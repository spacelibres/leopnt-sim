//! Two independently exported fixed-station reports, compared by common broadcast.

use crate::{doppler::SPEED_OF_LIGHT_M_S as C, simulation::propagation::stationary_range};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

use super::carrier::{calibration, PilotCarrier};
use super::pps::{counter, Time};

pub(crate) mod delivery;
mod doppler;
pub mod rover;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Broadcast<'a> {
    allocation: &'a str,
    fleet: u64,
    counter: u64,
    message_gps_ns: u64,
}

fn hex(value: &Value, size: usize) -> Option<&str> {
    value
        .as_str()
        .filter(|s| s.len() == size && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn vector(value: &Value) -> Option<[f64; 3]> {
    let arr = value.as_array()?;
    match arr.as_slice() {
        [x, y, z] => Some([x.as_f64()?, y.as_f64()?, z.as_f64()?]),
        _ => None,
    }
}

fn finite_magnitude(xyz: [f64; 3]) -> Option<f64> {
    let norm = xyz[0].hypot(xyz[1]).hypot(xyz[2]);
    norm.is_finite().then_some(norm)
}

struct Station<'a> {
    digest: &'a str,
    metadata_digest: &'a str,
    survey_source: &'a str,
    site_ecef: [f64; 3],
    survey_bound_m: f64,
    diagnostic: bool,
    packets: BTreeMap<Broadcast<'a>, Option<&'a Value>>,
}

impl<'a> Station<'a> {
    fn read(outer: &'a Value) -> Result<Self, &'static str> {
        let site = &outer["ku_fixed_site"];
        if site["schema"] != "leopnt.ku-station-report/v1" {
            return Err("requires_current_fixed_station_report");
        }
        let digest = hex(&outer["dataset_sha512"], 128).ok_or("invalid_station_digest")?;
        let metadata_digest = hex(&outer["metadata_sha256"], 64).ok_or("invalid_station_digest")?;
        if site["dataset_sha512"] != digest || site["metadata_sha256"] != metadata_digest {
            return Err("station_report_digest_mismatch");
        }
        let survey_source = site["survey_source"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or("station_survey_unavailable")?;
        let site_ecef = vector(&site["survey_ecef_m"]).ok_or("station_survey_unavailable")?;
        if !finite_magnitude(site_ecef).is_some_and(|x| x > 0.0) {
            return Err("station_survey_unavailable");
        }
        let survey_bound_m = site["declared_survey_bound_m"]
            .as_f64()
            .filter(|&x| x.is_finite() && x > 0.0)
            .ok_or("station_survey_unavailable")?;
        let diagnostic = site["diagnostic"]
            .as_bool()
            .ok_or("invalid_station_provenance")?;
        let mut packets = BTreeMap::new();
        for packet in site["packets"]
            .as_array()
            .ok_or("station_packets_unavailable")?
        {
            if let (Some(allocation), Some(fleet), Some(counter), Some(message_gps_ns)) = (
                hex(&packet["allocation_sha256"], 64),
                counter(&packet["fleet_number"]),
                counter(&packet["frame_counter"]),
                counter(&packet["message_gps_ns"]),
            ) {
                let key = Broadcast {
                    allocation,
                    fleet,
                    counter,
                    message_gps_ns,
                };
                packets
                    .entry(key)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(packet));
            }
        }
        Ok(Self {
            digest,
            metadata_digest,
            survey_source,
            site_ecef,
            survey_bound_m,
            diagnostic,
            packets,
        })
    }
}

struct Pair {
    reference_time: Time,
    second_time: Time,
    observed_ns: f64,
    expected_ns: f64,
    vacuum_ns: [f64; 2],
    arrival_guard_ns: f64,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Track {
    fleet: u64,
    center_hz_bits: u64,
    paths: [[u64; 2]; 2],
}

impl Track {
    fn from_packets(fleet: u64, first: &Value, second: &Value) -> Option<Self> {
        let path = |packet: &Value| {
            Some([
                counter(&packet["capture_segment_start"])?,
                counter(&packet["channel_index"])?,
            ])
        };
        Some(Self {
            fleet,
            center_hz_bits: first["nominal_center_frequency_hz"].as_f64()?.to_bits(),
            paths: [path(first)?, path(second)?],
        })
    }
}

struct TimingSample<'a> {
    row: usize,
    broadcast: Broadcast<'a>,
    pair: Pair,
}

fn median(sorted: &[f64]) -> f64 {
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 0 {
        sorted[middle - 1] * 0.5 + sorted[middle] * 0.5
    } else {
        sorted[middle]
    }
}

fn timing_diagnostics(
    rows: &mut [Value],
    tracks: BTreeMap<Track, Vec<TimingSample<'_>>>,
) -> Vec<Value> {
    let mut groups = Vec::with_capacity(tracks.len());
    for (track, mut samples) in tracks {
        samples.sort_by(|a, b| {
            a.pair
                .reference_time
                .difference_ns(&b.pair.reference_time)
                .total_cmp(&0.0)
        });
        let mut jumps = 0;
        for (previous, current) in samples.iter().zip(samples.iter().skip(1)) {
            let reference_ns = current
                .pair
                .reference_time
                .difference_ns(&previous.pair.reference_time);
            let second_ns = current
                .pair
                .second_time
                .difference_ns(&previous.pair.second_time);
            let row = &mut rows[current.row];
            if reference_ns <= 0.0 || second_ns <= 0.0 {
                row["timing_change_reason"] = json!("nonincreasing_pair_arrival_time");
                continue;
            }
            let message_ns = (i128::from(current.broadcast.message_gps_ns)
                - i128::from(previous.broadcast.message_gps_ns))
                as f64;
            let path_ns = [reference_ns, second_ns];
            let change: [f64; 2] = std::array::from_fn(|i| {
                (path_ns[i] - message_ns) - (current.pair.vacuum_ns[i] - previous.pair.vacuum_ns[i])
            });
            let differential = (current.pair.observed_ns - current.pair.expected_ns)
                - (previous.pair.observed_ns - previous.pair.expected_ns);
            row["timing_change_reason"] = Value::Null;
            row["timing_change"] = json!({
                "previous_allocation_sha256":previous.broadcast.allocation,
                "previous_frame_counter":previous.broadcast.counter,
                "previous_message_gps_ns":previous.broadcast.message_gps_ns.to_string(),
                "reference_arrival_interval_ns":reference_ns,
                "second_arrival_interval_ns":second_ns,
                "message_interval_ns":message_ns,
                "reference_closure_change_ns":change[0],
                "second_closure_change_ns":change[1],
                "differential_closure_change_ns":differential,
                "differential_closure_change_equivalent_m":differential * 1e-9 * C,
            });
            jumps += 1;
        }

        let mut closures: Vec<_> = samples
            .iter()
            .map(|s| s.pair.observed_ns - s.pair.expected_ns)
            .collect();
        closures.sort_by(f64::total_cmp);
        let centre = median(&closures);
        let mut deviations: Vec<_> = closures.iter().map(|v| (v - centre).abs()).collect();
        deviations.sort_by(f64::total_cmp);
        let mut absolute: Vec<_> = closures.iter().map(|v| v.abs()).collect();
        absolute.sort_by(f64::total_cmp);
        let p95 = absolute[(0.95 * absolute.len() as f64).ceil() as usize - 1];
        groups.push(json!({
            "fleet_number":track.fleet,
            "nominal_center_frequency_hz":f64::from_bits(track.center_hz_bits),
            "reference":{"capture_segment_start":track.paths[0][0].to_string(), "channel_index":track.paths[0][1]},
            "second":{"capture_segment_start":track.paths[1][0].to_string(), "channel_index":track.paths[1][1]},
            "matched_count":samples.len(),
            "adjacent_change_count":jumps,
            "reference_first_arrival":samples[0].pair.reference_time.as_json(),
            "reference_last_arrival":samples[samples.len() - 1].pair.reference_time.as_json(),
            "closure_median_ns":centre,
            "closure_mad_ns":median(&deviations),
            "closure_abs_p95_ns":p95,
            "closure_abs_p95_equivalent_m":p95 * 1e-9 * C,
        }));
    }
    groups
}

fn phase_time(record: &Value) -> Result<(Time, f64), &'static str> {
    let arrival = &record["absolute"]["phase_centre_arrival"];
    let time = Time::from_json(arrival).ok_or("phase_centre_time_unavailable")?;
    let bound = record["absolute"]["declared_phase_centre_delay_bound_ns"]
        .as_f64()
        .filter(|&b| b.is_finite() && b > 0.0)
        .ok_or("phase_centre_delay_bound_unavailable")?;
    Ok((time, bound))
}

fn time_guard(sat: [f64; 3], distance_bound_m: f64, margin_ns: f64) -> Result<f64, &'static str> {
    // Bound extra slant-range variation due to different receive rotations.
    let rotation_fraction = crate::geodesy::EARTH_ROTATION_RAD_S * sat[0].hypot(sat[1]) / C;
    if !rotation_fraction.is_finite() || rotation_fraction >= 1.0 {
        return Err("invalid_station_geometry");
    }
    let bound = distance_bound_m / (1.0 - rotation_fraction) / C * 1e9 + margin_ns;
    bound
        .is_finite()
        .then_some(bound)
        .ok_or("invalid_station_geometry")
}

fn compare(
    a: &Station<'_>,
    b: &Station<'_>,
    first: &Value,
    second: &Value,
    baseline_m: f64,
    margin_ns: f64,
) -> Result<Pair, &'static str> {
    let center = first["nominal_center_frequency_hz"]
        .as_f64()
        .filter(|f| f.is_finite() && *f > 0.0);
    if center.is_none() || center != second["nominal_center_frequency_hz"].as_f64() {
        return Err("station_rf_centers_unmatched");
    }
    let sat = vector(&first["satellite_ecef_m"]).ok_or("shared_satellite_state_missing")?;
    if vector(&second["satellite_ecef_m"]) != Some(sat) {
        return Err("shared_satellite_state_mismatch");
    }

    let (ta, ua) = phase_time(first)?;
    let (tb, ub) = phase_time(second)?;
    let observed_ns = tb.difference_ns(&ta);
    let arrival_guard_ns = time_guard(
        sat,
        baseline_m + a.survey_bound_m + b.survey_bound_m,
        ua + ub + margin_ns,
    )?;
    if !arrival_guard_ns.is_finite() || observed_ns.abs() > arrival_guard_ns {
        return Err("arrivals_exceed_baseline_time_guard");
    }
    let (ra, _) = stationary_range(sat, a.site_ecef, true).ok_or("invalid_station_geometry")?;
    let (rb, _) = stationary_range(sat, b.site_ecef, true).ok_or("invalid_station_geometry")?;
    Ok(Pair {
        reference_time: ta,
        second_time: tb,
        observed_ns,
        expected_ns: (rb - ra) * 1e9 / C,
        vacuum_ns: [ra * 1e9 / C, rb * 1e9 / C],
        arrival_guard_ns,
    })
}

/// The reports carry a phase-centre time in their declared GPST realization.
/// A match is a common-broadcast candidate; the radio path needs independent
/// evidence to exclude two distinct emissions carrying the same allocation.
pub fn inspect(first_report: &[u8], second_report: &[u8], margin_ns: f64) -> Value {
    inspect_with_rate_diagnostic(first_report, second_report, margin_ns, false)
}

/// Optionally compare fixed-station rates under the shared-emission hypothesis.
pub fn inspect_with_rate_diagnostic(
    first_report: &[u8],
    second_report: &[u8],
    margin_ns: f64,
    assume_common_emission_rate: bool,
) -> Value {
    let unavailable = |reason| {
        json!({
            "status":"unavailable", "reason":reason, "pairs":[], "matched_count":0, "timing_tracks":[],
            "pilot_difference_count":0, "calibrated_differential_range_rate_m_s":null,
            "calibrated_rf_difference_count":0,
            "conditional_rate_count":0,
            "receiver_position":null, "true_transmission_epoch":null
        })
    };
    if !margin_ns.is_finite() || margin_ns < 0.0 {
        return unavailable("invalid_pair_margin");
    }
    let Ok(first) = serde_json::from_slice::<Value>(first_report) else {
        return unavailable("invalid_reference_report");
    };
    let Ok(second) = serde_json::from_slice::<Value>(second_report) else {
        return unavailable("invalid_second_station_report");
    };
    let a = match Station::read(&first) {
        Ok(station) => station,
        Err(reason) => return unavailable(reason),
    };
    let b = match Station::read(&second) {
        Ok(station) => station,
        Err(reason) => return unavailable(reason),
    };
    if a.digest.eq_ignore_ascii_case(b.digest) {
        return unavailable("same_recording_at_both_stations");
    }
    let Some(baseline) = finite_magnitude(std::array::from_fn(|i| b.site_ecef[i] - a.site_ecef[i]))
    else {
        return unavailable("invalid_station_geometry");
    };

    let keys: BTreeSet<_> = a.packets.keys().chain(b.packets.keys()).copied().collect();
    let mut pairs = Vec::new();
    let mut residuals = Vec::new();
    let mut pilot_differences = 0;
    let mut calibrated_differences = 0;
    let mut rate_count = 0;
    let mut rate_squared_error = 0.0;
    let mut tracks: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for key in keys {
        let first = a.packets.get(&key);
        let second = b.packets.get(&key);
        let result = match (first, second) {
            (Some(Some(first)), Some(Some(second))) => {
                compare(&a, &b, first, second, baseline, margin_ns)
            }
            (Some(None), _) | (_, Some(None)) => Err("ambiguous_broadcast_occurrence"),
            (None, _) => Err("broadcast_missing_at_reference"),
            (_, None) => Err("broadcast_missing_at_second_station"),
        };
        let details = result.as_ref().ok();
        let sources = first.copied().flatten().zip(second.copied().flatten());
        let track =
            sources.and_then(|(first, second)| Track::from_packets(key.fleet, first, second));
        let pilot = match (details, sources) {
            (Some(_), Some((first, second))) => PilotCarrier::compare(first, second),
            _ => Err("timing_pair_unavailable"),
        };
        pilot_differences += usize::from(pilot.is_ok());
        let rf = match (pilot.as_ref(), sources) {
            (Ok(_), Some((first, second))) => calibration::Received::compare(first, second),
            _ => Err("pilot_pair_unavailable"),
        };
        calibrated_differences += usize::from(rf.is_ok());
        let rate = match (assume_common_emission_rate, rf.as_ref(), sources) {
            (false, _, _) => Err("rate_diagnostic_disabled"),
            (true, Ok(pair), Some((first, second))) => {
                doppler::compare(&a, &b, first, second, pair.readings)
            }
            _ => Err("calibrated_rf_pair_unavailable"),
        };
        if let Ok(row) = &rate {
            rate_count += 1;
            rate_squared_error += row.frequency_minus_geometry_m_s.powi(2);
        }
        let residual = details.map(|m| m.observed_ns - m.expected_ns);
        residuals.extend(residual);
        let path_start =
            |record: &Value| counter(&record["capture_segment_start"]).map(|i| i.to_string());
        let angle = |record: &Value| {
            record["elevation_deg"]
                .as_f64()
                .filter(|x| (-90.0..=90.0).contains(x))
        };
        let row = pairs.len();
        pairs.push(json!({
            "allocation_sha256":key.allocation,
            "fleet_number":key.fleet,
            "frame_counter":key.counter,
            "message_gps_ns":key.message_gps_ns.to_string(),
            "status":if residual.is_some() { "timing_pair_candidate" } else { "unavailable" },
            "reason":result.as_ref().err(),
            "reference_storage_index":first.copied().flatten().map(|r| &r["storage_index"]),
            "second_station_storage_index":second.copied().flatten().map(|r| &r["storage_index"]),
            "reference_capture_segment_start":first.copied().flatten().and_then(path_start),
            "second_capture_segment_start":second.copied().flatten().and_then(path_start),
            "reference_channel_index":first.copied().flatten().and_then(|r| counter(&r["channel_index"])),
            "second_channel_index":second.copied().flatten().and_then(|r| counter(&r["channel_index"])),
            "nominal_center_frequency_hz":track.map(|t| f64::from_bits(t.center_hz_bits)),
            "reference_elevation_deg":first.copied().flatten().and_then(angle),
            "second_elevation_deg":second.copied().flatten().and_then(angle),
            "observed_difference_ns":details.map(|m| m.observed_ns),
            "geometric_difference_ns":details.map(|m| m.expected_ns),
            "arrival_guard_ns":details.map(|m| m.arrival_guard_ns),
            "closure_ns":residual,
            "closure_equivalent_m":residual.map(|r| r * 1e-9 * C),
            "pilot_carrier_difference":pilot.as_ref().ok(),
            "pilot_carrier_difference_reason":pilot.as_ref().err(),
            "calibrated_rf_difference":rf.as_ref().ok(),
            "calibrated_rf_difference_reason":rf.as_ref().err(),
            "conditional_range_rate":rate.as_ref().ok(),
            "conditional_range_rate_reason":rate.as_ref().err(),
            "reference_arrival":details.map(|m| m.reference_time.as_json()),
            "second_arrival":details.map(|m| m.second_time.as_json()),
            "timing_change":null,
            "timing_change_reason":if details.is_none() { "pair_unavailable" } else if track.is_none() {
                "capture_path_unavailable"
            } else { "timing_track_first_pair" },
        }));
        if let (Ok(pair), Some(track)) = (result, track) {
            tracks.entry(track).or_default().push(TimingSample {
                row,
                broadcast: key,
                pair,
            });
        }
    }
    let timing_tracks = timing_diagnostics(&mut pairs, tracks);
    let n = residuals.len();
    let ok = n > 0;
    json!({
        "schema":"leopnt.ku-station-pair/v1",
        "status":if ok { "differential_check_available" } else { "unavailable" },
        "reason":(!ok).then_some("no_unique_qualified_broadcast_pair"),
        "diagnostic":a.diagnostic || b.diagnostic,
        "reference":{"dataset_sha512":a.digest, "metadata_sha256":a.metadata_digest,
            "report_sha256":crate::bits::sha256_hex(first_report), "survey_source":a.survey_source},
        "second_station":{"dataset_sha512":b.digest, "metadata_sha256":b.metadata_digest,
            "report_sha256":crate::bits::sha256_hex(second_report), "survey_source":b.survey_source},
        "baseline_m":baseline,
        "additional_association_margin_ns":margin_ns,
        "matched_count":n,
        "closure_mean_ns":ok.then(|| residuals.iter().sum::<f64>() / n as f64),
        "closure_rms_ns":ok.then(|| (residuals.iter().map(|r| r*r).sum::<f64>() / n as f64).sqrt()),
        "pilot_difference_count":pilot_differences,
        "calibrated_rf_difference_count":calibrated_differences,
        "conditional_rate_count":rate_count,
        "rate_diagnostic_assumption":assume_common_emission_rate.then_some("shared_physical_emission_in_rotating_wgs84_vacuum"),
        "conditional_rate_residual_rms_m_s":(rate_count > 0).then(|| (rate_squared_error / rate_count as f64).sqrt()),
        "calibrated_differential_range_rate_m_s":null,
        "range_rate_missing_inputs":if calibrated_differences > 0 {
            vec!["verified_common_physical_emission","independent_geometry_and_propagation_uncertainty"]
        } else {
            vec!["calibrated_receive_frequency_grid_for_both_paths",
                "verified_common_physical_emission","independent_geometry_and_propagation_uncertainty"]
        },
        "timing_tracks":timing_tracks,
        "pairs":pairs,
        "receiver_position":null,
        "true_transmission_epoch":null,
        "provenance":{
            "decoded":"fleet, frame counter, message epoch, satellite state and previous frame identifiers from the supplied reports",
            "measured":"underlying IQ synchronizer picks, nominal ADC pilot phase slopes and formal errors, recording path metadata and supplied calibration observations",
            "derived":"allocation digest, elevations, baseline, arrival intervals, geometry, closure changes, common pilot slots, frequency differences and the optional shared-emission rate comparison",
            "fitted_nuisance":[],
            "unavailable":"independent hardware provenance, proof of a single physical transmission, differential receiver clock bias, emitted RF carrier and differential range rate",
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 1_420_000_000_000_000_000;

    fn report(digit: &str, source: &str, station: [f64; 3], clock_bias_ns: f64) -> Value {
        let iq = digit.repeat(128);
        let metadata = digit.repeat(64);
        let mut records = Vec::new();
        for (i, broadcast_bias) in [300_000.0, -160_000.0, 90_000.0].into_iter().enumerate() {
            let satellite = [
                6_950_000.0,
                250_000.0 + 160_000.0 * i as f64,
                380_000.0 + 90_000.0 * i as f64,
            ];
            let travel = stationary_range(satellite, station, true).unwrap().0 * 1e9 / C;
            let epoch = BASE + 200_000_000 * i as u64;
            let arrival = travel + broadcast_bias + clock_bias_ns;
            records.push(json!({
                "allocation_sha256":"c".repeat(64), "fleet_number":5,
                "frame_counter":i, "message_gps_ns":epoch.to_string(),
                "nominal_center_frequency_hz":11_700_000_000.0,
                "satellite_ecef_m":satellite, "storage_index":i.to_string(),
                "capture_segment_start":"0","channel_index":0,"elevation_deg":55.0,
                "absolute":{"phase_centre_arrival":{"gps_ns":(epoch+arrival.floor() as u64).to_string(),
                    "fraction_ns":arrival.fract()}, "declared_phase_centre_delay_bound_ns":1.0},
            }));
        }
        json!({
            "dataset_sha512":iq,"metadata_sha256":metadata,
            "ku_fixed_site":{
                "schema":"leopnt.ku-station-report/v1", "diagnostic":true,
                "dataset_sha512":iq, "metadata_sha256":metadata,
                "survey_source":source, "survey_ecef_m":station,
                "declared_survey_bound_m":0.1, "packets":records,
            }
        })
    }

    fn reports(bias: f64) -> (Value, Value) {
        let ra = crate::geodesy::WGS84_A;
        let angle = 5550.0 / ra;
        (
            report("a", "synthetic reference", [ra, 0.0, 0.0], 0.0),
            report(
                "b",
                "synthetic second",
                [ra * angle.cos(), ra * angle.sin(), 0.0],
                bias,
            ),
        )
    }

    fn pilot(offset_hz: f64, last_slot: u16) -> Value {
        json!({
            "baseband_offset_hz_nominal":offset_hz,
            "formal_sigma_hz":1.5,
            "phase_residual_rms_rad":0.05,
            "phase_coherence":0.99,
            "first_slot":2, "last_slot":last_slot, "grid":"nominal_adc",
        })
    }

    fn run(a: &Value, b: &Value) -> Value {
        inspect(
            &serde_json::to_vec(a).unwrap(),
            &serde_json::to_vec(b).unwrap(),
            0.0,
        )
    }

    #[test]
    fn cancels_common_transmitter_errors_but_keeps_interreceiver_clock_bias() {
        let (a, b) = reports(25.0);
        let result = run(&a, &b);
        assert_eq!(result["matched_count"], 3);
        assert!(result["diagnostic"].as_bool().unwrap());
        assert!(result["receiver_position"].is_null());
        assert!(result["true_transmission_epoch"].is_null());
        assert!((result["closure_mean_ns"].as_f64().unwrap() - 25.0).abs() < 1e-7);
        assert!((result["closure_rms_ns"].as_f64().unwrap() - 25.0).abs() < 1e-7);
        let group = &result["timing_tracks"][0];
        assert_eq!(group["adjacent_change_count"], 2);
        assert!((group["closure_median_ns"].as_f64().unwrap() - 25.0).abs() < 1e-7);
        let change = &result["pairs"][1]["timing_change"];
        assert_eq!(change["previous_frame_counter"], 0);
        assert!((change["reference_closure_change_ns"].as_f64().unwrap() + 460_000.0).abs() < 1e-6);
        assert!((change["second_closure_change_ns"].as_f64().unwrap() + 460_000.0).abs() < 1e-6);
        assert!(
            change["differential_closure_change_ns"]
                .as_f64()
                .unwrap()
                .abs()
                < 1e-7
        );
        let (a, b) = reports(0.0);
        assert!(run(&a, &b)["closure_rms_ns"].as_f64().unwrap() < 1e-7);
    }

    #[test]
    fn reports_nominal_frequency_difference_only_on_matching_symbol_intervals() {
        let (mut a, mut b) = reports(0.0);
        for index in 0..3 {
            a["ku_fixed_site"]["packets"][index]["pilot_carrier"] = pilot(-171_700.0, 301);
        }
        b["ku_fixed_site"]["packets"][0]["pilot_carrier"] = pilot(-171_580.0, 301);
        b["ku_fixed_site"]["packets"][1]["pilot_carrier"] = pilot(-171_590.0, 36);
        let report = run(&a, &b);
        assert_eq!(report["matched_count"], 3);
        assert_eq!(report["pilot_difference_count"], 1);
        assert_eq!(
            report["pairs"][0]["pilot_carrier_difference"]["second_minus_reference_hz_nominal"],
            json!(120.0)
        );
        assert_eq!(
            report["pairs"][0]["pilot_carrier_difference"]["formal_sigma_sum_hz"],
            json!(3.0)
        );
        assert_eq!(
            report["pairs"][1]["pilot_carrier_difference_reason"],
            "pilot_symbol_intervals_unmatched"
        );
        assert_eq!(
            report["pairs"][2]["pilot_carrier_difference_reason"],
            "second_pilot_carrier_unavailable"
        );
        assert!(report["calibrated_differential_range_rate_m_s"].is_null());

        b["ku_fixed_site"]["packets"][0]["nominal_center_frequency_hz"] = json!(11_750_000_000.0);
        let mismatched = run(&a, &b);
        assert_eq!(mismatched["pilot_difference_count"], 0);
        assert!(mismatched["pairs"][0]["pilot_carrier_difference"].is_null());
    }

    #[test]
    fn checks_signed_range_rates_against_emission_time_finite_differences() {
        let (mut a, mut b) = reports(0.0);
        let site_a = vector(&a["ku_fixed_site"]["survey_ecef_m"]).unwrap();
        let site_b = vector(&b["ku_fixed_site"]["survey_ecef_m"]).unwrap();
        let mut expected = Vec::new();
        let emitted_hz = 11_700_000_000.0;
        for i in 0..3 {
            let sign = if i == 1 { -1.0 } else { 1.0 };
            let velocity = [-1400.0 * sign, 7100.0 * sign, 450.0 * sign];
            let p = vector(&a["ku_fixed_site"]["packets"][i]["satellite_ecef_m"]).unwrap();
            // Difference the light paths in emission time, then independently
            // change variables to receive time using t_rx = t_tx + R(t_tx)/c.
            let emission_rate = |site| {
                let delay = |t: f64| {
                    stationary_range(std::array::from_fn(|j| p[j] + t * velocity[j]), site, true)
                        .unwrap()
                        .0
                };
                (delay(0.01) - delay(-0.01)) / 0.02
            };
            let [d_a, d_b] = [site_a, site_b].map(emission_rate);
            let receive_rate = |dr: f64| dr / (1.0 + dr / C);
            expected.push(receive_rate(d_b) - receive_rate(d_a));
            for (report, dr) in [(&mut a, d_a), (&mut b, d_b)] {
                let record = &mut report["ku_fixed_site"]["packets"][i];
                record["satellite_velocity_ecef_m_s"] = json!(velocity);
                record["pilot_carrier"] = pilot(-171_700.0, 301);
                record["calibrated_rf_carrier"] = json!({
                    "received_rf_hz":emitted_hz/(1.0+dr/C), "formal_sigma_hz":0.4,
                    "declared_calibration_bound_hz":0.25,"source":"diagnostic finite difference",
                    "reference_plane":"diagnostic measurement plane",
                    "adc_support_start":"0","adc_support_end_exclusive":"1000",
                });
            }
        }
        let inspect_rate = |a: &Value, b: &Value, enabled| {
            inspect_with_rate_diagnostic(
                &serde_json::to_vec(a).unwrap(),
                &serde_json::to_vec(b).unwrap(),
                0.0,
                enabled,
            )
        };
        assert_eq!(inspect_rate(&a, &b, false)["conditional_rate_count"], 0);
        let result = inspect_rate(&a, &b, true);
        assert_eq!(result["conditional_rate_count"], 3);
        assert!(result["calibrated_differential_range_rate_m_s"].is_null());
        assert!(expected.iter().any(|&r| r > 1.0) && expected.iter().any(|&r| r < -1.0));
        for (pair, expected) in result["pairs"].as_array().unwrap().iter().zip(expected) {
            let rate = &pair["conditional_range_rate"];
            for field in [
                "frequency_derived_second_minus_reference_m_s",
                "geometry_second_minus_reference_m_s",
            ] {
                assert!((rate[field].as_f64().unwrap() - expected).abs() < 1e-5);
            }
            let band = &rate["frequency_derived_calibration_interval_m_s"];
            assert!(band[0].as_f64().unwrap() < expected && band[1].as_f64().unwrap() > expected);
        }
        b["ku_fixed_site"]["packets"][0]["satellite_velocity_ecef_m_s"] = Value::Null;
        b["ku_fixed_site"]["packets"][1]["satellite_velocity_ecef_m_s"] = json!([0.0, 0.0, 0.0]);
        b["ku_fixed_site"]["packets"][2]["calibrated_rf_carrier"]
            ["declared_calibration_bound_hz"] = json!(2.0 * emitted_hz);
        let invalid = inspect_rate(&a, &b, true);
        assert_eq!(invalid["conditional_rate_count"], 0);
        assert_eq!(invalid["calibrated_rf_difference_count"], 3);
        assert_eq!(
            invalid["pairs"][0]["conditional_range_rate_reason"],
            "shared_satellite_velocity_unavailable"
        );
        assert_eq!(
            invalid["pairs"][1]["conditional_range_rate_reason"],
            "shared_satellite_velocity_mismatch"
        );
        assert_eq!(
            invalid["pairs"][2]["conditional_range_rate_reason"],
            "rf_frequency_interval_invalid"
        );
    }

    #[test]
    fn reports_a_one_station_change_in_arrival_order_and_preserves_path_boundaries() {
        let (mut a, mut b) = reports(25.0);
        for report in [&mut a, &mut b] {
            report["ku_fixed_site"]["packets"][1]["allocation_sha256"] = json!("a".repeat(64));
        }
        let second = &mut b["ku_fixed_site"]["packets"][1]["absolute"]["phase_centre_arrival"];
        *second = Time::from_json(second)
            .unwrap()
            .apply(20.0)
            .unwrap()
            .as_json();
        let result = run(&a, &b);
        let row = &result["pairs"][0]; // Lexicographic identity order precedes the earlier arrival.
        assert_eq!(row["frame_counter"], 1);
        assert_eq!(row["timing_change"]["previous_frame_counter"], 0);
        let change = row["timing_change"]["differential_closure_change_ns"]
            .as_f64()
            .unwrap();
        assert!((change - 20.0).abs() < 1e-7);
        let group = &result["timing_tracks"][0];
        assert!((group["closure_abs_p95_ns"].as_f64().unwrap() - 45.0).abs() < 1e-7);

        b["ku_fixed_site"]["packets"][1]["channel_index"] = json!(1);
        let separated = run(&a, &b);
        assert_eq!(separated["matched_count"], 3);
        assert_eq!(separated["timing_tracks"].as_array().unwrap().len(), 2);
        assert!(separated["pairs"][0]["timing_change"].is_null());
        assert_eq!(
            separated["pairs"][2]["timing_change"]["previous_frame_counter"],
            0
        );

        b["ku_fixed_site"]["packets"][1]["channel_index"] = Value::Null;
        let missing = run(&a, &b);
        assert_eq!(missing["matched_count"], 3);
        assert_eq!(missing["timing_tracks"][0]["matched_count"], 2);
        assert_eq!(
            missing["pairs"][0]["timing_change_reason"],
            "capture_path_unavailable"
        );
        assert!(missing["pairs"][0]["timing_change"].is_null());
    }

    #[test]
    fn rejects_identical_recording_and_per_station_ambiguous_occurrences() {
        let (a, mut b) = reports(0.0);
        assert_eq!(run(&a, &a)["reason"], "same_recording_at_both_stations");
        let packets = b["ku_fixed_site"]["packets"].as_array_mut().unwrap();
        packets.push(packets[0].clone());
        let result = run(&a, &b);
        assert_eq!(result["matched_count"], 2);
        assert_eq!(
            result["pairs"][0]["reason"],
            "ambiguous_broadcast_occurrence"
        );
        assert!(result["pairs"][0]["observed_difference_ns"].is_null());
    }

    #[test]
    fn checks_rf_center_and_rejects_geometrically_impossible_associations() {
        let (a, mut b) = reports(0.0);
        b["ku_fixed_site"]["packets"][0]["nominal_center_frequency_hz"] = json!(11_750_000_000.0);
        b["ku_fixed_site"]["packets"][1]["absolute"]["phase_centre_arrival"]["gps_ns"] =
            json!((BASE + 1_000_000_000).to_string());
        b["ku_fixed_site"]["packets"][2]["absolute"] = Value::Null;
        let result = run(&a, &b);
        assert_eq!(result["matched_count"], 0);
        let reasons: Vec<_> = result["pairs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["reason"].as_str().unwrap())
            .collect();
        assert_eq!(
            reasons,
            [
                "station_rf_centers_unmatched",
                "arrivals_exceed_baseline_time_guard",
                "phase_centre_time_unavailable",
            ]
        );
        assert!(result["closure_rms_ns"].is_null());
        assert!(result["timing_tracks"].as_array().unwrap().is_empty());
    }
}
