//! CASIC receiver time reports. A TIM-TP packet describes a predicted pulse.
use crate::ephemeris::ocm::Epoch;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) enum Packet {
    NavigationUtc,
    NextPulse,
}

#[derive(Serialize)]
struct NavigationTime {
    byte_offset: usize,
    receiver_uptime_ms: u32,
    uptime_segment: usize,
    time_valid_flags: u8,
    date_valid_code: u8,
    timing_source_code: u8,
    utc: Option<String>,
    reason: Option<&'static str>,
}

#[derive(Serialize)]
struct PulseTime {
    byte_offset: usize,
    receiver_uptime_ms: u32,
    uptime_segment: usize,
    time_base_code: u8,
    timing_source_code: u8,
    utc_parameter_valid_code: u8,
    next_pulse_week: Option<u16>,
    next_pulse_time_of_week_s: Option<f64>,
    reported_quantization_error_s: Option<f32>,
    reason: Option<&'static str>,
}

impl PulseTime {
    fn gpst(&self) -> Option<(u16, f64)> {
        if self.time_base_code == 1 && self.timing_source_code == 0 {
            self.next_pulse_week.zip(self.next_pulse_time_of_week_s)
        } else {
            None
        }
    }
}

#[derive(Serialize)]
struct PulseInterval {
    earlier_byte_offset: usize,
    later_byte_offset: usize,
    reported_pulse_interval_s: f64,
}

#[derive(Default)]
pub(super) struct Evidence {
    utc: Vec<NavigationTime>,
    pulse: Vec<PulseTime>,
    malformed: usize,
    last_uptime: Option<u32>,
    uptime_segment: usize,
}

fn validated_utc(body: &[u8]) -> Result<String, &'static str> {
    let year = u16::from_le_bytes(body[14..16].try_into().unwrap());
    let millis = u16::from_le_bytes(body[12..14].try_into().unwrap());
    let (month, day, hour, minute, second) = (body[16], body[17], body[18], body[19], body[20]);
    if body[21] & 7 != 7 || !matches!(body[23], 2 | 3) || body[22] > 2 {
        return Err("receiver_did_not_report_valid_satellite_utc");
    }
    if !(1999..=2099).contains(&year) || second > 59 || millis >= 1000 {
        return Err("invalid_casic_utc_fields");
    }
    let stamp =
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z");
    Epoch::parse_utc(&stamp).map_err(|_| "invalid_casic_utc_fields")?;
    Ok(stamp)
}

fn index_unique<T>(
    rows: &[T],
    key: impl Fn(&T) -> (usize, u32),
) -> BTreeMap<(usize, u32), Option<&T>> {
    let mut index = BTreeMap::new();
    for row in rows {
        index
            .entry(key(row))
            .and_modify(|old| *old = None)
            .or_insert(Some(row));
    }
    index
}

impl Evidence {
    pub(super) fn record(&mut self, body: &[u8], offset: usize, packet: Packet) {
        if body.len() != 24 {
            self.malformed += 1;
            return;
        }
        let uptime = u32::from_le_bytes(body[..4].try_into().unwrap());
        if self.last_uptime.is_some_and(|previous| uptime < previous) {
            self.uptime_segment += 1;
        }
        self.last_uptime = Some(uptime);
        if matches!(packet, Packet::NavigationUtc) {
            let utc = validated_utc(body);
            self.utc.push(NavigationTime {
                byte_offset: offset,
                receiver_uptime_ms: uptime,
                uptime_segment: self.uptime_segment,
                time_valid_flags: body[21],
                date_valid_code: body[23],
                timing_source_code: body[22],
                reason: utc.as_ref().err().copied(),
                utc: utc.ok(),
            });
        } else {
            let (base, source) = (body[18] >> 4, body[18] & 0x0f);
            let tow = f64::from_le_bytes(body[8..16].try_into().unwrap());
            let qerr = f32::from_le_bytes(body[4..8].try_into().unwrap());
            let reason = if base > 1 || source > 2 {
                Some("unsupported_pulse_time_reference")
            } else if base == 0 && body[19] != 3 {
                Some("invalid_utc_correction_for_pulse_time_base")
            } else if !(0.0..604_800.0).contains(&tow) {
                Some("invalid_pulse_time_of_week")
            } else {
                None
            };
            self.pulse.push(PulseTime {
                byte_offset: offset,
                receiver_uptime_ms: uptime,
                uptime_segment: self.uptime_segment,
                time_base_code: base,
                timing_source_code: source,
                utc_parameter_valid_code: body[19],
                next_pulse_week: reason
                    .is_none()
                    .then(|| u16::from_le_bytes(body[16..18].try_into().unwrap())),
                next_pulse_time_of_week_s: reason.is_none().then_some(tow),
                reported_quantization_error_s: (reason.is_none() && qerr.is_finite())
                    .then_some(qerr),
                reason,
            });
        }
    }

    pub(super) fn report(&self) -> Value {
        let utc = index_unique(&self.utc, |row| {
            (row.uptime_segment, row.receiver_uptime_ms)
        });
        let pulse = index_unique(&self.pulse, |row| {
            (row.uptime_segment, row.receiver_uptime_ms)
        });
        let pairs: Vec<_> = pulse.into_iter().filter_map(|(key, pulse)| {
            let pulse = pulse?;
            let nav = utc.get(&key).copied().flatten()?;
            // Only GPS-time pulses with a valid UTC correction support this
            // comparison. The offset describes reported times in two packets.
            if pulse.utc_parameter_valid_code != 3 {
                return None;
            }
            let (pulse_week, pulse_tow) = pulse.gpst()?;
            let (_, tai) = Epoch::parse_with_tai(nav.utc.as_deref()?, 0).ok()?;
            let tai = tai?;
            let gps_epoch = stkcraft_time::convert::gps_to_tai(0.0);
            let seconds_in_week = tai.sec() - gps_epoch.sec() - i64::from(pulse_week) * 604_800;
            let nominal_delta_s = pulse_tow - seconds_in_week as f64
                - f64::from(tai.nanos()) * 1e-9;
            Some(json!({
                "nav_timeutc_byte_offset":nav.byte_offset,"tim_tp_byte_offset":pulse.byte_offset,
                "reported_next_pulse_minus_nav_epoch_s":nominal_delta_s,
            }))
        }).collect();
        let intervals: Vec<_> = self
            .pulse
            .windows(2)
            .filter_map(|window| {
                let [earlier, later] = window else {
                    return None;
                };
                if earlier.uptime_segment != later.uptime_segment
                    || earlier.receiver_uptime_ms >= later.receiver_uptime_ms
                {
                    return None;
                }
                let (week_a, tow_a) = earlier.gpst()?;
                let (week_b, tow_b) = later.gpst()?;
                Some(PulseInterval {
                    earlier_byte_offset: earlier.byte_offset,
                    later_byte_offset: later.byte_offset,
                    reported_pulse_interval_s: f64::from(i32::from(week_b) - i32::from(week_a))
                        * 604_800.0
                        + (tow_b - tow_a),
                })
            })
            .collect();
        json!({
            "provenance":"decoded",
            "nav_timeutc":self.utc,"tim_tp":self.pulse,"malformed_timing_payloads":self.malformed,
            "valid_satellite_utc_packet_count":self.utc.iter().filter(|record|record.utc.is_some()).count(),
            "supported_next_pulse_packet_count":self.pulse.iter().filter(|record|record.reason.is_none()).count(),
            "same_receiver_uptime_comparison":{
                "provenance":"derived","pairs":pairs,
                "reason":pairs.is_empty().then_some("no_unique_supported_gps_pulse_and_utc_pair"),
            },
            "adjacent_gps_pulse_predictions":{
                "provenance":"derived","intervals":intervals,
                "repeated_prediction_count":intervals.iter().filter(|row|row.reported_pulse_interval_s == 0.0).count(),
                "reversed_prediction_count":intervals.iter().filter(|row|row.reported_pulse_interval_s < 0.0).count(),
                "reason":intervals.is_empty().then_some("no_contiguous_gps_pulse_predictions"),
            },
            "hardware_pps_edge":null,"hardware_pps_edge_reason":"serial_messages_do_not_capture_the_pps_pin_edge",
        })
    }
}
