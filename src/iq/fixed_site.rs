//! Independent fixed-site timing check. A decoded Code 5 epoch is a tested
//! hypothesis for transmission, never an input certified as an emission time.

use super::{
    carrier::{calibration, PilotCarrier},
    phase_centre::{self, Arrivals, Corrections, InputPath, PacketKey, TimingCalibration},
    pps::{counter, digest_matches, peak_fraction},
};
use crate::{
    doppler::SPEED_OF_LIGHT_M_S as C,
    geodesy::{geodetic_to_ecef, Geodetic},
    simulation::propagation::{rotate_to_receive, stationary_range},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    schema: String,
    #[serde(default)]
    diagnostic: bool,
    dataset_sha512: String,
    metadata_sha256: String,
    survey_source: String,
    latitude_deg: f64,
    longitude_deg: f64,
    ellipsoid_height_m: f64,
    survey_bound_m: f64,
    sample_start: String,
    sample_end_exclusive: String,
    #[serde(default)]
    antenna_paths: Vec<InputPath>,
    #[serde(default)]
    rf_frequency_paths: Vec<calibration::Input>,
}

#[derive(Serialize)]
struct Absolute<'a> {
    phase_centre_arrival: Value,
    message_to_phase_centre_ns: f64,
    closure_ns: f64,
    closure_equivalent_m: f64,
    reference_plane: &'a str,
    phase_centre_to_rf_delay_ns: f64,
    declared_phase_centre_delay_bound_ns: f64,
    correction_source: &'a str,
    receiver_timing_calibration: TimingCalibration,
}

#[derive(Serialize)]
struct Relative {
    reference_storage_index: String,
    receive_interval_ns: f64,
    message_interval_ns: f64,
    geometry_interval_ns: f64,
    residual_ns: f64,
    residual_equivalent_m: f64,
    clock_model: &'static str,
}

struct Observed<'a> {
    allocation: &'a str,
    segment: u64,
    channel: u64,
    fleet: u64,
    sample: u64,
    fractional: f64,
    message: u64,
    vacuum_m: f64,
    elevation_deg: f64,
}

impl Observed<'_> {
    fn key(&self) -> PacketKey<'_> {
        (self.segment, self.channel, self.sample, self.allocation)
    }

    fn relative(&self, reference: &Self, rate: f64, calibrated: bool) -> Option<Relative> {
        let delta = self.sample.checked_sub(reference.sample)? as f64 + self.fractional
            - reference.fractional;
        if delta <= 0.0 {
            return None;
        }
        let receive = delta * 1e9 / rate;
        let message = (i128::from(self.message) - i128::from(reference.message)) as f64;
        let geometry = (self.vacuum_m - reference.vacuum_m) / C * 1e9;
        let residual = receive - message - geometry;
        residual.is_finite().then(|| Relative {
            reference_storage_index: reference.sample.to_string(),
            receive_interval_ns: receive,
            message_interval_ns: message,
            geometry_interval_ns: geometry,
            residual_ns: residual,
            residual_equivalent_m: residual * 1e-9 * C,
            clock_model: if calibrated {
                "pps_rate"
            } else {
                "nominal_sample_rate"
            },
        })
    }
}

fn observe<'a>(
    window: &Value,
    record: &'a Value,
    bounds: std::ops::Range<u64>,
    receiver: [f64; 3],
    up: [f64; 3],
) -> Result<Observed<'a>, &'static str> {
    let allocation = record["allocation_sha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("verified_allocation_missing")?;
    let segment = counter(&window["capture_segment_sample_start"])
        .ok_or("fixed_site_capture_segment_missing")?;
    let sample =
        counter(&record["pss_sample"]["storage_index"]).ok_or("missing_pss_storage_index")?;
    if !bounds.contains(&sample) {
        return Err("outside_fixed_site_sample_interval");
    }
    let fractional =
        peak_fraction(window, record, sample).ok_or("missing_consistent_pss_fraction")?;
    let channel = record["channel_index"]
        .as_u64()
        .ok_or("fixed_site_adc_lane_missing")?;
    let fleet = record["fleet_number"]
        .as_u64()
        .ok_or("fixed_site_fleet_missing")?;
    let message = counter(&record["decoded_gps_ns"]).ok_or("fixed_site_code5_time_missing")?;
    let satellite: [f64; 3] = serde_json::from_value(record["satellite_position_ecef_m"].clone())
        .map_err(|_| "fixed_site_code5_position_missing")?;
    let (range, _) =
        stationary_range(satellite, receiver, true).ok_or("fixed_site_invalid_geometry")?;
    let rotated = rotate_to_receive(satellite, range / C);
    let vertical = up
        .into_iter()
        .enumerate()
        .map(|(i, x)| x * (rotated[i] - receiver[i]))
        .sum::<f64>();
    Ok(Observed {
        allocation,
        segment,
        channel,
        fleet,
        sample,
        fractional,
        message,
        vacuum_m: range,
        elevation_deg: (vertical / range).clamp(-1.0, 1.0).asin().to_degrees(),
    })
}

fn absolute<'a>(
    observation: &Observed<'_>,
    paths: &'a Corrections,
    arrivals: &Arrivals<'_>,
    center_hz: Option<f64>,
    original_stream_index: Option<u64>,
) -> Result<Absolute<'a>, &'static str> {
    let (phase_centre, correction) = arrivals.antenna_time(observation.key(), paths)?;
    let interval = phase_centre.since_epoch_ns(observation.message);
    let residual = interval - observation.vacuum_m / C * 1e9;
    if !residual.is_finite() {
        return Err("fixed_site_invalid_timing");
    }
    Ok(Absolute {
        phase_centre_arrival: phase_centre.as_json(),
        message_to_phase_centre_ns: interval,
        closure_ns: residual,
        closure_equivalent_m: residual * 1e-9 * C,
        reference_plane: &correction.rf_reference_plane,
        phase_centre_to_rf_delay_ns: correction.phase_centre_to_rf_delay_ns,
        declared_phase_centre_delay_bound_ns: correction.delay_bound_ns,
        correction_source: &correction.source,
        receiver_timing_calibration: arrivals.timing_calibration(
            observation.key(), &correction.rf_reference_plane, center_hz,
            original_stream_index.map(|tick| (tick, observation.fractional)),
        ),
    })
}

fn stats(values: &[f64]) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let n = values.len() as f64;
    json!({
        "count":values.len(),
        "mean_ns":values.iter().sum::<f64>() / n,
        "rms_ns":(values.iter().map(|x| x.powi(2)).sum::<f64>() / n).sqrt(),
        "max_abs_ns":values.iter().map(|x| x.abs()).fold(0.0, f64::max),
    })
}

pub fn inspect(bytes: &[u8], dataset: &Value, windows: &[Value], pps: &Value) -> Value {
    let unavailable = |reason: &str| {
        json!({
            "status":"unavailable", "reason":reason, "packets":[],
            "receiver_position":null, "measured_pseudoranges":null
        })
    };
    if dataset["event"] != "dataset_end" || dataset["diagnostic"] == true {
        return unavailable("requires_nondiagnostic_recording");
    }
    let Ok(site) = serde_json::from_slice::<Site>(bytes) else {
        return unavailable("invalid_fixed_site_schema");
    };
    if site.schema != "leopnt.ku-fixed-site/v1"
        || site.survey_source.trim().is_empty()
        || !(-90.0..=90.0).contains(&site.latitude_deg)
        || !(-180.0..=180.0).contains(&site.longitude_deg)
        || !site.ellipsoid_height_m.is_finite()
        || !site.survey_bound_m.is_finite()
        || site.survey_bound_m <= 0.0
    {
        return unavailable("invalid_fixed_site_schema");
    }
    if !digest_matches(&dataset["dataset_sha512"], &site.dataset_sha512, 128)
        || !digest_matches(&dataset["metadata_sha256"], &site.metadata_sha256, 64)
    {
        return unavailable("fixed_site_recording_digest_mismatch");
    }
    let nominal_rate = dataset["sample_rate_hz"]
        .as_f64()
        .filter(|&r| r.is_finite() && r > 0.0);
    let Some(nominal_rate) = nominal_rate else {
        return unavailable("missing_nominal_sample_rate");
    };
    let (Ok(first), Ok(end)) = (
        site.sample_start.parse::<u64>(),
        site.sample_end_exclusive.parse::<u64>(),
    ) else {
        return unavailable("invalid_fixed_site_sample_interval");
    };
    if first >= end {
        return unavailable("invalid_fixed_site_sample_interval");
    }

    let receiver = geodetic_to_ecef(Geodetic {
        latitude_deg: site.latitude_deg,
        longitude_deg: site.longitude_deg,
        height_m: site.ellipsoid_height_m,
    });
    let (s_lat, c_lat) = site.latitude_deg.to_radians().sin_cos();
    let (s_lon, c_lon) = site.longitude_deg.to_radians().sin_cos();
    let up = [c_lat * c_lon, c_lat * s_lon, s_lat];

    let Some(corrections) = phase_centre::corrections(site.antenna_paths) else {
        return unavailable("invalid_fixed_site_antenna_path");
    };
    let frequency_paths = calibration::read(site.rf_frequency_paths);
    let arrivals = Arrivals::from_pps(dataset, pps);
    let bound_pps = arrivals.bound;
    let mut anchors = BTreeMap::<_, Observed<'_>>::new();
    let mut table = Vec::new();
    let (mut relatives, mut absolutes) = (Vec::new(), Vec::new());
    let mut calibrated_rf_count = 0;
    for window in windows {
        for record in window["verified_code5_records"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let pilot = PilotCarrier::from_record(record);
            let mut row = json!({
                "storage_index":counter(&record["pss_sample"]["storage_index"]).map(|i| i.to_string()),
                "channel_index":record["channel_index"], "allocation_sha256":record["allocation_sha256"],
                "relative":null, "absolute":null, "vacuum_range_m":null,
                "pilot_carrier":pilot, "calibrated_rf_carrier":null,
                "calibrated_rf_carrier_reason":"fixed_site_packet_unavailable",
                "rate_adc_support_after_arrival_ms":null,
                "rate_adc_support_reason":"fixed_site_packet_unavailable",
            });
            match observe(window, record, first..end, receiver, up) {
                Err(reason) => row["reason"] = json!(reason),
                Ok(obs) => {
                    row["vacuum_range_m"] = json!(obs.vacuum_m);
                    row["elevation_deg"] = json!(obs.elevation_deg);
                    row["fleet_number"] = json!(obs.fleet);
                    row["capture_segment_start"] = json!(obs.segment.to_string());
                    row["frame_counter"] = record["counter"].clone();
                    row["message_gps_ns"] = json!(obs.message.to_string());
                    row["satellite_ecef_m"] = record["satellite_position_ecef_m"].clone();
                    row["satellite_velocity_ecef_m_s"] =
                        record["satellite_velocity_ecef_m_s"].clone();
                    row["nominal_center_frequency_hz"] =
                        window["metadata_center_frequency_hz"].clone();
                    let key = (obs.segment, obs.channel, obs.fleet, arrivals.pps_span_start_tick(obs.key()));
                    let receiver_path = (obs.segment, obs.channel);
                    let received_frequency = (|| {
                        let paths = frequency_paths.as_ref().map_err(|&e| e)?;
                        let fit = paths
                            .get(&receiver_path)
                            .ok_or("rf_frequency_calibration_missing")?;
                        let timing_plane = corrections
                            .get(&receiver_path)
                            .map(|path| path.rf_reference_plane.as_str());
                        fit.as_ref().map_err(|&e| e)?.receive(
                            pilot.ok_or("rf_frequency_adc_basis_unavailable")?,
                            obs.sample,
                            window["metadata_center_frequency_hz"].as_f64(),
                            timing_plane,
                        )
                    })();
                    calibrated_rf_count += usize::from(received_frequency.is_ok());
                    row["calibrated_rf_carrier"] = json!(received_frequency.as_ref().ok());
                    row["calibrated_rf_carrier_reason"] = json!(received_frequency.as_ref().err());
                    let support_after_arrival = (|| {
                        let carrier = received_frequency.as_ref().map_err(|&reason| reason)?;
                        let (arrival, _) = arrivals.antenna_time(obs.key(), &corrections)?;
                        let tick = counter(&record["pss_sample"]["original_stream_index"])
                            .ok_or("rate_adc_pss_tick_missing")?;
                        let end = carrier
                            .support_end_sample()
                            .ok_or("rate_adc_end_sample_missing")?;
                        arrivals
                            .support_after_arrival_ms(obs.key(), tick, end, &arrival)
                            .ok_or("rate_end_sample_not_bound_to_adc_clock")
                    })();
                    row["rate_adc_support_after_arrival_ms"] =
                        json!(support_after_arrival.as_ref().ok());
                    row["rate_adc_support_reason"] = json!(support_after_arrival.as_ref().err());

                    if let Some(reference) = anchors.get(&key) {
                        let calibrated_rate =
                            arrivals.calibrated_rate_between(reference.key(), obs.key());
                        let result = obs.relative(
                            reference,
                            calibrated_rate.unwrap_or(nominal_rate),
                            calibrated_rate.is_some(),
                        );
                        if result.is_none() {
                            row["relative_reason"] = json!("nonincreasing_fixed_site_samples");
                        }
                        if let Some(row) = &result {
                            relatives.push(row.residual_ns);
                        }
                        row["relative"] = json!(result);
                    } else {
                        row["relative_reason"] = json!("fixed_site_relative_reference");
                    }
                    let result = absolute(&obs, &corrections, &arrivals, window["metadata_center_frequency_hz"].as_f64(),
                        counter(&record["pss_sample"]["original_stream_index"]));
                    if let Ok(row) = &result {
                        absolutes.push(row.closure_ns);
                    }
                    row["absolute"] = json!(result.as_ref().ok());
                    row["absolute_reason"] = json!(result.err());
                    anchors.entry(key).or_insert(obs);
                }
            }
            table.push(row);
        }
    }
    json!({
        "status":if !relatives.is_empty() || !absolutes.is_empty() { "timing_comparison_available" } else { "unavailable" },
        "reason":(relatives.is_empty() && absolutes.is_empty()).then_some("no_fixed_site_timing_comparisons"),
        "diagnostic":site.diagnostic || (bound_pps && pps["diagnostic"] == true),
        "evidence_sha256":crate::bits::sha256_hex(bytes),
        "schema":"leopnt.ku-station-report/v1",
        "dataset_sha512":dataset["dataset_sha512"],
        "metadata_sha256":dataset["metadata_sha256"],
        "clock_source":(bound_pps && pps["pps_source"].is_string()).then(|| &pps["pps_source"]),
        "survey_source":site.survey_source, "declared_survey_bound_m":site.survey_bound_m,
        "survey_ecef_m":receiver,
        "model":"rotating_wgs84_vacuum_with_code5_epoch_hypothesis",
        "relative_summary":stats(&relatives), "absolute_summary":stats(&absolutes),
        "calibrated_rf_count":calibrated_rf_count,
        "rf_frequency_paths":frequency_paths.as_ref().map(calibration::audit).ok(),
        "rf_frequency_paths_reason":frequency_paths.as_ref().err(),
        "packets":table,
        "receiver_position":null, "measured_pseudoranges":null, "true_transmission_epoch":null,
        "provenance":{
            "decoded":"Code 5 fleet, position, velocity and message epoch",
            "measured":"IQ PSS sample, pilot frequency, formal fit metrics and supplied survey or calibration observations",
            "derived":"rotating-Earth vacuum geometry, timing differences, calibration holdout residuals, calibrated received RF frequency and ADC support timing",
            "fitted_nuisance":["PPS-derived ADC clock rate", "RF mapping slope and RF value at lower calibration tone"],
            "unavailable":"measured pseudorange, true emission time, emitted RF frequency, and independently solved station position",
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPST: u64 = 1_420_000_000_000_000_000;

    fn fixture() -> (Value, Value, Vec<Value>, Value) {
        let iq = "a".repeat(128);
        let metadata = "b".repeat(64);
        let station = json!({
            "schema":"leopnt.ku-fixed-site/v1", "diagnostic":true,
            "dataset_sha512":iq, "metadata_sha256":metadata,
            "survey_source":"synthetic station", "latitude_deg":0.0, "longitude_deg":0.0,
            "ellipsoid_height_m":0.0, "survey_bound_m":0.1,
            "sample_start":"0", "sample_end_exclusive":"25000000",
            "antenna_paths":[{"segment_start":"0", "channel_index":0,
                "rf_reference_plane":"test input", "phase_centre_to_rf_delay_ns":15.0,
                "delay_bound_ns":0.5, "source":"synthetic antenna to input reference"}]
        });
        let dataset = json!({"event":"dataset_end", "dataset_sha512":iq, "metadata_sha256":metadata, "sample_rate_hz":250000000});
        let mut arrivals = Vec::new();
        let mut records = Vec::new();
        let rx = [crate::geodesy::WGS84_A, 0.0, 0.0];
        for (i, closure) in [6.0, -2.0].into_iter().enumerate() {
            let message = GPST + i as u64 * 30_000_000;
            let sat = [rx[0] + 500_000.0 + 150.0 * i as f64, 170.0 * i as f64, 0.0];
            let flight = stationary_range(sat, rx, true).unwrap().0 / C * 1e9;
            let receiver_delay = 15.0;
            let nominal = flight + closure + receiver_delay;
            let rx_epoch = message + nominal.floor() as u64;
            let sample_offset = (message - GPST) as f64 / 4.0 + nominal / 4.0;
            let storage_index = (sample_offset.floor() as u64).to_string();
            records.push(json!({
                "pss_sample":{"storage_index":storage_index}, "pss_sample_offset":sample_offset,
                "allocation_sha256":"c".repeat(64), "decoded_gps_ns":message.to_string(),
                "satellite_position_ecef_m":sat, "fleet_number":5, "channel_index":0
            }));
            arrivals.push(json!({
                "segment_start":"0", "channel_index":0, "storage_index":storage_index,
                "allocation_sha256":"c".repeat(64), "adc_gps_ns":rx_epoch.to_string(),
                "rf_reference_arrival":{"gps_ns":rx_epoch.to_string(),"fraction_ns":nominal.fract()}
            }));
        }
        let windows = vec![json!({
            "capture_segment_sample_start":0, "sample_start":0,"sample_count":25000000,
            "verified_code5_records":records
        })];
        let pps = json!({
            "diagnostic":true, "dataset_sha512":iq, "metadata_sha256":metadata,
            "spans":[{"segment_start":"0", "clock_rate_hz":250000000}],
            "rf_paths":[{"segment_start":"0", "channel_index":0, "fit":{"reference_plane":"test input"}}],
            "packets":arrivals
        });
        (station, dataset, windows, pps)
    }

    fn run(site: &Value, dataset: &Value, windows: &[Value], pps: &Value) -> Value {
        inspect(&serde_json::to_vec(site).unwrap(), dataset, windows, pps)
    }

    #[test]
    fn measures_fixed_site_absolute_and_relative_closures_without_certifying_tx_time() {
        let (site, dataset, windows, pps) = fixture();
        let report = run(&site, &dataset, &windows, &pps);
        assert_eq!(report["status"], "timing_comparison_available");
        assert_eq!(report["absolute_summary"]["count"], 2);
        assert_eq!(report["relative_summary"]["count"], 1);
        assert_eq!(report["packets"][1]["relative"]["clock_model"], "pps_rate");
        let value = |row: usize, field: &str, key: &str| {
            report["packets"][row][field][key].as_f64().unwrap()
        };
        assert!((value(0, "absolute", "closure_ns") - 6.0).abs() < 1e-7);
        assert!((value(1, "absolute", "closure_ns") + 2.0).abs() < 1e-7);
        assert!((value(1, "relative", "residual_ns") + 8.0).abs() < 1e-7);
        assert!(report["true_transmission_epoch"].is_null());
        assert!(report["measured_pseudoranges"].is_null());
        assert!(report["packets"][0]["absolute"]["receiver_timing_calibration"]["pps"].is_null());
    }

    #[test]
    fn exports_capture_bound_pps_and_rf_holdouts_for_the_packet_path() {
        let (site, dataset, mut windows, mut pps) = fixture();
        windows[0]["metadata_center_frequency_hz"] = json!(11_700_000_000.0);
        for record in windows[0]["verified_code5_records"].as_array_mut().unwrap() {
            record["pss_sample"]["original_stream_index"] = record["pss_sample"]["storage_index"].clone();
        }
        pps["evidence_sha256"] = json!("d".repeat(64));
        pps["clock_id"] = json!("synthetic ADC clock");
        pps["pps_source"] = json!("synthetic latch records");
        pps["stated_latch_bound_ns"] = json!(4.0);
        pps["holdout_limit_ns"] = json!(10.0);
        pps["spans"][0] = json!({"segment_start":"0", "first_tick":"0", "last_tick":"25000000",
            "holdout_count":2,"max_holdout_residual_ns":3.0,"clock_rate_hz":250000000});
        pps["rf_paths"][0]["fit"] = json!({"reference_plane":"test input", "source":"synthetic loopback pulses",
            "center_frequency_hz":11_700_000_000.0, "first_tick":"0","last_tick":"25000000",
            "first_subsample":0.0,"last_subsample":0.0,"holdout_count":3,"max_holdout_residual_ns":5.0,
            "fixture_bound_ns":2.0,"holdout_limit_ns":8.0});
        let report = run(&site, &dataset, &windows, &pps);
        let audit = &report["packets"][0]["absolute"]["receiver_timing_calibration"];
        assert_eq!(audit["adc_pick"]["original_stream_index"], windows[0]["verified_code5_records"][0]["pss_sample"]["storage_index"]);
        assert_eq!(audit["pps"]["holdout"]["maximum_absolute_residual_ns"], 3.0);
        assert_eq!(audit["rf"]["holdout"]["maximum_absolute_residual_ns"], 5.0);
        assert_eq!(audit["rf"]["declared_fixture_bound_ns"], 2.0);

        pps["rf_paths"][0]["fit"]["center_frequency_hz"] = json!(11_710_000_000.0);
        let mismatch = run(&site, &dataset, &windows, &pps);
        let audit = &mismatch["packets"][0]["absolute"]["receiver_timing_calibration"];
        assert!(audit["pps"].is_object());
        assert!(audit["rf"].is_null());
    }

    #[test]
    fn rejects_wrong_path_and_keeps_relative_mode_without_clock_evidence() {
        let (mut site, dataset, mut windows, pps) = fixture();
        site["antenna_paths"][0]["rf_reference_plane"] = json!("different reference");
        let wrong = run(&site, &dataset, &windows, &pps);
        assert_eq!(
            wrong["packets"][0]["absolute_reason"],
            "fixed_site_rf_reference_plane_mismatch"
        );
        assert!(wrong["absolute_summary"].is_null());
        let relative = run(&site, &dataset, &windows, &Value::Null);
        assert_eq!(
            relative["packets"][1]["relative"]["clock_model"],
            "nominal_sample_rate"
        );
        assert_eq!(relative["relative_summary"]["count"], 1);
        assert!(relative["absolute_summary"].is_null());
        windows[0]["verified_code5_records"][1]["channel_index"] = json!(1);
        let split = run(&site, &dataset, &windows, &Value::Null);
        assert!(split["relative_summary"].is_null());
        assert_eq!(
            split["packets"][1]["relative_reason"],
            "fixed_site_relative_reference"
        );
    }

    #[test]
    fn segment_coverage_and_recording_hashes_limit_comparisons() {
        let (mut site, dataset, windows, mut pps) = fixture();
        pps["packets"][0]["adc_gps_ns"] = Value::Null;
        let incomplete = run(&site, &dataset, &windows, &pps);
        assert_eq!(
            incomplete["packets"][1]["relative"]["clock_model"],
            "nominal_sample_rate"
        );
        site["sample_end_exclusive"] = json!("7000000");
        let outside = run(&site, &dataset, &windows, &pps);
        assert_eq!(outside["absolute_summary"]["count"], 1);
        assert!(outside["relative_summary"].is_null());
        assert_eq!(
            outside["packets"][1]["reason"],
            "outside_fixed_site_sample_interval"
        );
        site["metadata_sha256"] = json!("d".repeat(64));
        assert_eq!(
            run(&site, &dataset, &windows, &pps)["reason"],
            "fixed_site_recording_digest_mismatch"
        );
    }
}
