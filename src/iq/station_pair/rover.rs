//! Receiver-coordinate-free pairing and causal 5 Hz replay from calibrated IQ.

use super::emission::{Address, Evidence, PairMatch, VerificationError};
use super::ionosphere_budget::{self, Budget};
use super::neutral_delay_rate;
use super::{
    finite_magnitude, hex, phase_time, pss_observation_id, time_guard, vector, Broadcast, Station,
    Time, C,
};
use crate::{
    iq::{
        carrier::{calibration, PilotCarrier},
    phase_centre::{self, Arrivals, Corrections, InputPath, PacketKey, TimingCalibration},
        pps::{counter, digest_matches, peak_fraction},
    },
    navigation::{
        endpoint::{self, ClockPrior, Options, Range, Rate},
        paced,
    },
    simulation::{
        atmosphere::{NeutralAtmosphere, Weather},
        propagation::stationary_range,
    },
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
    #[serde(default)]
    same_satellite_bias_sigma_ns: Option<f64>,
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
    #[serde(default)]
    common_emission: Option<Evidence>,
    #[serde(default)]
    troposphere: Option<StationWeather>,
    #[serde(default)]
    ionosphere_budget: Option<Value>,
    assessment_schedule: Option<paced::segmented::Schedule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StationWeather {
    reference: Vec<Weather>,
    rover: Vec<Weather>,
    range_rate_evidence: Option<Value>,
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
    rover_atmosphere: Option<NeutralAtmosphere>,
    ionosphere_bound: Option<ionosphere_budget::Bound>,
    track: TrackKey,
    fleet: u64,
    observation_ids: Option<[String; 2]>,
    delivery_binding: Option<super::delivery::Binding>,
    rate: Option<QualifiedRate>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct TrackKey {
    capture_segments: [u64; 2],
    pps_span_starts: [Option<u64>; 2],
}

type Tracks = BTreeMap<TrackKey, Vec<Match>>;

#[derive(Serialize)]
struct QualifiedRate {
    rate: Rate,
    reference_geometry_m_s: f64,
    frequency_rate: super::doppler::FrequencyRate,
    received_rf: [calibration::Received; 2],
    adc_support_after_arrival_ms: [f64; 2],
    neutral_delay_rate: Option<neutral_delay_rate::Correction>,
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
    let reference_span = TimingCalibration::from_station_packet(reference).span_start_tick();
    if !reference["absolute"]["receiver_timing_calibration"]["pps_span_start_tick"].is_null()
        && reference_span.is_none()
    {
        return Err("reference_pps_span_binding_invalid");
    }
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
    let (reference_delay_m, rover_atmosphere) = if let Some(weather) = &config.troposphere {
        let reference_weather =
            Weather::at_epoch(&weather.reference, anchor_time.since_epoch_ns(0) * 1e-9)
                .map_err(|_| "reference_troposphere_time_unavailable")?;
        let rover_weather = Weather::at_epoch(&weather.rover, time.since_epoch_ns(0) * 1e-9)
            .map_err(|_| "rover_troposphere_time_unavailable")?;
        let mut reference_model = reference_weather.neutral();
        let mut rover_model = rover_weather.neutral();
        if reference_model.wet_zenith_m.is_none() || rover_model.wet_zenith_m.is_none() {
            reference_model.wet_zenith_m = None;
            rover_model.wet_zenith_m = None;
        }
        let delay =
            endpoint::neutral_path(reference_model, satellite, base.site_ecef, reference_range)
                .ok_or("reference_troposphere_elevation_outside_support")?;
        (delay, Some(rover_model))
    } else {
        (0.0, None)
    };
    // Bind each pick independently so a reused reference pick is visible even
    // if the rover input or the position solver changes.
    let observation_ids = counter(&reference["channel_index"])
        .zip(counter(&reference["storage_index"]))
        .map(|(channel, sample)| {
            [
                pss_observation_id(base.digest, channel, sample),
                pss_observation_id(&config.dataset_sha512, rover.address.1, rover.address.2),
            ]
        });
    Ok(Match {
        reference_time: anchor_time,
        time,
        sat: satellite,
        range_m: reference_range + reference_delay_m + delta * C * 1e-9,
        rover_atmosphere,
        ionosphere_bound: None,
        track: TrackKey {
            capture_segments: [base_segment, rover.address.0],
            pps_span_starts: [reference_span, arrivals.pps_span_start_tick(rover.address)],
        },
        fleet: counter(&reference["fleet_number"]).ok_or("shared_satellite_state_missing")?,
        observation_ids,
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
    neutral: Option<&neutral_delay_rate::Evidence>,
) -> Result<QualifiedRate, &'static str> {
    let pilot_comparison = PilotCarrier::compare(reference, rover.record)?;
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
    let frequencies = [a.reading(), b.reading()];
    let frequency_rate = super::doppler::from_frequencies(frequencies, reference_geometry_m_s)?;
    let [lower, upper] = frequency_rate.calibration_interval_m_s;
    let differential = frequency_rate.differential_m_s;
    let neutral_delay_rate = neutral.map(|evidence| {
        evidence.match_frame(rover.broadcast, [&matched.reference_time, &matched.time], pilot_comparison.slots())?
            .correct(reference_geometry_m_s, frequencies)
    }).transpose()?;
    let (value_m_s, sigma_m_s) = neutral_delay_rate.as_ref().map_or_else(
        || (reference_geometry_m_s + differential,
            config.additional_sigma_m_s + frequency_rate.formal_sigma_sum_m_s
                + (differential - lower).max(upper - differential)),
        |correction| {
            let value = correction.rover_geometry_rate_m_s;
            let [lower, upper] = correction.rover_geometry_rate_interval_m_s;
            (value, config.additional_sigma_m_s + correction.formal_sigma_sum_m_s
                + (value - lower).max(upper - value))
        },
    );
    let rate = Rate {
        satellite_velocity_ecef_m_s: velocity,
        value_m_s,
        sigma_m_s,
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
        neutral_delay_rate,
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
    groups: &mut Tracks,
    config: &Setup,
    report_ionosphere: bool,
) -> (Vec<Value>, usize) {
    let mut output = Vec::new();
    let mut retained = 0;
    let sigma_m = config.differential_sigma_ns * 1e-9 * C;
    for (track, samples) in groups {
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
                    rover_atmosphere: p.rover_atmosphere,
                })
                .collect();
            let clock = config
                .clock_transfer
                .as_ref()
                .and_then(|c| c.at(&last.time));
            let correlated: Vec<_> =
                config
                    .same_satellite_bias_sigma_ns
                    .map_or_else(Vec::new, |sigma| {
                        samples[first..=i]
                            .iter()
                            .map(|sample| Some((sample.fleet, sigma * C * 1e-9)))
                            .collect()
                    });
            let fit = endpoint::fit_joint(
                &ranges,
                &[],
                config.coarse_ecef_m,
                Options {
                    acceleration: config.estimate_acceleration,
                    max_axis_m: 100.0,
                    radius_m: config.search_radius_m,
                    max_residual_sigma: 4.0,
                    clock,
                },
                &correlated,
            );
            let geographic = fit.position_ecef_m.map(|ecef| {
                let position = crate::geodesy::ecef_to_geodetic(ecef);
                json!({"longitude_deg":position.longitude_deg,"latitude_deg":position.latitude_deg,
                    "ellipsoid_height_m":position.height_m})
            });
            let observation_ids = fit.position_ecef_m.and_then(|_| {
                let mut ids = BTreeSet::new();
                for sample in &samples[first..=i] {
                    ids.extend(sample.observation_ids.as_ref()?.iter().map(String::as_str));
                }
                Some(ids)
            });
            let observation_ids_reason = if fit.position_ecef_m.is_none() {
                Some("position_unavailable")
            } else {
                observation_ids.is_none().then_some("recorded_pss_sample_identity_missing")
            };
            output.push(json!({
                "capture_segments":track.capture_segments.map(|s| s.to_string()),
                "pps_span_start_ticks":track.pps_span_starts.map(|start| start.map(|tick| tick.to_string())),
                "bin_gps_ns":(bin * PERIOD_NS).to_string(),
                "endpoint":last.time.as_json(),
                "used_samples":ranges.len(),
                "troposphere_samples":ranges.iter().filter(|range| range.rover_atmosphere.is_some()).count(),
                "ionosphere_budget":report_ionosphere.then(|| ionosphere_budget::coverage(
                    samples[first..=i].iter().map(|sample| sample.ionosphere_bound))),
                "observed_span_s":-ranges[0].time_from_endpoint_s,
                "status":fit.status,
                "state_rank":fit.rank, "state_dimension":if config.estimate_acceleration { 11 } else { 8 },
                "condition":fit.condition, "longest_position_axis_m":fit.longest_axis_m,
                "formal_position_covariance_ecef_m2":fit.position_ecef_m.and(fit.position_covariance_m2),
                "observation_ids":observation_ids,"observation_ids_reason":observation_ids_reason,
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
    groups: &Tracks,
    config: &Setup,
    base: &Station<'_>,
    diagnostic: bool,
) -> Value {
    let tracks = groups
        .iter()
        .filter_map(|(track, matches)| {
            let first = matches.iter().map(|m| m.time.whole_gps_ns()).min()?;
            let origin = first / PERIOD_NS * PERIOD_NS;
            Some(paced::Track {
                origin_gps_ns: Some(origin.to_string()),
                segments: Some(track.capture_segments.map(|s| s.to_string())),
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
                        rover_atmosphere: m.rover_atmosphere,
                        link_bias_sigma_m: config
                            .same_satellite_bias_sigma_ns
                            .map(|sigma| sigma * C * 1e-9),
                        replay_delay_ms: None,
                        rate: m.rate.as_ref().map(|r| r.rate),
                        rate_acquisition_ms: m
                            .rate
                            .as_ref()
                            .map(|r| r.adc_support_after_arrival_ms),
                        rate_auxiliary_ready_after_rover_ms: m.rate.as_ref()
                            .and_then(|r| r.neutral_delay_rate.as_ref().map(|correction| correction.ready_after_rover_ms)),
                        observation_ids: m.observation_ids.clone(),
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
    if let Some(schedule) = &config.assessment_schedule {
        plan["assessment_schedule"] = json!(schedule);
    }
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
    inspect_with_emission_artifact(reference, settings, dataset, windows, pps, None)
}

pub fn inspect_with_emission_artifact(
    reference: &[u8],
    settings: &[u8],
    dataset: &Value,
    windows: &[Value],
    pps: &Value,
    emission_artifact: Option<&[u8]>,
) -> Value {
    let unavailable = |reason: &str| {
        json!({
            "status":"unavailable", "reason":reason, "solutions":[], "matched":0,
            "fits":0, "receiver_position":null, "actual_receiver_position_ecef_m":null,
            "ionosphere_budget":{"status":"unavailable","reason":"requires_qualified_rover_context"},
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
        || config
            .same_satellite_bias_sigma_ns
            .is_some_and(|sigma| !sigma.is_finite() || sigma <= 0.0)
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
        || config.troposphere.as_ref().is_some_and(|weather| {
            weather.reference.is_empty()
                || weather.rover.is_empty()
                || weather
                    .reference
                    .iter()
                    .chain(&weather.rover)
                    .any(|row| !row.valid())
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

    let diagnostic_input = config.diagnostic || base.diagnostic || pps["diagnostic"] == true;
    let diagnostic = diagnostic_input || config.conditional_range_rate.is_some();
    let emission_evidence = match &config.common_emission {
        Some(evidence) => evidence.verify(
            emission_artifact,
            [
                (base.digest, base.metadata_digest),
                (&config.dataset_sha512, &config.metadata_sha256),
            ],
        ),
        None => Err(VerificationError {
            reason: "common_emission_manifest_unavailable",
            digest_verified: false,
        }),
    };
    if emission_evidence.as_ref().err()
        .is_some_and(|error| error.reason == "invalid_common_emission_evidence")
    {
        return unavailable("invalid_common_emission_evidence");
    }
    let Some(paths) = phase_centre::corrections(std::mem::take(&mut config.antenna_paths)) else {
        return unavailable("invalid_rover_antenna_paths");
    };
    let ionosphere_budget = Budget::prepare(
        config.ionosphere_budget.take(),
        &base,
        (&config.dataset_sha512, &config.metadata_sha256),
    );
    let neutral_evidence = neutral_delay_rate::Evidence::read(
        config.troposphere.as_mut().and_then(|weather| weather.range_rate_evidence.take()),
        &base,
        (&config.dataset_sha512, &config.metadata_sha256),
    );
    let mut groups = Tracks::new();
    let mut rejections = BTreeMap::new();
    let frequency_paths = calibration::read(std::mem::take(&mut config.rf_frequency_paths));
    let mut rate_rejections = BTreeMap::new();
    let mut rate_pairs = Vec::new();
    let mut neutral_rate_pairs = 0;
    let mut ionosphere_pairs = Vec::new();
    let mut matched = 0;
    let mut candidate_pairs = 0;
    let mut corroborated_pairs = 0;
    let mut sample_address_mismatch_pairs = 0;
    let candidates = match_records(windows);
    let broadcast_keys = candidates.len();
    for (key, packet) in candidates {
        let result = match (base.packets.get(&key), packet) {
            (Some(Some(reference_packet)), Some(packet)) => pair(
                &base, reference_packet, &packet, &config, distance_bound, &arrivals, &paths,
            ).and_then(|mut joined| {
                candidate_pairs += 1;
                let witness_match = emission_evidence.as_ref().ok().map(|frames| {
                    let (segment, channel, sample, _) = packet.address;
                    frames.compare_pair(key, [
                        Address::from_packet(reference_packet),
                        Some(Address::new(segment, channel, sample)),
                    ])
                });
                let mismatch = witness_match == Some(PairMatch::SampleAddressMismatch);
                sample_address_mismatch_pairs += usize::from(mismatch);
                let corroborated = witness_match.is_some_and(|result| result.agrees(diagnostic_input));
                if !diagnostic_input && !corroborated {
                    if mismatch {
                        return Err("common_emission_sample_address_mismatch");
                    }
                    return Err("common_physical_emission_unconfirmed");
                }
                corroborated_pairs += usize::from(corroborated);
                if let Ok(budget) = &ionosphere_budget {
                    let assessment = budget.for_pair(key, packet.center_hz);
                    ionosphere_pairs.push(json!({
                        "broadcast":{"allocation_sha256":key.allocation, "fleet_number":key.fleet,
                            "frame_counter":key.counter,"message_gps_ns":key.message_gps_ns.to_string()},
                        "reference_arrival":joined.reference_time.as_json(),
                        "rover_arrival":joined.time.as_json(),
                        "bounds":assessment.as_ref().ok(),"reason":assessment.as_ref().err(),
                    }));
                    joined.ionosphere_bound = assessment.ok();
                }
                if let Some(rate_setup) = &config.conditional_range_rate {
                    let path = &paths[&(packet.address.0, packet.address.1)];
                    let neutral = if joined.rover_atmosphere.is_some() {
                        neutral_evidence.as_ref().map(Some).map_err(|&reason| reason)
                    } else {
                        Ok(None)
                    };
                    let rate = neutral.and_then(|neutral| {
                        let fits = frequency_paths.as_ref().map_err(|&reason| reason)?;
                        qualify_rate((&base, reference_packet), &packet, &joined, &arrivals, path, fits, rate_setup, neutral)
                    });
                    match rate {
                        Ok(rate) => {
                            neutral_rate_pairs += usize::from(rate.neutral_delay_rate.is_some());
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
                Ok(joined)
            }),
            (Some(None), _) | (_, None) => Err("ambiguous_broadcast_occurrence"),
            (None, _) => Err("broadcast_missing_at_reference"),
        };
        match result {
            Ok(joined) => {
                groups.entry(joined.track).or_default().push(joined);
                matched += 1;
            }
            Err(reason) => *rejections.entry(reason).or_insert(0) += 1,
        }
    }

    let budget_coverage = |groups: &Tracks| {
        ionosphere_budget::coverage(groups.values().flatten().map(|sample| sample.ionosphere_bound))
    };
    let paired_ionosphere = budget_coverage(&groups);
    let paced_replay = replay_plan(&groups, &config, &base, diagnostic);
    let (solutions, retained) = solve_windows(&mut groups, &config, ionosphere_budget.is_ok());
    let ionosphere_report = match ionosphere_budget {
        Ok(budget) => json!({
            "status":paired_ionosphere.status, "reason":paired_ionosphere.reason,
            "model":"first_order_ionospheric_group_delay", "budget_scope":"differential_pseudorange",
            "source":budget.source, "provenance":"derived",
            "matched":paired_ionosphere, "retained_at_5hz":budget_coverage(&groups),
            "pairs":ionosphere_pairs,
        }),
        Err(reason) => json!({"status":"unavailable","reason":reason,"matched":null,"retained_at_5hz":null,"pairs":null}),
    };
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
    let evidence_reason = match &emission_evidence {
        Err(error) => Some(error.reason),
        Ok(frames) if !frames.sample_bound() && !diagnostic_input => {
            Some("common_emission_sample_binding_required")
        }
        Ok(_) if corroborated_pairs == 0 && sample_address_mismatch_pairs > 0 => {
            Some("common_emission_sample_address_mismatch")
        }
        Ok(_) if corroborated_pairs == 0 => Some("no_corroborated_timing_pair"),
        Ok(_) => None,
    };
    json!({
        "schema":"leopnt.ku-rover-solution/v1", "status":status, "reason":reason, "diagnostic":diagnostic,
        "configuration_sha256":crate::bits::sha256_hex(settings), "reference_report_sha256":crate::bits::sha256_hex(reference),
        "reference_dataset_sha512":base.digest, "rover_dataset_sha512":dataset["dataset_sha512"],
        "window_seconds":config.window_seconds, "differential_sigma_ns":config.differential_sigma_ns,
        "same_satellite_bias_sigma_ns":config.same_satellite_bias_sigma_ns,
        "uncertainty_source":config.uncertainty_source,
        "common_emission": {
            "candidate_pairs":candidate_pairs, "corroborated_pairs":corroborated_pairs,
            "diagnostic_assumption_allowed":diagnostic_input,
            "artifact_digest_verified":emission_evidence.as_ref().map_or_else(|error| error.digest_verified, |_| true),
            "artifact_scope":emission_evidence.as_ref().ok().map(|frames| frames.scope()),
            "sample_address_mismatch_pairs":emission_evidence.as_ref().ok().filter(|frames| frames.sample_bound())
                .map(|_| sample_address_mismatch_pairs),
            "reason":evidence_reason,
            "source":config.common_emission.as_ref().map(|evidence| &evidence.source),
            "evidence_sha256":config.common_emission.as_ref().map(|evidence| &evidence.evidence_sha256),
        },
        "troposphere":config.troposphere.as_ref().map(|weather| json!({
            "model":"saastamoinen_black_eisner", "reference_sources":weather.reference.iter().map(|row| &row.source).collect::<BTreeSet<_>>(),
            "rover_sources":weather.rover.iter().map(|row| &row.source).collect::<BTreeSet<_>>(),
            "retained_hydrostatic_pairs":groups.values().flatten().filter(|row| row.rover_atmosphere.is_some()).count(),
            "retained_wet_pairs":groups.values().flatten().filter(|row| row.rover_atmosphere.is_some_and(|model| model.wet_zenith_m.is_some())).count(),
        })),
        "ionosphere_budget":ionosphere_report,
        "paced_replay":paced_replay,
        "conditional_range_rate":config.conditional_range_rate.as_ref().map(|settings| json!({
            "assumption":"common_emission", "settings":settings, "qualified_pairs":rate_pairs.len(),
            "pairs":rate_pairs, "rejection_counts":rate_rejections,
            "neutral_delay_rate":config.troposphere.as_ref().map(|_| json!({
                "status":if neutral_rate_pairs > 0 {"available"} else {"unavailable"},
                "source":neutral_evidence.as_ref().ok().map(|evidence| &evidence.source),
                "reason":if neutral_rate_pairs > 0 {None} else {Some(neutral_evidence.as_ref().err()
                    .copied().unwrap_or("no_pilot_pair_with_supported_neutral_delay_rates"))},
                "corrected_pairs":neutral_rate_pairs,
            })),
            "rover_rf_frequency_calibrations":frequency_paths.as_ref().ok().map(calibration::audit),
            "provenance":{
                "decoded":"matched broadcast identity and satellite ECEF velocity",
                "measured":"two calibrated pilot RF estimates over the same symbol interval",
                "derived":"frequency-ratio differential range rate, optional neutral delay-rate correction, and causal ADC and correction availability",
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
            "derived":"qualified common-broadcast range differences, recorded sample identifiers, causal endpoint estimates and uncertainty",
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

    #[test]
    fn field_pairing_requires_corroboration_bound_to_both_recordings() {
        let (mut reference, mut setup, dataset, windows, mut pps, _) = fixture();
        reference["ku_fixed_site"]["diagnostic"] = json!(false);
        setup["diagnostic"] = json!(false);
        pps["diagnostic"] = json!(false);
        let run = |setup: &Value, artifact: Option<&[u8]>| {
            inspect_with_emission_artifact(
                &serde_json::to_vec(&reference).unwrap(),
                &serde_json::to_vec(setup).unwrap(),
                &dataset,
                &windows,
                &pps,
                artifact,
            )
        };
        let pending = run(&setup, None);
        assert!(
            pending["common_emission"]["candidate_pairs"]
                .as_u64()
                .unwrap()
                > 0
        );
        assert_eq!(pending["matched"], 0);
        assert_eq!(pending["fits"], 0);
        assert!(pending["paced_replay"]["tracks"]
            .as_array()
            .unwrap()
            .is_empty());

        let frame = &reference["ku_fixed_site"]["packets"][0];
        let artifact = b"synthetic independent\0emission trace\0";
        setup["common_emission"] = json!({
            "source":"synthetic independent frame binding fixture",
            "evidence_sha256":crate::bits::sha256_hex(artifact).unwrap(),
            "reference_dataset_sha512":"a".repeat(128),
            "rover_dataset_sha512":dataset["dataset_sha512"],
            "frames":[{"allocation_sha256":frame["allocation_sha256"], "fleet_number":frame["fleet_number"],
                "frame_counter":frame["frame_counter"], "message_gps_ns":frame["message_gps_ns"]}],
        });
        for (file, expected_reason) in [
            (None, "common_emission_artifact_unavailable"),
            (Some(&b"different trace"[..]), "common_emission_artifact_digest_mismatch"),
        ] {
            let rejected = run(&setup, file);
            assert_eq!(rejected["common_emission"]["reason"], expected_reason);
            assert_eq!(rejected["common_emission"]["artifact_digest_verified"], false);
            assert_eq!(rejected["common_emission"]["candidate_pairs"], 56);
            assert_eq!(rejected["common_emission"]["corroborated_pairs"], 0);
            assert_eq!(rejected["matched"], 0);
        }
        let legacy = run(&setup, Some(artifact));
        assert_eq!(legacy["common_emission"]["artifact_digest_verified"], true);
        assert_eq!(legacy["common_emission"]["artifact_scope"], "diagnostic_identity_only");
        assert_eq!(legacy["common_emission"]["reason"], "common_emission_sample_binding_required");
        assert_eq!(legacy["common_emission"]["sample_address_mismatch_pairs"], Value::Null);
        assert_eq!(legacy["matched"], 0);
        let mut diagnostic = setup.clone();
        diagnostic["diagnostic"] = json!(true);
        let assumed = run(&diagnostic, None);
        assert_eq!(assumed["matched"], 56);
        assert_eq!(assumed["common_emission"]["corroborated_pairs"], 0);
        assert_eq!(run(&diagnostic, Some(artifact))["common_emission"]["corroborated_pairs"], 1);

        let format = "leopnt.ku-emission-sample-binding/v1";
        setup["common_emission"]["artifact_format"] = json!(format);
        let sample = windows[0]["verified_code5_records"][0]["pss_sample"]["storage_index"].as_u64().unwrap();
        let witness = json!({
            "schema":format,
            "reference":{"dataset_sha512":reference["dataset_sha512"],"metadata_sha256":reference["metadata_sha256"]},
            "rover":{"dataset_sha512":dataset["dataset_sha512"],"metadata_sha256":dataset["metadata_sha256"]},
            "frames":[{
                "broadcast":setup["common_emission"]["frames"][0],
                "reference":{"segment_start":frame["capture_segment_start"],"channel_index":frame["channel_index"],
                    "storage_index":frame["storage_index"]},
                "rover":{"segment_start":"0","channel_index":0,"storage_index":sample.to_string()},
            }],
        });
        let structured = |settings: &Value, witness: &Value| {
            let mut settings = settings.clone();
            let artifact = serde_json::to_vec(witness).unwrap();
            settings["common_emission"]["evidence_sha256"] = json!(crate::bits::sha256_hex(&artifact));
            run(&settings, Some(&artifact))
        };
        let admitted = structured(&setup, &witness);
        assert_eq!(admitted["common_emission"]["artifact_digest_verified"], true);
        assert_eq!(admitted["common_emission"]["artifact_scope"], "sample_binding");
        assert_eq!(admitted["matched"], 1);
        assert_eq!(admitted["common_emission"]["corroborated_pairs"], 1);
        assert_eq!(admitted["fits"], 0);
        let mut different_sample = witness.clone();
        different_sample["frames"][0]["rover"]["storage_index"] = json!((sample + 1).to_string());
        let rejected = structured(&setup, &different_sample);
        assert_eq!(rejected["common_emission"]["reason"], "common_emission_sample_address_mismatch");
        assert_eq!(rejected["common_emission"]["sample_address_mismatch_pairs"], 1);
        assert_eq!(rejected["common_emission"]["candidate_pairs"], 56);
        assert_eq!(rejected["matched"], 0);
        let mut different_metadata = witness.clone();
        different_metadata["rover"]["metadata_sha256"] = json!("9".repeat(64));
        let rejected = structured(&setup, &different_metadata);
        assert_eq!(rejected["common_emission"]["reason"], "common_emission_sample_binding_capture_mismatch");
        assert_eq!(rejected["common_emission"]["artifact_digest_verified"], true);
        assert_eq!(rejected["matched"], 0);
        let rejected = run(&setup, Some(artifact));
        assert_eq!(rejected["common_emission"]["reason"], "invalid_common_emission_sample_binding");
        assert_eq!(rejected["matched"], 0);
        setup["common_emission"]["reference_dataset_sha512"] = json!("0".repeat(128));
        assert_eq!(
            run(&setup, Some(artifact))["reason"],
            "invalid_common_emission_evidence"
        );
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
    fn starts_separate_paced_tracks_at_a_rover_pps_calibration_boundary() {
        let (base, setup, dataset, windows, mut pps, _) = fixture();
        let joined = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(joined["matched"], 56);
        assert_eq!(joined["paced_replay"]["tracks"].as_array().unwrap().len(), 1);

        pps["spans"] = json!([
            {"segment_start":"0", "pps_span_start_tick":"0",
             "first_tick":"0", "last_tick":"345000000", "clock_rate_hz":250_000_000.0},
            {"segment_start":"0", "pps_span_start_tick":"350000000",
             "first_tick":"350000000", "last_tick":"700000000", "clock_rate_hz":250_000_000.0},
        ]);
        let radio = pps["rf_paths"][0].clone();
        let mut first_path = radio.clone();
        first_path["pps_span_start_tick"] = json!("0");
        let mut second_path = radio;
        second_path["pps_span_start_tick"] = json!("350000000");
        pps["rf_paths"] = json!([first_path, second_path]);
        for (index, packet) in pps["packets"].as_array_mut().unwrap().iter_mut().enumerate() {
            packet["pps_span_start_tick"] = json!(if index < 28 { "0" } else { "350000000" });
        }

        let report = run(&base, &setup, &dataset, &windows, &pps);
        let tracks = report["paced_replay"]["tracks"].as_array().unwrap();
        assert_eq!(report["matched"], 56);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0]["samples"].as_array().unwrap().len(), 28);
        assert_eq!(tracks[1]["samples"].as_array().unwrap().len(), 28);
        let first_second_span = report["solutions"].as_array().unwrap().iter()
            .find(|window| window["pps_span_start_ticks"][1] == "350000000")
            .unwrap();
        assert_eq!(first_second_span["used_samples"], 4);
    }

    #[test]
    fn fits_separate_receiver_without_rover_truth_using_matched_broadcasts() {
        let (base, setup, dataset, windows, pps, t) = fixture();
        let out = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(out["status"], "position_estimates_available");
        assert_eq!(out["matched"], 56);
        let solutions = out["solutions"].as_array().unwrap();
        let last = solutions.last().unwrap();
        assert_eq!(last["state_rank"], 8);
        let covariance = serde_json::from_value(last["formal_position_covariance_ecef_m2"].clone()).unwrap();
        assert!(crate::navigation::inertial::position_covariance(covariance).is_some());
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

        let ids = last["observation_ids"].as_array().unwrap();
        let previous = solutions[solutions.len() - 2]["observation_ids"].as_array().unwrap();
        assert_eq!(ids.len() as u64, 2 * last["used_samples"].as_u64().unwrap());
        assert!(ids.iter().any(|id| previous.contains(id)));
        assert!(ids.iter().any(|id| !previous.contains(id)));
        for capture in [&base, &dataset] {
            let prefix = format!("ku-iq-pss:{}:0:", capture["dataset_sha512"].as_str().unwrap());
            assert_eq!(ids.iter().filter(|id| id.as_str().unwrap().starts_with(&prefix)).count() as u64,
                last["used_samples"].as_u64().unwrap());
        }
    }

    #[test]
    fn ionosphere_budget_covers_only_bound_pairs_without_changing_the_solution() {
        let (base, mut settings, dataset, windows, pps, _) = fixture();
        let baseline = run(&base, &settings, &dataset, &windows, &pps);
        assert_eq!(baseline["ionosphere_budget"]["reason"], "no_ku_ionosphere_budget");
        assert!(baseline["ionosphere_budget"]["matched"].is_null());

        let frames: Vec<_> = base["ku_fixed_site"]["packets"]
            .as_array().unwrap().iter().map(|packet| json!({
                "broadcast":{"allocation_sha256":packet["allocation_sha256"],
                    "fleet_number":packet["fleet_number"],"frame_counter":packet["frame_counter"],
                    "message_gps_ns":packet["message_gps_ns"]},
                "received_band_hz":[11_600_000_000.0, 11_800_000_000.0],
                "reference_slant_tec_tecu":[10.0,12.0],"rover_slant_tec_tecu":[25.0,28.0],
            })).collect();
        settings["ionosphere_budget"] = json!({
            "source":"analytical slant TEC bounds fixture",
            "reference":{"dataset_sha512":base["dataset_sha512"],"metadata_sha256":base["metadata_sha256"]},
            "rover":{"dataset_sha512":dataset["dataset_sha512"],"metadata_sha256":dataset["metadata_sha256"]},
            "frames":frames,
        });
        settings["ionosphere_budget"]["frames"][0]["rover_slant_tec_tecu"] = json!([4.0, 7.0]);
        let complete = run(&base, &settings, &dataset, &windows, &pps);
        let budget = &complete["ionosphere_budget"];
        assert_eq!(budget["status"], "available");
        assert_eq!(budget["matched"]["bounded_pairs"], 56);
        assert_eq!(budget["retained_at_5hz"]["bounded_pairs"], 56);
        let scale = |hertz: f64| 40.3e16 / hertz.powi(2);
        let low = scale(11_800_000_000.0);
        let high = scale(11_600_000_000.0);
        let verify = |output: &Value, expected: [f64; 2]| {
            for (i, expected) in expected.into_iter().enumerate() {
                assert!((output[i].as_f64().unwrap() - expected).abs() < 1e-12);
            }
        };
        verify(&budget["pairs"][0]["bounds"]["rover_minus_reference_group_delay_m"],
            [4.0 * low - 12.0 * high, 7.0 * high - 10.0 * low]);
        verify(&budget["pairs"][1]["bounds"]["rover_minus_reference_group_delay_m"],
            [25.0 * low - 12.0 * high, 28.0 * high - 10.0 * low]);
        let maximum = budget["matched"]["max_absolute_differential_group_delay_m"].as_f64().unwrap();
        assert!((maximum - (28.0 * high - 10.0 * low)).abs() < 1e-12);
        assert_eq!(complete["solutions"][0]["ionosphere_budget"]["bounded_pairs"], 4);
        assert_eq!(complete["paced_replay"], baseline["paced_replay"]);
        for (before, after) in baseline["solutions"].as_array().unwrap().iter()
            .zip(complete["solutions"].as_array().unwrap())
        {
            assert_eq!(before["estimated_ecef_m"], after["estimated_ecef_m"]);
            assert_eq!(before["formal_position_covariance_ecef_m2"], after["formal_position_covariance_ecef_m2"]);
        }

        let mut partial = settings.clone();
        let frames = partial["ionosphere_budget"]["frames"].as_array_mut().unwrap();
        frames.truncate(3);
        frames[1]["received_band_hz"] = json!([12_000_000_000.0, 12_200_000_000.0]);
        let second_epoch = counter(&frames[2]["broadcast"]["message_gps_ns"]).unwrap();
        frames[2]["broadcast"]["message_gps_ns"] = json!((second_epoch + 1).to_string());
        let incomplete = run(&base, &partial, &dataset, &windows, &pps);
        let budget = &incomplete["ionosphere_budget"];
        assert_eq!(budget["status"], "partial");
        assert_eq!(budget["matched"]["bounded_pairs"], 1);
        assert_eq!(budget["matched"]["qualified_pairs"], 56);
        assert!(budget["matched"]["max_absolute_differential_group_delay_m"].is_null());
        assert_eq!(budget["pairs"][1]["reason"], "ku_ionosphere_budget_rf_band_mismatch");
        assert_eq!(budget["pairs"][2]["reason"], "no_ku_ionosphere_budget_for_broadcast");
        assert_eq!(incomplete["solutions"][0]["ionosphere_budget"]["bounded_pairs"], 1);
        assert!(incomplete["solutions"][0]["ionosphere_budget"]["max_absolute_differential_group_delay_m"].is_null());
        assert_eq!(incomplete["paced_replay"], baseline["paced_replay"]);

        let mut wrong_capture = settings.clone();
        wrong_capture["ionosphere_budget"]["reference"]["metadata_sha256"] = json!("0".repeat(64));
        let rejected = run(&base, &wrong_capture, &dataset, &windows, &pps);
        assert_eq!(rejected["ionosphere_budget"]["reason"], "ku_ionosphere_budget_recording_binding_mismatch");
        assert_eq!(rejected["solutions"], baseline["solutions"]);
        let frames = settings["ionosphere_budget"]["frames"].as_array_mut().unwrap();
        frames.push(frames[0].clone());
        let duplicate = run(&base, &settings, &dataset, &windows, &pps);
        assert_eq!(duplicate["ionosphere_budget"]["reason"], "duplicate_ku_ionosphere_budget_frame");
        assert_eq!(duplicate["solutions"], baseline["solutions"]);
    }

    fn calibrated_pilot_fixture() -> (Value, Value, Value, Vec<Value>, Value, f64) {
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
        (base, setup, dataset, windows, pps, t_end)
    }

    #[test]
    fn calibrated_pilot_pairs_feed_moving_endpoint_only_with_both_clock_supports() {
        let (base, setup, dataset, windows, pps, t_end) = calibrated_pilot_fixture();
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

    #[test]
    fn ku_neutral_delay_rates_correct_replay_only_with_matching_causal_evidence() {
        let (mut base, mut setup, dataset, mut windows, mut pps, _) = calibrated_pilot_fixture();
        let vacuum = run(&base, &setup, &dataset, &windows, &pps);
        let fixed = vector(&base["ku_fixed_site"]["survey_ecef_m"]).unwrap();
        let start = BASE as f64 * 1e-9;
        let weather = Weather {
            source: "synthetic weather".to_owned(),
            available_gps_s: start - 70.0,
            valid_from_gps_s: start - 60.0,
            valid_until_gps_s: start + 60.0,
            pressure_hpa: 1000.0,
            temperature_k: Some(290.0),
            vapor_pressure_hpa: Some(12.0),
            wet_zenith_delay_budget: None,
        };
        setup["troposphere"] = json!({"reference":[weather], "rover":[weather]});
        let mut frames = Vec::new();
        for (i, rover) in windows.iter_mut()
            .flat_map(|w| w["verified_code5_records"].as_array_mut().unwrap())
            .enumerate()
        {
            let receive_s = counter(&rover["pss_sample"]["storage_index"]).unwrap() as f64 / 250e6;
            let satellite = vector(&rover["satellite_position_ecef_m"]).unwrap();
            let delay_at = |receiver| endpoint::neutral_path(weather.neutral(), satellite, receiver,
                stationary_range(satellite, receiver, true).unwrap().0).unwrap();
            let delta_ns = (delay_at(trajectory(receive_s)) - delay_at(fixed)) / C * 1e9;
            let timed = &mut pps["packets"][i]["rf_reference_arrival"];
            let rf_arrival = Time::from_json(timed).unwrap().apply(delta_ns).unwrap();
            *timed = rf_arrival.as_json();
            let antenna_arrival = rf_arrival.apply(-15.0).unwrap();

            // Inject independent signed phase-path slopes during each pilot arc.
            // The common emission frequency is the synthetic fixture's hidden carrier.
            let [reference_rate, rover_rate] = [[0.35, -0.9], [-0.31, 0.55],
                [0.13, 1.1], [0.5, -0.2]][i % 4];
            let reference = &mut base["ku_fixed_site"]["packets"][i];
            let shift = |hz: &mut Value, rate| {
                *hz = json!(hz.as_f64().unwrap() - (CENTER as f64 + 17_000.0) * rate / C);
            };
            shift(&mut reference["calibrated_rf_carrier"]["received_rf_hz"], reference_rate);
            for (row, rate) in [(reference, reference_rate), (rover, rover_rate)] {
                let carrier = &mut row["pilot_carrier"];
                shift(&mut carrier["baseband_offset_hz_nominal"], rate);
                shift(&mut carrier["adc_fit"]["offset_hz_nominal"], rate);
            }
            let reference = &base["ku_fixed_site"]["packets"][i];
            let wait_ns = if i == 55 { 300e6 } else { 10e6 };
            frames.push(json!({
                "broadcast":{"allocation_sha256":reference["allocation_sha256"],
                    "fleet_number":reference["fleet_number"],"frame_counter":reference["frame_counter"],
                    "message_gps_ns":reference["message_gps_ns"]},
                "reference_arrival":reference["absolute"]["phase_centre_arrival"],
                "rover_arrival":antenna_arrival.as_json(), "pilot_slots":[2, 301],
                "available_to_solver_by_gps":antenna_arrival.apply(wait_ns).unwrap().as_json(),
                "reference_neutral_delay_rate_m_s":reference_rate,
                "rover_neutral_delay_rate_m_s":rover_rate,
                "reference_absolute_rate_error_bound_m_s":0.02,
                "rover_absolute_rate_error_bound_m_s":0.02,
            }));
        }
        let unavailable = run(&base, &setup, &dataset, &windows, &pps);
        let conditional = &unavailable["conditional_range_rate"];
        assert_eq!(unavailable["matched"], 56);
        assert_eq!(conditional["qualified_pairs"], 0);
        assert_eq!(conditional["rejection_counts"]["differential_neutral_delay_rate_unavailable"], 56);
        setup["troposphere"]["range_rate_evidence"] = json!({
            "source":"synthetic independent pilot-arc slopes",
            "reference":{"dataset_sha512":base["dataset_sha512"], "metadata_sha256":base["metadata_sha256"]},
            "rover":{"dataset_sha512":dataset["dataset_sha512"], "metadata_sha256":dataset["metadata_sha256"]},
            "frames":frames,
        });
        let corrected = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(corrected["solutions"], unavailable["solutions"]);
        let conditional = &corrected["conditional_range_rate"];
        assert_eq!(conditional["qualified_pairs"], 54);
        assert_eq!(conditional["neutral_delay_rate"]["corrected_pairs"], 54);
        let plan = &corrected["paced_replay"];
        let mut model: paced::Model = serde_json::from_value(plan["model"].clone()).unwrap();
        assert!(!model.use_range_rate);
        model.use_range_rate = true;
        let samples: Vec<paced::Observation> =
            serde_json::from_value(plan["tracks"][0]["samples"].clone()).unwrap();
        let mut control = samples.clone();
        let rate_pairs = conditional["pairs"].as_array().unwrap();
        let vacuum_pairs = vacuum["conditional_range_rate"]["pairs"].as_array().unwrap();
        for ((row, pair), expected) in control.iter_mut().filter_map(|s| s.rate.as_mut())
            .zip(rate_pairs).zip(vacuum_pairs)
        {
            assert_eq!(pair["broadcast"], expected["broadcast"]);
            let true_rate = expected["evidence"]["rate"]["value_m_s"].as_f64().unwrap();
            assert!((row.value_m_s - true_rate).abs() < 1e-6);
            let evidence = &pair["evidence"];
            let neutral = &evidence["neutral_delay_rate"];
            let interval = &neutral["rover_geometry_rate_interval_m_s"];
            assert!(interval[0].as_f64().unwrap() < true_rate - 0.04);
            assert!(interval[1].as_f64().unwrap() > true_rate + 0.04);
            row.value_m_s = evidence["reference_geometry_m_s"].as_f64().unwrap()
                + evidence["frequency_rate"]["differential_m_s"].as_f64().unwrap();
        }
        let replay = |rows| paced::tick(13, model, paced::Delivery {
            rover_delay_ms: 0.0, reference_delay_ms: 0.0, reference_burst_delay_ms: 0.0,
            burst_every_periods: 0, wait_ms: 0.0, rate: None,
        }, rows, None).unwrap();
        let result = replay(&samples);
        let control = replay(&control);
        for output in [&result, &control] {
            assert_eq!(output["status"], "fit", "{output}");
            assert_eq!(output["late_current_rate_candidates"], 1);
        }
        assert_eq!(result["used_range_rates"], control["used_range_rates"]);
        let velocity_error = |output: &Value| {
            let velocity = vector(&output["estimated_velocity_ecef_m_s"]).unwrap();
            let truth = [1.5, 27.0, -0.4];
            finite_magnitude(std::array::from_fn(|j| velocity[j] - truth[j])).unwrap()
        };
        let before = velocity_error(&control);
        let after = velocity_error(&result);
        eprintln!("synthetic Ku neutral delay-rate 3D velocity errors: {before:.6} -> {after:.6} m/s");
        assert!(after < 1e-3 && before > 0.1);

        let evidence = &mut setup["troposphere"]["range_rate_evidence"];
        evidence["frames"][2]["pilot_slots"] = json!([3, 301]);
        let shifted = Time::from_json(&evidence["frames"][3]["rover_arrival"]).unwrap().apply(0.01).unwrap();
        evidence["frames"][3]["rover_arrival"] = shifted.as_json();
        let mismatched = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(mismatched["solutions"], unavailable["solutions"]);
        let conditional = &mismatched["conditional_range_rate"];
        assert_eq!(conditional["qualified_pairs"], 52);
        assert_eq!(conditional["rejection_counts"]["neutral_delay_rate_pilot_interval_mismatch"], 1);
        assert_eq!(conditional["rejection_counts"]["neutral_delay_rate_reception_epoch_mismatch"], 1);
        setup["troposphere"]["range_rate_evidence"]["rover"]["metadata_sha256"] = json!("0".repeat(64));
        let wrong_capture = run(&base, &setup, &dataset, &windows, &pps);
        assert_eq!(wrong_capture["solutions"], unavailable["solutions"]);
        assert_eq!(wrong_capture["conditional_range_rate"]["neutral_delay_rate"]["reason"],
            "neutral_delay_rate_recording_binding_mismatch");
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
        assert!(late["observation_ids"].is_null());
        let next = evaluate(8);
        assert!(next["used"].as_array().unwrap().iter().any(|p| {
            p["replay_delay_ms"][0] == 500.0 && p["delivery_ms"].as_f64().unwrap() <= 1800.0
        }));
        let last = evaluate(13);
        let point = vector(&last["estimated_ecef_m"]).unwrap();
        let truth = trajectory(t);
        assert!(finite_magnitude(std::array::from_fn(|i| point[i] - truth[i])).unwrap() < 1e-4);
        let paced_ids = last["observation_ids"].as_array().unwrap();
        assert_eq!(paced_ids.len(), 2 * last["used"].as_array().unwrap().len());
        let raw_ids = report["solutions"].as_array().unwrap().last().unwrap()["observation_ids"]
            .as_array().unwrap();
        assert!(paced_ids.iter().any(|id| raw_ids.contains(id)));
        let covariance = serde_json::from_value(last["formal_position_covariance_ecef_m2"].clone()).unwrap();
        assert!(crate::navigation::inertial::position_covariance(covariance).is_some());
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

        let mut old_plan = plan.clone();
        old_plan["tracks"][0]["samples"][0]["observation_ids"] = json!(["stale ID", "wrong ID"]);
        let repaired = super::super::delivery::prepare(old_plan, &reference, &rover).unwrap();
        assert_eq!(repaired["tracks"][0]["samples"][0]["observation_ids"], track["samples"][0]["observation_ids"]);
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
            .all(|r| r["estimated_ecef_m"].is_null()
                && r["formal_position_covariance_ecef_m2"].is_null()
                && r["observation_ids"].is_null()
                && r["observation_ids_reason"] == "position_unavailable"));
        assert_eq!(
            run(&base, &setup, &dataset, &windows, &Value::Null)["reason"],
            "rover_pps_recording_unavailable"
        );
    }
}
