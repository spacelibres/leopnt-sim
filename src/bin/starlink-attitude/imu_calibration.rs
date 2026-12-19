//! Pair independently referenced bench windows with byte-verified IMU frames.

use super::imu_serial::{Capture, DeviceSettings, Sample};
use serde::Deserialize;
use serde_json::{json, Value};
use starlink_downlink::{
    bits::sha256_hex,
    navigation::imu_calibration::{assess, Limits, Observation},
};
use std::{fs, io, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    schema: String,
    device_id: String,
    mounting_id: String,
    reference_source: String,
    reference_independent: bool,
    #[serde(default)]
    diagnostic: bool,
    fit: Selection,
    holdout: Selection,
    accelerometer_limits: Limits,
    gyroscope_limits: Limits,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    capture_sha256: String,
    windows: Vec<Window>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Window {
    first_byte_offset: u64,
    last_byte_offset: u64,
    specific_force_frd_m_s2: Option<[f64; 3]>,
    angular_rate_frd_rad_s: Option<[f64; 3]>,
}

#[derive(Default)]
struct Selected {
    accelerometer: Vec<Observation>,
    gyroscope: Vec<Observation>,
    temperature_range: Option<[i16; 2]>,
}

fn select(
    capture: &Capture,
    selection: &Selection,
    settings: DeviceSettings,
) -> Result<Selected, &'static str> {
    let mut selected = Selected::default();
    let mut right = None;
    for window in &selection.windows {
        if right.is_some_and(|prior| prior >= window.first_byte_offset)
            || window.last_byte_offset < window.first_byte_offset
        {
            return Err("imu_calibration_windows_overlap_or_are_out_of_order");
        }
        right = Some(window.last_byte_offset);
        let start = capture
            .frame_index(window.first_byte_offset)
            .ok_or("imu_calibration_window_not_bound_to_complete_frame")?;
        let end = capture
            .frame_index(window.last_byte_offset)
            .ok_or("imu_calibration_window_not_bound_to_complete_frame")?;
        let samples = &capture.samples[start..=end];
        if samples.iter().any(|s| s.settings != settings)
            || samples
                .windows(2)
                .any(|pair| pair[1].continuous_segment != pair[0].continuous_segment)
        {
            return Err("imu_calibration_window_crosses_a_gap_or_device_change");
        }
        for sample in samples {
            let t = sample
                .temperature_counts
                .ok_or("imu_calibration_window_missing_temperature_counts")?;
            let [lower, upper] = selected.temperature_range.unwrap_or([t, t]);
            selected.temperature_range = Some([lower.min(t), upper.max(t)]);
        }
        let accel: fn(&Sample) -> [i16; 3] = |sample| sample.accelerometer_counts;
        let gyro: fn(&Sample) -> [i16; 3] = |sample| sample.gyroscope_counts;
        for (reference, measurements, output) in [
            (
                window.specific_force_frd_m_s2,
                accel,
                &mut selected.accelerometer,
            ),
            (window.angular_rate_frd_rad_s, gyro, &mut selected.gyroscope),
        ] {
            if let Some(reference_frd) = reference {
                let mut sum = [0.0; 3];
                for sample in samples {
                    for (sum, count) in sum.iter_mut().zip(measurements(sample)) {
                        if matches!(count, i16::MIN | i16::MAX) {
                            return Err("imu_calibration_window_contains_saturated_counts");
                        }
                        *sum += f64::from(count);
                    }
                }
                output.push(Observation {
                    counts: sum.map(|x| x / samples.len() as f64),
                    reference_frd,
                });
            }
        }
    }
    Ok(selected)
}

pub(super) fn inspect(manifest: &Path, fit: &Path, holdout: &Path) -> io::Result<Value> {
    let bytes = fs::read(manifest)?;
    let plan: Plan =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
    let (fit, holdout) = (Capture::read(fit)?, Capture::read(holdout)?);
    let mut report = json!({
        "schema":"leopnt.imu-calibration-audit/v1","status":"unavailable","reason":null,
        "plan_sha256":sha256_hex(&bytes),"fit_capture_sha256":fit.source_sha256,
        "holdout_capture_sha256":holdout.source_sha256,"device_id":plan.device_id,"mounting_id":plan.mounting_id,
        "reference_source":plan.reference_source,"diagnostic":plan.diagnostic,"body_frame":"FRD",
        "reference_scope":"independent_fixture_vectors_at_selected_capture_windows",
        "device_settings":null,"accelerometer":null,"gyroscope":null,
    });
    if let Err(reason) = check(&plan, &fit, &holdout, &mut report) {
        report["reason"] = json!(reason);
    }
    Ok(report)
}

fn check(
    plan: &Plan,
    fit: &Capture,
    holdout: &Capture,
    report: &mut Value,
) -> Result<(), &'static str> {
    if plan.schema != "leopnt.imu-calibration-plan/v1"
        || !plan.reference_independent
        || [&plan.device_id, &plan.mounting_id, &plan.reference_source]
            .iter()
            .any(|s| s.trim().is_empty())
    {
        return Err("imu_calibration_requires_named_independent_fixture_and_mount");
    }
    if !fit
        .source_sha256
        .eq_ignore_ascii_case(&plan.fit.capture_sha256)
        || !holdout
            .source_sha256
            .eq_ignore_ascii_case(&plan.holdout.capture_sha256)
    {
        return Err("imu_calibration_capture_digest_mismatch");
    }
    let disjoint = fit
        .session_span()
        .zip(holdout.session_span())
        .is_some_and(|((a, b), (c, d))| b <= c || d <= a);
    if fit.recording_status != "completed"
        || holdout.recording_status != "completed"
        || !disjoint
        || fit.source_sha256 == holdout.source_sha256
    {
        return Err("imu_calibration_requires_separate_completed_capture_sessions");
    }
    let a = fit
        .samples
        .first()
        .ok_or("no_complete_bench_imu_frames")?
        .settings;
    let b = holdout
        .samples
        .first()
        .ok_or("no_complete_bench_imu_frames")?
        .settings;
    if a != b {
        return Err("imu_calibration_capture_device_settings_differ");
    }
    let fit = select(fit, &plan.fit, a)?;
    let holdout = select(holdout, &plan.holdout, a)?;
    report["device_settings"] = json!(a);
    report["fit_temperature_counts_range"] = json!(fit.temperature_range);
    report["holdout_temperature_counts_range"] = json!(holdout.temperature_range);
    report["accelerometer"] = assess(
        &fit.accelerometer,
        &holdout.accelerometer,
        plan.accelerometer_limits,
    );
    report["gyroscope"] = assess(&fit.gyroscope, &holdout.gyroscope, plan.gyroscope_limits);
    report["accelerometer"]["output_unit"] = json!("m/s^2");
    report["gyroscope"]["output_unit"] = json!("rad/s");
    match (
        report["accelerometer"]["status"] == "available",
        report["gyroscope"]["status"] == "available",
    ) {
        (true, true) => report["status"] = json!("available"),
        (true, false) | (false, true) => {
            report["status"] = json!("partial");
            report["reason"] = json!("one_imu_triad_calibration_is_unavailable");
        }
        (false, false) => return Err("no_imu_triad_calibration_passed_holdout"),
    }
    Ok(())
}
