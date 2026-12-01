//! Compare relative arrival-time models on held-out later frames of one IQ recording.

use serde::Serialize;
use serde_json::json;
use starlink_downlink::receiver::capture::{CaptureOptions, CaptureReport};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Serialize)]
struct Frame {
    counter: u32,
    decoded_gps_ns: String,
    pss_file_offset_ms: f64,
    decoded_elapsed_s: f64,
    relative_discrepancy_ns: f64,
}

#[derive(Serialize)]
struct Comparison {
    method: &'static str,
    held_out_rms_ns: f64,
    held_out_residuals_ns: Vec<f64>,
    fitted_offset_ns: Option<f64>,
    fitted_combined_slope_ns_per_s: Option<f64>,
}

fn median(numbers: &mut [f64]) -> f64 {
    numbers.sort_unstable_by(f64::total_cmp);
    (numbers[(numbers.len() - 1) / 2] + numbers[numbers.len() / 2]) / 2.0
}

fn evaluate(method: &'static str, offset: f64, slope: f64, held: &[(f64, f64)]) -> Comparison {
    summarize(
        method,
        Some((offset, slope)),
        held.iter().map(|&(t, y)| y - offset - slope * t).collect(),
    )
}

fn summarize(
    method: &'static str,
    coefficients: Option<(f64, f64)>,
    residuals: Vec<f64>,
) -> Comparison {
    Comparison {
        method,
        held_out_rms_ns: (residuals.iter().map(|r| r * r).sum::<f64>() / residuals.len() as f64)
            .sqrt(),
        held_out_residuals_ns: residuals,
        fitted_offset_ns: coefficients.map(|(offset, _)| offset),
        fitted_combined_slope_ns_per_s: coefficients.map(|(_, slope)| slope),
    }
}

fn affine(train: &[(f64, f64)]) -> Option<(f64, f64)> {
    let count = train.len() as f64;
    let time_mean = train.iter().map(|&(t, _)| t).sum::<f64>() / count;
    let error_mean = train.iter().map(|&(_, y)| y).sum::<f64>() / count;
    let variance: f64 = train.iter().map(|&(t, _)| (t - time_mean).powi(2)).sum();
    if variance <= 0.0 {
        return None;
    }
    let covariance: f64 = train
        .iter()
        .map(|&(t, y)| (t - time_mean) * (y - error_mean))
        .sum();
    let slope = covariance / variance;
    Some((error_mean - slope * time_mean, slope))
}

fn compare(points: &[(f64, f64)], split: usize) -> Option<[Comparison; 4]> {
    let (train, held) = points.split_at(split);
    let error_mean = train.iter().map(|&(_, y)| y).sum::<f64>() / train.len() as f64;
    let (offset, slope) = affine(train)?;
    let mut slopes = Vec::new();
    for (i, &(t0, y0)) in train.iter().enumerate() {
        for &(t1, y1) in &train[i + 1..] {
            if t1 > t0 {
                slopes.push((y1 - y0) / (t1 - t0));
            }
        }
    }
    if slopes.is_empty() {
        return None;
    }
    let robust_slope = median(&mut slopes);
    let robust_offset = median(
        &mut train
            .iter()
            .map(|&(t, y)| y - robust_slope * t)
            .collect::<Vec<_>>(),
    );
    let causal_residuals = (split..points.len())
        .map(|i| {
            let (offset, slope) = affine(&points[..i])?;
            let (t, measured) = points[i];
            Some(measured - offset - slope * t)
        })
        .collect::<Option<Vec<_>>>()?;
    Some([
        evaluate("constant", error_mean, 0.0, held),
        evaluate("affine_least_squares", offset, slope, held),
        evaluate("theil_sen", robust_offset, robust_slope, held),
        summarize("causal_affine", None, causal_residuals),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let input = args
        .next()
        .map(PathBuf::from)
        .ok_or("Usage: capture_timing <capture.bin> <result.json>")?;
    let output = args
        .next()
        .map(PathBuf::from)
        .ok_or("Missing result path")?;
    let capture = CaptureReport::run_file(
        input.to_str().ok_or("Capture path is not UTF-8")?,
        &CaptureOptions {
            verbose: false,
            ..CaptureOptions::default()
        },
    )?;
    let mut fleets: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for frame in &capture.candidates {
        if let (Some(record), Some(t)) = (&frame.record, frame.epoch_ms()) {
            if let Some(gps) = record.gps.total_nanoseconds() {
                fleets
                    .entry(record.fleet_number)
                    .or_default()
                    .push((t, gps, record.counter));
            }
        }
    }
    let series: Vec<_> = fleets
        .into_iter()
        .map(|(fleet, mut rows)| {
            rows.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let (start, start_gps, _) = rows[0];
            let frames: Vec<_> = rows
                .into_iter()
                .map(|(pss, gps, counter)| Frame {
                    counter,
                    decoded_gps_ns: gps.to_string(),
                    pss_file_offset_ms: pss,
                    decoded_elapsed_s: (gps - start_gps) as f64 / 1e9,
                    relative_discrepancy_ns: (pss - start) * 1e6 - (gps - start_gps) as f64,
                })
                .collect();
            let points: Vec<_> = frames
                .iter()
                .map(|f| (f.decoded_elapsed_s, f.relative_discrepancy_ns))
                .collect();
            let trials: Vec<_> = [3, 5, 7]
                .into_iter()
                .filter_map(|split| {
                    if points.len() <= split + 1 {
                        return None;
                    }
                    compare(&points, split).map(|models| json!({
                "training_frames": split, "held_out_frames": points.len() - split, "models": models,
            }))
                })
                .collect();
            json!({"fleet_number": fleet, "frames": frames, "trials": trials})
        })
        .collect();
    let report = json!({
        "source_sha256": capture.source_sha256,
        "source_samples": capture.source_samples,
        "sample_rate_hz": starlink_downlink::iq::SAMPLE_RATE_HZ,
        "complete_frames": capture.complete_frames,
        "decode_candidates": capture.candidates.len(),
        "series": series,
        "field_provenance": {
            "decoded": ["fleet_number", "counter", "decoded_gps_ns"],
            "measured": ["pss_file_offset_ms"],
            "derived": ["source_sha256", "source_samples", "complete_frames", "decode_candidates", "decoded_elapsed_s",
                "relative_discrepancy_ns", "held_out_residuals_ns", "held_out_rms_ns",
                "training_frames", "held_out_frames"],
            "fitted_nuisance": ["fitted_offset_ns", "fitted_combined_slope_ns_per_s"],
        },
        "absolute_time_of_arrival": null,
        "receiver_clock_rate": null,
        "cause": "The capture lacks a calibrated ADC epoch and independently surveyed receiver position. A slope also contains line-of-sight delay rate and any transmit timing change.",
    });
    fs::write(
        output,
        format!("{}\n", serde_json::to_string_pretty(&report)?),
    )?;
    Ok(())
}
