//! Bounded replay of a single ADC lane. A verified control frame opens
//! narrow searches at the nominal OFDM frame period.

use super::{
    focus::{self, PilotFit},
    resample, SOURCE_RATE_HZ,
};
use crate::complex::Complex32;
use crate::grid::FRAME_RATE_HZ;
use crate::{Error, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::ops::Range;

const PERIOD_SAMPLES: f64 = SOURCE_RATE_HZ / FRAME_RATE_HZ as f64;
const GATE_RADIUS: u64 = 256;
const MAX_MISSES: u16 = 12;
const COUNTER_MODULUS: u16 = 1 << 14;
// The detector searches within the PSS repetition, and focused decoding
// needs enough subsequent pilot symbols to estimate residual clock drift.
const LEAD: u64 = 1024;
const DETECTOR_TAIL: u64 = 1024;
const PILOT_TAIL: u64 = 106_000;

#[derive(Clone, Debug, Serialize)]
pub struct TrackedPacket {
    pub fleet_number: u16,
    pub counter: u32,
    pub counter_14bit: u16,
    pub gps_ns: i64,
    pub allocation_sha256: String,
    pub pss_sample_offset: f64,
    pub input_available_through_sample_exclusive: u64,
    pub source: &'static str,
    pub reused_pilot_counter: Option<u32>,
}

#[derive(Debug, Default, Serialize)]
pub struct TrackingReport {
    pub source_samples: u64,
    pub acquisition_searches: u64,
    pub predicted_searches: u64,
    pub predicted_searches_without_verified_match: u64,
    pub drops_to_acquisition: u64,
    pub reused_pilot_packets: u64,
    pub full_pilot_retries: u64,
    pub packets: Vec<TrackedPacket>,
}

#[derive(Clone, Copy)]
struct FitReference {
    pilot: PilotFit,
    counter: u32,
    pss_sample_offset: f64,
}

struct Packet {
    observed: TrackedPacket,
    fresh_fit: Option<FitReference>,
}

#[derive(Default)]
struct Probe {
    pss_in_gate: bool,
    packets: Vec<Packet>,
}

struct Adc<R> {
    input: R,
    first: u64,
    samples: Vec<Complex32>,
    bytes: Vec<u8>,
    eof: bool,
}

impl<R: Read> Adc<R> {
    fn new(input: R) -> Self {
        Self {
            input,
            first: 0,
            samples: Vec::new(),
            bytes: Vec::new(),
            eof: false,
        }
    }

    fn end(&self) -> u64 {
        self.first + self.samples.len() as u64
    }

    fn read_window(&mut self, gate: &Range<u64>, tail: u64) -> Result<()> {
        // Align each crop to the original polyphase grid. Keep the receive
        // filter stencil and the detector context before the earliest peak.
        let first = gate.start.saturating_sub(LEAD) / resample::DOWN as u64 * resample::DOWN as u64;
        let end = gate.end + tail;
        let discard = first
            .saturating_sub(self.first)
            .min(self.samples.len() as u64) as usize;
        self.samples.drain(..discard);
        self.first += discard as u64;
        if !self.eof && self.end() < end {
            let previous_end = self.end();
            let missing_bytes = (end - previous_end) * 4;
            self.bytes.clear();
            (&mut self.input)
                .take(missing_bytes)
                .read_to_end(&mut self.bytes)?;
            if self.bytes.len() % 4 != 0 {
                return Err(Error::Receiver {
                    reason: "partial complex ci16 ADC sample".into(),
                });
            }
            // All bytes still pass through the reader and its digest. Only
            // convert samples that can contribute to the upcoming search.
            let skipped = first
                .saturating_sub(previous_end)
                .min(self.bytes.len() as u64 / 4) as usize;
            self.first += skipped as u64;
            self.samples.extend(
                self.bytes[skipped * 4..]
                    .chunks_exact(4)
                    .map(crate::iq::ci16_le),
            );
            self.eof = self.end() < end;
        }
        Ok(())
    }

    fn probe(
        &mut self,
        gate: &Range<u64>,
        source: &'static str,
        hint: Option<FitReference>,
    ) -> Result<Probe> {
        let tail = if hint.is_some() {
            focus::WARM_TAIL_SAMPLES
        } else {
            PILOT_TAIL
        };
        self.read_window(gate, tail)?;
        Ok(self.decode_samples(&self.samples, self.first, gate, source, hint, &[]))
    }

    fn probe_buffered(
        &self,
        gate: &Range<u64>,
        source: &'static str,
        hint: Option<FitReference>,
        already_verified: &[TrackedPacket],
    ) -> Probe {
        if self.end() <= gate.start {
            return Probe::default();
        }
        let first = gate.start.saturating_sub(LEAD) / resample::DOWN as u64 * resample::DOWN as u64;
        let first = first.max(self.first);
        let tail = if hint.is_some() {
            focus::WARM_TAIL_SAMPLES
        } else {
            PILOT_TAIL
        };
        let end = (gate.end + tail).min(self.end());
        let samples = &self.samples[(first - self.first) as usize..(end - self.first) as usize];
        self.decode_samples(samples, first, gate, source, hint, already_verified)
    }

    fn decode_samples(
        &self,
        samples: &[Complex32],
        origin: u64,
        gate: &Range<u64>,
        source: &'static str,
        hint: Option<FitReference>,
        already_verified: &[TrackedPacket],
    ) -> Probe {
        let mut probe = Probe::default();
        if self.end() <= gate.start {
            return probe;
        }
        let search_start = gate.start.saturating_sub(128).saturating_sub(origin) as usize;
        let search_end =
            ((gate.end + DETECTOR_TAIL).min(origin + samples.len() as u64) - origin) as usize;
        let storage_sample =
            |epoch| origin as f64 + epoch * (resample::DOWN as f64 / resample::UP as f64);
        probe.packets = focus::decode_selected(
            samples,
            search_start..search_end,
            hint.map(|last| last.pilot),
            |epoch| {
                let pss = storage_sample(epoch);
                // A different cropping origin can round the same peak by
                // a few floating-point steps. Skip only a matching peak.
                !already_verified
                    .iter()
                    .any(|p| (p.pss_sample_offset - pss).abs() < 1e-6)
            },
        )
        .into_iter()
        .filter_map(|f| {
            let pss = storage_sample(f.pss_epoch?);
            if !(gate.start as f64..gate.end as f64).contains(&pss) {
                return None;
            }
            probe.pss_in_gate = true;
            let record = f.record.as_ref()?;
            let fresh_fit = f
                .sampling_scale
                .filter(|_| hint.is_none())
                .map(|scale| FitReference {
                    pilot: PilotFit {
                        scale,
                        cfo_hz: f.cfo_hz,
                    },
                    counter: record.counter,
                    pss_sample_offset: pss,
                });
            Some(Packet {
                fresh_fit,
                observed: TrackedPacket {
                    fleet_number: record.fleet_number,
                    counter: record.counter,
                    counter_14bit: record.counter_14bit,
                    gps_ns: record.gps.total_nanoseconds()?,
                    allocation_sha256: f.allocation_sha256()?,
                    pss_sample_offset: pss,
                    input_available_through_sample_exclusive: self.end(),
                    source,
                    reused_pilot_counter: hint.map(|reference| reference.counter),
                },
            })
        })
        .collect::<Vec<_>>();
        probe.packets.sort_by(|a, b| {
            a.observed
                .pss_sample_offset
                .total_cmp(&b.observed.pss_sample_offset)
        });
        probe
    }
}

fn expected_counter(last: u16, steps: u16) -> u16 {
    (last + steps) % COUNTER_MODULUS
}

fn predicted_sample(last: &TrackedPacket, steps: u16) -> u64 {
    (last.pss_sample_offset + f64::from(steps) * PERIOD_SAMPLES).round() as u64
}

fn predicted_gate(sample: u64) -> Range<u64> {
    sample.saturating_sub(GATE_RADIUS)..sample + GATE_RADIUS + 1
}

fn reusable_fit(fit: Option<FitReference>, predicted: u64) -> Option<FitReference> {
    fit.filter(|fit| {
        predicted as f64 - fit.pss_sample_offset <= f64::from(MAX_MISSES) * PERIOD_SAMPLES
    })
}

fn follows(p: &Packet, last: &TrackedPacket, steps: u16) -> bool {
    p.observed.fleet_number == last.fleet_number
        && p.observed.gps_ns > last.gps_ns
        && p.observed.counter_14bit == expected_counter(last.counter_14bit, steps)
}

/// Replay interleaved ci16 I/Q for one ADC lane and one continuous capture
/// segment. Probe using only earlier verified packets. An empty search gate
/// never generates a timing observation.
pub fn track(input: impl Read) -> Result<TrackingReport> {
    track_impl(input, false)
}

/// Test prefix decoding with a recent verified frame's pilot fit. When a
/// current PSS peak is present but prefix verification fails, refit its pilots.
pub fn track_reusing(input: impl Read) -> Result<TrackingReport> {
    track_impl(input, true)
}

fn track_impl(input: impl Read, reuse: bool) -> Result<TrackingReport> {
    let mut adc = Adc::new(input);
    let mut report = TrackingReport::default();
    let mut cursor = 0;
    let mut steps = 1;
    let mut locked = false;
    let mut reference = None::<FitReference>;
    loop {
        if adc.eof && cursor >= adc.end() {
            break;
        }
        if !locked {
            let gate_end = cursor + PERIOD_SAMPLES.ceil() as u64;
            let probe = adc.probe(&(cursor..gate_end), "acquisition", None)?;
            if cursor < adc.end() {
                report.acquisition_searches += 1;
            }
            cursor = gate_end;
            if let Some(first) = probe.packets.into_iter().next() {
                reference = first.fresh_fit;
                report.packets.push(first.observed);
                steps = 1;
                locked = true;
            }
            continue;
        }
        let last = report.packets.last().unwrap();
        let predicted = predicted_sample(last, steps);
        let gate = predicted_gate(predicted);
        cursor = gate.end;
        let hint = if reuse {
            reusable_fit(reference, predicted)
        } else {
            None
        };
        let eligible = |p: &Packet| follows(p, last, steps);
        let mut probe = adc.probe(&gate, "tracked", hint)?;
        probe.packets.retain(eligible);
        if hint.is_some() && probe.pss_in_gate && probe.packets.is_empty() {
            report.full_pilot_retries += 1;
            probe = adc.probe(&gate, "tracked", None)?;
            probe.packets.retain(eligible);
        }
        if gate.start >= adc.end() {
            break;
        }
        report.predicted_searches += 1;
        if probe.packets.len() == 1 {
            let packet = probe.packets.pop().unwrap();
            report.reused_pilot_packets +=
                u64::from(packet.observed.reused_pilot_counter.is_some());
            reference = packet.fresh_fit.or(reference);
            report.packets.push(packet.observed);
            steps = 1;
        } else {
            report.predicted_searches_without_verified_match += 1;
            if steps == MAX_MISSES {
                report.drops_to_acquisition += 1;
                locked = false;
            }
            steps += 1;
        }
    }
    report.source_samples = adc.end();
    Ok(report)
}

struct FleetLock {
    last: TrackedPacket,
    fit: Option<FitReference>,
    steps: u16,
}

/// Completed decision block on the capture segment's sample clock.
pub struct FleetBlock {
    pub settled_sample_end_exclusive: u64,
    pub packets: Vec<TrackedPacket>,
    pub skipped: Option<SkippedBlock>,
}

/// Raw samples deliberately advanced past on the capture segment clock.
pub struct SkippedBlock {
    pub samples: Range<u64>,
    pub locks_reset: usize,
}

/// Search for newly appearing fleets while maintaining independent
/// predictions and verified pilot references on the same ADC lane.
pub fn track_fleets(input: impl Read) -> Result<TrackingReport> {
    let mut packets = Vec::new();
    let mut report = stream_fleets(input, |block| {
        packets.extend(block.packets);
        Ok(())
    })?;
    packets.sort_by(|a, b| a.pss_sample_offset.total_cmp(&b.pss_sample_offset));
    report.packets = packets;
    Ok(report)
}

/// Send each completed block as soon as the receiver has processed it. The
/// returned report contains totals; packets are delivered to `publish`.
pub fn stream_fleets(
    input: impl Read,
    publish: impl FnMut(FleetBlock) -> Result<()>,
) -> Result<TrackingReport> {
    stream_fleets_admitted(input, |_| true, publish)
}

/// Decide whether to search a block using the exclusive upper bound of the
/// possible peak positions. Recheck after sample delivery before decoding.
pub(crate) fn stream_fleets_admitted(
    input: impl Read,
    mut admit: impl FnMut(u64) -> bool,
    mut publish: impl FnMut(FleetBlock) -> Result<()>,
) -> Result<TrackingReport> {
    let mut adc = Adc::new(input);
    let mut report = TrackingReport::default();
    let mut locks = BTreeMap::<u16, FleetLock>::new();
    let mut latest_gps = BTreeMap::<u16, i64>::new();
    let mut start = 0u64;
    let block_samples = PERIOD_SAMPLES.ceil() as u64;
    loop {
        let end = start + block_samples;
        let peak_limit = end + GATE_RADIUS;
        let admitted = admit(peak_limit);
        // A prediction belongs to the block containing its centre. Retain
        // sample context for gates that straddle either boundary.
        if admitted {
            adc.read_window(&(start.saturating_sub(GATE_RADIUS)..peak_limit), PILOT_TAIL)?;
        } else {
            // Advance the stream with only the lookbehind needed by the
            // following block. The producer still hashes the discarded IQ.
            adc.read_window(&(end.saturating_sub(GATE_RADIUS)..end), 0)?;
        }
        if start >= adc.end() {
            break;
        }
        if !admitted || !admit(peak_limit) {
            let locks_reset = locks.len();
            locks.clear();
            publish(FleetBlock {
                settled_sample_end_exclusive: start,
                packets: Vec::new(),
                skipped: Some(SkippedBlock {
                    samples: start..end.min(adc.end()),
                    locks_reset,
                }),
            })?;
            start = end;
            continue;
        }
        let mut packets = Vec::new();
        locks.retain(|&fleet, lock| {
            while lock.steps <= MAX_MISSES {
                let last = &lock.last;
                let predicted = predicted_sample(last, lock.steps);
                if predicted >= end {
                    return true;
                }
                let gate = predicted_gate(predicted);
                if gate.start >= adc.end() {
                    return true;
                }
                let hint = reusable_fit(lock.fit, predicted);
                let matches = |p: &Packet| follows(p, last, lock.steps);
                let mut probe = adc.probe_buffered(&gate, "tracked", hint, &[]);
                probe.packets.retain(matches);
                if hint.is_some() && probe.pss_in_gate && probe.packets.is_empty() {
                    report.full_pilot_retries += 1;
                    probe = adc.probe_buffered(&gate, "tracked", None, &[]);
                    probe.packets.retain(matches);
                }
                report.predicted_searches += 1;
                if probe.packets.len() == 1 {
                    let packet = probe.packets.pop().unwrap();
                    report.reused_pilot_packets +=
                        u64::from(packet.observed.reused_pilot_counter.is_some());
                    lock.last = packet.observed.clone();
                    lock.fit = packet.fresh_fit.or(lock.fit);
                    lock.steps = 1;
                    latest_gps.insert(fleet, packet.observed.gps_ns);
                    packets.push(packet.observed);
                } else {
                    report.predicted_searches_without_verified_match += 1;
                    lock.steps += 1;
                }
            }
            report.drops_to_acquisition += 1;
            false
        });

        report.acquisition_searches += 1;
        let probe = adc.probe_buffered(&(start..end), "acquisition", None, &packets);
        let mut discovery = BTreeMap::new();
        for packet in probe.packets {
            let fleet = packet.observed.fleet_number;
            if !locks.contains_key(&fleet)
                && latest_gps
                    .get(&fleet)
                    .is_none_or(|&gps| packet.observed.gps_ns > gps)
            {
                // Multiple verified candidates for one untracked identity
                // in a block are ambiguous. Leave that identity unlocked.
                discovery
                    .entry(fleet)
                    .and_modify(|p| *p = None)
                    .or_insert(Some(packet));
            }
        }
        for (fleet, packet) in discovery {
            if let Some(packet) = packet {
                locks.insert(
                    fleet,
                    FleetLock {
                        last: packet.observed.clone(),
                        fit: packet.fresh_fit,
                        steps: 1,
                    },
                );
                latest_gps.insert(fleet, packet.observed.gps_ns);
                packets.push(packet.observed);
            }
        }
        publish(FleetBlock {
            // In the next block, a verified peak can land slightly before
            // its predicted center. At EOF all remaining gates are final.
            settled_sample_end_exclusive: if adc.eof && end >= adc.end() {
                adc.end()
            } else {
                end.saturating_sub(GATE_RADIUS)
            },
            packets,
            skipped: None,
        })?;
        start = end;
    }
    report.source_samples = adc.end();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_peaks_and_truncated_adc_do_not_produce_observations() {
        let blanks = vec![0; 65_000];
        let report = track(blanks.as_slice()).unwrap();
        assert!(report.packets.is_empty());
        assert_eq!(report.source_samples, 16_250);
        assert_eq!(report.acquisition_searches, 1);
        assert!(track(&blanks[..64_999]).is_err());
    }

    #[test]
    fn decoded_counter_can_roll_over_between_received_frames() {
        assert_eq!(expected_counter(16_383, 5), 4);
    }

    #[test]
    fn skipped_block_preserves_the_following_capture_offsets() {
        let size = PERIOD_SAMPLES.ceil() as u64;
        let bytes = vec![0; (size as usize * 2 + 31) * 4];
        let mut blocks = Vec::new();
        let result = stream_fleets_admitted(
            bytes.as_slice(),
            |end| end != 2 * size + GATE_RADIUS,
            |block| {
                blocks.push(block);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(result.source_samples, 2 * size + 31);
        assert_eq!(result.acquisition_searches, 2);
        assert_eq!(blocks.len(), 3);
        let skipped = blocks[1].skipped.as_ref().unwrap();
        assert_eq!(skipped.samples, size..2 * size);
        assert_eq!(skipped.locks_reset, 0);
        assert!(blocks[1].packets.is_empty());
        assert!(blocks[2].skipped.is_none());
        assert_eq!(blocks[2].settled_sample_end_exclusive, 2 * size + 31);
    }
}
