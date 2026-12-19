//! Two independently exported fixed-station reports, compared by common broadcast.

use crate::{
    doppler::SPEED_OF_LIGHT_M_S as C,
    geodesy::local_enu,
    simulation::propagation::{rotate_to_receive, stationary_range},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

use self::emission::{Address, PairMatch, VerificationError};
use super::carrier::{calibration, PilotCarrier};
use super::phase_centre::TimingCalibration;
use super::pps::{counter, Time};

pub(crate) mod delivery;
mod diagnostics;
mod doppler;
mod emission;
mod emission_changes;
mod emission_timing;
mod ionosphere_budget;
mod neutral_delay_rate;
mod orbit_geometry;
mod orbit_state_age;
pub mod rover;
pub use diagnostics::ChangeSettings;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Broadcast<'a> {
    allocation: &'a str,
    fleet: u64,
    counter: u64,
    message_gps_ns: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureBinding {
    dataset_sha512: String,
    metadata_sha256: String,
}

impl CaptureBinding {
    fn matches(&self, dataset: &str, metadata: &str) -> bool {
        self.dataset_sha512.eq_ignore_ascii_case(dataset)
            && self.metadata_sha256.eq_ignore_ascii_case(metadata)
    }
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

const PSS_OBSERVATION_KIND: &str = "ku-iq-pss";

fn pss_observation_id(digest: &str, channel: u64, sample: u64) -> String {
    format!("{PSS_OBSERVATION_KIND}:{}:{channel}:{sample}", digest.to_ascii_lowercase())
}

/// Read the ADC lane and storage sample of an observation from the given dataset.
pub(crate) fn pss_observation_address(id: &str, digest: &str) -> Option<(u64, u64)> {
    let mut fields = id.split(':');
    if fields.next()? != PSS_OBSERVATION_KIND || !fields.next()?.eq_ignore_ascii_case(digest) {
        return None;
    }
    let channel = fields.next()?.parse().ok()?;
    let storage_sample = fields.next()?.parse::<u64>().ok()?;
    fields.next().is_none().then_some((channel, storage_sample))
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
    satellite_ecef_m: [f64; 3],
    vacuum_ns: [f64; 2],
    elevation: diagnostics::Elevation,
    arrival_guard_ns: f64,
    antenna_bounds_ns: [f64; 2],
    calibration: [TimingCalibration; 2],
}

#[derive(Default, Serialize)]
struct PathCoverage {
    pps_count: usize,
    rf_count: usize,
    pps_and_rf_count: usize,
    maximum_observed_pps_holdout_residual_ns: Option<f64>,
    maximum_observed_rf_holdout_residual_ns: Option<f64>,
}

impl PathCoverage {
    fn observe(&mut self, timing: &TimingCalibration) -> bool {
        fn observe_max(maximum: &mut Option<f64>, sample: f64) {
            *maximum = Some(maximum.map_or(sample, |old| old.max(sample)));
        }
        if let Some(pps) = &timing.pps {
            self.pps_count += 1;
            observe_max(&mut self.maximum_observed_pps_holdout_residual_ns,
                pps.holdout.maximum_absolute_residual_ns);
        }
        if let Some(rf) = &timing.rf {
            self.rf_count += 1;
            observe_max(&mut self.maximum_observed_rf_holdout_residual_ns,
                rf.holdout.maximum_absolute_residual_ns);
        }
        let complete = timing.pps.is_some() && timing.rf.is_some();
        self.pps_and_rf_count += usize::from(complete);
        complete
    }
}

#[derive(Default, Serialize)]
struct CalibrationCoverage {
    pair_count: usize,
    both_stations_pps_and_rf_count: usize,
    reference: PathCoverage,
    second: PathCoverage,
}

impl CalibrationCoverage {
    fn observe(&mut self, pair: &Pair) {
        self.pair_count += 1;
        let reference = self.reference.observe(&pair.calibration[0]);
        let second = self.second.observe(&pair.calibration[1]);
        self.both_stations_pps_and_rf_count += usize::from(reference && second);
    }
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
    corroborated: Option<bool>,
    orbit_age: Option<orbit_state_age::Age>,
    orbit_geometry: Option<orbit_geometry::Comparison>,
    emission_timing: Option<emission_timing::Sample>,
}

fn median(sorted: &[f64]) -> f64 {
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 0 {
        sorted[middle - 1] * 0.5 + sorted[middle] * 0.5
    } else {
        sorted[middle]
    }
}

fn closure_statistics(mut residuals: Vec<f64>) -> Value {
    if residuals.is_empty() {
        return Value::Null;
    }
    let count = residuals.len();
    let rms_ns = (residuals.iter().map(|value| value * value).sum::<f64>() / count as f64).sqrt();
    residuals.sort_by(f64::total_cmp);
    let signed_median_ns = median(&residuals);
    residuals.iter_mut().for_each(|value| *value = value.abs());
    residuals.sort_by(f64::total_cmp);
    let p95_ns = residuals[(95 * count).div_ceil(100) - 1];
    json!({
        "count":count,"rms_ns":rms_ns,"signed_median_ns":signed_median_ns,
        "abs_p95_ns":p95_ns,"abs_p95_equivalent_m":p95_ns * 1e-9 * C,
        "provenance":"derived",
    })
}

fn timing_diagnostics(
    rows: &mut [Value],
    tracks: BTreeMap<Track, Vec<TimingSample<'_>>>,
    change_settings: Option<ChangeSettings>,
    orbit_age_evidence: Option<&orbit_state_age::Evidence>,
    all_emission_changes: &mut emission_changes::Profile,
) -> Vec<Value> {
    let mut groups = Vec::with_capacity(tracks.len());
    let emission_settings = orbit_age_evidence.and_then(|evidence| evidence.emission_change_settings.ok());
    for (track, mut samples) in tracks {
        samples.sort_by(|a, b| {
            a.pair
                .reference_time
                .difference_ns(&b.pair.reference_time)
                .total_cmp(&0.0)
        });
        let mut changes = 0;
        let mut corroborated_changes = 0;
        let mut change_profile = diagnostics::ChangeProfile::default();
        let mut corroborated_change_profile = diagnostics::ChangeProfile::default();
        let mut emission_changes = emission_changes::Profile::default();
        for pair in samples.windows(2) {
            let (previous, current) = (&pair[0], &pair[1]);
            let reference_ns = current
                .pair
                .reference_time
                .difference_ns(&previous.pair.reference_time);
            let second_ns = current
                .pair
                .second_time
                .difference_ns(&previous.pair.second_time);
            let row = &mut rows[current.row];
            let message_delta_ns = i128::from(current.broadcast.message_gps_ns)
                - i128::from(previous.broadcast.message_gps_ns);
            let message_ns = message_delta_ns as f64;
            let ordered_arrivals = reference_ns > 0.0 && second_ns > 0.0;
            let calibration_changed = (change_settings.is_some() || emission_settings.is_some())
                && previous.pair.calibration.iter().zip(&current.pair.calibration)
                    .any(|(a, b)| a.incompatible_with(b));
            if let Some(settings) = emission_settings {
                let result = settings.compare(previous.emission_timing.as_ref(), current.emission_timing.as_ref(),
                    message_delta_ns, ordered_arrivals, calibration_changed);
                emission_changes.observe(&result);
                all_emission_changes.observe(&result);
                row["emission_timing_change"] = json!({
                    "previous_allocation_sha256":previous.broadcast.allocation,
                    "previous_frame_counter":previous.broadcast.counter,
                    "previous_message_gps_ns":previous.broadcast.message_gps_ns.to_string(),
                    "interval_assessment":result.as_ref().ok(),"reason":result.as_ref().err(),
                });
            }
            if !ordered_arrivals {
                row["timing_change_reason"] = json!("nonincreasing_pair_arrival_time");
                continue;
            }
            let path_ns = [reference_ns, second_ns];
            let change: [f64; 2] = std::array::from_fn(|i| {
                (path_ns[i] - message_ns) - (current.pair.vacuum_ns[i] - previous.pair.vacuum_ns[i])
            });
            let differential = (current.pair.observed_ns - current.pair.expected_ns)
                - (previous.pair.observed_ns - previous.pair.expected_ns);
            let corroborated = current
                .corroborated
                .zip(previous.corroborated)
                .map(|(current, previous)| current && previous);
            let assessment = change_settings.map(|settings| settings.classify(
                reference_ns, second_ns, message_ns > 0.0, calibration_changed, differential));
            if let Some(assessment) = &assessment {
                change_profile.observe(assessment);
                if corroborated == Some(true) {
                    corroborated_change_profile.observe(assessment);
                }
            }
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
                "corroborated_by_supplied_evidence":corroborated,
                "interval_assessment":assessment,
            });
            changes += 1;
            corroborated_changes += usize::from(corroborated == Some(true));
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
        let mut calibration = CalibrationCoverage::default();
        let mut corroborated_calibration = CalibrationCoverage::default();
        let mut elevations = diagnostics::ElevationProfile::default();
        let mut orbit_age_profile = orbit_state_age::Profile::default();
        let mut orbit_geometry_profile = orbit_geometry::Profile::default();
        let mut emission_timing_profile = emission_timing::Profile::default();
        for sample in &samples {
            let corroborated = sample.corroborated == Some(true);
            elevations.observe(&sample.pair.elevation, sample.pair.observed_ns - sample.pair.expected_ns, corroborated);
            calibration.observe(&sample.pair);
            if corroborated {
                corroborated_calibration.observe(&sample.pair);
            }
            if orbit_age_evidence.is_some() {
                orbit_age_profile.observe(sample.corroborated, sample.orbit_age);
                orbit_geometry_profile.observe(sample.corroborated, sample.orbit_geometry);
                emission_timing_profile.observe(sample.corroborated, sample.emission_timing.as_ref());
            }
        }
        groups.push(json!({
            "fleet_number":track.fleet,
            "nominal_center_frequency_hz":f64::from_bits(track.center_hz_bits),
            "reference":{"capture_segment_start":track.paths[0][0].to_string(), "channel_index":track.paths[0][1]},
            "second":{"capture_segment_start":track.paths[1][0].to_string(), "channel_index":track.paths[1][1]},
            "matched_count":samples.len(),
            "adjacent_change_count":changes,
            "corroborated_adjacent_change_count":samples[0].corroborated.map(|_| corroborated_changes),
            "corroborated_closure":closure_statistics(samples.iter()
                .filter(|sample| sample.corroborated == Some(true))
                .map(|sample| sample.pair.observed_ns - sample.pair.expected_ns).collect()),
            "elevation_profile":elevations.report(samples[0].corroborated.is_some()),
            "orbit_state_age":orbit_age_evidence.map(|evidence| orbit_age_profile.report(evidence.maximum_age_s)),
            "orbit_geometry":orbit_age_evidence.map(|_| orbit_geometry_profile.report()),
            "emission_timing":orbit_age_evidence.map(|_| emission_timing_profile.report()),
            "emission_timing_changes":emission_settings.map(|settings| emission_changes.report(settings)),
            "closure_change_profile":change_settings.map(|settings| json!({
                "candidates":change_profile.report(settings),
                "corroborated":(corroborated_changes > 0).then(|| corroborated_change_profile.report(settings)),
            })),
            "receiver_timing_calibration":calibration,
            "corroborated_receiver_timing_calibration":(corroborated_calibration.pair_count > 0)
                .then_some(corroborated_calibration),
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
    let elevations = [(a.site_ecef, ra), (b.site_ecef, rb)].map(|(site, distance)| {
        let degrees = local_enu(site, rotate_to_receive(sat, distance / C)).elevation_deg;
        (-90.0..=90.0).contains(&degrees).then_some(degrees)
    });
    Ok(Pair {
        reference_time: ta,
        second_time: tb,
        observed_ns,
        expected_ns: (rb - ra) * 1e9 / C,
        satellite_ecef_m: sat,
        vacuum_ns: [ra * 1e9 / C, rb * 1e9 / C],
        elevation: diagnostics::Elevation::from_paths(elevations),
        arrival_guard_ns,
        antenna_bounds_ns: [ua, ub],
        calibration: [first, second].map(TimingCalibration::from_station_packet),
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
    inspect_with_emission_evidence(
        first_report,
        second_report,
        margin_ns,
        assume_common_emission_rate,
        None,
    )
}

/// Audit timing candidates and, when supplied, rehash the independent artifact
/// cited by the common-emission manifest before scoring the corroborated subset.
pub fn inspect_with_emission_evidence(
    first_report: &[u8],
    second_report: &[u8],
    margin_ns: f64,
    assume_common_emission_rate: bool,
    evidence_files: Option<(&[u8], &[u8])>,
) -> Value {
    inspect_with_closure_diagnostics(first_report, second_report, margin_ns, assume_common_emission_rate, evidence_files, None)
}

pub fn inspect_with_closure_diagnostics(
    first_report: &[u8],
    second_report: &[u8],
    margin_ns: f64,
    assume_common_emission_rate: bool,
    evidence_files: Option<(&[u8], &[u8])>,
    change_settings: Option<ChangeSettings>,
) -> Value {
    inspect_with_orbit_age(first_report, second_report, margin_ns, assume_common_emission_rate,
        evidence_files, change_settings, None)
}

pub fn inspect_with_orbit_age(
    first_report: &[u8],
    second_report: &[u8],
    margin_ns: f64,
    assume_common_emission_rate: bool,
    evidence_files: Option<(&[u8], &[u8])>,
    change_settings: Option<ChangeSettings>,
    orbit_age_manifest: Option<&[u8]>,
) -> Value {
    let unavailable = |reason| {
        json!({
            "status":"unavailable", "reason":reason, "pairs":[], "matched_count":0, "timing_tracks":[],
            "pilot_difference_count":0, "calibrated_differential_range_rate_m_s":null,
            "calibrated_rf_difference_count":0,
            "conditional_rate_count":0,
            "receiver_timing_calibration":null,
            "elevation_profile":null, "closure_change_settings":null,
            "orbit_state_age":orbit_state_age::unavailable("requires_qualified_fixed_station_reports"),
            "orbit_geometry":orbit_geometry::unavailable("requires_qualified_fixed_station_reports"),
            "emission_timing":emission_timing::unavailable("requires_qualified_fixed_station_reports"),
            "emission_timing_changes":{"status":"unavailable","reason":"requires_qualified_fixed_station_reports","summary":null},
            "common_emission":{"status":"unavailable","reason":reason,"corroborated_closure":null,
                "receiver_timing_calibration":null},
            "receiver_position":null, "true_transmission_epoch":null
        })
    };
    if !margin_ns.is_finite() || margin_ns < 0.0 {
        return unavailable("invalid_pair_margin");
    }
    if change_settings.is_some_and(|settings| !settings.valid()) {
        return unavailable("invalid_closure_change_settings");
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
    let diagnostic = a.diagnostic || b.diagnostic;
    let evidence = evidence_files
        .map(|(manifest, artifact)| {
            serde_json::from_slice::<emission::Evidence>(manifest)
                .map(|evidence| (evidence, artifact))
                .map_err(|_| "invalid_common_emission_evidence")
        })
        .transpose();
    let verified = match &evidence {
        Ok(Some((evidence, artifact))) => evidence.verify(
            Some(artifact),
            [(a.digest, a.metadata_digest), (b.digest, b.metadata_digest)],
        ),
        other => Err(VerificationError {
            reason: other.as_ref().err().copied()
                .unwrap_or("common_emission_evidence_missing"),
            digest_verified: false,
        }),
    };
    let sample_bound = verified.as_ref().is_ok_and(|frames| frames.sample_bound());
    let can_corroborate = verified.is_ok() && (diagnostic || sample_bound);
    let report_digests = [first_report, second_report].map(crate::bits::sha256_hex);
    let orbit_age_evidence = orbit_age_manifest
        .ok_or("independently_timed_orbit_state_unavailable")
        .and_then(|bytes| orbit_state_age::Evidence::read(
            bytes, report_digests[0].as_deref(), report_digests[1].as_deref(),
        ));
    let mut orbit_age_profile = orbit_state_age::Profile::default();
    let mut orbit_geometry_profile = orbit_geometry::Profile::default();
    let mut emission_timing_profile = emission_timing::Profile::default();

    let keys: BTreeSet<_> = a.packets.keys().chain(b.packets.keys()).copied().collect();
    let mut pairs = Vec::new();
    let mut residuals = Vec::new();
    let mut corroborated_residuals = Vec::new();
    let mut sample_address_mismatch_pairs = 0;
    let mut receiver_timing_calibration = CalibrationCoverage::default();
    let mut corroborated_calibration = CalibrationCoverage::default();
    let mut elevations = diagnostics::ElevationProfile::default();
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
        let witness_match = residual
            .and_then(|_| sources.zip(verified.as_ref().ok()))
            .map(|((first, second), frames)| {
                frames.compare_pair(key, [first, second].map(Address::from_packet))
            });
        sample_address_mismatch_pairs +=
            usize::from(witness_match == Some(PairMatch::SampleAddressMismatch));
        let corroborated = witness_match
            .filter(|_| can_corroborate)
            .map(|result| result.agrees(diagnostic));
        let (orbit_age, orbit_age_detail) = match (details, orbit_age_evidence.as_ref()) {
            (Some(_), Ok(evidence)) => match evidence.assess(key, corroborated) {
                Ok((age, detail)) => (Some(age), Some(detail)),
                Err(reason) => (None, Some(orbit_state_age::unavailable(reason))),
            },
            _ => (None, None),
        };
        let (orbit_geometry, orbit_geometry_detail) = match (details, orbit_age_evidence.as_ref()) {
            (Some(pair), Ok(evidence)) => match evidence.compare_orbits(key, corroborated, pair, [a.site_ecef, b.site_ecef]) {
                Ok((geometry, detail)) => (Some(geometry), Some(detail)),
                Err(reason) => (None, Some(orbit_geometry::unavailable(reason))),
            },
            _ => (None, None),
        };
        let (emission_timing, emission_timing_detail) = match (details, orbit_age_evidence.as_ref()) {
            (Some(pair), Ok(evidence)) => match evidence.compare_emission_time(key, corroborated, pair, orbit_geometry) {
                Ok((timing, detail)) => (Some(timing), Some(detail)),
                Err(reason) => (None, Some(emission_timing::unavailable(reason))),
            },
            _ => (None, None),
        };
        if orbit_age_evidence.is_ok() {
            orbit_age_profile.observe(corroborated, orbit_age);
            orbit_geometry_profile.observe(corroborated, orbit_geometry);
            emission_timing_profile.observe(corroborated, emission_timing.as_ref());
        }
        if corroborated == Some(true) {
            corroborated_residuals.extend(residual);
        }
        if let Some(pair) = details {
            elevations.observe(&pair.elevation, pair.observed_ns - pair.expected_ns, corroborated == Some(true));
            receiver_timing_calibration.observe(pair);
            if corroborated == Some(true) {
                corroborated_calibration.observe(pair);
            }
        }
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
            "vacuum_elevation":details.map(|pair| &pair.elevation),
            "observed_difference_ns":details.map(|m| m.observed_ns),
            "geometric_difference_ns":details.map(|m| m.expected_ns),
            "arrival_guard_ns":details.map(|m| m.arrival_guard_ns),
            "closure_ns":residual,
            "closure_equivalent_m":residual.map(|r| r * 1e-9 * C),
            "receiver_timing_calibration":details.map(|pair| json!({
                "reference":pair.calibration[0], "second":pair.calibration[1],
                "declared_phase_centre_path_bounds_ns":pair.antenna_bounds_ns,
            })),
            "corroborated_by_supplied_evidence":corroborated,
            "common_emission_reason":(witness_match == Some(PairMatch::SampleAddressMismatch))
                .then_some("common_emission_sample_address_mismatch"),
            "orbit_state_age":orbit_age_detail,
            "orbit_geometry":orbit_geometry_detail,
            "emission_timing":emission_timing_detail,
            "emission_timing_change":null,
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
                corroborated,
                orbit_age,
                orbit_geometry,
                emission_timing,
            });
        }
    }
    let mut all_emission_changes = emission_changes::Profile::default();
    let timing_tracks = timing_diagnostics(&mut pairs, tracks, change_settings,
        orbit_age_evidence.as_ref().ok(), &mut all_emission_changes);
    let n = residuals.len();
    let ok = n > 0;
    let corroborated = closure_statistics(corroborated_residuals);
    let elevation_profile = ok.then(|| elevations.report(can_corroborate));
    let evidence_reason = match &verified {
        Err(error) => Some(error.reason),
        Ok(_) if !can_corroborate => Some("common_emission_sample_binding_required"),
        Ok(_) if corroborated.is_null() && sample_address_mismatch_pairs > 0 => {
            Some("common_emission_sample_address_mismatch")
        }
        Ok(_) if corroborated.is_null() => Some("no_corroborated_timing_pair"),
        Ok(_) => None,
    };
    let evidence = evidence.as_ref().ok().and_then(|files| files.as_ref())
        .map(|(evidence, _)| evidence);
    json!({
        "schema":"leopnt.ku-station-pair/v1",
        "status":if ok { "differential_check_available" } else { "unavailable" },
        "reason":(!ok).then_some("no_unique_qualified_broadcast_pair"),
        "diagnostic":diagnostic,
        "reference":{"dataset_sha512":a.digest, "metadata_sha256":a.metadata_digest,
            "report_sha256":report_digests[0], "survey_source":a.survey_source},
        "second_station":{"dataset_sha512":b.digest, "metadata_sha256":b.metadata_digest,
            "report_sha256":report_digests[1], "survey_source":b.survey_source},
        "baseline_m":baseline,
        "additional_association_margin_ns":margin_ns,
        "matched_count":n,
        "closure_mean_ns":ok.then(|| residuals.iter().sum::<f64>() / n as f64),
        "closure_rms_ns":ok.then(|| (residuals.iter().map(|r| r*r).sum::<f64>() / n as f64).sqrt()),
        "receiver_timing_calibration":ok.then_some(receiver_timing_calibration),
        "elevation_profile":elevation_profile,
        "closure_change_settings":change_settings,
        "orbit_geometry":match orbit_age_evidence.as_ref() {
            Ok(_) => orbit_geometry_profile.report(),
            Err(reason) => orbit_geometry::unavailable(reason),
        },
        "emission_timing":match orbit_age_evidence.as_ref() {
            Ok(_) => emission_timing_profile.report(),
            Err(reason) => emission_timing::unavailable(reason),
        },
        "emission_timing_changes":match orbit_age_evidence.as_ref().map_err(|reason| *reason)
            .and_then(|evidence| evidence.emission_change_settings) {
                Ok(settings) => json!({"status":if all_emission_changes.has_estimates() {"available"} else {"unavailable"},
                    "reason":(!all_emission_changes.has_estimates()).then_some("no_comparable_emission_offset_intervals"),
                    "provenance":"derived",
                    "settings":settings,"summary":all_emission_changes.report(settings)}),
                Err(reason) => json!({"status":"unavailable","reason":reason,"summary":null}),
        },
        "orbit_state_age":match orbit_age_evidence {
            Ok(evidence) => evidence.report(orbit_age_profile),
            Err(reason) => orbit_state_age::unavailable(reason),
        },
        "common_emission":{
            "status":if evidence_reason.is_none() {"available"} else {"unavailable"},
            "reason":evidence_reason,
            "artifact_verified":verified.as_ref().map_or_else(|error| error.digest_verified, |_| true),
            "artifact_scope":verified.as_ref().ok().map(|frames| frames.scope()),
            "sample_address_mismatch_pairs":sample_bound.then_some(sample_address_mismatch_pairs),
            "source":evidence.map(|evidence| &evidence.source),
            "evidence_sha256":evidence.map(|evidence| &evidence.evidence_sha256),
            "corroborated_closure":corroborated,
            "receiver_timing_calibration":(corroborated_calibration.pair_count > 0).then_some(corroborated_calibration),
        },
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
            "derived":"allocation digest, elevations, baseline, arrival intervals, geometry, closure changes and interval slopes, calibration evidence coverage, common pilot slots, frequency differences, optional orbit state age, independent orbit geometry, independent RF-marker epoch comparison, and shared-emission rate comparison",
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
    fn audits_orbit_state_age_only_for_bound_timing_and_corroborated_emissions() {
        let (a, b) = reports(25.0);
        let first = serde_json::to_vec(&a).unwrap();
        let second = serde_json::to_vec(&b).unwrap();
        let frames: Vec<_> = a["ku_fixed_site"]["packets"].as_array().unwrap().iter().map(|packet| json!({
            "allocation_sha256":packet["allocation_sha256"],"fleet_number":packet["fleet_number"],
            "frame_counter":packet["frame_counter"],"message_gps_ns":packet["message_gps_ns"],
        })).collect();
        let witness = b"synthetic\0shared\0emission";
        let witness_manifest = serde_json::to_vec(&json!({
            "source":"synthetic emission witness", "evidence_sha256":crate::bits::sha256_hex(witness),
            "reference_dataset_sha512":a["dataset_sha512"], "rover_dataset_sha512":b["dataset_sha512"],
            "frames":frames,
        })).unwrap();
        let stamp = |ns: u64, fraction_ns| json!({"gps_ns":ns.to_string(),"fraction_ns":fraction_ns});
        let chronology: Vec<_> = frames.iter().zip([200_000_000, 300_000_000, 600_000_000])
            .map(|(broadcast, age_ns)| {
                let emission = counter(&broadcast["message_gps_ns"]).unwrap() + 1_000;
                json!({"broadcast":broadcast,"orbit_product_id":"synthetic orbit solution with independent epochs",
                    "orbit_state_epoch":stamp(emission - age_ns, 0.25),
                    "physical_emission_epoch":stamp(emission, 0.75),
                    "relative_epoch_error_bound_ns":1.0})
            }).collect();
        let mut manifest = json!({
            "schema":"leopnt.ku-orbit-state-age/v1","reference_report_sha256":crate::bits::sha256_hex(&first),
            "second_report_sha256":crate::bits::sha256_hex(&second),
            "orbit_epoch_source":"synthetic orbit state epoch fixture","emission_epoch_source":"synthetic RF epoch witness",
            "maximum_age_s":0.3,"frames":chronology,
        });
        let run = |age: &Value, has_witness: bool| {
            let bytes = serde_json::to_vec(age).unwrap();
            inspect_with_orbit_age(&first, &second, 0.0, false,
                has_witness.then_some((witness_manifest.as_slice(), witness.as_slice())), None, Some(&bytes))
        };
        let baseline = inspect_with_emission_evidence(&first, &second, 0.0, false,
            Some((&witness_manifest, witness)));
        let audited = run(&manifest, true);
        assert_eq!(audited["orbit_state_age"]["status"], "available");
        let summary = &audited["orbit_state_age"]["summary"];
        assert_eq!(summary["scored_pairs"], 3);
        assert_eq!(summary["age_limit_counts"], json!({"within_limit":1,"above_limit":1,"indeterminate":1}));
        assert_eq!(summary["scored_pairs"], audited["timing_tracks"][0]["orbit_state_age"]["scored_pairs"]);
        assert!((summary["p95_age_s"].as_f64().unwrap() - 0.6000000005).abs() < 1e-13);
        assert!((summary["maximum_upper_age_s"].as_f64().unwrap() - 0.6000000015).abs() < 1e-13);
        assert_eq!(audited["pairs"][0]["orbit_state_age"]["limit_outcome"], "within_limit");
        assert_eq!(audited["pairs"][1]["orbit_state_age"]["limit_outcome"], "indeterminate");
        assert_eq!(audited["pairs"][2]["orbit_state_age"]["limit_outcome"], "above_limit");
        assert_eq!(audited["common_emission"], baseline["common_emission"]);
        assert_eq!(audited["closure_rms_ns"], baseline["closure_rms_ns"]);

        let no_witness = run(&manifest, false);
        assert_eq!(no_witness["orbit_state_age"]["summary"]["scored_pairs"], 0);
        assert_eq!(no_witness["pairs"][0]["orbit_state_age"]["reason"], "orbit_state_age_requires_verified_common_emission");
        let second_emission = counter(&manifest["frames"][1]["physical_emission_epoch"]["gps_ns"]).unwrap();
        manifest["frames"][1]["orbit_state_epoch"] = stamp(second_emission, 0.25);
        let third_emission = counter(&manifest["frames"][2]["physical_emission_epoch"]["gps_ns"]).unwrap();
        manifest["frames"][2]["orbit_state_epoch"] = stamp(third_emission + 5, 0.25);
        let partial = run(&manifest, true);
        assert_eq!(partial["orbit_state_age"]["status"], "partial");
        assert_eq!(partial["orbit_state_age"]["summary"]["scored_pairs"], 1);
        assert_eq!(partial["pairs"][1]["orbit_state_age"]["reason"], "orbit_state_and_emission_order_uncertain");
        assert_eq!(partial["pairs"][2]["orbit_state_age"]["reason"], "orbit_state_epoch_after_emission");
        assert!(partial["pairs"][2]["orbit_state_age"]["age_s"].is_null());

        manifest["reference_report_sha256"] = json!("0".repeat(64));
        let mismatch = run(&manifest, true);
        assert_eq!(mismatch["orbit_state_age"]["reason"], "orbit_state_age_report_digest_mismatch");
        assert_eq!(mismatch["pairs"], baseline["pairs"]);
    }

    #[test]
    fn compares_independent_orbits_on_the_same_closure_pairs_and_bounds_the_gain() {
        let (mut a, mut b) = reports(25.0);
        let mut broadcasts = Vec::new();
        let mut orbit_frames = Vec::new();
        for i in 0..3 {
            let reference = &mut a["ku_fixed_site"]["packets"][i];
            let second = &mut b["ku_fixed_site"]["packets"][i];
            let truth = vector(&reference["satellite_ecef_m"]).unwrap();
            let broadcast = json!({
                "allocation_sha256":reference["allocation_sha256"],"fleet_number":reference["fleet_number"],
                "frame_counter":reference["frame_counter"],"message_gps_ns":reference["message_gps_ns"],
            });
            broadcasts.push(broadcast.clone());
            let emission_gps_ns = counter(&reference["message_gps_ns"]).unwrap() + 7_000;
            let epoch = json!({"gps_ns":emission_gps_ns.to_string(),"fraction_ns":0.125});
            orbit_frames.push(json!({
                "broadcast":broadcast,"orbit_product_id":"synthetic state-age input",
                "orbit_state_epoch":{"gps_ns":(emission_gps_ns - 100_000_000).to_string(),"fraction_ns":0.125},
                "physical_emission_epoch":epoch,"relative_epoch_error_bound_ns":1.0,
                "orbit_position":{"source":"analytical independent orbit fixture", "coordinate_frame":"WGS84_ECEF",
                    "broadcast_position_epoch":epoch,"independent_position_epoch":epoch,
                    "independent_ecef_m":truth,"position_error_bound_m":1.0},
            }));
            let perturbed = json!([truth[0], truth[1] + 10_000.0, truth[2]]);
            reference["satellite_ecef_m"] = perturbed.clone();
            second["satellite_ecef_m"] = perturbed;
        }
        let first = serde_json::to_vec(&a).unwrap();
        let second = serde_json::to_vec(&b).unwrap();
        let witness = b"synthetic common emission with known positions";
        let witness_manifest = serde_json::to_vec(&json!({
            "source":"synthetic emission witness", "evidence_sha256":crate::bits::sha256_hex(witness),
            "reference_dataset_sha512":a["dataset_sha512"], "rover_dataset_sha512":b["dataset_sha512"],
            "frames":broadcasts,
        })).unwrap();
        let mut manifest = json!({
            "schema":"leopnt.ku-orbit-state-age/v1","reference_report_sha256":crate::bits::sha256_hex(&first),
            "second_report_sha256":crate::bits::sha256_hex(&second),
            "orbit_epoch_source":"synthetic orbit state epoch","emission_epoch_source":"synthetic RF epoch",
            "frames":orbit_frames,
        });
        let run = |input: &Value| {
            let bytes = serde_json::to_vec(input).unwrap();
            inspect_with_orbit_age(&first, &second, 0.0, false,
                Some((&witness_manifest, witness)), None, Some(&bytes))
        };
        let baseline = inspect_with_emission_evidence(&first, &second, 0.0, false,
            Some((&witness_manifest, witness)));
        let result = run(&manifest);
        let geometry = &result["orbit_geometry"];
        assert_eq!(geometry["status"], "available");
        assert_eq!(geometry["scored_pairs"], 3);
        let closure = &geometry["paired_closure"];
        assert_eq!(closure["outcome"], "reduced_within_declared_orbit_bound");
        assert!((closure["broadcast_abs_p95_m"].as_f64().unwrap() - 74.356064).abs() < 1e-5);
        let expected = 25.0 * 1e-9 * C;
        assert!((closure["independent_orbit_abs_p95_m"].as_f64().unwrap() - expected).abs() < 1e-6);
        let comparison = &result["pairs"][0]["orbit_geometry"]["comparison"];
        assert_eq!(comparison["broadcast_minus_independent_ecef_m"], json!([0.0, 10_000.0, 0.0]));
        assert!(comparison["differential_geometry_error_bound_m"].as_f64().unwrap() > 2.0);
        assert_eq!(result["common_emission"], baseline["common_emission"]);
        assert_eq!(result["closure_rms_ns"], baseline["closure_rms_ns"]);
        assert_eq!(result["timing_tracks"][0]["orbit_geometry"], *geometry);

        for frame in manifest["frames"].as_array_mut().unwrap() {
            frame["orbit_position"]["position_error_bound_m"] = json!(100.0);
        }
        let unresolved = run(&manifest);
        assert_eq!(unresolved["orbit_geometry"]["paired_closure"]["outcome"], "unresolved_within_declared_orbit_bound");
        assert_eq!(unresolved["orbit_geometry"]["paired_closure"]["independent_orbit_abs_p95_m"], closure["independent_orbit_abs_p95_m"]);

        manifest["frames"][1]["orbit_position"]["coordinate_frame"] = json!("GCRF");
        manifest["frames"][2]["orbit_position"]["independent_position_epoch"]["fraction_ns"] = json!(0.126);
        let incomplete = run(&manifest);
        assert_eq!(incomplete["orbit_geometry"]["status"], "partial");
        assert_eq!(incomplete["orbit_geometry"]["scored_pairs"], 1);
        assert_eq!(incomplete["pairs"][1]["orbit_geometry"]["reason"], "independent_orbit_position_frame_mismatch");
        assert_eq!(incomplete["pairs"][2]["orbit_geometry"]["reason"], "orbit_positions_must_share_physical_emission_epoch");
        assert_eq!(incomplete["orbit_state_age"]["summary"], result["orbit_state_age"]["summary"]);
    }

    #[test]
    fn separates_independent_pss_emission_epoch_from_the_two_station_residuals() {
        let (a, b) = reports(25.0);
        let first = serde_json::to_vec(&a).unwrap();
        let second = serde_json::to_vec(&b).unwrap();
        let mut broadcasts = Vec::new();
        let mut frames = Vec::new();
        for (packet, bias_ns) in a["ku_fixed_site"]["packets"].as_array().unwrap().iter()
            .zip([300_000, -160_000, 90_000])
        {
            let broadcast = json!({
                "allocation_sha256":packet["allocation_sha256"],"fleet_number":packet["fleet_number"],
                "frame_counter":packet["frame_counter"],"message_gps_ns":packet["message_gps_ns"],
            });
            let emission_ns = counter(&broadcast["message_gps_ns"]).unwrap().checked_add_signed(bias_ns).unwrap();
            let emission = json!({"gps_ns":emission_ns.to_string(),"fraction_ns":0.25});
            frames.push(json!({
                "broadcast":broadcast,"orbit_product_id":"synthetic orbit timing fixture",
                "orbit_state_epoch":{"gps_ns":(emission_ns - 100_000_000).to_string(),"fraction_ns":0.25},
                "physical_emission_epoch":emission,"relative_epoch_error_bound_ns":1.0,
                "emission_timing":{"marker_reference":"matched_pss_timing_marker","continuity_id":"synthetic clock segment",
                    "uncertainty_source":"synthetic fixture limits",
                    "physical_minus_message_bound_ns":2.0,"arrival_minus_emission_bound_ns":[5.0, 5.0]},
                "orbit_position":{"source":"synthetic independent orbit", "coordinate_frame":"WGS84_ECEF",
                    "broadcast_position_epoch":emission,"independent_position_epoch":emission,
                    "independent_ecef_m":packet["satellite_ecef_m"],"position_error_bound_m":0.30},
            }));
            broadcasts.push(broadcast);
        }
        frames[1]["emission_timing"] = json!({"marker_reference":"matched_pss_timing_marker","continuity_id":"synthetic clock segment"});
        frames[2]["emission_timing"]["arrival_minus_emission_bound_ns"][1] = json!(5_000_000.0);
        let witness = b"synthetic PSS marker witness";
        let witness_manifest = serde_json::to_vec(&json!({
            "source":"synthetic same-emission evidence", "evidence_sha256":crate::bits::sha256_hex(witness),
            "reference_dataset_sha512":a["dataset_sha512"], "rover_dataset_sha512":b["dataset_sha512"],
            "frames":broadcasts,
        })).unwrap();
        let mut manifest = json!({
            "schema":"leopnt.ku-orbit-state-age/v1","reference_report_sha256":crate::bits::sha256_hex(&first),
            "second_report_sha256":crate::bits::sha256_hex(&second),
            "orbit_epoch_source":"synthetic orbital epoch","emission_epoch_source":"synthetic PSS hardware time",
            "emission_timing_changes":{"maximum_interval_s":0.3,"alert_absolute_offset_change_ns":25.0},
            "frames":frames,
        });
        let run = |input: &Value, verified: bool| {
            let bytes = serde_json::to_vec(input).unwrap();
            inspect_with_orbit_age(&first, &second, 0.0, false,
                verified.then_some((witness_manifest.as_slice(), witness.as_slice())), None, Some(&bytes))
        };
        let result = run(&manifest, true);
        let summary = &result["emission_timing"];
        assert_eq!(summary["scored_pairs"], 3);
        assert_eq!(summary["pairs_with_offset_interval"], 2);
        assert_eq!(summary["physical_minus_message_median_ns"], 90_000.25);
        assert_eq!(summary["physical_minus_message_abs_p95_ns"], 300_000.25);
        assert_eq!(summary["station_vacuum_closure"]["reference"]["paired_frames"], 3);
        assert_eq!(summary["station_vacuum_closure"]["second_station"]["paired_frames"], 2);
        assert_eq!(result["timing_tracks"][0]["emission_timing"], *summary);
        let changes = &result["emission_timing_changes"]["summary"];
        assert_eq!(changes["reported_intervals"], 2);
        assert_eq!(changes["bounded_intervals"], 0);
        assert_eq!(changes["alert_counts"]["unavailable_without_bounds"], 2);
        assert_eq!(result["pairs"][1]["emission_timing_change"]["interval_assessment"]["offset_change_ns"], -460000.0);
        let mut interrupted = manifest.clone();
        interrupted["frames"][1]["emission_timing"] = Value::Null;
        let interrupted = run(&interrupted, true);
        assert_eq!(interrupted["emission_timing"]["scored_pairs"], 2);
        let changes = &interrupted["emission_timing_changes"]["summary"];
        assert_eq!(changes["reported_intervals"], 0);
        assert_eq!(changes["rejection_counts"]["adjacent_emission_timing_missing"], 2);

        let timing = &result["pairs"][0]["emission_timing"];
        assert_eq!(timing["physical_minus_message_interval_ns"], json!([299_998.25, 300_002.25]));
        let closures = &timing["station_vacuum_closure"];
        for (station, expected) in [("reference", -0.25), ("second_station", 24.75)] {
            let raw = closures[station]["decoded_stamp_vacuum_residual_ns"].as_f64().unwrap();
            let shifted = closures[station]["independent_emission_broadcast_geometry_residual_ns"].as_f64().unwrap();
            let full = closures[station]["independent_emission_and_orbit_residual_ns"].as_f64().unwrap();
            assert!((raw - shifted - 300_000.25).abs() < 1e-7);
            assert!((full - expected).abs() < 1e-7);
            let bounds = closures[station]["independent_emission_and_orbit_residual_interval_ns"].as_array().unwrap();
            assert!(bounds[0].as_f64().unwrap() < expected - 6.0 && bounds[1].as_f64().unwrap() > expected + 6.0);
        }
        let second_timing = &result["pairs"][1]["emission_timing"];
        assert_eq!(second_timing["physical_minus_message_ns"], -159_999.75);
        assert!(second_timing["physical_minus_message_interval_ns"].is_null());
        assert_eq!(second_timing["station_vacuum_closure"]["reference"]["interval_reason"],
            "independent_arrival_to_emission_time_bound_missing");
        let last = &result["pairs"][2]["emission_timing"]["station_vacuum_closure"]["second_station"];
        assert_eq!(last["reason"], "emission_arrival_order_uncertain");
        assert!(last["independent_emission_and_orbit_residual_ns"].is_null());
        assert!((result["closure_rms_ns"].as_f64().unwrap() - 25.0).abs() < 1e-7);

        manifest["frames"][0]["emission_timing"]["marker_reference"] = json!("undocumented_marker");
        manifest["frames"][2]["physical_emission_epoch"]["gps_ns"] = json!((BASE + 800_000_000).to_string());
        let rejected = run(&manifest, true);
        assert_eq!(rejected["emission_timing"]["scored_pairs"], 1);
        assert_eq!(rejected["pairs"][0]["emission_timing"]["reason"], "emission_timing_marker_mismatch");
        assert_eq!(rejected["pairs"][2]["emission_timing"]["reason"], "physical_emission_not_before_arrival");
        assert_eq!(rejected["common_emission"], result["common_emission"]);
        let uncorroborated = run(&manifest, false);
        assert_eq!(uncorroborated["emission_timing"]["scored_pairs"], 0);
        assert_eq!(uncorroborated["pairs"][0]["emission_timing"]["reason"], "emission_timing_requires_verified_common_emission");
    }

    #[test]
    fn restricts_fixed_station_closure_to_capture_bound_physical_emission_evidence() {
        let (mut a, mut b) = reports(25.0);
        let last_arrival =
            &mut b["ku_fixed_site"]["packets"][2]["absolute"]["phase_centre_arrival"];
        *last_arrival = Time::from_json(last_arrival)
            .unwrap()
            .apply(12.0)
            .unwrap()
            .as_json();
        let audit = |maximum| json!({
            "capture_segment_start":"0","channel_index":0,
            "adc_pick":{"original_stream_index":"250","fractional_sample":0.25},
            "pps":{"evidence_sha256":"e".repeat(64),"clock_id":"synthetic clock","source":"synthetic PPS",
                "adc_tick_bracket":["100","500"],"rate_hz":250_000_000.0,"declared_latch_bound_ns":1.0,
                "holdout":{"count":2,"maximum_absolute_residual_ns":2.0,"acceptance_limit_ns":10.0}},
            "rf":{"source":"synthetic loopback","reference_plane":"test input",
                "nominal_center_frequency_hz":11_700_000_000.0,"adc_tick_bracket":["200","350"],
                "fractional_tick_bracket":[0.0,0.0],"declared_fixture_bound_ns":1.0,
                "holdout":{"count":2,"maximum_absolute_residual_ns":maximum,"acceptance_limit_ns":10.0}},
        });
        let mark = |station: &mut Value, index: usize, maximum| {
            let absolute = &mut station["ku_fixed_site"]["packets"][index]["absolute"];
            absolute["reference_plane"] = json!("test input");
            absolute["receiver_timing_calibration"] = audit(maximum);
        };
        mark(&mut a, 0, 3.0);
        mark(&mut b, 0, 4.0);
        mark(&mut a, 1, 5.0);
        mark(&mut b, 1, 6.0);
        mark(&mut b, 2, 7.0);
        b["ku_fixed_site"]["packets"][1]["absolute"]["receiver_timing_calibration"]["rf"]["nominal_center_frequency_hz"] = json!(11_710_000_000.0);
        let artifact = b"synthetic\0independent event witness";
        let frames = [0usize, 1].map(|index| {
            let packet = &a["ku_fixed_site"]["packets"][index];
            json!({
                "allocation_sha256":packet["allocation_sha256"].as_str().unwrap().to_ascii_uppercase(),
                "fleet_number":packet["fleet_number"],"frame_counter":packet["frame_counter"],
                "message_gps_ns":packet["message_gps_ns"],
            })
        });
        let mut manifest = json!({
            "source":"synthetic independent witness",
            "evidence_sha256":crate::bits::sha256_hex(artifact),
            "reference_dataset_sha512":a["dataset_sha512"],
            "rover_dataset_sha512":b["dataset_sha512"],
            "frames":frames,
        });
        let check = |manifest: &Value, bytes: &[u8]| {
            inspect_with_emission_evidence(
                &serde_json::to_vec(&a).unwrap(),
                &serde_json::to_vec(&b).unwrap(),
                0.0,
                false,
                Some((&serde_json::to_vec(manifest).unwrap(), bytes)),
            )
        };
        let result = check(&manifest, artifact);
        assert_eq!(result["matched_count"], 3);
        assert_eq!(result["common_emission"]["artifact_verified"], true);
        let candidates = &result["receiver_timing_calibration"];
        assert_eq!(candidates["pair_count"], 3);
        assert_eq!(candidates["both_stations_pps_and_rf_count"], 1);
        assert_eq!(candidates["second"]["pps_count"], 3);
        assert_eq!(candidates["second"]["rf_count"], 2);
        assert_eq!(candidates["second"]["maximum_observed_rf_holdout_residual_ns"], 7.0);
        let verified = &result["common_emission"]["receiver_timing_calibration"];
        assert_eq!(verified["pair_count"], 2);
        assert_eq!(verified["both_stations_pps_and_rf_count"], 1);
        assert_eq!(verified["second"]["maximum_observed_rf_holdout_residual_ns"], 4.0);
        assert_eq!(result["timing_tracks"][0]["corroborated_receiver_timing_calibration"], *verified);
        assert!(result["pairs"][1]["receiver_timing_calibration"]["second"]["rf"].is_null());
        let mut wrong_path = b.clone();
        wrong_path["ku_fixed_site"]["packets"][0]["absolute"]["receiver_timing_calibration"]["channel_index"] = json!(1);
        wrong_path["ku_fixed_site"]["packets"][2]["absolute"]["receiver_timing_calibration"]["adc_pick"]["original_stream_index"] = json!("400");
        let invalid = run(&a, &wrong_path);
        assert_eq!(invalid["matched_count"], 3);
        assert!(invalid["pairs"][0]["receiver_timing_calibration"]["second"]["pps"].is_null());
        assert!(invalid["pairs"][0]["receiver_timing_calibration"]["second"]["rf"].is_null());
        assert!(invalid["pairs"][2]["receiver_timing_calibration"]["second"]["pps"].is_object());
        assert!(invalid["pairs"][2]["receiver_timing_calibration"]["second"]["rf"].is_null());
        assert_eq!(
            result["common_emission"]["corroborated_closure"]["count"],
            2
        );
        let p95 = result["common_emission"]["corroborated_closure"]["abs_p95_ns"]
            .as_f64()
            .unwrap();
        assert!((p95 - 25.0).abs() < 1e-7);
        assert!(result["closure_rms_ns"].as_f64().unwrap() > p95);
        assert_eq!(
            result["timing_tracks"][0]["corroborated_adjacent_change_count"],
            1
        );
        assert_eq!(
            result["pairs"][1]["timing_change"]["corroborated_by_supplied_evidence"],
            true
        );
        assert_eq!(
            result["pairs"][2]["timing_change"]["corroborated_by_supplied_evidence"],
            false
        );
        let bad_artifact = check(&manifest, b"changed bytes");
        assert_eq!(bad_artifact["matched_count"], 3);
        assert_eq!(
            bad_artifact["common_emission"]["reason"],
            "common_emission_artifact_digest_mismatch"
        );
        assert!(bad_artifact["common_emission"]["corroborated_closure"].is_null());
        assert!(bad_artifact["common_emission"]["receiver_timing_calibration"].is_null());
        assert!(bad_artifact["pairs"][0]["corroborated_by_supplied_evidence"].is_null());
        let candidate_only = run(&a, &b);
        assert_eq!(
            candidate_only["common_emission"]["reason"],
            "common_emission_evidence_missing"
        );
        assert!(candidate_only["common_emission"]["corroborated_closure"].is_null());
        manifest["rover_dataset_sha512"] = a["dataset_sha512"].clone();
        assert_eq!(
            check(&manifest, artifact)["common_emission"]["reason"],
            "invalid_common_emission_evidence"
        );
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
