//! Native, wall-paced replay for measuring the raw-IQ tracking stage.
//! Observation deadlines run independently from the decoder.

mod input;
use self::input::{Chunk, QueuedIq, ReceiveTiming, VerifiedSource, CHUNK_BYTES, QUEUE_CHUNKS};
use super::{invalid, line, Recording, Result};
use crate::receiver::tracking::{
    prepare_fleet_blocks, FleetBlock, FleetTracker, PreparedFleetBlock, TrackedPacket,
};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

const SAMPLE_NS: u64 = 4;
const BYTES_PER_SAMPLE: u64 = 4;
const PERIOD_NS: u64 = 200_000_000;
const PERIOD_SAMPLES: u64 = PERIOD_NS / SAMPLE_NS;
const QUEUE_BLOCKS: usize = 32;
const PREPARED_QUEUE_BLOCKS: usize = 2;

#[derive(Clone, Copy, Serialize)]
struct Span {
    storage_start: u64,
    sample_count: u64,
    clock_start: u64,
}

impl Span {
    fn end(self) -> u64 {
        self.clock_start + self.sample_count
    }
}

fn elapsed_ns(origin: Instant) -> u64 {
    origin.elapsed().as_nanos() as u64
}

fn search_expired(span: Span, peak_end: u64, wait_ns: u64, now_ns: u64) -> bool {
    let end_ns = (span.clock_start + peak_end.min(span.sample_count)) * SAMPLE_NS;
    let last_period = (end_ns - 1) / PERIOD_NS;
    now_ns > (last_period + 1) * PERIOD_NS + wait_ns
}

struct DecodedBlock {
    span: Span,
    block: FleetBlock,
    last_input_chunk_ready_ns: u64,
    last_input_read_ns: u64,
    decode_ready_ns: u64,
}

enum DecoderEvent {
    Block(DecodedBlock),
    Finished(Result<Pipeline>),
}

#[derive(Serialize)]
struct PreparationTiming {
    elapsed_ns: u64,
    input_wait_ns: u64,
    input_copy_ns: u64,
    coarse_search_ns: u64,
    block_delivery_ns: u64,
}

#[derive(Serialize)]
struct DecoderTiming {
    elapsed_ns: u64,
    input_wait_ns: u64,
    input_copy_ns: u64,
    block_delivery_ns: u64,
    processing_ns: u64,
}

struct Pipeline {
    source: VerifiedSource,
    preparation: PreparationTiming,
    decoder: DecoderTiming,
}

struct PreparedBlock {
    span: Span,
    block: PreparedFleetBlock,
    last_input_chunk_ready_ns: u64,
    last_input_read_ns: u64,
}

#[derive(Serialize)]
struct Observation {
    packet: TrackedPacket,
    broadcast_gps_ns: String,
    segment_storage_offset: u64,
    receive_offset_ns: f64,
    input_scheduled_available_ns: u64,
    input_chunk_ready_ns: u64,
    input_observed_read_ns: u64,
    decode_ready_ns: u64,
    publisher_observed_ns: u64,
}

#[derive(Default)]
struct Window {
    on_time_packets: usize,
    latest: BTreeMap<u16, Observation>,
    other_on_time: Vec<Observation>,
}

#[derive(Serialize)]
struct DiscardedRange {
    segment_storage_offset: u64,
    start_sample: u64,
    end_sample_exclusive: u64,
    clock_start_ns: u64,
    clock_end_ns: u64,
    first_recorded_ns: u64,
    last_recorded_ns: u64,
    locks_reset: usize,
}

struct Publication {
    spans: Vec<Span>,
    audit_packets: bool,
    wait_ns: u64,
    total: u64,
    current: u64,
    decoded_through_at_cutoff: u64,
    progress: VecDeque<(u64, u64)>,
    pending: BTreeMap<u64, Window>,
    late: u64,
    on_time: u64,
    complete: u64,
    skipped_samples: u64,
    skipped_blocks: u64,
    pending_discard: Option<DiscardedRange>,
}

impl Publication {
    fn deadline(&self, period: u64) -> u64 {
        (period + 1) * PERIOD_NS + self.wait_ns
    }

    fn observe(
        &mut self,
        block: DecodedBlock,
        observed_ns: u64,
        out: &mut impl Write,
    ) -> Result<()> {
        if let Some(skipped) = block.block.skipped {
            let start = skipped.samples.start;
            let end = skipped.samples.end;
            self.skipped_samples += end - start;
            self.skipped_blocks += 1;
            let offset = block.span.storage_start;
            let clock_end_ns = (block.span.clock_start + end) * SAMPLE_NS;
            if let Some(previous) = self.pending_discard.as_mut().filter(|range| {
                range.segment_storage_offset == offset && range.end_sample_exclusive == start
            }) {
                previous.end_sample_exclusive = end;
                previous.clock_end_ns = clock_end_ns;
                previous.last_recorded_ns = block.decode_ready_ns;
                previous.locks_reset += skipped.locks_reset;
            } else {
                self.flush_discard(out)?;
                self.pending_discard = Some(DiscardedRange {
                    segment_storage_offset: offset,
                    start_sample: start,
                    end_sample_exclusive: end,
                    clock_start_ns: (block.span.clock_start + start) * SAMPLE_NS,
                    clock_end_ns,
                    first_recorded_ns: block.decode_ready_ns,
                    last_recorded_ns: block.decode_ready_ns,
                    locks_reset: skipped.locks_reset,
                });
            }
            return Ok(());
        }
        self.flush_discard(out)?;
        if self.current < self.total {
            self.progress.push_back((
                block.decode_ready_ns,
                block.span.clock_start + block.block.settled_sample_end_exclusive,
            ));
        }
        for packet in block.block.packets {
            let offset =
                (block.span.clock_start as f64 + packet.pss_sample_offset) * SAMPLE_NS as f64;
            let period = offset.floor() as u64 / PERIOD_NS;
            let observation = Observation {
                input_scheduled_available_ns: (block.span.clock_start
                    + packet.input_available_through_sample_exclusive)
                    * SAMPLE_NS,
                segment_storage_offset: block.span.storage_start,
                receive_offset_ns: offset,
                input_chunk_ready_ns: block.last_input_chunk_ready_ns,
                input_observed_read_ns: block.last_input_read_ns,
                decode_ready_ns: block.decode_ready_ns,
                publisher_observed_ns: observed_ns,
                broadcast_gps_ns: packet.gps_ns.to_string(),
                packet,
            };
            if period >= self.total {
                return Err(invalid("tracked packet is outside its replay clock"));
            }
            if period < self.current || block.decode_ready_ns > self.deadline(period) {
                self.late += 1;
                line(
                    out,
                    &json!({"event": "late_ku_observation", "period": period,
                    "deadline_ns": self.deadline(period), "observation": observation}),
                )?;
                continue;
            }
            self.on_time += 1;
            let window = self.pending.entry(period).or_default();
            window.on_time_packets += 1;
            let fleet = observation.packet.fleet_number;
            let other = if window
                .latest
                .get(&fleet)
                .is_none_or(|old| observation.receive_offset_ns > old.receive_offset_ns)
            {
                window.latest.insert(fleet, observation)
            } else {
                Some(observation)
            };
            if self.audit_packets {
                window.other_on_time.extend(other);
            }
        }
        Ok(())
    }

    fn flush_discard(&mut self, out: &mut impl Write) -> Result<()> {
        if let Some(range) = self.pending_discard.take() {
            line(out, &json!({"event":"expired_ku_samples", "range":range}))?;
        }
        Ok(())
    }

    fn close(&mut self, now_ns: u64, out: &mut impl Write) -> Result<()> {
        let index = self.current;
        let deadline = self.deadline(index);
        while self
            .progress
            .front()
            .is_some_and(|&(when, _)| when <= deadline)
        {
            let (_, through) = self.progress.pop_front().unwrap();
            self.decoded_through_at_cutoff = self.decoded_through_at_cutoff.max(through);
        }
        let first = index * PERIOD_SAMPLES;
        let end = first + PERIOD_SAMPLES;
        let mut samples = 0u64;
        let mut last = None;
        let start_index = self.spans.partition_point(|s| s.end() <= first);
        for span in self.spans[start_index..]
            .iter()
            .take_while(|s| s.clock_start < end)
        {
            let through = span.end().min(end);
            samples += through - span.clock_start.max(first);
            last = Some(through);
        }
        let tracked = last.map(|s| self.decoded_through_at_cutoff >= s);
        self.complete += u64::from(tracked == Some(true));
        let window = self.pending.remove(&index).unwrap_or_default();
        let observations = window.latest.into_values().collect::<Vec<_>>();
        let mut row = json!({
                "event": "ku_observation_period",
                "period": index, "start_ns": first * SAMPLE_NS, "end_ns": end * SAMPLE_NS,
                "deadline_ns": deadline, "published_ns": now_ns,
                "scheduled_capture_samples": samples,
                "tracking_complete_at_deadline": tracked,
                "last_settled_sample_at_deadline": self.decoded_through_at_cutoff,
                "verified_on_time_count": window.on_time_packets,
                "selected": observations,
                "dataset_verification": "pending_until_replay_end",
                "position_ecef_m": null,
                "position_unavailable_reason": "requires calibrated ranging and an observable navigation solution"
        });
        if self.audit_packets {
            row["other_on_time"] = json!(window.other_on_time);
        }
        line(out, &row)?;
        self.current += 1;
        Ok(())
    }
}

fn admit_block(span: Span, peak_end: u64, origin: Instant, expiry_wait_ns: Option<u64>) -> bool {
    expiry_wait_ns.is_none_or(|wait| !search_expired(span, peak_end, wait, elapsed_ns(origin)))
}

fn prepare(
    chunks: Receiver<Chunk>,
    spans: &[Span],
    origin: Instant,
    expiry_wait_ns: Option<u64>,
    tx: SyncSender<PreparedBlock>,
) -> Result<PreparationTiming> {
    let timing = ReceiveTiming::default();
    let started = Instant::now();
    let mut search = 0;
    let mut delivery = 0;
    let mut input = QueuedIq::new(chunks, origin, &timing);
    for &span in spans {
        let source = (&mut input).take(span.sample_count * BYTES_PER_SAMPLE);
        let count = prepare_fleet_blocks(
            source,
            |peak_end| admit_block(span, peak_end, origin, expiry_wait_ns),
            |block| {
                search += block.coarse_search_ns;
                let update = PreparedBlock {
                    span,
                    block,
                    last_input_chunk_ready_ns: timing.last_source_ready_ns.get(),
                    last_input_read_ns: timing.last_read_ns.get(),
                };
                let start = Instant::now();
                tx.send(update)
                    .map_err(|_| invalid("paced frame decoder disconnected"))?;
                delivery += elapsed_ns(start);
                Ok(())
            },
        )?;
        if count != span.sample_count {
            return Err(invalid(
                "paced input ended before the declared segment boundary",
            ));
        }
    }
    if input.read(&mut [0])? != 0 {
        return Err(invalid("paced input grew after recording validation"));
    }
    Ok(PreparationTiming {
        elapsed_ns: elapsed_ns(started),
        input_wait_ns: timing.wait_ns.get(),
        input_copy_ns: timing.copy_ns.get(),
        coarse_search_ns: search,
        block_delivery_ns: delivery,
    })
}

fn decode_prepared(
    rx: Receiver<PreparedBlock>,
    origin: Instant,
    expiry_wait_ns: Option<u64>,
    tx: &SyncSender<DecoderEvent>,
) -> Result<DecoderTiming> {
    let started = Instant::now();
    let mut input_wait_ns = 0;
    let mut delivery = 0;
    let mut tracker = FleetTracker::default();
    let mut last_segment = None;
    loop {
        let start = Instant::now();
        let prepared = rx.recv();
        input_wait_ns += elapsed_ns(start);
        let Ok(PreparedBlock {
            span,
            block,
            last_input_chunk_ready_ns,
            last_input_read_ns,
        }) = prepared
        else {
            break;
        };
        if last_segment != Some(span.storage_start) {
            tracker = FleetTracker::default();
            last_segment = Some(span.storage_start);
        }
        let block = tracker.consume(block, |peak_end| {
            admit_block(span, peak_end, origin, expiry_wait_ns)
        });
        let update = DecodedBlock {
            span,
            block,
            last_input_chunk_ready_ns,
            last_input_read_ns,
            decode_ready_ns: elapsed_ns(origin),
        };
        let start = Instant::now();
        tx.send(DecoderEvent::Block(update))
            .map_err(|_| invalid("paced observation publisher disconnected"))?;
        delivery += elapsed_ns(start);
    }
    let elapsed_ns = elapsed_ns(started);
    Ok(DecoderTiming {
        elapsed_ns,
        input_wait_ns,
        // Prepared samples transfer by ownership. Byte copies are timed
        // by the input reader in the preparation stage.
        input_copy_ns: 0,
        block_delivery_ns: delivery,
        processing_ns: elapsed_ns.saturating_sub(input_wait_ns + delivery),
    })
}

fn decode(
    chunks: Receiver<Chunk>,
    spans: &[Span],
    origin: Instant,
    expiry_wait_ns: Option<u64>,
    tx: &SyncSender<DecoderEvent>,
) -> Result<(PreparationTiming, DecoderTiming)> {
    std::thread::scope(|scope| {
        let (prepared_tx, prepared_rx) = mpsc::sync_channel(PREPARED_QUEUE_BLOCKS);
        let feeder =
            scope.spawn(move || prepare(chunks, spans, origin, expiry_wait_ns, prepared_tx));
        let decoder = decode_prepared(prepared_rx, origin, expiry_wait_ns, tx)?;
        let preparation = feeder
            .join()
            .map_err(|_| invalid("paced coarse search panicked"))??;
        Ok((preparation, decoder))
    })
}

fn run(
    mut publication: Publication,
    rx: Receiver<DecoderEvent>,
    origin: Instant,
    mut out: impl Write,
) -> Result<()> {
    let mut pipeline = None;
    while pipeline.is_none() || publication.current < publication.total {
        if publication.current == publication.total {
            match rx
                .recv()
                .map_err(|_| invalid("paced decoder disconnected"))?
            {
                DecoderEvent::Block(block) => {
                    publication.observe(block, elapsed_ns(origin), &mut out)?
                }
                DecoderEvent::Finished(result) => pipeline = Some(result?),
            }
            continue;
        }
        let wait = Duration::from_nanos(publication.deadline(publication.current))
            .saturating_sub(origin.elapsed());
        if pipeline.is_some() {
            std::thread::sleep(wait);
        } else {
            match rx.recv_timeout(wait) {
                Ok(DecoderEvent::Block(block)) => {
                    publication.observe(block, elapsed_ns(origin), &mut out)?
                }
                Ok(DecoderEvent::Finished(result)) => pipeline = Some(result?),
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(invalid("paced decoder disconnected"))
                }
            }
        }
        // Account for data that was queued before the deadline. The
        // worker's time stamp still governs eligibility.
        if elapsed_ns(origin) >= publication.deadline(publication.current) {
            for _ in 0..QUEUE_BLOCKS {
                match rx.try_recv() {
                    Ok(DecoderEvent::Block(block)) => {
                        publication.observe(block, elapsed_ns(origin), &mut out)?
                    }
                    Ok(DecoderEvent::Finished(result)) => pipeline = Some(result?),
                    Err(_) => break,
                }
            }
            publication.close(elapsed_ns(origin), &mut out)?;
        }
    }
    let pipeline = pipeline.unwrap();
    publication.flush_discard(&mut out)?;
    line(
        &mut out,
        &json!({
            "event": "ku_observation_replay_end", "dataset_sha512": pipeline.source.sha512,
            "pipeline": {"source":pipeline.source.timing, "preparation":pipeline.preparation, "decoder":pipeline.decoder},
            "period_count": publication.total, "fully_processed_period_count": publication.complete,
            "on_time_packet_count": publication.on_time, "late_packet_count": publication.late,
            "skipped_sample_count": publication.skipped_samples, "skipped_block_count": publication.skipped_blocks,
            "finished_ns": elapsed_ns(origin)
        }),
    )
}

impl Recording {
    /// Replay local IQ at the nominal ADC sample rate while measuring
    /// independently scheduled 200 ms observation cutoffs.
    pub fn track_paced_file(&self, output: impl Write, wait_ms: u64) -> Result<()> {
        self.track_paced_file_impl(output, wait_ms, false, false)
    }

    pub fn track_paced_file_skipping_expired(
        &self,
        output: impl Write,
        wait_ms: u64,
    ) -> Result<()> {
        self.track_paced_file_impl(output, wait_ms, true, false)
    }

    /// Include timely packets that were displaced by another packet of the same fleet.
    pub fn track_paced_file_with_packet_audit(
        &self,
        output: impl Write,
        wait_ms: u64,
        skip_expired: bool,
    ) -> Result<()> {
        self.track_paced_file_impl(output, wait_ms, skip_expired, true)
    }

    fn track_paced_file_impl(
        &self,
        mut output: impl Write,
        wait_ms: u64,
        skip_expired: bool,
        audit_packets: bool,
    ) -> Result<()> {
        if self.bytes_per_tick != 4 {
            return Err(invalid("paced frame tracking requires one ci16 ADC lane"));
        }
        let (file, bytes) = self.checked_file()?;
        let total_samples = bytes / BYTES_PER_SAMPLE;
        let mut spans = Vec::new();
        let mut storage_start = 0;
        let mut clock_start = 0u64;
        let stops = self
            .metadata
            .captures
            .iter()
            .map(|s| {
                (
                    s.start - self.metadata.global.offset,
                    s.missing_before.unwrap_or(0),
                )
            })
            .chain(std::iter::once((total_samples, 0)));
        for (next, missing) in stops {
            if next > storage_start {
                spans.push(Span {
                    storage_start,
                    sample_count: next - storage_start,
                    clock_start,
                });
            }
            clock_start = clock_start
                .checked_add(next - storage_start)
                .and_then(|end| end.checked_add(missing))
                .ok_or_else(|| invalid("paced sample clock overflow"))?;
            storage_start = next;
        }
        let span_ns = clock_start
            .checked_mul(SAMPLE_NS)
            .ok_or_else(|| invalid("paced replay duration overflow"))?;
        let wait_ns = wait_ms
            .checked_mul(1_000_000)
            .ok_or_else(|| invalid("paced publication wait overflow"))?;
        let total = span_ns.div_ceil(PERIOD_NS);
        total
            .checked_mul(PERIOD_NS)
            .and_then(|end| end.checked_add(wait_ns))
            .ok_or_else(|| invalid("paced replay deadline overflow"))?;
        line(
            &mut output,
            &json!({
                "event": "ku_observation_replay_start", "schema": "leopnt-ku-paced-iq/v1",
                "diagnostic": true, "source": "recorded_ci16_paced_from_storage_clock",
                "metadata_sha256": self.metadata_sha256,
                "expected_dataset_sha512": self.metadata.global.sha512,
                "stored_samples": total_samples, "nominal_duration_ns": span_ns,
                "sample_index_origin": self.metadata.global.offset.to_string(),
                "input_chunk_bytes": CHUNK_BYTES, "input_queue_chunks": QUEUE_CHUNKS,
                "prepared_queue_blocks": PREPARED_QUEUE_BLOCKS,
                "skip_expired": skip_expired,
                "audit_packets": audit_packets,
                "period_ns": PERIOD_NS, "wait_ns": wait_ns, "spans": spans,
            }),
        )?;
        let origin = Instant::now();
        std::thread::scope(|scope| {
            let (tx, rx) = mpsc::sync_channel(QUEUE_BLOCKS);
            let (send_chunks, recv_chunks) = mpsc::sync_channel(QUEUE_CHUNKS);
            let source_spans = spans.clone();
            let source =
                scope.spawn(move || input::feed(self, file, &source_spans, origin, send_chunks));
            let decoder_spans = spans.clone();
            scope.spawn(move || {
                let decoder = decode(
                    recv_chunks,
                    &decoder_spans,
                    origin,
                    skip_expired.then_some(wait_ns),
                    &tx,
                );
                let result = source
                    .join()
                    .map_err(|_| invalid("paced file reader panicked"))
                    .and_then(|source| source)
                    .and_then(|source| {
                        decoder.map(|(preparation, decoder)| Pipeline {
                            source,
                            preparation,
                            decoder,
                        })
                    });
                let _ = tx.send(DecoderEvent::Finished(result));
            });
            let publication = Publication {
                spans,
                audit_packets,
                wait_ns,
                total,
                current: 0,
                decoded_through_at_cutoff: 0,
                progress: VecDeque::new(),
                pending: BTreeMap::new(),
                late: 0,
                on_time: 0,
                complete: 0,
                skipped_samples: 0,
                skipped_blocks: 0,
                pending_discard: None,
            };
            run(publication, rx, origin, output)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn an_open_boundary_gate_keeps_its_samples() {
        let span = Span {
            storage_start: 0,
            sample_count: PERIOD_SAMPLES + 2,
            clock_start: 0,
        };
        let wait = 60_000_000;
        let expired = PERIOD_NS + wait + 1;
        assert!(search_expired(span, PERIOD_SAMPLES, wait, expired));
        assert!(!search_expired(span, PERIOD_SAMPLES + 1, wait, expired));
        let truncated = Span {
            sample_count: PERIOD_SAMPLES,
            ..span
        };
        assert!(search_expired(truncated, PERIOD_SAMPLES + 1, wait, expired));
    }

    #[test]
    fn cutoff_keeps_latest_ready_fleet_and_ignores_late_progress() {
        let span = Span {
            storage_start: 0,
            sample_count: 2 * PERIOD_SAMPLES,
            clock_start: 0,
        };
        let mut publication = Publication {
            spans: vec![span],
            audit_packets: true,
            wait_ns: 60_000_000,
            total: 2,
            current: 0,
            decoded_through_at_cutoff: 0,
            progress: VecDeque::new(),
            pending: BTreeMap::new(),
            late: 0,
            on_time: 0,
            complete: 0,
            skipped_samples: 0,
            skipped_blocks: 0,
            pending_discard: None,
        };
        let block = |ready, progress, sample, counter| DecodedBlock {
            span,
            block: FleetBlock {
                settled_sample_end_exclusive: progress,
                skipped: None,
                packets: vec![TrackedPacket {
                    fleet_number: 7,
                    counter,
                    counter_14bit: counter as u16,
                    gps_ns: 1_450_000_000_000_000_003,
                    allocation_sha256: "test".into(),
                    pss_sample_offset: sample,
                    input_available_through_sample_exclusive: progress,
                    source: "tracked",
                    reused_pilot_counter: None,
                }],
            },
            decode_ready_ns: ready,
            last_input_chunk_ready_ns: ready - 2,
            last_input_read_ns: ready - 1,
        };
        let mut out = Vec::new();
        publication
            .observe(
                block(250_000_000, PERIOD_SAMPLES - 1, 20.0, 1),
                250_000_001,
                &mut out,
            )
            .unwrap();
        publication
            .observe(
                block(260_000_000, PERIOD_SAMPLES - 1, 21.0, 2),
                260_000_001,
                &mut out,
            )
            .unwrap();
        publication
            .observe(
                block(260_000_001, PERIOD_SAMPLES, 22.0, 3),
                260_000_002,
                &mut out,
            )
            .unwrap();
        publication.close(270_000_000, &mut out).unwrap();
        publication
            .observe(
                block(280_000_000, PERIOD_SAMPLES, 23.0, 4),
                280_000_001,
                &mut out,
            )
            .unwrap();
        publication.close(460_000_000, &mut out).unwrap();
        let rows: Vec<Value> = std::str::from_utf8(&out)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(rows[1]["tracking_complete_at_deadline"], false);
        assert_eq!(rows[1]["selected"][0]["packet"]["counter"], 2);
        assert_eq!(rows[1]["verified_on_time_count"], 2);
        assert_eq!(rows[1]["other_on_time"][0]["packet"]["counter"], 1);
        assert_eq!(
            rows[1]["other_on_time"][0]["broadcast_gps_ns"],
            "1450000000000000003"
        );
        assert_eq!(rows[1]["selected"][0]["publisher_observed_ns"], 260_000_001);
        assert_eq!(rows[2]["event"], "late_ku_observation");
        assert_eq!(rows[3]["selected"], json!([]));
        assert_eq!(publication.late, 2);
    }
}
