//! Receive a contiguous region of a virtual single-channel ADC stream.
//! Headers and PSS peaks come from IQ. There is no transmit schedule input.

use super::{collect_lane_records, decode_lane, invalid, ReceivedRecord};
use crate::doppler::SPEED_OF_LIGHT_M_S as C;
use crate::iq::SAMPLE_RATE_HZ;
use crate::receiver::focus;
use crate::Result;
use serde_json::{json, Value};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};

const NS_PER_SAMPLE: u64 = 1_000_000_000 / SAMPLE_RATE_HZ as u64;

/// The virtual ADC has exact zero IQ outside modeled emissions. Return a
/// losslessly cropped span with receiver filter context around the activity.
pub fn active_adc_samples(bytes: &[u8]) -> Option<(usize, usize)> {
    let nonzero = |word: &[u8]| word != [0; 4];
    let mut iq = bytes.chunks_exact(4);
    let first = iq.position(nonzero)?;
    let last = iq.rposition(nonzero).map_or(first, |i| first + 1 + i);
    let context = SAMPLE_RATE_HZ as usize / 1_000;
    Some((
        first.saturating_sub(context),
        (last + 1 + context).min(bytes.len() / 4),
    ))
}

struct Ranged<'a> {
    packet: &'a ReceivedRecord,
    tick: u64,
    fraction: f64,
    range_m: f64,
}

pub fn decode_passive_adc(
    bytes: &[u8],
    first_sample: u64,
    adc_gps_origin_ns: u64,
    delay_sigma_m: f64,
    phase_speed_bound_m_s: f64,
) -> Result<Value> {
    decode_passive_adc_timing(
        bytes,
        first_sample,
        adc_gps_origin_ns,
        delay_sigma_m,
        phase_speed_bound_m_s,
        false,
    )
}

pub fn decode_passive_adc_timing(
    bytes: &[u8],
    first_sample: u64,
    adc_gps_origin_ns: u64,
    delay_sigma_m: f64,
    phase_speed_bound_m_s: f64,
    fractional: bool,
) -> Result<Value> {
    decode_trial_adc(bytes, first_sample, Some(adc_gps_origin_ns), delay_sigma_m, phase_speed_bound_m_s, fractional, false)
}

/// Offline laboratory receiver. A missing ADC clock still permits packet
/// decoding, but supplies no arrival-time ranges.
pub fn decode_trial_adc(
    bytes: &[u8],
    first_sample: u64,
    adc_gps_origin_ns: Option<u64>,
    delay_sigma_m: f64,
    phase_speed_bound_m_s: f64,
    fractional: bool,
    retain_decoded: bool,
) -> Result<Value> {
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return Err(invalid(
            "passive ADC span must contain whole complex samples",
        ));
    }
    let end = first_sample
        .checked_add((bytes.len() / 4) as u64)
        .ok_or_else(|| invalid("ADC span index overflow"))?;
    let samples: Vec<_> = bytes.chunks_exact(4).map(crate::iq::ci16_le).collect();
    let frames = focus::decode(&samples);
    let (path, records) = if frames.iter().filter(|f| f.record.is_some()).count() < 4 {
        (
            "full_blind",
            decode_lane(bytes, 4, 0, first_sample, 0, samples.len(), None)?.records,
        )
    } else {
        (
            "focused",
            collect_lane_records(frames, &samples, 0, first_sample, 0, samples.len(), None)?
                .records,
        )
    };
    let hash = format!("{:x}", sha2::Sha512::digest(bytes));
    let mut report = json!({
        "event": "passive_adc",
        "decoder_path": path,
        "first_sample": first_sample,
        "end_sample": end,
        "sha512": hash,
        "verified_packets": records.len(),
        "groups": adc_gps_origin_ns.map_or_else(Vec::new, |origin|
            group_ranges(&records, end, origin, delay_sigma_m, phase_speed_bound_m_s, fractional)),
    });
    if retain_decoded {
        report["decoded_frames"] = json!(records.iter().map(|packet| json!({
            "fleet_number": packet.fleet_number,
            "allocation_sha256": packet.allocation_sha256,
            "satellite_ecef_m": packet.satellite_position_ecef_m,
            "state_gps_ns": packet.decoded_gps_ns.map(|n| n.to_string()),
            "message_utc": packet.message_utc,
            "window_sample_start": packet.window_sample_start,
            "pss_sample_offset": packet.pss_sample_offset,
            "provenance": "decoded_and_measured_virtual_iq",
        })).collect::<Vec<_>>());
        report["time_status"] = json!(if adc_gps_origin_ns.is_some() {
            "virtual_adc_clock_available"
        } else {
            "adc_clock_unavailable"
        });
    }
    Ok(report)
}

fn group_ranges(
    records: &[ReceivedRecord],
    end: u64,
    adc_origin_ns: u64,
    sigma: f64,
    speed_bound: f64,
    fractional: bool,
) -> Vec<Value> {
    let mut epochs: BTreeMap<u64, Vec<Ranged<'_>>> = BTreeMap::new();
    for packet in records {
        let Some(transmit_ns) = packet.decoded_gps_ns.and_then(|ns| u64::try_from(ns).ok()) else {
            continue;
        };
        let Some(tick) = packet
            .window_sample_start
            .checked_add(packet.pss_sample_offset.round() as u64)
            .filter(|&tick| tick < end)
        else {
            continue;
        };
        let Some(transit_ns) = tick
            .checked_mul(NS_PER_SAMPLE)
            .and_then(|ns| adc_origin_ns.checked_add(ns))
            .and_then(|receive_ns| receive_ns.checked_sub(transmit_ns))
            .filter(|&ns| ns > 0)
        else {
            continue;
        };
        if packet.allocation_sha256.is_none()
            || packet.satellite_position_ecef_m.is_none()
            || packet.message_utc.is_none()
        {
            continue;
        }
        let fraction = packet.pss_sample_offset - packet.pss_sample_offset.round();
        // Difference the integer GPS epochs first. A fractional ADC sample is
        // below the precision of an absolute GPS epoch represented as f64.
        let range_s = transit_ns as f64 / 1e9
            + if fractional {
                fraction / f64::from(SAMPLE_RATE_HZ)
            } else {
                0.0
            };
        epochs.entry(transmit_ns).or_default().push(Ranged {
            packet,
            tick,
            fraction,
            range_m: C * range_s,
        });
    }
    epochs.into_values().map(|rows| {
        let utc = rows[0].packet.message_utc.as_deref();
        let mut seen = BTreeSet::new();
        let duplicates: BTreeSet<_> = rows.iter().map(|row| row.packet.fleet_number)
            .filter(|id| !seen.insert(*id)).collect();
        let rows: Vec<_> = rows.iter().filter(|r| !duplicates.contains(&r.packet.fleet_number)).collect();
        let start = rows.iter().map(|r| r.tick).min();
        let finish = rows.iter().map(|r| r.tick).max();
        let span = start.zip(finish).map(|(first, last)| last - first);
        let reference_tick = start.zip(span).map(|(first, span)| first + span / 2);
        let reference_utc = reference_tick
            .and_then(|tick| tick.checked_mul(NS_PER_SAMPLE))
            .and_then(|ns| adc_origin_ns.checked_add(ns))
            .and_then(|ns| {
                let seconds = u32::try_from(ns / 1_000_000_000).ok()?;
                let nanos = (ns % 1_000_000_000) as u32;
                crate::gps::calibrate(seconds, nanos).ok().map(|time| time.utc_string)
            });
        let motion_bound = span.filter(|_| speed_bound.is_finite() && speed_bound > 0.0)
            .map(|s| speed_bound * (s / 2 + s % 2) as f64 / f64::from(SAMPLE_RATE_HZ));
        let mut missing = Vec::new();
        if !sigma.is_finite() || sigma <= 0.0 {
            missing.push("calibrated_delay_uncertainty");
        }
        if !speed_bound.is_finite() || speed_bound <= 0.0 {
            missing.push("phase_centre_speed_bound");
        }
        let sigma = motion_bound.filter(|_| sigma.is_finite() && sigma > 0.0).map(|motion| {
            let quan = C / f64::from(SAMPLE_RATE_HZ) / 12.0_f64.sqrt();
            // The motion error may be shared. Bound its spectral contribution
            // by adding N times the squared per-observation motion allowance.
            sigma.hypot(quan).hypot(motion * (rows.len() as f64).sqrt())
        });
        let observations = if let Some(sigma) = sigma {
            rows.iter().map(|r| json!({
                "name": format!("fleet {}", r.packet.fleet_number),
                "fleet_number": r.packet.fleet_number,
                "utc": utc,
                "clock_id": "passive-virtual-adc",
                "latch_tick": end - 1,
                "geometry_source": "decoded_code5",
                "propagation_model": "wgs84_rotating_earth",
                "satellite_ecef_m": r.packet.satellite_position_ecef_m,
                "pseudorange_m": r.range_m,
                "sigma_m": sigma,
                "receive_sample": r.tick,
                "receive_sample_fraction": r.fraction,
                "pss_score": r.packet.pss_score,
                "allocation_sha256": r.packet.allocation_sha256,
                "state_gps_ns": r.packet.decoded_gps_ns.map(|n| n.to_string()),
            })).collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        json!({
            "utc": utc,
            "arrivals": rows.len(),
            "duplicate_fleets": duplicates,
            "reference_sample": reference_tick,
            "reference_utc": reference_utc,
            "receive_span_samples": span,
            "motion_bound_m": motion_bound,
            "observations": observations,
            "reason": (!missing.is_empty()).then_some("missing calibrated delay uncertainty or phase-centre motion bound"),
            "missing_inputs": missing,
        })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lossless_zero_skip_preserves_filter_context_at_activity() {
        let mut bytes = vec![0; 3_000_000];
        bytes[1_200_000] = 1;
        assert_eq!(active_adc_samples(&bytes), Some((50_000, 550_001)));
        assert_eq!(active_adc_samples(&[0; 16]), None);
    }

    #[test]
    fn ranges_use_adc_clock_and_decoded_epoch_and_reject_duplicate_fleets() {
        let start = 1_200_000_000_000_000_000u64;
        let emitted = start + 20_000_000;
        let packet = |fleet, adc_sample| ReceivedRecord {
            channel_index: 0,
            allocation_sha256: Some("test-verified".into()),
            retained_allocation: None,
            allocation_phase_reference: "training_pilots",
            interference_cancellation: None,
            fleet_number: fleet,
            counter: 1,
            decoded_gps_ns: Some(emitted as i64),
            message_utc: Some("2018-01-14T21:20:00Z".into()),
            satellite_position_ecef_m: Some([6_930_000.0, 0.0, 0.0]),
            satellite_velocity_ecef_m_s: None,
            ground_vector_ecef_m: None,
            h3_reference: Value::Null,
            window_sample_start: 5_000_000,
            pss_sample_offset: adc_sample,
            pss_score: None,
            pss_sample: super::super::PssSample::from_storage(5_000_000, None),
            pilot_symbol_interval: super::super::PilotSymbolInterval::from_tracking(None),
            pilot_carrier: None,
            pilot_carrier_reason: None,
            pss_spectrum: super::super::PssSpectrum::at(&[], 0),
        };
        let group = group_ranges(
            &[
                packet(1, 500_000.0),
                packet(2, 750_000.0),
                packet(2, 751_000.0),
            ],
            8_000_000,
            start,
            1.5,
            15.0,
            false,
        );
        assert_eq!(group[0]["reference_sample"], 5_500_000);
        assert_eq!(group[0]["reference_utc"], "2018-01-14T21:19:42.022000000Z");
        assert_eq!(group[0]["duplicate_fleets"], json!([2]));
        assert_eq!(group[0]["observations"].as_array().unwrap().len(), 1);
        let range = group[0]["observations"][0]["pseudorange_m"]
            .as_f64()
            .unwrap();
        assert!((range - C * 0.002).abs() < 1e-8);
        let sub_sample = group_ranges(&[packet(1, 500_000.25)], 8_000_000, start, 1.5, 15.0, true);
        let sub_range = sub_sample[0]["observations"][0]["pseudorange_m"]
            .as_f64()
            .unwrap();
        assert!((sub_range - range - C * 1e-9).abs() < 1e-9);
        let uncalibrated = group_ranges(
            &[packet(1, 500_000.0)],
            8_000_000,
            start,
            f64::NAN,
            15.0,
            true,
        );
        assert_eq!(uncalibrated[0]["observations"], json!([]));
        assert_eq!(
            uncalibrated[0]["missing_inputs"],
            json!(["calibrated_delay_uncertainty"])
        );
    }
}
