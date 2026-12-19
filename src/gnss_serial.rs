//! Observation availability in mixed GNSS receiver serial captures.

mod navigation_solution;
mod position_quality;
mod rinex;
mod rxm2;
mod timing;
pub use navigation_solution::{CasicNavSol, NavigationRecord, NavigationSolution};
pub use position_quality::ReceiverGst;
pub use rinex::{export_rinex, RinexExport};

use crate::bits::sha256_hex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Protocol {
    Casic,
    Ubx,
}

enum FrameError {
    Truncated,
    InvalidLength,
    Checksum,
}

enum SerialItem<'a> {
    Binary(Protocol, Result<Frame<'a>, FrameError>),
    Nmea(&'a str),
}

struct Frame<'a> {
    class: u8,
    id: u8,
    payload: &'a [u8],
    size: usize,
}

impl Protocol {
    fn frame(self, data: &[u8]) -> Result<Frame<'_>, FrameError> {
        let h = data.get(..6).ok_or(FrameError::Truncated)?;
        let (class, id, size, checksum_size) = match self {
            Self::Casic => {
                let size = usize::from(u16::from_le_bytes([h[2], h[3]]));
                let max_len = if [h[4], h[5]] == [0x13, 0x00] {
                    rxm2::MAX_PAYLOAD_LEN
                } else {
                    2047
                };
                if size > max_len || size % 4 != 0 {
                    return Err(FrameError::InvalidLength);
                }
                (h[4], h[5], size, 4)
            }
            Self::Ubx => (h[2], h[3], usize::from(u16::from_le_bytes([h[4], h[5]])), 2),
        };
        let end = 6 + size;
        let frame = data
            .get(..end + checksum_size)
            .ok_or(FrameError::Truncated)?;
        let checked = &frame[2..end];
        let checksum = &frame[end..];
        let valid = match self {
            Self::Casic => {
                let sum = checked.chunks_exact(4).fold(0_u32, |sum, chunk| {
                    sum.wrapping_add(u32::from_le_bytes(chunk.try_into().unwrap()))
                });
                checksum == sum.to_le_bytes()
            }
            Self::Ubx => {
                let (a, b) = checked.iter().fold((0_u8, 0_u8), |(a, b), &byte| {
                    let a = a.wrapping_add(byte);
                    (a, b.wrapping_add(a))
                });
                checksum == [a, b]
            }
        };
        if !valid {
            return Err(FrameError::Checksum);
        }
        Ok(Frame {
            class,
            id,
            payload: &frame[6..end],
            size: frame.len(),
        })
    }
}

#[derive(Default, Serialize)]
struct Acknowledgments {
    accepted: usize,
    rejected: usize,
}

#[derive(Serialize)]
struct RateRecord {
    byte_offset: usize,
    message: &'static str,
    rate_per_navigation_cycle: u16,
}

#[derive(Serialize)]
struct NavigationPeriodRecord {
    byte_offset: usize,
    navigation_period_ms: u16,
    reserved: u16,
}

#[derive(Default, Serialize)]
struct Counts {
    signal_records: usize,
    valid_pseudoranges: usize,
    valid_carrier_phases: usize,
    finite_dopplers_with_valid_tracking: usize,
}

#[derive(Default)]
struct BinaryReport {
    frames: BTreeMap<String, usize>,
    bad_checksums: usize,
    invalid_lengths: usize,
    truncated_candidates: usize,
    commands: BTreeMap<String, Acknowledgments>,
    navigation_periods: Vec<NavigationPeriodRecord>,
    timing: timing::Evidence,
    navigation_solutions: navigation_solution::Evidence,
    unsupported_raw_frames: usize,
    malformed_raw_frames: usize,
    raw_frames: usize,
    rxm2_frames: usize,
    clock_reset_frames: usize,
    invalid_receiver_times: usize,
    timed_code_epochs: BTreeSet<(u16, u64)>,
    measurements: Counts,
}

impl BinaryReport {
    fn record(
        &mut self,
        protocol: Protocol,
        frame: Frame<'_>,
        offset: usize,
        rates: &mut Vec<RateRecord>,
    ) {
        *self
            .frames
            .entry(format!("{:02x}/{:02x}", frame.class, frame.id))
            .or_default() += 1;
        let body = frame.payload;
        match (protocol, frame.class, frame.id) {
            (Protocol::Casic, 0x01, 0x02) => self.navigation_solutions.record(body, offset),
            (Protocol::Casic, 0x01, 0x03) => self
                .navigation_solutions
                .quality
                .record_nav_pv(body, offset),
            (Protocol::Casic, 0x01, 0x10) => {
                self.timing
                    .record(body, offset, timing::Packet::NavigationUtc)
            }
            (Protocol::Casic, 0x02, 0x00) => {
                self.timing.record(body, offset, timing::Packet::NextPulse)
            }
            (Protocol::Casic, 0x03, 0x10) | (Protocol::Ubx, 0x02, 0x15) => {
                self.observations(protocol, body)
            }
            (Protocol::Casic, 0x13, 0x00) => self.rxm2_observations(body),
            (Protocol::Casic, 0x03, 0x00) | (Protocol::Ubx, 0x02, 0x10) => {
                self.unsupported_raw_frames += 1
            }
            (Protocol::Casic, 0x06, 0x01) if body.len() == 4 => {
                let message = match [body[0], body[1]] {
                    [0x03, 0x10] => "RXM-MEASX",
                    [0x13, 0x00] => "RXM2-MEASX",
                    _ => return,
                };
                rates.push(RateRecord {
                    byte_offset: offset,
                    message,
                    rate_per_navigation_cycle: u16::from_le_bytes([body[2], body[3]]),
                });
            }
            (Protocol::Casic, 0x06, 0x04) if body.len() == 4 => {
                self.navigation_periods.push(NavigationPeriodRecord {
                    byte_offset: offset,
                    navigation_period_ms: u16::from_le_bytes([body[0], body[1]]),
                    reserved: u16::from_le_bytes([body[2], body[3]]),
                });
            }
            (Protocol::Casic, 0x05, 0x00..=0x01) if body.len() == 4 => {
                self.acknowledge(body, frame.id == 1);
            }
            (Protocol::Ubx, 0x05, 0x00..=0x01) if body.len() == 2 => {
                self.acknowledge(body, frame.id == 1);
            }
            _ => {}
        }
    }

    fn acknowledge(&mut self, body: &[u8], accepted: bool) {
        let counter = self
            .commands
            .entry(format!("{:02x}/{:02x}", body[0], body[1]))
            .or_default();
        if accepted {
            counter.accepted += 1;
        } else {
            counter.rejected += 1;
        }
    }

    fn observations(&mut self, protocol: Protocol, body: &[u8]) {
        let Some(header) = body.get(..16) else {
            self.malformed_raw_frames += 1;
            return;
        };
        let count = usize::from(header[11]);
        if body.len() != 16 + count * 32 || (matches!(protocol, Protocol::Casic) && count > 32) {
            self.malformed_raw_frames += 1;
            return;
        }
        if matches!(protocol, Protocol::Ubx) && header[13] > 1 {
            self.unsupported_raw_frames += 1;
            return;
        }
        self.raw_frames += 1;
        self.clock_reset_frames += usize::from(header[12] & 2 != 0);
        let tow = f64::from_le_bytes(header[..8].try_into().unwrap());
        let week = u16::from_le_bytes([header[8], header[9]]);
        let valid_time = (0.0..604_800.0).contains(&tow)
            && (!matches!(protocol, Protocol::Casic) || week <= i16::MAX as u16);
        self.invalid_receiver_times += usize::from(!valid_time);
        let mut code_at_this_epoch = false;
        for signal in body[16..].chunks_exact(32) {
            let code_m = f64::from_le_bytes(signal[0..8].try_into().unwrap());
            let phase_cycles = f64::from_le_bytes(signal[8..16].try_into().unwrap());
            let doppler_hz = f32::from_le_bytes(signal[16..20].try_into().unwrap());
            let flags = signal[30];
            let code = flags & 1 != 0 && code_m.is_finite() && code_m > 0.0;
            let phase = flags & 2 != 0 && phase_cycles.is_finite();
            self.measurements.signal_records += 1;
            self.measurements.valid_pseudoranges += usize::from(code);
            self.measurements.valid_carrier_phases += usize::from(phase);
            self.measurements.finite_dopplers_with_valid_tracking +=
                usize::from((code || phase) && doppler_hz.is_finite());
            code_at_this_epoch |= code;
        }
        if valid_time && code_at_this_epoch {
            // Nonnegative finite time-of-week bits preserve order within the week.
            self.timed_code_epochs.insert((week, (tow + 0.0).to_bits()));
        }
    }

    fn rxm2_observations(&mut self, body: &[u8]) {
        let Some(frame) = rxm2::Frame::read(body) else {
            self.malformed_raw_frames += 1;
            return;
        };
        self.raw_frames += 1;
        self.rxm2_frames += 1;
        self.clock_reset_frames += usize::from(frame.clock_jump);
        let tow = frame.tow_s();
        self.invalid_receiver_times += usize::from(tow.is_none());
        let mut has_code = false;
        for measurement in frame.measurements() {
            let code = measurement.code_m().is_some();
            self.measurements.signal_records += 1;
            self.measurements.valid_pseudoranges += usize::from(code);
            self.measurements.valid_carrier_phases += usize::from(measurement.phase_m().is_some());
            self.measurements.finite_dopplers_with_valid_tracking +=
                usize::from(measurement.phase_rate_m_s().is_some());
            has_code |= code;
        }
        if let Some(tow) = tow.filter(|_| has_code) {
            self.timed_code_epochs.insert((frame.week, tow.to_bits()));
        }
    }

    fn summary(&self) -> Value {
        let local_epoch =
            |&(week, tow): &(u16, u64)| json!({"week":week,"time_of_week_s":f64::from_bits(tow)});
        let max_gap = if self.clock_reset_frames > 0 {
            None
        } else {
            self.timed_code_epochs
                .iter()
                .zip(self.timed_code_epochs.iter().skip(1))
                .map(|(&(a, t0), &(b, t1))| {
                    f64::from(b - a) * 604_800.0 + (f64::from_bits(t1) - f64::from_bits(t0))
                })
                .reduce(f64::max)
        };
        let gap_reason = max_gap.is_none().then(|| {
            if self.clock_reset_frames > 0 {
                "receiver_clock_reset_present"
            } else {
                "fewer_than_two_timed_code_epochs"
            }
        });
        let mut result = json!({
            "valid_frames":self.frames,"bad_checksum_candidates":self.bad_checksums,
            "invalid_length_candidates":self.invalid_lengths,"truncated_candidates":self.truncated_candidates,
            "command_acknowledgments":self.commands,"raw_measurement_frames":self.raw_frames,
            "unsupported_raw_frames":self.unsupported_raw_frames,"malformed_raw_frames":self.malformed_raw_frames,
            "raw_frames_with_invalid_receiver_time":self.invalid_receiver_times,
            "raw_frames_with_clock_reset":self.clock_reset_frames,"measurements":self.measurements,
            "distinct_receiver_epochs_with_valid_pseudorange":self.timed_code_epochs.len(),
            "first_receiver_epoch":self.timed_code_epochs.first().map(local_epoch),
            "last_receiver_epoch":self.timed_code_epochs.last().map(local_epoch),
            "max_gap_between_code_epochs_s":max_gap,"gap_reason":gap_reason,
        });
        if self.rxm2_frames > 0 {
            result["rxm2_measx_frames"] = json!(self.rxm2_frames);
        }
        result
    }
}

fn nmea_body(data: &[u8]) -> Option<(&str, usize)> {
    // Bound the search at the next sentence or a non-ASCII byte to resynchronize mixed streams.
    let end = data
        .get(1..)?
        .iter()
        .position(|&byte| byte == b'\n' || byte == b'$' || !byte.is_ascii())?
        + 1;
    if data[end] != b'\n' {
        return None;
    }
    let line = data[1..end].strip_suffix(b"\r").unwrap_or(&data[1..end]);
    let separator = line.iter().rposition(|&byte| byte == b'*')?;
    let (body, sent) = line.split_at(separator);
    let sent = std::str::from_utf8(sent.get(1..)?).ok()?;
    if sent.len() != 2
        || !body.iter().all(|&byte| (b' '..=b'~').contains(&byte))
        || u8::from_str_radix(sent, 16).ok()? != body.iter().fold(0, |sum, &byte| sum ^ byte)
    {
        return None;
    }
    Some((std::str::from_utf8(body).ok()?, end + 1))
}

fn serial_items(bytes: &[u8]) -> impl Iterator<Item = (usize, SerialItem<'_>)> + '_ {
    let mut offset = 0;
    std::iter::from_fn(move || {
        while let Some(remaining) = bytes.get(offset..).filter(|tail| !tail.is_empty()) {
            let start = offset;
            let protocol = match remaining {
                [0xba, 0xce, ..] => Some(Protocol::Casic),
                [0xb5, 0x62, ..] => Some(Protocol::Ubx),
                _ => None,
            };
            if let Some(protocol) = protocol {
                let frame = protocol.frame(remaining);
                offset += frame.as_ref().map_or(1, |packet| packet.size);
                return Some((start, SerialItem::Binary(protocol, frame)));
            }
            if remaining[0] == b'$' {
                if let Some((sentence, size)) = nmea_body(remaining) {
                    offset += size;
                    return Some((start, SerialItem::Nmea(sentence)));
                }
            }
            offset += 1;
        }
        None
    })
}

/// Inspect raw serial bytes without inferring observations from position or status messages.
pub fn inspect(bytes: &[u8]) -> Value {
    let mut casic = BinaryReport::default();
    let mut ubx = BinaryReport::default();
    let mut nmea = BTreeMap::<&str, usize>::new();
    let mut software = BTreeSet::new();
    let mut rates = Vec::new();
    for (offset, item) in serial_items(bytes) {
        if let SerialItem::Binary(protocol, frame) = item {
            let summary = match protocol {
                Protocol::Casic => &mut casic,
                Protocol::Ubx => &mut ubx,
            };
            match frame {
                Ok(packet) => summary.record(protocol, packet, offset, &mut rates),
                Err(FrameError::Truncated) => summary.truncated_candidates += 1,
                Err(FrameError::InvalidLength) => summary.invalid_lengths += 1,
                Err(FrameError::Checksum) => summary.bad_checksums += 1,
            }
        } else if let SerialItem::Nmea(sentence) = item {
            if let Some((name, fields)) = sentence.split_once(',') {
                let standard = name.len() == 5
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
                if standard {
                    *nmea.entry(name).or_default() += 1;
                    if name.ends_with("GST") {
                        casic
                            .navigation_solutions
                            .quality
                            .record_gst(name, fields, offset);
                    }
                    if name.ends_with("TXT") {
                        if let Some(version) = fields
                            .strip_prefix("01,01,02,SW=")
                            .filter(|id| !id.is_empty() && id.len() <= 96)
                        {
                            software.insert(version);
                        }
                    }
                }
            }
        }
    }

    let has_code = !casic.timed_code_epochs.is_empty() || !ubx.timed_code_epochs.is_empty();
    let reason = if has_code {
        None
    } else if casic.raw_frames + ubx.raw_frames > 0 {
        Some("no_receiver_epoch_with_valid_pseudorange")
    } else if casic.unsupported_raw_frames + ubx.unsupported_raw_frames > 0 {
        Some("uninterpreted_raw_message_format")
    } else if casic.malformed_raw_frames + ubx.malformed_raw_frames > 0 {
        Some("invalid_raw_measurement_payload")
    } else if nmea.is_empty() && casic.frames.is_empty() && ubx.frames.is_empty() {
        Some("no_checksum_valid_gnss_frames")
    } else {
        Some("no_raw_measurement_frames")
    };
    let rinex_input_preflight = if has_code {
        export_rinex(bytes).audit["rinex_input_preflight"].take()
    } else {
        json!({"status":"unavailable","reason":reason,"observation_coverage":null})
    };
    json!({
        "schema":"leopnt.gnss-serial-evidence/v1","status":if has_code {"available"} else {"unavailable"},
        "reason":reason,"scope":"raw_receiver_observation_preflight","source_sha256":sha256_hex(bytes),"source_bytes":bytes.len(),
        "time_scope":"receiver_local_time_near_gpst","hardware_time_alignment_verified":null,
        "hardware_time_alignment_reason":"serial_inspection_does_not_measure_a_hardware_clock_transform",
        "nmea":{"valid_sentences":nmea,"reported_firmware":software},
        "casic":casic.summary(),"casic_reported_raw_output_rates":rates,"ubx":ubx.summary(),
        "casic_reported_navigation_periods":casic.navigation_periods,
        "casic_timing":casic.timing.report(),
        "casic_navigation_solutions":casic.navigation_solutions.report(),
        "receiver_position_quality":casic.navigation_solutions.quality.report(),
        "rinex_input_preflight":rinex_input_preflight,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn casic(class: u8, id: u8, payload: &[u8]) -> Vec<u8> {
        let count = u16::try_from(payload.len()).unwrap();
        let mut sum = u32::from(count) | (u32::from(class) << 16) | (u32::from(id) << 24);
        for word in payload.chunks_exact(4) {
            sum = sum.wrapping_add(u32::from_le_bytes(word.try_into().unwrap()));
        }
        let mut frame = vec![0xba, 0xce];
        frame.extend_from_slice(&count.to_le_bytes());
        frame.extend_from_slice(&[class, id]);
        frame.extend_from_slice(payload);
        frame.extend_from_slice(&sum.to_le_bytes());
        frame
    }

    fn ubx(payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![0xb5, 0x62, 0x02, 0x15];
        frame.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        frame.extend_from_slice(payload);
        let mut a = 0_u8;
        let mut b = 0_u8;
        for &byte in &frame[2..] {
            a = a.wrapping_add(byte);
            b = b.wrapping_add(a);
        }
        frame.extend([a, b]);
        frame
    }

    #[test]
    fn casic_timing_pairs_receiver_message_epochs_without_claiming_a_pps_edge() {
        let mut nav = [0; 24];
        nav[..4].copy_from_slice(&2000_u32.to_le_bytes());
        nav[14..16].copy_from_slice(&2026_u16.to_le_bytes());
        nav[16..24].copy_from_slice(&[12, 15, 5, 33, 45, 7, 0, 3]);
        let mut pulse = [0; 24];
        pulse[..4].copy_from_slice(&nav[..4]);
        pulse[8..16].copy_from_slice(&192_844.0_f64.to_le_bytes());
        pulse[16..20].copy_from_slice(&[0x91, 0x09, 0x10, 3]);
        let mut capture = casic(1, 0x10, &nav);
        capture.extend(casic(2, 0, &pulse));
        let result = inspect(&capture);
        let timing = &result["casic_timing"];
        assert_eq!(timing["nav_timeutc"][0]["utc"], "2026-12-15T05:33:45.000Z");
        assert_eq!(timing["tim_tp"][0]["next_pulse_week"], 2449);
        assert_eq!(
            timing["same_receiver_uptime_comparison"]["pairs"][0]
                ["reported_next_pulse_minus_nav_epoch_s"],
            1.0
        );
        assert!(timing["hardware_pps_edge"].is_null());
        assert!(result["hardware_time_alignment_verified"].is_null());
        assert_eq!(result["reason"], "no_raw_measurement_frames");

        capture.extend(casic(2, 0, &pulse));
        assert_eq!(
            inspect(&capture)["casic_timing"]["same_receiver_uptime_comparison"]["pairs"],
            json!([])
        );
        pulse[..4].copy_from_slice(&3000_u32.to_le_bytes());
        capture.extend(casic(2, 0, &pulse));
        pulse[..4].copy_from_slice(&4000_u32.to_le_bytes());
        pulse[8..16].copy_from_slice(&192_846.0_f64.to_le_bytes());
        capture.extend(casic(2, 0, &pulse));
        let report = inspect(&capture);
        let continuity = &report["casic_timing"]["adjacent_gps_pulse_predictions"];
        assert_eq!(continuity["repeated_prediction_count"], 1);
        assert_eq!(continuity["intervals"][1]["reported_pulse_interval_s"], 2.0);
        nav[23] = 1; // An externally seeded date does not verify satellite UTC.
        let invalid = inspect(&casic(1, 0x10, &nav));
        assert!(invalid["casic_timing"]["nav_timeutc"][0]["utc"].is_null());
        assert_eq!(
            invalid["casic_timing"]["valid_satellite_utc_packet_count"],
            0
        );
    }

    fn nmea(body: &str) -> Vec<u8> {
        let checksum = body.bytes().fold(0, |a, b| a ^ b);
        format!("{}{}*{checksum:02X}\r\n", '$', body).into_bytes()
    }

    #[test]
    fn receiver_quality_pairs_gst_and_nav_pv_without_fabricating_covariance() {
        let mut sol = [0; 72];
        sol[..4].copy_from_slice(&2_000_u32.to_le_bytes());
        sol[4] = 7;
        sol[14..16].copy_from_slice(&2449_u16.to_le_bytes());
        sol[16..24].copy_from_slice(&192_843.12500002_f64.to_le_bytes());
        sol[24..32].copy_from_slice(&crate::geodesy::WGS84_A.to_le_bytes());
        sol[48..52].copy_from_slice(&14.25_f32.to_le_bytes());
        let mut pv = [0; 80];
        pv[..4].copy_from_slice(&sol[..4]);
        pv[4] = 7;
        pv[40..44].copy_from_slice(&5.5_f32.to_le_bytes());
        pv[44..48].copy_from_slice(&9.0_f32.to_le_bytes());
        let good = nmea("GNGST,053345.125,0.5,,,,1.0,2.0,3.0");
        let mut data = casic(1, 2, &sol);
        let pv_offset = data.len();
        data.extend(casic(1, 3, &pv));
        let gst_offset = data.len();
        data.extend(&good);
        let result = inspect(&data);
        let quality = &result["receiver_position_quality"];
        assert_eq!(quality["nav_sol_gst_pairs"], 1);
        assert_eq!(quality["nav_sol_nav_pv_pairs"], 1);
        assert_eq!(quality["pairs"][0]["nav_sol_byte_offset"], 0);
        assert_eq!(quality["pairs"][0]["nav_pv_byte_offset"], pv_offset);
        assert_eq!(quality["pairs"][0]["gst_byte_offset"], gst_offset);
        assert_eq!(
            quality["gst"][0]["reported_sigma_enu_m"],
            json!([2.0, 1.0, 3.0])
        );
        assert_eq!(
            quality["p95_abs_reported_variance_difference_m2"],
            json!({
                "nav_sol_total_minus_nav_pv_total":0.25,
                "nav_sol_total_minus_gst":0.25,"nav_pv_horizontal_minus_gst":0.5,"nav_pv_vertical_minus_gst":0.0,
            })
        );
        assert!(quality["fusion_covariance_ecef_m2"].is_null());
        assert_eq!(result["reason"], "no_raw_measurement_frames");

        data.extend(good);
        data.extend(nmea("GNGST,053345.325,0.5,,,,2.0,,3.0"));
        let result = inspect(&data);
        let quality = &result["receiver_position_quality"];
        assert_eq!(quality["nav_sol_gst_pairs"], 0);
        assert_eq!(quality["unpaired_gst"], 3);
        assert_eq!(quality["nav_sol_nav_pv_pairs"], 1);
        assert!(quality["gst"][2]["reported_sigma_enu_m"][0].is_null());
        assert!(
            quality["p95_abs_reported_variance_difference_m2"]["nav_sol_total_minus_gst"].is_null()
        );
    }

    #[test]
    fn casic_nav_sol_preserves_receiver_modes_and_leaves_unsupported_epochs_empty() {
        // Synthetic packets exercise the receiver schema independently of real captures.
        let mut payload = [0; 72];
        payload[4..8].copy_from_slice(&[7, 7, 0, 1]);
        payload[14..16].copy_from_slice(&2449_u16.to_le_bytes());
        payload[16..24].copy_from_slice(&192_843.125_f64.to_le_bytes());
        payload[24..32].copy_from_slice(&crate::geodesy::WGS84_A.to_le_bytes());
        payload[48..52].copy_from_slice(&2.5_f32.to_le_bytes());
        payload[52..56].copy_from_slice(&1.25_f32.to_le_bytes());
        let mut bytes = casic(1, 2, &payload);
        payload[6] = 1;
        bytes.extend(casic(1, 2, &payload));
        payload[4] = 3;
        payload[5] = 3;
        bytes.extend(casic(1, 2, &payload));
        bytes.extend(casic(1, 2, &payload[..68]));
        let mut corrupt = casic(1, 2, &payload);
        corrupt[24] ^= 1;
        bytes.extend(corrupt);
        let report = inspect(&bytes);
        let pvt = &report["casic_navigation_solutions"];
        assert_eq!(report["reason"], "no_raw_measurement_frames");
        assert_eq!(pvt["malformed_payloads"], 1);
        assert_eq!(pvt["standalone_3d_with_gps_epoch"], 1);
        assert_eq!(
            pvt["records"][0]["receiver_utc"],
            "2026-12-15T05:33:45.125000000Z"
        );
        assert_eq!(
            pvt["records"][0]["velocity_ecef_m_s"],
            json!([1.25, 0.0, 0.0])
        );
        assert_eq!(
            pvt["records"][0]["uncertainty"]["receiver_reported_3d_position_variance_m2"],
            2.5
        );
        assert_eq!(pvt["records"][1]["status"], "available");
        assert!(pvt["records"][1]["receiver_utc"].is_null());
        assert!(pvt["records"][2]["position_ecef_m"].is_null());
        assert!(pvt["records"][2]["velocity_ecef_m_s"].is_null());
        assert!(pvt["hardware_time_alignment_verified"].is_null());
    }

    #[test]
    fn live_nav_sol_decoder_recovers_from_a_truncated_or_corrupt_frame() {
        let mut payload = [0; 72];
        payload[..4].copy_from_slice(&2000_u32.to_le_bytes());
        payload[4..8].copy_from_slice(&[7, 7, 0, 1]);
        payload[14..16].copy_from_slice(&2449_u16.to_le_bytes());
        payload[16..24].copy_from_slice(&192_843.125_f64.to_le_bytes());
        payload[24..32].copy_from_slice(&crate::geodesy::WGS84_A.to_le_bytes());
        let frame = casic(1, 2, &payload);
        let mut decoder = CasicNavSol::default();
        let mut corrupt = frame.clone();
        corrupt[81] ^= 1;
        let decoded: Vec<_> = [
            b"$GPGGA,bogus\r\n".as_slice(),
            &frame[..17],
            &corrupt,
            &frame,
        ]
        .into_iter()
        .flat_map(|bytes| bytes.iter().copied())
        .filter_map(|byte| decoder.push(byte))
        .collect();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].receiver_uptime_ms, 2000);
        assert_eq!(
            decoded[0].gps_time.as_ref().unwrap().1,
            "2026-12-15T05:33:45.125000000Z"
        );
    }

    #[test]
    fn mixed_live_decoder_keeps_gst_inside_a_valid_binary_payload_opaque() {
        let clean = nmea("GNGST,053345.125,0.5,,,,1.0,2.0,3.0");
        let mut payload = clean.clone();
        payload.resize(payload.len().next_multiple_of(4), 0);
        let opaque = casic(1, 0x10, &payload);
        let mut parser = CasicNavSol::default();
        parser.feed(&opaque);
        parser.feed(&clean[..7]);
        assert!(parser.next_record().is_none());
        assert_eq!(parser.consumed(), opaque.len() as u64);
        parser.feed(&clean[7..]);
        let Some((end, NavigationRecord::Quality(gst))) = parser.next_record() else {
            panic!("expected the complete standalone GST sentence");
        };
        assert_eq!(end, (opaque.len() + clean.len()) as u64);
        assert_eq!(gst.reported_sigma_enu_m, [Some(2.0), Some(1.0), Some(3.0)]);
        let mut corrupt = clean;
        corrupt[4] ^= 1;
        parser.feed(&corrupt);
        assert!(parser.next_record().is_none());
    }

    fn observation(week: u16, tow: f64, status: u8, tracking: u8) -> Vec<u8> {
        let mut payload = vec![0_u8; 48];
        payload[..8].copy_from_slice(&tow.to_le_bytes());
        payload[8..10].copy_from_slice(&week.to_le_bytes());
        payload[11] = 1;
        payload[12] = status;
        payload[13] = 1;
        payload[16..24].copy_from_slice(&22_000_000.0_f64.to_le_bytes());
        payload[24..32].copy_from_slice(&100_000_000.0_f64.to_le_bytes());
        payload[32..36].copy_from_slice(&(-1000.0_f32).to_le_bytes());
        payload[46] = tracking;
        payload
    }

    fn rxm2_payload(tow_ms: u32, time_flags: u8, rows: &[[u8; 32]]) -> Vec<u8> {
        let mut payload = vec![0; 16];
        payload[..4].copy_from_slice(&tow_ms.to_le_bytes());
        payload[4..8].copy_from_slice(&(-(1_i32 << 29)).to_le_bytes());
        payload[8..10].copy_from_slice(&2449_u16.to_le_bytes());
        payload[11] = u8::try_from(rows.len()).unwrap();
        payload[12] = time_flags;
        payload.extend(rows.iter().flatten().copied());
        payload
    }

    fn rxm2_row(system: u8, prn: u8, signal: u8, flags: u8) -> [u8; 32] {
        let mut row = [0; 32];
        row[..8].copy_from_slice(&22_000_000.0_f64.to_le_bytes());
        row[8..16].copy_from_slice(&190.293_672_798_364_87_f64.to_le_bytes());
        row[16..20].copy_from_slice(&(-10.0_f32).to_le_bytes());
        row[20..23].copy_from_slice(&[system, prn, signal]);
        row[24..26].copy_from_slice(&1000_u16.to_le_bytes());
        row[26] = 41;
        row[30] = flags;
        row
    }

    #[test]
    fn casic_rxm2_exports_documented_signals_and_preserves_local_time() {
        let rows = [
            rxm2_row(0, 3, 0, 0x17),   // GPS L1 C/A
            rxm2_row(0, 3, 1, 0x17),   // GPS L2 channel unspecified
            rxm2_row(1, 12, 11, 0x17), // BDS B1I
            rxm2_row(1, 12, 13, 0x17), // BDS B3I
            rxm2_row(1, 12, 18, 0x07), // phase valid, code has whole-millisecond ambiguity
        ];
        let mut data = casic(0x13, 0, &rxm2_payload(1000, 0x0b, &rows));
        let second = [rxm2_row(0, 3, 0, 0x13)]; // second half-cycle unresolved
        data.extend(casic(0x13, 0, &rxm2_payload(2000, 0x1b, &second)));
        let report = inspect(&data);
        assert_eq!(report["status"], "available");
        assert_eq!(report["casic"]["rxm2_measx_frames"], 2);
        assert_eq!(report["casic"]["measurements"]["valid_pseudoranges"], 5);
        assert_eq!(report["casic"]["measurements"]["valid_carrier_phases"], 6);
        assert!(report["hardware_time_alignment_verified"].is_null());

        let export = export_rinex(&data);
        let preflight = &export.audit["rinex_input_preflight"];
        assert_eq!(preflight, &report["rinex_input_preflight"]);
        let coverage = &preflight["observation_coverage"];
        assert_eq!(coverage["clock_referenced_epochs"], 0);
        assert_eq!(
            coverage["dual_signal_coverage"]["C2I/C6I"],
            json!({
                "code_satellite_epochs": 1,
                "phase_satellite_epochs": 1,
                "doppler_satellite_epochs": 1,
                "complete_satellite_epochs": 1,
                "epochs_with_complete_satellite": 1
            })
        );
        assert_eq!(
            coverage["dual_signal_coverage"]["C2I/C7I"]["code_satellite_epochs"],
            0
        );
        let half_unresolved = [
            rxm2_row(1, 12, 11, 0x17),
            rxm2_row(1, 12, 13, 0x13),
        ];
        let partial = casic(0x13, 0, &rxm2_payload(1000, 0x0b, &half_unresolved));
        let partial_export = export_rinex(&partial);
        let pair = &partial_export.audit["rinex_input_preflight"]["observation_coverage"]
            ["dual_signal_coverage"]["C2I/C6I"];
        assert_eq!(pair["code_satellite_epochs"], 1);
        assert_eq!(pair["doppler_satellite_epochs"], 1);
        assert_eq!(pair["phase_satellite_epochs"], 0);
        assert_eq!(pair["epochs_with_complete_satellite"], 0);
        assert_eq!(export.audit["epochs"], 2);
        assert_eq!(export.audit["pseudoranges"], 4);
        assert_eq!(export.audit["unsupported_signal_records"], 1);
        assert_eq!(export.audit["receiver_clock_resets"], 1);
        assert!(export.audit["independent_receiver_clock_offset_s"].is_null());
        let text = export.observation.unwrap();
        assert!(text.contains("0.9995000"));
        assert!(text.contains("C2I L2I D2I S2I C6I L6I D6I S6I C7I L7I D7I S7I"));
        let gps: Vec<_> = text
            .lines()
            .filter(|line| line.starts_with("G03"))
            .collect();
        assert_eq!(gps[0][19..33].trim(), "1000.000");
        assert_eq!(gps[0][35..49].trim(), "52.550");
        assert_eq!(gps[1].as_bytes()[33], b'3');
        let bds = text.lines().find(|line| line.starts_with("C12")).unwrap();
        assert_eq!(&bds[131..147], "                ");
        assert!(!bds[147..161].trim().is_empty());

        let request = json!({"operation":"inspect_gnss_rinex_observations","text":text});
        let decoded =
            crate::simulation::browser::execute(&serde_json::to_vec(&request).unwrap()).unwrap();
        assert_eq!(decoded["bds"]["dual_code_pairs"], 1);
        assert_eq!(decoded["gps"]["pseudoranges"], 2);
        assert_eq!(decoded["receiver_clock_offset_applied"], false);
        assert_eq!(decoded["clock_referenced_epochs"], 0);
        assert_eq!(
            decoded["dual_signal_coverage"],
            coverage["dual_signal_coverage"]
        );
    }

    #[test]
    fn casic_rxm2_rejects_invalid_time_ambiguous_codes_and_mixed_raw_clocks() {
        let row = rxm2_row(0, 3, 0, 0x17);
        let invalid_time = casic(0x13, 0, &rxm2_payload(0, 0x0b, &[row]));
        let unreliable = casic(0x13, 0, &rxm2_payload(1000, 0x03, &[row]));
        let ambiguous = casic(
            0x13,
            0,
            &rxm2_payload(1000, 0x0b, &[rxm2_row(0, 3, 0, 0x07)]),
        );
        for bytes in [&invalid_time, &unreliable, &ambiguous] {
            let export = export_rinex(bytes);
            assert!(export.observation.is_none());
            assert_eq!(
                export.audit["reason"],
                "no_supported_unambiguous_rxm2_pseudoranges_with_valid_receiver_time"
            );
            assert_eq!(inspect(bytes)["status"], "unavailable");
        }

        let mut ubx_data = observation(2449, 1.0, 0, 3);
        ubx_data[16 + 21] = 3;
        let mut mixed = ubx(&ubx_data);
        assert!(export_rinex(&mixed).observation.is_some());
        mixed.extend(casic(0x13, 0, &rxm2_payload(2000, 0x0b, &[row])));
        let export = export_rinex(&mixed);
        assert!(export.observation.is_none());
        assert_eq!(
            export.audit["reason"],
            "mixed_ubx_and_casic_raw_clock_domains"
        );
        assert_eq!(export.audit["epochs"], 0);
    }

    #[test]
    fn casic_rxm2_accepts_the_documented_large_payload_and_checks_row_count() {
        let row = rxm2_row(1, 12, 11, 0x17);
        let mut payload = rxm2_payload(1000, 0x0b, &[row; 255]);
        assert_eq!(payload.len(), rxm2::MAX_PAYLOAD_LEN);
        let complete = inspect(&casic(0x13, 0, &payload));
        assert_eq!(complete["casic"]["measurements"]["signal_records"], 255);
        payload[11] = 254;
        let mismatched = inspect(&casic(0x13, 0, &payload));
        assert_eq!(mismatched["casic"]["malformed_raw_frames"], 1);
        assert_eq!(mismatched["casic"]["raw_measurement_frames"], 0);
    }

    #[test]
    fn accepted_casic_configuration_is_distinct_from_raw_observation_output() {
        let mut data = nmea("GPTXT,01,01,02,SW=synthetic,firmware");
        data.extend(nmea("GNGGA,102000.00,,,,,0,00,99.99,,,,,,"));
        data.extend(casic(0x06, 0x01, &[0x03, 0x10, 1, 0]));
        data.extend([
            0xba, 0xce, 0x04, 0, 0x05, 0x01, 0x06, 0x01, 0, 0, 0x0a, 0x01, 0x05, 0x01,
        ]);
        let first_period_offset = data.len();
        data.extend(casic(0x06, 0x04, &[200, 0, 0, 0]));
        let mut corrupted_period = casic(0x06, 0x04, &[232, 3, 0, 0]);
        corrupted_period[13] ^= 1;
        data.extend(corrupted_period);

        let report = inspect(&data);
        assert_eq!(report["status"], "unavailable");
        assert_eq!(report["reason"], "no_raw_measurement_frames");
        assert_eq!(
            report["nmea"]["reported_firmware"],
            json!(["synthetic,firmware"])
        );
        assert_eq!(report["nmea"]["valid_sentences"]["GNGGA"], 1);
        assert_eq!(
            report["casic"]["command_acknowledgments"]["06/01"]["accepted"],
            1
        );
        assert_eq!(
            report["casic_reported_raw_output_rates"][0]["rate_per_navigation_cycle"],
            1
        );
        assert_eq!(report["casic"]["raw_measurement_frames"], 0);
        assert_eq!(
            report["casic_reported_navigation_periods"],
            json!([{
                "byte_offset":first_period_offset,"navigation_period_ms":200,"reserved":0,
            }])
        );
        assert!(report["hardware_time_alignment_verified"].is_null());
    }

    #[test]
    fn mixed_raw_packets_preserve_tracking_validity_and_receiver_epoch_boundaries() {
        let complete = casic(0x03, 0x10, &observation(2400, 604_799.75, 0, 3));
        let export = export_rinex(&complete);
        assert!(export.observation.is_none());
        assert_eq!(
            export.audit["reason"],
            "casic_measx_has_no_documented_signal_id"
        );
        assert_eq!(export.audit["casic_measx_frames_without_signal_id"], 1);
        let mut bad = complete.clone();
        bad[28] ^= 1;
        let mut data = bad;
        data.extend_from_slice(&complete);
        data.extend_from_slice(&complete);
        data.extend(casic(0x03, 0x10, &observation(2401, 0.0, 0, 1)));
        data.extend(casic(0x03, 0x10, &observation(2401, 0.5, 0, 0)));
        data.extend(casic(0x03, 0x10, &observation(u16::MAX, 2.0, 0, 1)));
        data.extend(ubx(&observation(2401, 22.0, 2, 3)));
        data.extend(ubx(&observation(2401, 23.0, 0, 3)));
        data.extend(casic(0x13, 0x00, &[0, 0, 0, 0]));
        data.extend(&complete[..10]);
        let report = inspect(&data);
        assert_eq!(report["status"], "available");
        assert_eq!(report["casic"]["bad_checksum_candidates"], 1);
        assert_eq!(report["casic"]["truncated_candidates"], 1);
        assert_eq!(report["casic"]["raw_measurement_frames"], 5);
        assert_eq!(report["casic"]["unsupported_raw_frames"], 0);
        assert_eq!(report["casic"]["malformed_raw_frames"], 1);
        assert_eq!(report["casic"]["raw_frames_with_invalid_receiver_time"], 1);
        assert_eq!(
            report["casic"]["distinct_receiver_epochs_with_valid_pseudorange"],
            2
        );
        assert_eq!(report["casic"]["measurements"]["valid_pseudoranges"], 4);
        assert_eq!(report["casic"]["measurements"]["valid_carrier_phases"], 2);
        assert_eq!(
            report["casic"]["measurements"]["finite_dopplers_with_valid_tracking"],
            4
        );
        assert_eq!(report["casic"]["max_gap_between_code_epochs_s"], 0.25);
        assert_eq!(
            report["ubx"]["distinct_receiver_epochs_with_valid_pseudorange"],
            2
        );
        assert!(report["ubx"]["max_gap_between_code_epochs_s"].is_null());
        assert_eq!(report["ubx"]["gap_reason"], "receiver_clock_reset_present");
    }
}
