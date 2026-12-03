//! Two independently exported fixed-station reports, compared by common broadcast.

use crate::{doppler::SPEED_OF_LIGHT_M_S as C, simulation::propagation::stationary_range};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

use super::pps::{counter, Time};

pub mod rover;
pub(crate) mod delivery;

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
    observed_ns: f64,
    expected_ns: f64,
    arrival_guard_ns: f64,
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
        observed_ns,
        expected_ns: (rb - ra) * 1e9 / C,
        arrival_guard_ns,
    })
}

/// The reports carry a phase-centre time in their declared GPST realization.
/// A match is a common-broadcast candidate; the radio path needs independent
/// evidence to exclude two distinct emissions carrying the same allocation.
pub fn inspect(first_report: &[u8], second_report: &[u8], margin_ns: f64) -> Value {
    let unavailable = |reason| {
        json!({
            "status":"unavailable", "reason":reason, "pairs":[], "matched_count":0,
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
    for key in keys {
        let result = match (a.packets.get(&key), b.packets.get(&key)) {
            (Some(Some(first)), Some(Some(second))) => {
                compare(&a, &b, first, second, baseline, margin_ns)
            }
            (Some(None), _) | (_, Some(None)) => Err("ambiguous_broadcast_occurrence"),
            (None, _) => Err("broadcast_missing_at_reference"),
            (_, None) => Err("broadcast_missing_at_second_station"),
        };
        let details = result.as_ref().ok();
        let residual = details.map(|m| m.observed_ns - m.expected_ns);
        residuals.extend(residual);
        pairs.push(json!({
            "allocation_sha256":key.allocation,
            "fleet_number":key.fleet,
            "frame_counter":key.counter,
            "message_gps_ns":key.message_gps_ns.to_string(),
            "status":if residual.is_some() { "timing_pair_candidate" } else { "unavailable" },
            "reason":result.as_ref().err(),
            "reference_storage_index":a.packets.get(&key).copied().flatten().map(|r| &r["storage_index"]),
            "second_station_storage_index":b.packets.get(&key).copied().flatten().map(|r| &r["storage_index"]),
            "observed_difference_ns":details.map(|m| m.observed_ns),
            "geometric_difference_ns":details.map(|m| m.expected_ns),
            "arrival_guard_ns":details.map(|m| m.arrival_guard_ns),
            "closure_ns":residual,
            "closure_equivalent_m":residual.map(|r| r * 1e-9 * C),
        }));
    }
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
        "pairs":pairs,
        "receiver_position":null,
        "true_transmission_epoch":null,
        "provenance":{
            "decoded":"fleet, frame counter and message epoch from the two supplied reports",
            "measured":"underlying IQ synchronizer picks and independently supplied calibration observations",
            "derived":"allocation digest, baseline, second-minus-reference arrival and geometric differences, closure and candidate association guard",
            "fitted_nuisance":[],
            "unavailable":"independent hardware provenance, proof of a single physical transmission, and differential receiver clock bias",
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
        let (a, b) = reports(0.0);
        assert!(run(&a, &b)["closure_rms_ns"].as_f64().unwrap() < 1e-7);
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
    }
}
