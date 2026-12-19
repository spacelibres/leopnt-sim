//! Bind calibrated SI measurements to externally logged IMU acquisition epochs.

use super::imu_serial::{Capture, DeviceSettings};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use starlink_downlink::{bits::sha256_hex, simulation::gnss_ku::inspect_imu_replay_input};
use std::{fs, io, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    schema: String,
    capture_sha256: String,
    calibration_sha256: String,
    device_id: String,
    mounting_id: String,
    reference_point: String,
    time_sync_source: String,
    acquisition_scope: String,
    availability_scope: Option<String>,
    relative_clock_bound_ms: f64,
    max_sample_gap_ms: f64,
    #[serde(default)]
    diagnostic: bool,
    clock_transfer: Option<Value>,
    timestamps: Vec<Timestamp>,
    reference_manifest: Option<Map<String, Value>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Timestamp {
    source_byte_offset: u64,
    utc: Option<String>,
    available_utc: Option<String>,
    acquisition_tick: Option<String>,
    available_tick: Option<String>,
}

#[derive(Deserialize)]
struct Calibration {
    schema: String,
    status: String,
    diagnostic: bool,
    device_id: String,
    mounting_id: String,
    body_frame: String,
    fit_capture_sha256: String,
    holdout_capture_sha256: String,
    device_settings: Option<DeviceSettings>,
    fit_temperature_counts_range: Option<[i16; 2]>,
    holdout_temperature_counts_range: Option<[i16; 2]>,
    accelerometer: Option<Triad>,
    gyroscope: Option<Triad>,
}

#[derive(Deserialize)]
struct Triad {
    status: String,
    output_unit: String,
    transform: Option<Transform>,
    holdout: Option<Holdout>,
    training_count_ranges: Option<[[f64; 2]; 3]>,
}

#[derive(Deserialize)]
struct Holdout {
    maximum_error_upper_bound: f64,
    maximum_accepted_error: f64,
}

#[derive(Deserialize)]
struct Transform {
    matrix_frd_per_count: [[f64; 3]; 3],
    offset_frd: [f64; 3],
}

impl Triad {
    fn accepted(&self, unit: &str) -> bool {
        self.status == "available"
            && self.output_unit == unit
            && self.transform.is_some()
            && self.holdout.as_ref().is_some_and(|h| {
                h.maximum_error_upper_bound >= 0.0
                    && h.maximum_error_upper_bound <= h.maximum_accepted_error
            })
            && self.training_count_ranges.as_ref().is_some_and(|ranges| {
                ranges
                    .iter()
                    .all(|[a, b]| a.is_finite() && b.is_finite() && a <= b)
            })
    }

    fn convert(&self, counts: [i16; 3]) -> Option<[f64; 3]> {
        let ranges = self.training_count_ranges?;
        let transform = self.transform.as_ref()?;
        if counts.iter().zip(ranges).any(|(&count, [lo, hi])| {
            matches!(count, i16::MIN | i16::MAX) || !(lo..=hi).contains(&f64::from(count))
        }) {
            return None;
        }
        let calibrated = std::array::from_fn(|axis| {
            transform.offset_frd[axis]
                + transform.matrix_frd_per_count[axis]
                    .iter()
                    .zip(counts)
                    .map(|(&coefficient, count)| coefficient * f64::from(count))
                    .sum::<f64>()
        });
        calibrated
            .iter()
            .all(|value| value.is_finite())
            .then_some(calibrated)
    }
}

pub(super) fn prepare(timing: &Path, calibration: &Path, capture: &Path) -> io::Result<Value> {
    let timing_bytes = fs::read(timing)?;
    let calibration_bytes = fs::read(calibration)?;
    let mut plan: Plan = serde_json::from_slice(
        timing_bytes
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(&timing_bytes),
    )?;
    let table: Calibration = serde_json::from_slice(
        calibration_bytes
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(&calibration_bytes),
    )?;
    let capture = Capture::read(capture)?;
    let calibration_sha256 = sha256_hex(&calibration_bytes).expect("SHA-256 digest");
    let mut report = json!({
        "schema":"leopnt.imu-replay-preparation/v1", "status":"unavailable", "reason":null,
        "capture_sha256":capture.source_sha256,"calibration_sha256":calibration_sha256,
        "timing_manifest_sha256":sha256_hex(&timing_bytes),"capture_status":capture.recording_status,
        "device_id":plan.device_id,"mounting_id":plan.mounting_id,"diagnostic":plan.diagnostic,
        "time_sync_source":plan.time_sync_source,"acquisition_scope":plan.acquisition_scope,
        "availability_scope":plan.availability_scope,
    });
    let mut manifest = plan.reference_manifest.take().unwrap_or_default();
    for key in ["raw_imu", "imu_preparation"] {
        if manifest.get(key).is_some_and(|value| !value.is_null()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("reference_manifest already supplies {key}"),
            ));
        }
    }
    match assemble(&plan, &table, &capture, &calibration_sha256, &mut report) {
        Ok(raw_imu) => {
            report["status"] = json!("available");
            manifest.insert("raw_imu".into(), raw_imu);
        }
        Err(reason) => report["reason"] = json!(reason),
    }
    manifest.insert("imu_preparation".into(), report);
    Ok(Value::Object(manifest))
}

fn assemble(
    plan: &Plan,
    table: &Calibration,
    capture: &Capture,
    calibration_sha256: &str,
    report: &mut Value,
) -> Result<Value, &'static str> {
    if plan.schema != "leopnt.imu-replay-timing/v1"
        || [
            &plan.device_id,
            &plan.mounting_id,
            &plan.reference_point,
            &plan.time_sync_source,
        ]
        .iter()
        .any(|value| value.trim().is_empty())
    {
        return Err("invalid_imu_replay_timing_manifest");
    }
    if !capture
        .source_sha256
        .eq_ignore_ascii_case(&plan.capture_sha256)
        || !calibration_sha256.eq_ignore_ascii_case(&plan.calibration_sha256)
    {
        return Err("imu_replay_evidence_digest_mismatch");
    }
    if plan.acquisition_scope != "independent_hardware_sensor_sample"
        || (plan
            .timestamps
            .iter()
            .any(|stamp| stamp.available_utc.is_some() || stamp.available_tick.is_some())
            && plan.availability_scope.as_deref() != Some("navigation_input_available"))
    {
        return Err("imu_replay_requires_sensor_acquisition_and_navigation_availability_evidence");
    }
    if table.schema != "leopnt.imu-calibration-audit/v1"
        || table.status != "available"
        || table.body_frame != "FRD"
        || table.device_id != plan.device_id
        || table.mounting_id != plan.mounting_id
        || (!plan.diagnostic
            && (table.diagnostic
                || plan
                    .clock_transfer
                    .as_ref()
                    .is_some_and(|clock| clock["diagnostic"] == true)))
    {
        return Err("imu_replay_calibration_not_verified_for_device_and_mount");
    }
    if [&table.fit_capture_sha256, &table.holdout_capture_sha256]
        .iter()
        .any(|sha| capture.source_sha256.eq_ignore_ascii_case(sha))
    {
        return Err("imu_replay_reuses_a_calibration_capture");
    }
    let (Some(accel), Some(gyro), Some(settings), Some([fit_lo, fit_hi]), Some([held_lo, held_hi])) = (
        table.accelerometer.as_ref(),
        table.gyroscope.as_ref(),
        table.device_settings.as_ref(),
        table.fit_temperature_counts_range,
        table.holdout_temperature_counts_range,
    ) else {
        return Err("imu_replay_calibration_evidence_incomplete");
    };
    if !accel.accepted("m/s^2")
        || !gyro.accepted("rad/s")
        || fit_lo.max(held_lo) > fit_hi.min(held_hi)
    {
        return Err("imu_replay_calibration_evidence_incomplete");
    }
    let temperature = fit_lo.max(held_lo)..=fit_hi.min(held_hi);
    if plan.timestamps.is_empty() {
        return Err("imu_replay_no_timestamp_bound_to_captured_frame");
    }
    let frame_indices = plan
        .timestamps
        .iter()
        .map(|time| {
            capture
                .frame_index(time.source_byte_offset)
                .ok_or("imu_replay_timestamp_frame_missing")
        })
        .collect::<Result<Vec<_>, _>>()?;
    if frame_indices.windows(2).any(|pair| pair[1] <= pair[0]) {
        return Err("imu_replay_timestamp_frames_not_in_capture_order");
    }
    let frames = frame_indices.iter().map(|&index| &capture.samples[index]);
    if frames.clone().any(|frame| frame.settings != *settings) {
        return Err("imu_replay_capture_device_settings_differ_from_calibration");
    }
    let mut breaks = Vec::new();
    let mut segments = Vec::with_capacity(frame_indices.len());
    let mut segment = 0;
    segments.push(segment);
    for pair in frame_indices.windows(2) {
        let before = &capture.samples[pair[0]];
        let after = &capture.samples[pair[1]];
        let source_discontinuity = before.continuous_segment != after.continuous_segment;
        let omitted = pair[1] - pair[0] - 1;
        if source_discontinuity || omitted > 0 {
            segment += 1;
            breaks.push(json!({
                "last_before_byte_offset":before.source_byte_offset,
                "first_after_byte_offset":after.source_byte_offset,
                "capture_segment_break":source_discontinuity,
                "decoded_samples_without_timestamp_between":omitted,
            }));
        }
        segments.push(segment);
    }
    let mut excluded = Vec::new();
    let samples: Vec<_> = frames.zip(&plan.timestamps).zip(segments).map(|((frame, time), segment)| {
        let (force, rate, reason) = match frame.temperature_counts {
            Some(count) if temperature.contains(&count) => (
                accel.convert(frame.accelerometer_counts),
                gyro.convert(frame.gyroscope_counts),
                "raw_counts_outside_calibration_or_at_sensor_limit",
            ),
            Some(_) => (None, None, "temperature_outside_calibration_observations"),
            None => (None, None, "temperature_missing_in_capture"),
        };
        if force.is_none() || rate.is_none() {
            excluded.push(json!({"source_byte_offset":frame.source_byte_offset,"specific_force_missing":force.is_none(),
                "angular_rate_missing":rate.is_none(),"reason":reason}));
        }
        let mut row = json!(time);
        if !breaks.is_empty() {
            row["capture_segment"] = json!(segment);
        }
        row["specific_force_m_s2"] = json!(force);
        row["gyro_rad_s"] = json!(rate);
        row
    }).collect();
    report["bound_frames"] = json!(frame_indices.len());
    if !breaks.is_empty() {
        report["capture_continuity"] =
            json!({"segments":segment + 1,"breaks":breaks,"provenance":"derived"});
    }
    report["excluded_measurements"] = json!(excluded);
    let input = json!({
        "source":format!("byte-verified bench capture {}", capture.source_sha256),
        "sensor_calibration_source":format!("held-out IMU calibration {calibration_sha256}"),
        "time_sync_source":plan.time_sync_source,"body_frame":"FRD","reference_point":plan.reference_point,
        "relative_clock_bound_ms":plan.relative_clock_bound_ms,"max_sample_gap_ms":plan.max_sample_gap_ms,
        "clock_transfer":plan.clock_transfer,"samples":samples,
    });
    match inspect_imu_replay_input(input.clone()) {
        Ok(preflight) => {
            let available = preflight["status"] == "available";
            report["replay_input_check"] = preflight;
            available
                .then_some(input)
                .ok_or("imu_replay_no_supported_timed_interval")
        }
        Err(error) => {
            report["replay_input_error"] = json!(error.to_string());
            Err("imu_replay_timing_evidence_invalid")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_samples_to_sensor_time_and_keeps_out_of_range_rows_missing() {
        let timestamps = [
            (
                100,
                "2026-12-05T08:08:31.000Z",
                Some("2026-12-05T08:08:31.001Z"),
            ),
            (
                144,
                "2026-12-05T08:08:31.010Z",
                Some("2026-12-05T08:08:31.011Z"),
            ),
            (188, "2026-12-05T08:08:31.020Z", None),
        ];
        let mut plan: Plan = serde_json::from_value(json!({
            "schema":"leopnt.imu-replay-timing/v1", "capture_sha256":"capture", "calibration_sha256":"calibration",
            "device_id":"diagnostic device", "mounting_id":"fixture", "reference_point":"IMU centre",
            "time_sync_source":"synthetic hardware-labelled epochs", "acquisition_scope":"independent_hardware_sensor_sample",
            "availability_scope":"navigation_input_available", "diagnostic":true,"relative_clock_bound_ms":0.3,"max_sample_gap_ms":20.0,
            "timestamps":timestamps.map(|(offset, utc, available_utc)| json!({"source_byte_offset":offset,"utc":utc,"available_utc":available_utc})),
        })).unwrap();
        let triad = |unit| {
            json!({"status":"available","output_unit":unit,
                "transform":{"matrix_frd_per_count":[[0.0,0.2,0.0],[-0.2,0.0,0.0],[0.0,0.0,0.2]],"offset_frd":[1.0,0.0,0.0]},
                "holdout":{"maximum_error_upper_bound":0.01,"maximum_accepted_error":0.1},
                "training_count_ranges":[[-10.0,10.0],[-10.0,10.0],[-10.0,10.0]],
            })
        };
        let table: Calibration = serde_json::from_value(json!({
            "schema":"leopnt.imu-calibration-audit/v1","status":"available","diagnostic":true,
            "device_id":"diagnostic device","mounting_id":"fixture","body_frame":"FRD",
            "fit_capture_sha256":"fit","holdout_capture_sha256":"holdout",
            "device_settings":{"who_am_i":112,"accelerometer_config":8,"gyroscope_config":24},
            "fit_temperature_counts_range":[0,20],"holdout_temperature_counts_range":[5,25],
            "accelerometer":triad("m/s^2"),"gyroscope":triad("rad/s"),
        }))
        .unwrap();
        let frames = [(100,[1,2,3]),(144,[1,2,3]),(188,[1,2,11])].into_iter().enumerate().map(|(i,(offset, accel))| json!({
            "source_byte_offset":offset,"monotonic_segment":0,"poll_sequence":i,
            "host_read_completion_ns":"100000","device_read_before_us":10_000*i,"device_read_after_us":10_000*i+18,
            "temperature_counts":9,"accelerometer_counts":accel,"gyroscope_counts":[0,0,1],
            "who_am_i":112,"accelerometer_config":8,"gyroscope_config":24,
        })).collect::<Vec<_>>();
        let mut capture = Capture::from_report(
            json!({"source_sha256":"capture","recording_status":"completed",
            "host_recording_elapsed_ns":"1000000000","samples":frames}),
        )
        .unwrap();
        let mut report = json!({});
        let output = assemble(&plan, &table, &capture, "calibration", &mut report).unwrap();
        assert_eq!(output["samples"][0]["specific_force_m_s2"][0], 1.4);
        assert_eq!(output["samples"][2]["utc"], timestamps[2].1);
        assert!(output["samples"][2]["specific_force_m_s2"].is_null());
        assert!(output["samples"][2]["available_utc"].is_null());
        assert_eq!(report["replay_input_check"]["complete_timed_samples"], 2);
        assert_eq!(report["replay_input_check"]["supported_intervals"], 1);
        assert_eq!(
            report["excluded_measurements"][0]["source_byte_offset"],
            188
        );

        plan.timestamps[2].available_utc = Some("2026-12-05T08:08:31.021Z".into());
        capture.samples[2].accelerometer_counts = [1, 2, 3];
        capture.samples[2].continuous_segment = 1;
        let mut split = json!({});
        let output = assemble(&plan, &table, &capture, "calibration", &mut split).unwrap();
        assert_eq!(split["capture_continuity"]["segments"], 2);
        assert_eq!(
            split["capture_continuity"]["breaks"][0]["first_after_byte_offset"],
            188
        );
        assert_eq!(split["replay_input_check"]["complete_timed_samples"], 3);
        assert_eq!(split["replay_input_check"]["supported_intervals"], 1);
        assert_eq!(output["samples"][2]["capture_segment"], 1);

        plan.timestamps[0].available_utc = None;
        assert_eq!(
            assemble(&plan, &table, &capture, "calibration", &mut json!({})).unwrap_err(),
            "imu_replay_no_supported_timed_interval"
        );
        plan.timestamps[1].source_byte_offset = 143;
        assert_eq!(
            assemble(&plan, &table, &capture, "calibration", &mut json!({})).unwrap_err(),
            "imu_replay_timestamp_frame_missing"
        );
        plan.acquisition_scope = "host_serial_read_completion".into();
        assert_eq!(
            assemble(&plan, &table, &capture, "calibration", &mut json!({})).unwrap_err(),
            "imu_replay_requires_sensor_acquisition_and_navigation_availability_evidence"
        );
    }
}
