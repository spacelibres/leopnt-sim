//! Ku window fits based solely on validated receive-window observations.
use crate::iq::SAMPLE_RATE_HZ;
use crate::navigation::{
    range_quality::{self, PreviousEpoch, PreviousResidual},
    stationary::{self, TimedRanges, WindowOptions},
    RangeObservation,
};
use serde::Deserialize;
use serde_json::{json, Value};

// The same search region used by the original Ku moving-window fit.
const SEARCH_RADIUS_M: f64 = 12_000.0;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Method {
    Joint,
    Robust,
    Quality,
    QualityRecovery,
    Screen,
    Age,
    ScreenAge,
    Adaptive,
}

#[derive(Deserialize)]
pub(super) struct Window {
    step: u32,
    sample: u64,
    ranges: Vec<Observation>,
}

#[derive(Deserialize)]
struct Observation {
    name: String,
    pss_score: Option<f64>,
    single_residual_m: Option<f64>,
    #[serde(flatten)]
    range: RangeObservation,
}

pub(super) fn fit(
    origin: [f64; 3],
    windows: &[Window],
    step: u32,
    method: Method,
    fixed_position: bool,
) -> Result<Value, &'static str> {
    if !super::checked_ecef(origin) {
        return Err("缺少有效的 Ku 单窗定位初值");
    }
    let coarse = stationary::coarse_grid(origin);
    let options = WindowOptions {
        adaptive: matches!(method, Method::Adaptive),
        robust: matches!(
            method,
            Method::Robust | Method::Quality | Method::QualityRecovery
        ),
        screen: matches!(method, Method::Screen | Method::ScreenAge),
        age_weight: matches!(method, Method::Age | Method::ScreenAge),
        fixed_position,
        ..Default::default()
    };
    let base: Vec<_> = windows
        .iter()
        .map(|window| TimedRanges {
            step: window.step,
            adc_sample: Some(window.sample),
            ranges: window.ranges.iter().map(|row| row.range).collect(),
        })
        .collect();
    if !matches!(method, Method::Quality | Method::QualityRecovery) {
        let solution = stationary::fit_window(&base, step, coarse, SEARCH_RADIUS_M, options)?;
        return Ok(json!({ "joint_fit": solution }));
    }

    let first_sample = windows.first().map_or(0, |window| window.sample);
    let mut history = Vec::new();
    let mut current_weights = Vec::new();
    let weighted: Vec<_> = windows
        .iter()
        .map(|window| {
            let elapsed_s = (i128::from(window.sample) - i128::from(first_sample)) as f64
                / f64::from(SAMPLE_RATE_HZ);
            let peak = range_quality::peak_reference(
                window
                    .ranges
                    .iter()
                    .filter_map(|row| row.pss_score)
                    .collect(),
            );
            let ranges = window
                .ranges
                .iter()
                .map(|row| {
                    let mut range = row.range;
                    let factors = range_quality::weight(
                        &row.name,
                        coarse,
                        range.satellite_m,
                        row.pss_score.unwrap_or(f64::NAN),
                        peak,
                        elapsed_s,
                        &history,
                    );
                    range.sigma_m /= factors.applied.sqrt();
                    if window.step == step {
                        current_weights.push((&row.name, factors));
                    }
                    range
                })
                .collect();
            history.push(PreviousEpoch {
                elapsed_s,
                residuals: window
                    .ranges
                    .iter()
                    .map(|row| PreviousResidual {
                        id: row.name.clone(),
                        single_residual_m: row.single_residual_m,
                    })
                    .collect(),
            });
            TimedRanges {
                step: window.step,
                adc_sample: Some(window.sample),
                ranges,
            }
        })
        .collect();
    let result = stationary::fit_weighted_window(
        &base,
        &weighted,
        step,
        coarse,
        SEARCH_RADIUS_M,
        options,
        matches!(method, Method::QualityRecovery),
    )?;
    let mut response = json!(result);
    response["quality_factors"] = json!(current_weights);
    Ok(response)
}
