//! Native, wall-paced replay for measuring the raw-IQ tracking stage.
//! Observation deadlines run independently from the decoder.

use super::{invalid, line, HashReader, Recording, Result};
use crate::receiver::tracking::{stream_fleets, FleetBlock, TrackedPacket};
use serde::Serialize;
use serde_json::json;
use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

const SAMPLE_NS: u64 = 4;
const BYTES_PER_SAMPLE: u64 = 4;
const PERIOD_NS: u64 = 200_000_000;
const PERIOD_SAMPLES: u64 = PERIOD_NS / SAMPLE_NS;
const QUEUE_BLOCKS: usize = 32;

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

struct TimedInput<'a, R> {
    reader: R,
    origin: Instant,
    first_ns: u64,
    bytes: u64,
    last_read_ns: &'a Cell<u64>,
}

impl<R: Read> Read for TimedInput<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.reader.read(buf)?;
        if n > 0 {
            self.bytes += n as u64;
            // At 250 MS/s with four bytes per complex sample, each
            // additional byte represents one nanosecond on the replay clock.
            let available = self.first_ns + self.bytes;
            if let Some(delay) = Duration::from_nanos(available).checked_sub(self.origin.elapsed())
            {
                std::thread::sleep(delay);
            }
            self.last_read_ns.set(elapsed_ns(self.origin));
        }
        Ok(n)
    }
}

struct DecodedBlock {
    span: Span,
    block: FleetBlock,
    last_input_read_ns: u64,
    decode_ready_ns: u64,
}

enum DecoderEvent {
    Block(DecodedBlock),
    Finished(Result<String>),
}

#[derive(Serialize)]
struct Observation {
    packet: TrackedPacket,
    segment_storage_offset: u64,
    receive_offset_ns: f64,
    input_scheduled_available_ns: u64,
    input_observed_read_ns: u64,
    decode_ready_ns: u64,
}

#[derive(Default)]
struct Window {
    on_time_packets: usize,
    latest: BTreeMap<u16, Observation>,
}

struct Publication {
    spans: Vec<Span>,
    wait_ns: u64,
    total: u64,
    current: u64,
    decoded_through_at_cutoff: u64,
    progress: VecDeque<(u64, u64)>,
    pending: BTreeMap<u64, Window>,
    late: u64,
    on_time: u64,
    complete: u64,
}

impl Publication {
    fn deadline(&self, period: u64) -> u64 {
        (period + 1) * PERIOD_NS + self.wait_ns
    }

    fn observe(&mut self, block: DecodedBlock, out: &mut impl Write) -> Result<()> {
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
                input_observed_read_ns: block.last_input_read_ns,
                decode_ready_ns: block.decode_ready_ns,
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
            if window
                .latest
                .get(&fleet)
                .is_none_or(|old| observation.receive_offset_ns > old.receive_offset_ns)
            {
                window.latest.insert(fleet, observation);
            }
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
        line(
            out,
            &json!({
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
            }),
        )?;
        self.current += 1;
        Ok(())
    }
}

fn decode(
    recording: &Recording,
    file: impl Read,
    spans: &[Span],
    origin: Instant,
    tx: &SyncSender<DecoderEvent>,
) -> Result<String> {
    let mut input = HashReader::new(file);
    for &span in spans {
        let read_ns = Cell::new(0);
        let source = TimedInput {
            reader: (&mut input).take(span.sample_count * BYTES_PER_SAMPLE),
            origin,
            first_ns: span.clock_start * SAMPLE_NS,
            bytes: 0,
            last_read_ns: &read_ns,
        };
        let report = stream_fleets(source, |block| {
            let update = DecodedBlock {
                span,
                block,
                last_input_read_ns: read_ns.get(),
                decode_ready_ns: elapsed_ns(origin),
            };
            tx.send(DecoderEvent::Block(update))
                .map_err(|_| invalid("paced observation publisher disconnected"))
        })?;
        if report.source_samples != span.sample_count {
            return Err(invalid(
                "paced input ended before the declared segment boundary",
            ));
        }
    }
    if input.read(&mut [0])? != 0 {
        return Err(invalid("paced input grew after recording validation"));
    }
    let digest = input.digest();
    recording.verify_digest(&digest)?;
    Ok(digest)
}

fn run(
    mut publication: Publication,
    rx: Receiver<DecoderEvent>,
    origin: Instant,
    mut out: impl Write,
) -> Result<()> {
    let mut digest = None;
    while digest.is_none() || publication.current < publication.total {
        if publication.current == publication.total {
            match rx
                .recv()
                .map_err(|_| invalid("paced decoder disconnected"))?
            {
                DecoderEvent::Block(block) => publication.observe(block, &mut out)?,
                DecoderEvent::Finished(result) => digest = Some(result?),
            }
            continue;
        }
        let wait = Duration::from_nanos(publication.deadline(publication.current))
            .saturating_sub(origin.elapsed());
        if digest.is_some() {
            std::thread::sleep(wait);
        } else {
            match rx.recv_timeout(wait) {
                Ok(DecoderEvent::Block(block)) => publication.observe(block, &mut out)?,
                Ok(DecoderEvent::Finished(result)) => digest = Some(result?),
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
                    Ok(DecoderEvent::Block(block)) => publication.observe(block, &mut out)?,
                    Ok(DecoderEvent::Finished(result)) => digest = Some(result?),
                    Err(_) => break,
                }
            }
            publication.close(elapsed_ns(origin), &mut out)?;
        }
    }
    line(
        &mut out,
        &json!({
            "event": "ku_observation_replay_end", "dataset_sha512": digest,
            "period_count": publication.total, "fully_processed_period_count": publication.complete,
            "on_time_packet_count": publication.on_time, "late_packet_count": publication.late,
            "finished_ns": elapsed_ns(origin)
        }),
    )
}

impl Recording {
    /// Replay local IQ at the nominal ADC sample rate while measuring
    /// independently scheduled 200 ms observation cutoffs.
    pub fn track_paced_file(&self, mut output: impl Write, wait_ms: u64) -> Result<()> {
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
                "period_ns": PERIOD_NS, "wait_ns": wait_ns, "spans": spans,
            }),
        )?;
        let origin = Instant::now();
        std::thread::scope(|scope| {
            let (tx, rx) = mpsc::sync_channel(QUEUE_BLOCKS);
            let decoder_spans = spans.clone();
            scope.spawn(move || {
                let result = decode(self, file, &decoder_spans, origin, &tx);
                let _ = tx.send(DecoderEvent::Finished(result));
            });
            let publication = Publication {
                spans,
                wait_ns,
                total,
                current: 0,
                decoded_through_at_cutoff: 0,
                progress: VecDeque::new(),
                pending: BTreeMap::new(),
                late: 0,
                on_time: 0,
                complete: 0,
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
    fn cutoff_keeps_latest_ready_fleet_and_ignores_late_progress() {
        let span = Span {
            storage_start: 0,
            sample_count: 2 * PERIOD_SAMPLES,
            clock_start: 0,
        };
        let mut publication = Publication {
            spans: vec![span],
            wait_ns: 60_000_000,
            total: 2,
            current: 0,
            decoded_through_at_cutoff: 0,
            progress: VecDeque::new(),
            pending: BTreeMap::new(),
            late: 0,
            on_time: 0,
            complete: 0,
        };
        let block = |ready, progress, sample, counter| DecodedBlock {
            span,
            block: FleetBlock {
                settled_sample_end_exclusive: progress,
                packets: vec![TrackedPacket {
                    fleet_number: 7,
                    counter,
                    counter_14bit: counter as u16,
                    gps_ns: 1_450_000_000_000_000_000,
                    allocation_sha256: "test".into(),
                    pss_sample_offset: sample,
                    input_available_through_sample_exclusive: progress,
                    source: "tracked",
                    reused_pilot_counter: None,
                }],
            },
            decode_ready_ns: ready,
            last_input_read_ns: ready - 1,
        };
        let mut out = Vec::new();
        publication
            .observe(block(250_000_000, PERIOD_SAMPLES - 1, 20.0, 1), &mut out)
            .unwrap();
        publication
            .observe(block(260_000_000, PERIOD_SAMPLES - 1, 21.0, 2), &mut out)
            .unwrap();
        publication
            .observe(block(260_000_001, PERIOD_SAMPLES, 22.0, 3), &mut out)
            .unwrap();
        publication.close(270_000_000, &mut out).unwrap();
        publication
            .observe(block(280_000_000, PERIOD_SAMPLES, 23.0, 4), &mut out)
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
        assert_eq!(rows[2]["event"], "late_ku_observation");
        assert_eq!(rows[3]["selected"], json!([]));
        assert_eq!(publication.late, 2);
    }
}
