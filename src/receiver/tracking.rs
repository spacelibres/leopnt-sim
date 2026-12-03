//! Bounded replay of a single ADC lane. A verified control frame opens
//! narrow searches at the nominal OFDM frame period.

use super::{focus, resample, SOURCE_RATE_HZ};
use crate::complex::Complex32;
use crate::grid::FRAME_RATE_HZ;
use crate::{Error, Result};
use serde::Serialize;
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

#[derive(Debug, Serialize)]
pub struct TrackedPacket {
    pub fleet_number: u16,
    pub counter: u32,
    pub counter_14bit: u16,
    pub gps_ns: i64,
    pub allocation_sha256: String,
    pub pss_sample_offset: f64,
    pub input_available_through_sample_exclusive: u64,
    pub source: &'static str,
}

#[derive(Debug, Default, Serialize)]
pub struct TrackingReport {
    pub source_samples: u64,
    pub acquisition_searches: u64,
    pub predicted_searches: u64,
    pub predicted_searches_without_verified_match: u64,
    pub drops_to_acquisition: u64,
    pub packets: Vec<TrackedPacket>,
}

struct Adc<R> {
    input: R,
    first: u64,
    samples: Vec<Complex32>,
    bytes: Vec<u8>,
    eof: bool,
}

impl<R: Read> Adc<R> {
    fn end(&self) -> u64 {
        self.first + self.samples.len() as u64
    }

    fn read_window(&mut self, gate: &Range<u64>) -> Result<()> {
        // Align each crop to the original polyphase grid. Keep the receive
        // filter stencil and the detector context before the earliest peak.
        let first = gate.start.saturating_sub(LEAD) / resample::DOWN as u64 * resample::DOWN as u64;
        let end = gate.end + PILOT_TAIL;
        if !self.eof && self.end() < end {
            let missing_bytes = (end - self.end()) * 4;
            self.bytes.clear();
            (&mut self.input)
                .take(missing_bytes)
                .read_to_end(&mut self.bytes)?;
            if self.bytes.len() % 4 != 0 {
                return Err(Error::Receiver {
                    reason: "partial complex ci16 ADC sample".into(),
                });
            }
            self.samples
                .extend(self.bytes.chunks_exact(4).map(crate::iq::ci16_le));
            self.eof = self.end() < end;
        }
        let discard = (first - self.first).min(self.samples.len() as u64) as usize;
        self.samples.drain(..discard);
        self.first += discard as u64;
        Ok(())
    }

    fn probe(&mut self, gate: Range<u64>, source: &'static str) -> Result<Vec<TrackedPacket>> {
        self.read_window(&gate)?;
        if self.end() <= gate.start {
            return Ok(Vec::new());
        }
        let origin = self.first;
        let search_start = gate.start.saturating_sub(128).saturating_sub(origin) as usize;
        let search_end = ((gate.end + DETECTOR_TAIL).min(self.end()) - origin) as usize;
        let mut packets = focus::decode_near(&self.samples, search_start..search_end)
            .into_iter()
            .filter_map(|f| {
                let pss =
                    origin as f64 + f.pss_epoch? * (resample::DOWN as f64 / resample::UP as f64);
                if !(gate.start as f64..gate.end as f64).contains(&pss) {
                    return None;
                }
                let record = f.record.as_ref()?;
                Some(TrackedPacket {
                    fleet_number: record.fleet_number,
                    counter: record.counter,
                    counter_14bit: record.counter_14bit,
                    gps_ns: record.gps.total_nanoseconds()?,
                    allocation_sha256: f.allocation_sha256()?,
                    pss_sample_offset: pss,
                    input_available_through_sample_exclusive: self.end(),
                    source,
                })
            })
            .collect::<Vec<_>>();
        packets.sort_by(|a, b| a.pss_sample_offset.total_cmp(&b.pss_sample_offset));
        Ok(packets)
    }
}

fn expected_counter(last: u16, steps: u16) -> u16 {
    (last + steps) % COUNTER_MODULUS
}

/// Replay interleaved ci16 I/Q for one ADC lane and one continuous capture
/// segment. Probe using only earlier verified packets. An empty search gate
/// never generates a timing observation.
pub fn track(input: impl Read) -> Result<TrackingReport> {
    let mut adc = Adc {
        input,
        first: 0,
        samples: Vec::new(),
        bytes: Vec::new(),
        eof: false,
    };
    let mut report = TrackingReport::default();
    let mut cursor = 0;
    let mut steps = 1;
    let mut locked = false;
    loop {
        if adc.eof && cursor >= adc.end() {
            break;
        }
        if !locked {
            let gate_end = cursor + PERIOD_SAMPLES.ceil() as u64;
            let packets = adc.probe(cursor..gate_end, "acquisition")?;
            if cursor < adc.end() {
                report.acquisition_searches += 1;
            }
            cursor = gate_end;
            if let Some(first) = packets.into_iter().next() {
                report.packets.push(first);
                steps = 1;
                locked = true;
            }
            continue;
        }
        let last = report.packets.last().unwrap();
        let predicted = (last.pss_sample_offset + f64::from(steps) * PERIOD_SAMPLES).round() as u64;
        let gate = predicted.saturating_sub(GATE_RADIUS)..predicted + GATE_RADIUS + 1;
        let first = gate.start;
        cursor = gate.end;
        let mut matches = adc.probe(gate, "tracked")?.into_iter().filter(|p| {
            p.fleet_number == last.fleet_number
                && p.gps_ns > last.gps_ns
                && p.counter_14bit == expected_counter(last.counter_14bit, steps)
        });
        if first >= adc.end() {
            break;
        }
        report.predicted_searches += 1;
        match (matches.next(), matches.next()) {
            (Some(packet), None) => {
                report.packets.push(packet);
                steps = 1;
            }
            _ => {
                report.predicted_searches_without_verified_match += 1;
                if steps == MAX_MISSES {
                    report.drops_to_acquisition += 1;
                    locked = false;
                }
                steps += 1;
            }
        }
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
}
