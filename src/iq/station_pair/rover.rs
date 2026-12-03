//! Receiver-coordinate-free pairing and causal 5 Hz replay from calibrated IQ.

use super::{finite_magnitude, hex, phase_time, time_guard, vector, Broadcast, Station, Time, C};
use crate::{
    iq::{
        carrier::{calibration, PilotCarrier},
        phase_centre::{self, Arrivals, Corrections, InputPath, PacketKey},
        pps::{counter, digest_matches, peak_fraction},
    },
    navigation::{
        endpoint::{self, ClockPrior, Options, Range, Rate},
        paced,
    },
    simulation::propagation::stationary_range,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const PERIOD_NS: u64 = 200_000_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    schema: String,
    #[serde(default)]
    diagnostic: bool,
    dataset_sha512: String,
    metadata_sha256: String,
    coarse_ecef_m: [f64; 3],
    search_radius_m: f64,
    window_seconds: f64,
    differential_sigma_ns: f64,
    uncertainty_source: String,
    #[serde(default)]
    association_margin_ns: f64,
    #[serde(default)]
    estimate_acceleration: bool,
    #[serde(default)]
    clock_transfer: Option<Clock>,
    antenna_paths: Vec<InputPath>,
    #[serde(default)]
    rf_frequency_paths: Vec<calibration::Input>,
    #[serde(default)]
    conditional_range_rate: Option<RateSetup>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RateSetup {
    additional_sigma_m_s: f64,
    uncertainty_source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clock {
    sample_gps_ns: String,
    valid_through_gps_ns: String,
    rover_minus_reference_ns: f64,
    drift_ns_per_s: f64,
    offset_sigma_ns: f64,
    drift_sigma_ns_per_s: f64,
    source: String,
}

impl Clock {
    fn interval(&self) -> Option<(u64, u64)> {
        let start = self.sample_gps_ns.parse().ok()?;
        let end = self.valid_through_gps_ns.parse().ok()?;
        (start <= end
            && !self.source.trim().is_empty()
            && self.rover_minus_reference_ns.is_finite()
            && self.drift_ns_per_s.is_finite()
            && [self.offset_sigma_ns, self.drift_sigma_ns_per_s]
                .into_iter()
                .all(|v| v.is_finite() && v > 0.0))
        .then_some((start, end))
    }

    fn at(&self, time: &Time) -> Option<ClockPrior> {
        let (start, until) = self.interval()?;
        let since = time.since_epoch_ns(start) * 1e-9;
        if since < 0.0 || time.since_epoch_ns(until) > 0.0 {
            return None;
        }
        Some(ClockPrior {
            time_from_endpoint_s: -since,
            offset_m: self.rover_minus_reference_ns * C * 1e-9,
            drift_m_s: self.drift_ns_per_s * C * 1e-9,
            offset_sigma_m: self.offset_sigma_ns * C * 1e-9,
            drift_sigma_m_s: self.drift_sigma_ns_per_s * C * 1e-9,
        })
    }
}

struct RoverPacket<'a> {
    address: PacketKey<'a>,
    center_hz: Option<f64>,
    record: &'a Value,
    broadcast: Broadcast<'a>,
}

struct Match {
    reference_time: Time,
    time: Time,
    sat: [f64; 3],
    range_m: f64,
    segments: [u64; 2],
    fleet: u64,
    delivery_binding: Option<super::delivery::Binding>,
    rate: Option<QualifiedRate>,
}

#[derive(Serialize)]
struct QualifiedRate {
    rate: Rate,
    reference_geometry_m_s: f64,
    frequency_rate: super::doppler::FrequencyRate,
    received_rf: [calibration::Received; 2],
    adc_support_after_arrival_ms: [f64; 2],
}

fn pair(
    base: &Station<'_>,
    reference: &Value,
    rover: &RoverPacket<'_>,
    config: &Setup,
    distance_bound_m: f64,
    arrivals: &Arrivals<'_>,
    paths: &Corrections,
) -> Result<Match, &'static str> {
    if rover.center_hz.is_none()
        || rover.center_hz != reference["nominal_center_frequency_hz"].as_f64()
    {
        return Err("station_rf_centers_unmatched");
    }
    let satellite =
        vector(&reference["satellite_ecef_m"]).ok_or("shared_satellite_state_missing")?;
    if vector(&rover.record["satellite_position_ecef_m"]) != Some(satellite) {
        return Err("shared_satellite_state_mismatch");
    }
    let base_segment =
        counter(&reference["capture_segment_start"]).ok_or("reference_segment_missing")?;
    let (anchor_time, base_bound) = phase_time(reference)?;
    let (time, path) = arrivals.antenna_time(rover.address, paths)?;
    let delta = time.difference_ns(&anchor_time);
    let guard = time_guard(
        satellite,
        distance_bound_m,
        config.association_margin_ns + base_bound + path.delay_bound_ns,
    )?;
    if delta.abs() > guard {
        return Err("arrivals_exceed_baseline_time_guard");
    }
    let (reference_range, _) =
        stationary_range(satellite, base.site_ecef, true).ok_or("invalid_station_geometry")?;
    Ok(Match {
        reference_time: anchor_time,
        time,
        sat: satellite,
        range_m: reference_range + delta * C * 1e-9,
        segments: [base_segment, rover.address.0],
        fleet: counter(&reference["fleet_number"]).ok_or("shared_satellite_state_missing")?,
        delivery_binding: super::delivery::Binding::from_pair(
            rover.broadcast,
            reference,
            rover.address,
        ),
        rate: None,
    })
}

fn qualify_rate(
    (base, reference): (&Station<'_>, &Value),
    rover: &RoverPacket<'_>,
    matched: &Match,
    arrivals: &Arrivals<'_>,
    path: &InputPath,
    fits: &calibration::PathFits,
    config: &RateSetup,
) -> Result<QualifiedRate, &'static str> {
    PilotCarrier::compare(reference, rover.record)?;
    let velocity = vector(&reference["satellite_velocity_ecef_m_s"])
        .ok_or("shared_satellite_velocity_unavailable")?;
    if vector(&rover.record["satellite_velocity_ecef_m_s"]) != Some(velocity) {
        return Err("shared_satellite_velocity_mismatch");
    }
    let a = calibration::Received::read(reference).ok_or("reference_rf_frequency_unavailable")?;
    if !a.at_reference_plane(reference["absolute"]["reference_plane"].as_str()) {
        return Err("rf_frequency_calibration_plane_mismatch");
    }
    let key = rover.address;
    let fit = fits
        .get(&(key.0, key.1))
        .ok_or("rover_rf_frequency_calibration_missing")?
        .as_ref()
        .map_err(|&reason| reason)?;
    let pilot =
        PilotCarrier::from_record(rover.record).ok_or("second_pilot_carrier_unavailable")?;
    let b = fit.receive(
        pilot,
        key.2,
        rover.center_hz,
        Some(&path.rf_reference_plane),
    )?;
    let reference_support = reference["rate_adc_support_after_arrival_ms"]
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or("reference_rate_adc_support_unavailable")?;
    let rover_support = counter(&rover.record["pss_sample"]["original_stream_index"])
        .zip(b.support_end_sample())
        .and_then(|(tick, end)| arrivals.support_after_arrival_ms(key, tick, end, &matched.time))
        .ok_or("rover_rate_adc_support_unavailable")?;
    let reference_geometry_m_s =
        super::doppler::fixed_geometry_rate(matched.sat, velocity, base.site_ecef)
            .ok_or("invalid_rate_geometry")?;
    let frequency_rate =
        super::doppler::from_frequencies([a.reading(), b.reading()], reference_geometry_m_s)?;
    let [lower, upper] = frequency_rate.calibration_interval_m_s;
    let differential = frequency_rate.differential_m_s;
    let rate = Rate {
        satellite_velocity_ecef_m_s: velocity,
        value_m_s: reference_geometry_m_s + differential,
        sigma_m_s: config.additional_sigma_m_s
            + frequency_rate.formal_sigma_sum_m_s
            + (differential - lower).max(upper - differential),
    };
    if !rate.valid() {
        return Err("rf_frequency_result_invalid");
    }
    Ok(QualifiedRate {
        rate,
        reference_geometry_m_s,
        frequency_rate,
        received_rf: [a, b],
        adc_support_after_arrival_ms: [reference_support, rover_support],
    })
}

fn match_records<'a>(windows: &'a [Value]) -> BTreeMap<Broadcast<'a>, Option<RoverPacket<'a>>> {
    let mut by_key = BTreeMap::new();
    for w in windows {
        let Some(segment) = counter(&w["capture_segment_sample_start"]) else {
            continue;
        };
        let center_hz = w["metadata_center_frequency_hz"]
            .as_f64()
            .filter(|&hz| hz.is_finite() && hz > 0.0);
        for p in w["verified_code5_records"].as_array().into_iter().flatten() {
            let (Some(allocation), Some(fleet), Some(frame), Some(epoch), Some(lane), Some(sample)) = (
                hex(&p["allocation_sha256"], 64),
                counter(&p["fleet_number"]),
                counter(&p["counter"]),
                counter(&p["decoded_gps_ns"]),
                counter(&p["channel_index"]),
                counter(&p["pss_sample"]["storage_index"]),
            ) else {
                continue;
            };
            if peak_fraction(w, p, sample).is_none() {
                continue;
            }
            let key = Broadcast {
                allocation,
                fleet,
                counter: frame,
                message_gps_ns: epoch,
            };
            let packet = RoverPacket {
                address: (segment, lane, sample, allocation),
                center_hz,
                record: p,
                broadcast: key,
            };
            by_key
                .entry(key)
                .and_modify(|e| *e = None)
                .or_insert(Some(packet));
        }
    }
    by_key
}

fn solve_windows(
    groups: &mut BTreeMap<[u64; 2], Vec<Match>>,
    config: &Setup,
) -> (Vec<Value>, usize) {
    let mut output = Vec::new();
    let mut retained = 0;
    let sigma_m = config.differential_sigma_ns * 1e-9 * C;
    for (segments, samples) in groups {
        samples.sort_by(|a, b| a.time.difference_ns(&b.time).total_cmp(&0.0));
        // One observation per fleet per receiver period keeps bursts of related
        // correlation peaks from dominating the declared measurement weighting.
        let mut recent = BTreeSet::new();
        samples.reverse();
        samples.retain(|p| recent.insert((p.time.whole_gps_ns() / PERIOD_NS, p.fleet)));
        samples.reverse();
        retained += samples.len();

        let mut first = 0;
        for (i, last) in samples.iter().enumerate() {
            let bin = last.time.whole_gps_ns() / PERIOD_NS;
            if samples
                .get(i + 1)
                .is_some_and(|p| p.time.whole_gps_ns() / PERIOD_NS == bin)
            {
                continue;
            }
            while first < i
                && last.time.difference_ns(&samples[first].time) > config.window_seconds * 1e9
            {
                first += 1;
            }
            let ranges: Vec<_> = samples[first..=i]
                .iter()
                .map(|p| Range {
                    time_from_endpoint_s: p.time.difference_ns(&last.time) * 1e-9,
                    satellite_ecef_m: p.sat,
                    range_m: p.range_m,
                    sigma_m,
                })
                .collect();
            let clock = config
                .clock_transfer
                .as_ref()
                .and_then(|c| c.at(&last.time));
            let fit = endpoint::fit(
                &ranges,
                config.coarse_ecef_m,
                Options {
                    acceleration: config.estimate_acceleration,
                    max_axis_m: 100.0,
                    radius_m: config.search_radius_m,
                    max_residual_sigma: 4.0,
                    clock,
                },
            );
            let geographic = fit.position_ecef_m.map(|ecef| {
                let position = crate::geodesy::ecef_to_geodetic(ecef);
                json!({"longitude_deg":position.longitude_deg,"latitude_deg":position.latitude_deg,
                    "ellipsoid_height_m":position.height_m})
            });
            output.push(json!({
                "capture_segments":segments.map(|s| s.to_string()),
                "bin_gps_ns":(bin * PERIOD_NS).to_string(),
                "endpoint":last.time.as_json(),
                "used_samples":ranges.len(),
                "observed_span_s":-ranges[0].time_from_endpoint_s,
                "status":fit.status,
                "state_rank":fit.rank, "state_dimension":if config.estimate_acceleration { 11 } else { 8 },
                "condition":fit.condition, "longest_position_axis_m":fit.longest_axis_m,
                "actual_receiver_position_ecef_m":null, "estimated_ecef_m":fit.position_ecef_m, "estimated_wgs84":geographic,
                "fitted_relative_clock_bias_m":fit.clock_at_end_m,
                "clock_transfer_used":clock.is_some(),
                "normalized_residual_sigma":fit.residual_sigma,
            }));
        }
    }
    output.sort_by_key(|row| {
        let t = &row["endpoint"];
        (
            counter(&t["gps_ns"]),
            t["fraction_ns"].as_f64().map(f64::to_bits),
        )
    });
    (output, retained)
}

fn replay_plan(
    groups: &BTreeMap<[u64; 2], Vec<Match>>,
    config: &Setup,
    base: &Station<'_>,
    diagnostic: bool,
) -> Value {
    let tracks = groups
        .iter()
        .filter_map(|(segments, matches)| {
            let first = matches.iter().map(|m| m.time.whole_gps_ns()).min()?;
            let origin = first / PERIOD_NS * PERIOD_NS;
            Some(paced::Track {
                origin_gps_ns: Some(origin.to_string()),
                segments: Some(segments.map(|s| s.to_string())),
                clock: config.clock_transfer.as_ref().and_then(|c| {
                    let (start, end) = c.interval()?;
                    Some(paced::PaceClock {
                        sample_ms: (i128::from(start) - i128::from(origin)) as f64 * 1e-6,
                        valid_through_ms: (i128::from(end) - i128::from(origin)) as f64 * 1e-6,
                        offset_m: c.rover_minus_reference_ns * C * 1e-9,
                        drift_m_s: c.drift_ns_per_s * C * 1e-9,
                        offset_sigma_m: c.offset_sigma_ns * C * 1e-9,
                        drift_sigma_m_s: c.drift_sigma_ns_per_s * C * 1e-9,
                    })
                }),
                samples: matches
                    .iter()
                    .map(|m| paced::Observation {
                        rover_ms: m.time.since_epoch_ns(origin) * 1e-6,
                        reference_ms: m.reference_time.since_epoch_ns(origin) * 1e-6,
                        fleet: m.fleet,
                        satellite_ecef_m: m.sat,
                        range_m: m.range_m,
                        sigma_m: None,
                        link_bias_sigma_m: None,
                        replay_delay_ms: None,
                        rate: m.rate.as_ref().map(|r| r.rate),
                        rate_acquisition_ms: m
                            .rate
                            .as_ref()
                            .map(|r| r.adc_support_after_arrival_ms),
                    })
                    .collect(),
            })
        })
        .collect();
    let mut plan = json!(paced::Plan {
        source: "qualified_recording_pairs",
        source_digest: Some(config.dataset_sha512.clone()),
        diagnostic,
        model: paced::Model {
            seed_ecef_m: config.coarse_ecef_m,
            radius_m: config.search_radius_m,
            sigma_m: config.differential_sigma_ns * C * 1e-9,
            window_ms: config.window_seconds * 1000.0,
            acceleration: config.estimate_acceleration,
            exclude_one_link: false,
            preserve_ranges_on_rate_fault: false,
            use_range_rate: false,
            motion_limits: None,
            clock: None,
        },
        tracks,
    });
    plan["native_bindings"] = json!({
        "reference": {"dataset_sha512":base.digest,"metadata_sha256":base.metadata_digest},
        "rover": {"dataset_sha512":config.dataset_sha512,"metadata_sha256":config.metadata_sha256},
        "tracks": groups.values().map(|matches|
            matches.iter().map(|m| &m.delivery_binding).collect::<Vec<_>>()
        ).collect::<Vec<_>>(),
    });
    if groups.values().flatten().any(|m| m.rate.is_some()) {
        plan["recorded_rate_source"] = json!("calibrated_pilot_frequency_assuming_common_emission");
    }
    plan
}

pub fn inspect(
    reference: &[u8],
    settings: &[u8],
    dataset: &Value,
    windows: &[Value],
    pps: &Value,
) -> Value {
    let unavailable = |reason: &str| {
        json!({
            "status":"unavailable", "reason":reason, "solutions":[], "matched":0,
            "fits":0, "receiver_position":null, "actual_receiver_position_ecef_m":null,
        })
    };
    if dataset["event"] != "dataset_end" || dataset["diagnostic"] == true {
        return unavailable("requires_nondiagnostic_recording");
    }
    let Ok(mut config) = serde_json::from_slice::<Setup>(settings) else {
        return unavailable("invalid_rover_settings");
    };
    if config.schema != "leopnt.ku-rover/v1"
        || !finite_magnitude(config.coarse_ecef_m).is_some_and(|n| n > 0.0)
        || ![
            config.search_radius_m,
            config.window_seconds,
            config.differential_sigma_ns,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v > 0.0)
        || config.uncertainty_source.trim().is_empty()
        || !config.association_margin_ns.is_finite()
        || config.association_margin_ns < 0.0
        || config
            .clock_transfer
            .as_ref()
            .is_some_and(|c| c.interval().is_none())
        || config.conditional_range_rate.as_ref().is_some_and(|r| {
            !r.additional_sigma_m_s.is_finite()
                || r.additional_sigma_m_s <= 0.0
                || r.uncertainty_source.trim().is_empty()
        })
    {
        return unavailable("invalid_rover_settings");
    }
    if !digest_matches(&dataset["dataset_sha512"], &config.dataset_sha512, 128)
        || !digest_matches(&dataset["metadata_sha256"], &config.metadata_sha256, 64)
    {
        return unavailable("rover_recording_digest_mismatch");
    }
    let Ok(reference_json) = serde_json::from_slice::<Value>(reference) else {
        return unavailable("invalid_reference_report");
    };
    let base = match Station::read(&reference_json) {
        Ok(station) => station,
        Err(reason) => return unavailable(reason),
    };
    if base.digest.eq_ignore_ascii_case(&config.dataset_sha512) {
        return unavailable("same_recording_at_both_stations");
    }
    let Some(coarse_distance) = finite_magnitude(std::array::from_fn(|i| {
        base.site_ecef[i] - config.coarse_ecef_m[i]
    })) else {
        return unavailable("invalid_station_geometry");
    };
    let distance_bound = coarse_distance + config.search_radius_m + base.survey_bound_m;
    let arrivals = Arrivals::from_pps(dataset, pps);
    if !arrivals.bound {
        return unavailable("rover_pps_recording_unavailable");
    }

    let diagnostic = config.diagnostic
        || base.diagnostic
        || pps["diagnostic"] == true
        || config.conditional_range_rate.is_some();
    let Some(paths) = phase_centre::corrections(std::mem::take(&mut config.antenna_paths)) else {
        return unavailable("invalid_rover_antenna_paths");
    };
    let mut groups: BTreeMap<[u64; 2], Vec<Match>> = BTreeMap::new();
    let mut rejections = BTreeMap::new();
    let frequency_paths = calibration::read(std::mem::take(&mut config.rf_frequency_paths));
    let mut rate_rejections = BTreeMap::new();
    let mut rate_pairs = Vec::new();
    let mut matched = 0;
    let candidates = match_records(windows);
    let broadcast_keys = candidates.len();
    for (key, packet) in candidates {
        let result = match (base.packets.get(&key), packet) {
            (Some(Some(reference_packet)), Some(packet)) => pair(
                &base, reference_packet, &packet, &config, distance_bound, &arrivals, &paths,
            ).map(|mut joined| {
                if let Some(rate_setup) = &config.conditional_range_rate {
                    let path = &paths[&(packet.address.0, packet.address.1)];
                    let rate = frequency_paths.as_ref().map_err(|&reason| reason).and_then(|fits| {
                        qualify_rate((&base, reference_packet), &packet, &joined, &arrivals, path, fits, rate_setup)
                    });
                    match rate {
                        Ok(rate) => {
                            rate_pairs.push(json!({
                                "broadcast":{ "allocation_sha256":key.allocation, "fleet":key.fleet,
                                    "frame_counter":key.counter, "message_gps_ns":key.message_gps_ns.to_string() },
                                "reference_arrival":joined.reference_time.as_json(), "rover_arrival":joined.time.as_json(),
                                "sample_binding":joined.delivery_binding,
                                "evidence":rate,
                            }));
                            joined.rate = Some(rate);
                        }
                        Err(reason) => *rate_rejections.entry(reason).or_insert(0) += 1,
                    }
                }
                joined
            }),
            (Some(None), _) | (_, None) => Err("ambiguous_broadcast_occurrence"),
            (None, _) => Err("broadcast_missing_at_reference"),
        };
        match result {
            Ok(joined) => {
                groups.entry(joined.segments).or_default().push(joined);
                matched += 1;
            }
            Err(reason) => *rejections.entry(reason).or_insert(0) += 1,
        }
    }

    let paced_replay = replay_plan(&groups, &config, &base, diagnostic);
    let (solutions, retained) = solve_windows(&mut groups, &config);
    let fits = solutions.iter().filter(|r| r["status"] == "fit").count();
    let status = if fits > 0 {
        "position_estimates_available"
    } else {
        "unavailable"
    };
    let reason = (fits == 0).then_some(if matched == 0 {
        "no_qualified_broadcast_pairs"
    } else {
        "no_qualified_endpoint"
    });
    json!({
        "schema":"leopnt.ku-rover-solution/v1", "status":status, "reason":reason, "diagnostic":diagnostic,
        "configuration_sha256":crate::bits::sha256_hex(settings), "reference_report_sha256":crate::bits::sha256_hex(reference),
        "reference_dataset_sha512":base.digest, "rover_dataset_sha512":dataset["dataset_sha512"],
        "window_seconds":config.window_seconds, "differential_sigma_ns":config.differential_sigma_ns,
        "uncertainty_source":config.uncertainty_source,
        "paced_replay":paced_replay,
        "conditional_range_rate":config.conditional_range_rate.as_ref().map(|settings| json!({
            "assumption":"common_emission", "settings":settings, "qualified_pairs":rate_pairs.len(),
            "pairs":rate_pairs, "rejection_counts":rate_rejections,
            "rover_rf_frequency_calibrations":frequency_paths.as_ref().ok().map(calibration::audit),
            "provenance":{
                "decoded":"matched broadcast identity and satellite ECEF velocity",
                "measured":"two calibrated pilot RF estimates over the same symbol interval",
                "derived":"frequency-ratio differential range rate and earliest ADC availability",
                "fitted_nuisance":"common RF range-rate bias in joint replay",
                "unavailable":"independent common-emission confirmation, live range-rate delivery and dynamic accuracy"
            },
        })),
        "clock_transfer_source":config.clock_transfer.map(|c| c.source),
        "max_position_axis_m":100.0, "max_residual_sigma":4.0,
        "matched":matched, "retained_at_5hz":retained, "fits":fits, "broadcast_keys":broadcast_keys, "rejection_counts":rejections, "solutions":solutions,
        "actual_receiver_position_ecef_m":null,
        "provenance":{
            "decoded":"satellite state and broadcast identity",
            "measured":"phase-centre arrival inputs supplied by each calibrated recording and independent clock transfer when present",
            "derived":"qualified common-broadcast range differences, causal endpoint estimates and uncertainty",
            "fitted_nuisance":"relative receiver clock bias and drift, with velocity and optional acceleration",
            "unavailable":"actual receiver position, absolute transmit time and independent field accuracy",
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 1_420_000_000_000_000_000;
    const CENTER: u64 = 11_700_000_000;

    fn time(t: f64) -> Value {
        let ns = t * 1e9;
        json!({"gps_ns":(BASE + ns.floor() as u64).to_string(),"fraction_ns":ns.fract()})
    }

    fn trajectory(t: f64) -> [f64; 3] {
        [6_378_250.0 + 1.5 * t, 550.0 + 27.0 * t, 80.0 - 0.4 * t]
    }

    fn fixture() -> (Value, Value, Value, Vec<Value>, Value, f64) {
        let base_coord = [6_378_137.0, 0.0, 0.0];
        let base_digest = "a".repeat(128);
        let base_metadata = "b".repeat(64);
        let rover_digest = "d".repeat(128);
        let rover_metadata = "e".repeat(64);
        let setup = json!({
            "schema":"leopnt.ku-rover/v1", "diagnostic":true,
            "dataset_sha512":rover_digest, "metadata_sha256":rover_metadata,
            "coarse_ecef_m":[6_378_220.0,720.0,50.0],"search_radius_m":3000.0,
            "window_seconds":1.0, "differential_sigma_ns":4.0,"uncertainty_source":"synthetic",
            "antenna_paths":[{"segment_start":"0","channel_index":0,"rf_reference_plane":"input",
                "source":"synthetic","phase_centre_to_rf_delay_ns":15.0,"delay_bound_ns":2.0}]
        });
        let dataset = json!({"event":"dataset_end","dataset_sha512":rover_digest,
            "metadata_sha256":rover_metadata,"sample_rate_hz":250000000});
        let mut windows = Vec::new();
        let mut base_packets = Vec::new();
        let mut arrivals = Vec::new();
        let mut truth_t = 0.0;
        for g in 0..14 {
            let mut packets = Vec::new();
            for (i, state) in [
                [7_260_000.0, 150_000.0, 90_000.0],
                [7_100_000.0, 420_000.0, 500_000.0],
                [6_850_000.0, -170_000.0, 440_000.0],
                [6_800_000.0, -480_000.0, -470_000.0],
            ]
            .into_iter()
            .enumerate()
            {
                let t = g as f64 / 5.0 + i as f64 * 0.018 + 0.03;
                truth_t = t;
                let mut satellite = state;
                satellite[1] += 2300.0 * t;
                let (brange, _) = stationary_range(satellite, base_coord, true).unwrap();
                let (rrange, _) = stationary_range(satellite, trajectory(t), true).unwrap();
                // Common message-time error, deliberately irrelevant to the range difference.
                let stamp = BASE + ((t - rrange / C + 300e-6) * 1e9).round() as u64;
                let allocation = format!("{:064x}", g * 4 + i);
                let first = 50_000_000 * g;
                let sample = first + 7_500_000 + 4_500_000 * i;
                let reference_sample = ((t - (rrange - brange) / C) * 250e6).floor() as u64;
                base_packets.push(json!({
                    "allocation_sha256":allocation,"fleet_number":i,"frame_counter":g,
                    "message_gps_ns":stamp.to_string(),"capture_segment_start":"0",
                    "channel_index":0,"storage_index":reference_sample.to_string(),
                    "nominal_center_frequency_hz":CENTER, "satellite_ecef_m":satellite,
                    "absolute":{"phase_centre_arrival":time(t-(rrange-brange)/C),
                        "declared_phase_centre_delay_bound_ns":2.0}
                }));
                packets.push(json!({
                    "allocation_sha256":allocation,"fleet_number":i,"counter":g,
                    "decoded_gps_ns":stamp.to_string(),"channel_index":0,
                    "pss_sample":{"storage_index":sample},"pss_sample_offset":(sample-first) as f64+0.2,
                    "satellite_position_ecef_m":satellite,
                }));
                arrivals.push(json!({
                    "segment_start":"0","storage_index":sample.to_string(),"channel_index":0,
                    "allocation_sha256":allocation,"rf_reference_arrival":time(t+(35.0+2.0*t+15.0)*1e-9),
                }));
            }
            windows.push(json!({
                "capture_segment_sample_start":0,"sample_start":50_000_000*g,"sample_count":50_000_000,
                "metadata_center_frequency_hz":CENTER,"verified_code5_records":packets}
            ));
        }
        let base = json!({"dataset_sha512":base_digest,"metadata_sha256":base_metadata,
            "ku_fixed_site":{"schema":"leopnt.ku-station-report/v1","diagnostic":true,
                "dataset_sha512":base_digest,"metadata_sha256":base_metadata,
                "survey_source":"synthetic","survey_ecef_m":base_coord,
                "declared_survey_bound_m":0.1,"packets":base_packets}
        });
        let pps = json!({
            "dataset_sha512":rover_digest,"metadata_sha256":rover_metadata,"diagnostic":true,
            "rf_paths":[{"segment_start":"0","channel_index":0,"fit":{"reference_plane":"input"}}],
            "packets":arrivals,
        });
        (base, setup, dataset, windows, pps, truth_t)
    }

    fn run(
        base: &Value,
        settings: &Value,
        dataset: &Value,
        windows: &[Value],
        pps: &Value,
    ) -> Value {
        inspect(
            &serde_json::to_vec(base).unwrap(),
            &serde_json::to_vec(settings).unwrap(),
            dataset,
            windows,
            pps,
        )
    }

    #[test]
    fn fits_separate_receiver_without_rover_truth_using_matched_broadcasts() {
        let (base, setup, dataset, windows, pps, t) = fixture();
        let out = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(out["status"], "position_estimates_available");
        assert_eq!(out["matched"], 56);
        let last = out["solutions"].as_array().unwrap().last().unwrap();
        assert_eq!(last["state_rank"], 8);
        let received = vector(&last["estimated_ecef_m"]).unwrap();
        let expected = trajectory(t);
        assert!(
            finite_magnitude(std::array::from_fn(|i| received[i] - expected[i])).unwrap() < 1e-4
        );
        assert!(last["actual_receiver_position_ecef_m"].is_null());
        assert!(
            (last["fitted_relative_clock_bias_m"].as_f64().unwrap() - (35.0 + 2.0 * t) * C * 1e-9)
                .abs()
                < 1e-4
        );
        assert!(!last["clock_transfer_used"].as_bool().unwrap());
    }

    #[test]
    fn calibrated_pilot_pairs_feed_moving_endpoint_only_with_both_clock_supports() {
        let (mut base, mut setup, dataset, mut windows, mut pps, t_end) = fixture();
        let fixed = vector(&base["ku_fixed_site"]["survey_ecef_m"]).unwrap();
        let center = CENTER as f64;
        let satellite_velocity = [0.0, 2300.0, 0.0];
        let center_offset = 17_000.0;
        setup["conditional_range_rate"] = json!({
            "additional_sigma_m_s":0.2,"uncertainty_source":"synthetic diagnostic"
        });
        setup["rf_frequency_paths"] = json!([{
            "segment_start":"0","channel_index":0,"nominal_center_frequency_hz":center,
            "reference_plane":"input","source":"synthetic diagnostic",
            "sample_start":"0","sample_end_exclusive":"700000000","declared_bound_hz":0.25,
            "endpoints":[{"adc_hz_nominal":-1e6,"known_rf_hz":center-1e6},
                {"adc_hz_nominal":1e6,"known_rf_hz":center+1e6}],
            "holdout":[{"adc_hz_nominal":0.0,"known_rf_hz":center+0.125}],
        }]);
        pps["spans"] = json!([{"segment_start":"0","first_tick":"0","last_tick":"700000000",
            "clock_rate_hz":250_000_000.0}]);
        let pilot = |hz: f64| {
            json!({
                "baseband_offset_hz_nominal":hz,"formal_sigma_hz":0.5,
                "phase_residual_rms_rad":0.1,"phase_coherence":0.99,"first_slot":2,"last_slot":301,
                "grid":"nominal_adc","adc_fit":{"offset_hz_nominal":hz,"formal_sigma_hz":0.5,
                    "slot_spacing_ratio":1.0},
            })
        };
        for (i, packet) in windows
            .iter_mut()
            .flat_map(|w| w["verified_code5_records"].as_array_mut().unwrap())
            .enumerate()
        {
            let sample = counter(&packet["pss_sample"]["storage_index"]).unwrap();
            let t = sample as f64 / 250e6;
            let satellite = vector(&packet["satellite_position_ecef_m"]).unwrap();
            // Finite-difference a retarded path around the observed reception
            // epoch. The test signal has a shared but unknown emission offset.
            let rate = |receiver: &dyn Fn(f64) -> [f64; 3]| {
                let nominal_range = stationary_range(satellite, receiver(t), true).unwrap().0;
                let distance = |dt: f64| {
                    let mut range = nominal_range;
                    for _ in 0..8 {
                        let dt_emit = dt - (range - nominal_range) / C;
                        let emit = std::array::from_fn(|axis| {
                            satellite[axis] + satellite_velocity[axis] * dt_emit
                        });
                        range = stationary_range(emit, receiver(t + dt), true).unwrap().0;
                    }
                    range
                };
                (distance(1e-3) - distance(-1e-3)) / 2e-3
            };
            let f = |rate: f64| (center + center_offset) * (1.0 - rate / C);
            let reference = &mut base["ku_fixed_site"]["packets"][i];
            let ref_frequency = f(rate(&|_| fixed));
            let ref_sample = counter(&reference["storage_index"]).unwrap();
            reference["pilot_carrier"] = pilot(ref_frequency - center);
            reference["satellite_velocity_ecef_m_s"] = json!(satellite_velocity);
            reference["absolute"]["reference_plane"] = json!("input");
            reference["calibrated_rf_carrier"] = json!({
                "received_rf_hz":ref_frequency,"formal_sigma_hz":0.5,
                "declared_calibration_bound_hz":0.25,"source":"synthetic diagnostic",
                "reference_plane":"input","adc_support_start":(ref_sample-32).to_string(),
                "adc_support_end_exclusive":(ref_sample+335_000).to_string()
            });
            reference["rate_adc_support_after_arrival_ms"] = json!(1.340);
            packet["satellite_velocity_ecef_m_s"] = json!(satellite_velocity);
            packet["pilot_carrier"] = pilot(f(rate(&trajectory)) - center);
            packet["pss_sample"]["original_stream_index"] = json!(sample.to_string());
            pps["packets"][i]["adc_gps_ns"] = json!((BASE + sample * 4).to_string());
        }
        base["ku_fixed_site"]["packets"][0]["rate_adc_support_after_arrival_ms"] = Value::Null;
        windows[0]["verified_code5_records"][1]["pss_sample"]["original_stream_index"] =
            Value::Null;
        let report = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(report["matched"], 56);
        let conditional = &report["conditional_range_rate"];
        assert_eq!(conditional["qualified_pairs"], 54);
        assert_eq!(
            conditional["rejection_counts"]["reference_rate_adc_support_unavailable"],
            1
        );
        assert_eq!(
            conditional["rejection_counts"]["rover_rate_adc_support_unavailable"],
            1
        );
        let plan = &report["paced_replay"];
        assert_eq!(plan["model"]["use_range_rate"], false);
        let samples: Vec<paced::Observation> =
            serde_json::from_value(plan["tracks"][0]["samples"].clone()).unwrap();
        let mut model: paced::Model = serde_json::from_value(plan["model"].clone()).unwrap();
        model.use_range_rate = true;
        let result = paced::tick(
            13,
            model,
            paced::Delivery {
                rover_delay_ms: 0.0,
                reference_delay_ms: 0.0,
                reference_burst_delay_ms: 0.0,
                burst_every_periods: 0,
                wait_ms: 0.0,
                rate: None,
            },
            &samples,
            None,
        )
        .unwrap();
        assert_eq!(result["status"], "fit");
        assert_eq!(result["state_rank"], 9);
        let point = vector(&result["estimated_ecef_m"]).unwrap();
        let expected = trajectory(t_end);
        assert!(finite_magnitude(std::array::from_fn(|i| point[i] - expected[i])).unwrap() < 1e-3);
        let velocity = vector(&result["estimated_velocity_ecef_m_s"]).unwrap();
        let expected = [1.5, 27.0, -0.4];
        assert!(
            finite_magnitude(std::array::from_fn(|i| velocity[i] - expected[i])).unwrap() < 1e-3
        );
        assert!(result["used_range_rates"].as_u64().unwrap() > 0);
        for row in result["used_rates"].as_array().unwrap() {
            let support = &row["rate_acquisition_ms"];
            let earliest = (row["rover_ms"].as_f64().unwrap() + support[1].as_f64().unwrap())
                .max(row["reference_ms"].as_f64().unwrap() + support[0].as_f64().unwrap());
            assert!(earliest <= row["delivery_ms"].as_f64().unwrap());
        }
        let timed = super::super::delivery::prepare(
            plan.clone(),
            &timing_fixture(plan, "reference", false),
            &timing_fixture(plan, "rover", false),
        )
        .unwrap();
        assert!(timed["recorded_rate_source"].is_null());
        assert!(timed["tracks"][0]["samples"]
            .as_array()
            .unwrap()
            .iter()
            .all(|sample| sample["rate"].is_null()));
    }

    fn timing_fixture(plan: &Value, side: &str, stalled: bool) -> String {
        let binding = &plan["native_bindings"];
        let mut rows = vec![json!({
            "event":"ku_observation_replay_start","schema":"leopnt-ku-paced-iq/v1",
            "source":"recorded_ci16_paced_from_storage_clock","audit_packets":true,"diagnostic":true,
            "metadata_sha256":binding[side]["metadata_sha256"],"period_ns":200_000_000,
            "sample_index_origin":"0","nominal_duration_ns":2_800_000_000u64,"wait_ns":0,
            "spans":[{"storage_start":0,"clock_start":0,"sample_count":700_000_000}],
        })];
        for (period, keys) in binding["tracks"][0]
            .as_array()
            .unwrap()
            .chunks(4)
            .enumerate()
        {
            let deadline = (period as u64 + 1) * PERIOD_NS;
            let mut selected = Vec::new();
            for key in keys {
                let sample = counter(&key[side]["storage_sample"]).unwrap();
                let identity = &key["identity"];
                let lag = if stalled && period == 5 {
                    500_000_000
                } else {
                    25_000_000
                };
                let time = sample * 4;
                let packet = json!({
                    "packet":{"gps_ns":counter(&identity["broadcast_gps_ns"]),
                        "allocation_sha256":identity["allocation_sha256"],"fleet_number":identity["fleet"],
                        "counter":identity["frame_counter"],"pss_sample_offset":sample},
                    "broadcast_gps_ns":identity["broadcast_gps_ns"],"segment_storage_offset":0,
                    "receive_offset_ns":time,"input_scheduled_available_ns":time+4,
                    "decode_ready_ns":time+lag-500,"publisher_observed_ns":time+lag,
                });
                if time + lag > deadline {
                    rows.push(json!({"event":"late_ku_observation","period":period,
                        "deadline_ns":deadline,"observation":packet}));
                } else {
                    selected.push(packet);
                }
            }
            rows.push(
                json!({"event":"ku_observation_period","period":period,"deadline_ns":deadline,
                "verified_on_time_count":selected.len(),"selected":selected,"other_on_time":[]}),
            );
        }
        rows.push(json!({"event":"ku_observation_replay_end","period_count":14,
            "on_time_packet_count":if stalled {52} else {56},"late_packet_count":if stalled {4} else {0},
            "dataset_sha512":binding[side]["dataset_sha512"]}));
        rows.iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn replay_uses_two_bound_software_delays_at_each_causal_deadline() {
        let (base, setup, dataset, windows, pps, t) = fixture();
        let report = run(&base, &setup, &dataset, &windows, &pps);
        let plan = &report["paced_replay"];
        let reference = timing_fixture(plan, "reference", true);
        let rover = timing_fixture(plan, "rover", false);
        let timed = super::super::delivery::prepare(plan.clone(), &reference, &rover).unwrap();
        assert_eq!(timed["delivery_audit"]["confirmed_pair_count"], 56);
        let track = &timed["tracks"][0];
        assert_eq!(track["period_count"], 14);
        let samples: Vec<paced::Observation> =
            serde_json::from_value(track["samples"].clone()).unwrap();
        let evaluate = |period| {
            paced::tick(
                period,
                serde_json::from_value(timed["model"].clone()).unwrap(),
                paced::Delivery {
                    rover_delay_ms: 0.0,
                    reference_delay_ms: 0.0,
                    reference_burst_delay_ms: 0.0,
                    burst_every_periods: 0,
                    wait_ms: 0.0,
                    rate: None,
                },
                &samples,
                None,
            )
            .unwrap()
        };
        let late = evaluate(5);
        assert_eq!(late["status"], "current_pairs_late");
        assert_eq!(late["late_current_candidates"], 4);
        assert!(late["estimated_ecef_m"].is_null());
        let next = evaluate(8);
        assert!(next["used"].as_array().unwrap().iter().any(|p| {
            p["replay_delay_ms"][0] == 500.0 && p["delivery_ms"].as_f64().unwrap() <= 1800.0
        }));
        let last = evaluate(13);
        let point = vector(&last["estimated_ecef_m"]).unwrap();
        let truth = trajectory(t);
        assert!(finite_magnitude(std::array::from_fn(|i| point[i] - truth[i])).unwrap() < 1e-4);
        assert!(super::super::delivery::prepare(plan.clone(), &reference, &reference).is_err());
        assert!(super::super::delivery::prepare(
            plan.clone(),
            &reference,
            rover.rsplit_once('\n').unwrap().0
        )
        .is_err());
        let mut wrong = plan.clone();
        wrong["native_bindings"]["tracks"][0][0]["rover"]["storage_sample"] = json!("0");
        let timed = super::super::delivery::prepare(wrong, &reference, &rover).unwrap();
        assert_eq!(timed["delivery_audit"]["confirmed_pair_count"], 55);
        assert_eq!(
            timed["delivery_audit"]["rejection_counts"]["sample_address_mismatch"],
            1
        );
    }

    #[test]
    fn dated_clock_transfer_is_applied_only_inside_its_validity_interval() {
        let (base, mut setup, dataset, windows, pps, t) = fixture();
        let sample = 0.5;
        setup["clock_transfer"] = json!({
            "sample_gps_ns":(BASE+500_000_000).to_string(),"valid_through_gps_ns":(BASE+4_000_000_000).to_string(),
            "rover_minus_reference_ns":35.0+2.0*sample, "drift_ns_per_s":2.0,
            "offset_sigma_ns":2.0,"drift_sigma_ns_per_s":1.0,"source":"synthetic transfer"
        });
        let out = run(&base, &setup, &dataset, &windows, &pps);
        let rows = out["solutions"].as_array().unwrap();
        assert_eq!(rows[0]["clock_transfer_used"], false);
        assert_eq!(rows.last().unwrap()["clock_transfer_used"], true);
        let point = vector(&rows.last().unwrap()["estimated_ecef_m"]).unwrap();
        let truth = trajectory(t);
        assert!(finite_magnitude(std::array::from_fn(|i| point[i] - truth[i])).unwrap() < 1e-4);
    }

    #[test]
    fn withholds_one_satellite_and_checks_clock_report_binding() {
        let (base, setup, dataset, mut windows, pps, _) = fixture();
        for w in &mut windows {
            w["verified_code5_records"]
                .as_array_mut()
                .unwrap()
                .truncate(1);
        }
        let result = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(result["fits"], 0);
        assert_eq!(result["matched"], 14);
        assert!(result["solutions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["estimated_ecef_m"].is_null()));
        assert_eq!(
            run(&base, &setup, &dataset, &windows, &Value::Null)["reason"],
            "rover_pps_recording_unavailable"
        );
    }
}
