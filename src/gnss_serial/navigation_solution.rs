//! CASIC NAV-SOL receiver positions and velocity. These are receiver solutions.

use super::{nmea_body, position_quality, FrameError, Protocol, ReceiverGst};
use serde_json::{json, Value};

const PAYLOAD_LEN: usize = 72;
const SENTENCE_LIMIT: usize = 160;

/// Streaming decoder for checksum-valid CASIC NAV-SOL and NMEA GST records.
#[derive(Default)]
pub struct CasicNavSol {
    pending: Vec<u8>,
    consumed: u64,
}

pub enum NavigationRecord {
    Solution(NavigationSolution),
    Quality(ReceiverGst),
}

impl CasicNavSol {
    pub fn push(&mut self, byte: u8) -> Option<NavigationSolution> {
        self.feed(&[byte]);
        while let Some((_, record)) = self.next_record() {
            if let NavigationRecord::Solution(solution) = record {
                return Some(solution);
            }
        }
        None
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
    }

    /// Number of bytes consumed from this stream, including invalid input.
    pub fn consumed(&self) -> u64 {
        self.consumed
    }

    /// Return a verified record and the exclusive byte offset at its end.
    pub fn next_record(&mut self) -> Option<(u64, NavigationRecord)> {
        while let Some(&first) = self.pending.first() {
            let (size, record) = match first {
                0xba => match self.pending.as_slice() {
                    [0xba] => return None,
                    [0xba, 0xce, ..] => match Protocol::Casic.frame(&self.pending) {
                        Ok(frame) => {
                            let record = if (frame.class, frame.id) == (1, 2) {
                                frame
                                    .payload
                                    .try_into()
                                    .ok()
                                    .map(NavigationSolution::decode)
                                    .map(NavigationRecord::Solution)
                            } else {
                                None
                            };
                            (frame.size, record)
                        }
                        Err(FrameError::Truncated) => return None,
                        Err(_) => (1, None),
                    },
                    _ => (1, None),
                },
                b'$' => {
                    let stop = self
                        .pending
                        .iter()
                        .take(SENTENCE_LIMIT)
                        .skip(1)
                        .position(|&byte| byte == b'\n' || byte == b'$' || !byte.is_ascii());
                    match stop {
                        None if self.pending.len() < SENTENCE_LIMIT => return None,
                        Some(index) if self.pending[index + 1] == b'\n' => {
                            let size = index + 2;
                            let record = nmea_body(&self.pending[..size])
                                .and_then(|(body, _)| body.split_once(','))
                                .filter(|(id, _)| {
                                    id.len() == 5
                                        && id.ends_with("GST")
                                        && id.as_bytes()[..2].iter().all(u8::is_ascii_uppercase)
                                })
                                .and_then(|(id, body)| ReceiverGst::parse(id, body))
                                .map(NavigationRecord::Quality);
                            (size, record)
                        }
                        Some(index) => (index + 1, None),
                        None => (SENTENCE_LIMIT, None),
                    }
                }
                _ => (
                    self.pending
                        .iter()
                        .position(|&byte| byte == 0xba || byte == b'$')
                        .unwrap_or(self.pending.len()),
                    None,
                ),
            };
            self.pending.drain(..size);
            self.consumed += size as u64;
            if let Some(record) = record {
                return Some((self.consumed, record));
            }
        }
        None
    }
}

/// Decoded NAV-SOL, with receiver time converted only for a supported GPS epoch.
pub struct NavigationSolution {
    pub receiver_uptime_ms: u32,
    pub position: Result<[f64; 3], &'static str>,
    pub velocity: Option<[f32; 3]>,
    pub gps_time: Option<(u64, String)>,
    pub used_count: u8,
    pub position_variance_m2: Option<f32>,
    pub velocity_variance_m2_s2: Option<f32>,
    position_mode: u8,
    velocity_mode: u8,
    timing_source: u8,
    week: u16,
    tow_s: Option<f64>,
}

#[derive(Default)]
pub(super) struct Evidence {
    rows: Vec<Value>,
    usable: usize,
    malformed: usize,
    pub(super) quality: position_quality::Evidence,
}

impl NavigationSolution {
    fn decode(payload: &[u8; PAYLOAD_LEN]) -> Self {
        let read_u16 = |i: usize| u16::from_le_bytes(payload[i..i + 2].try_into().unwrap());
        let read_f32 = |i: usize| f32::from_le_bytes(payload[i..i + 4].try_into().unwrap());
        let read_f64 = |i: usize| f64::from_le_bytes(payload[i..i + 8].try_into().unwrap());
        let raw_position = [24, 32, 40].map(read_f64);
        let raw_velocity = [52, 56, 60].map(read_f32);
        let position_mode = payload[4];
        let velocity_mode = payload[5];
        let timing_source = payload[6];
        let position = if position_mode != 7 {
            Err("receiver_did_not_report_a_standalone_3d_position")
        } else if !crate::simulation::checked_ecef(raw_position) {
            Err("invalid_terrestrial_ecef_position")
        } else {
            Ok(raw_position)
        };
        let velocity = (velocity_mode == 7 && raw_velocity.iter().all(|v| v.is_finite()))
            .then_some(raw_velocity);

        let week = read_u16(14);
        let tow_s = read_f64(16);
        let valid_tow = (0.0..604_800.0).contains(&tow_s);
        let absolute_time = (|| {
            if timing_source != 0 || !valid_tow || position.is_err() {
                return None;
            }
            let tow_ns = (tow_s * 1e9).round() as u64;
            let seconds = u32::try_from(u64::from(week) * 604_800 + tow_ns / 1_000_000_000).ok()?;
            let nanos = (tow_ns % 1_000_000_000) as u32;
            let utc = crate::gps::calibrate(seconds, nanos).ok()?.utc_string;
            Some((u64::from(seconds) * 1_000_000_000 + u64::from(nanos), utc))
        })();
        let pos_variance = read_f32(48);
        let vel_variance = read_f32(64);
        Self {
            receiver_uptime_ms: u32::from_le_bytes(payload[..4].try_into().unwrap()),
            position,
            velocity,
            gps_time: absolute_time,
            used_count: payload[8],
            position_variance_m2: (position.is_ok()
                && pos_variance.is_finite()
                && pos_variance >= 0.0)
                .then_some(pos_variance),
            velocity_variance_m2_s2: (velocity.is_some()
                && vel_variance.is_finite()
                && vel_variance >= 0.0)
                .then_some(vel_variance),
            position_mode,
            velocity_mode,
            timing_source,
            week,
            tow_s: valid_tow.then_some(tow_s),
        }
    }
}

impl Evidence {
    pub(super) fn record(&mut self, payload: &[u8], offset: usize) {
        let Ok(payload) = <&[u8; PAYLOAD_LEN]>::try_from(payload) else {
            self.malformed += 1;
            return;
        };
        let fix = NavigationSolution::decode(payload);
        self.quality.record_solution(&fix, offset);
        let position = fix.position;
        self.usable += usize::from(fix.gps_time.is_some());
        self.rows.push(json!({
            "status":if position.is_ok() {"available"} else {"unavailable"},
            "provenance":if position.is_ok() {"decoded"} else {"unavailable"},
            "reason":position.err().unwrap_or("receiver_reported_standalone_3d_position"),
            "rank":null,"identifiable_2d":null,
            "missing_inputs":["receiver_observation_geometry_and_covariance","independent_position_reference"],
            "byte_offset":offset,
            "receiver_uptime_ms":fix.receiver_uptime_ms,
            "position_mode":fix.position_mode,"velocity_mode":fix.velocity_mode,"timing_source_code":fix.timing_source,
            "receiver_time_week":fix.tow_s.map(|_| fix.week),"receiver_time_of_week_s":fix.tow_s,
            "receiver_gps_ns":fix.gps_time.as_ref().map(|(ns, _)| ns.to_string()),
            "receiver_utc":fix.gps_time.as_ref().map(|(_, utc)| utc),
            "receiver_utc_reason":fix.gps_time.is_none().then_some("no_supported_gps_time_for_standalone_3d_solution"),
            "position_ecef_m":position.ok(),"velocity_ecef_m_s":fix.velocity,
            "velocity_reason":fix.velocity.is_none().then_some("no_valid_standalone_3d_velocity"),
            "uncertainty":{"axes":[],"receiver_reported_3d_position_variance_m2":fix.position_variance_m2,
                "receiver_reported_3d_velocity_variance_m2_s2":fix.velocity_variance_m2_s2},
        }));
    }

    pub(super) fn report(&self) -> Value {
        json!({
            "source":"CASIC NAV-SOL","records":self.rows,"malformed_payloads":self.malformed,
            "standalone_3d_with_gps_epoch":self.usable,
            "reason":self.rows.is_empty().then_some("no_checksum_valid_navigation_solution_payload"),
            "hardware_solution_completed_epoch":null,"hardware_time_alignment_verified":null,
        })
    }
}
