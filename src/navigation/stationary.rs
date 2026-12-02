//! Static positioning with one receiver clock bias per ADC epoch.
use super::{distance, norm, valid_ranges, Jacobi, RangeObservation, Vector3};
use crate::simulation::propagation::stationary_range;
use serde::Serialize;

const MAX_EPOCHS: usize = 25;
const MAX_CONDITION: f64 = 1e8;
const MAX_AXIS_M: f64 = 100.0;

#[derive(Serialize, Default)]
struct Uncertainty {
    axes: Vec<f64>,
    condition_number: Option<f64>,
}

#[derive(Serialize)]
pub(crate) struct Solution {
    position_ecef_m: Option<Vector3>,
    status: &'static str,
    reason: &'static str,
    rank: usize,
    identifiable_2d: bool,
    uncertainty: Uncertainty,
    missing_inputs: Vec<&'static str>,
    provenance: &'static str,
    epochs: usize,
    observations: usize,
    latest_clock_bias_m: Option<f64>,
    clock_provenance: &'static str,
}

struct Linearization {
    rows: Vec<Vector3>,
    residuals: Vec<f64>,
    residuals_m: Vec<f64>,
    latest_clock_bias_m: f64,
}

fn linearize(
    epochs: &[&[RangeObservation]],
    weights: &[f64],
    point: Vector3,
) -> Option<Linearization> {
    let mut result = Linearization {
        rows: Vec::with_capacity(weights.len()),
        residuals: Vec::with_capacity(weights.len()),
        residuals_m: Vec::with_capacity(weights.len()),
        latest_clock_bias_m: 0.0,
    };
    for epoch in epochs {
        let start = result.rows.len();
        let mut total_weight = 0.0;
        let mut mean_gradient = [0.0; 3];
        let mut mean_residual = 0.0;
        for (i, observation) in epoch.iter().enumerate() {
            let (range, gradient) = stationary_range(observation.satellite_m, point, true)?;
            let residual = observation.pseudorange_m - range;
            let weight = weights[start + i];
            total_weight += weight;
            mean_residual += residual * weight;
            for (mean, component) in mean_gradient.iter_mut().zip(gradient) {
                *mean += component * weight;
            }
            result.rows.push(gradient);
            result.residuals_m.push(residual);
        }
        mean_gradient = mean_gradient.map(|sum| sum / total_weight);
        mean_residual /= total_weight;
        result.latest_clock_bias_m = mean_residual;

        // Eliminate this epoch's clock column by subtracting its weighted mean.
        for (i, gradient) in result.rows[start..].iter_mut().enumerate() {
            let index = start + i;
            let whiten = weights[index].sqrt();
            for (g, mean) in gradient.iter_mut().zip(mean_gradient) {
                *g = (*g - mean) * whiten;
            }
            result.residuals_m[index] -= mean_residual;
            result.residuals.push(result.residuals_m[index] * whiten);
        }
    }
    Some(result)
}

fn converge(
    epochs: &[&[RangeObservation]],
    weights: &[f64],
    mut point: Vector3,
    coarse: Vector3,
    search_radius_m: f64,
    result: &mut Solution,
) -> Option<(Vector3, Vec<f64>, f64)> {
    for _ in 0..16 {
        let Some(system) = linearize(epochs, weights, point) else {
            result.reason = "测距方向无效";
            return None;
        };
        let svd = Jacobi::new(system.rows);
        result.rank = svd.rank;
        result.uncertainty.condition_number = svd.observable_condition;
        let order = svd.descending();
        result.uncertainty.axes = order
            .into_iter()
            .rev()
            .filter(|&i| svd.resolved[i])
            .map(|i| 1.0 / svd.values[i])
            .collect();
        if svd.rank != 3
            || !svd.observable_condition.is_some_and(|c| c <= MAX_CONDITION)
            || result.uncertainty.axes[0] > MAX_AXIS_M
        {
            result.reason = "联合观测几何不足以稳定确定三个坐标";
            return None;
        }
        let step = svd.step(&system.residuals);
        if norm(step.into_iter()) < 1e-5 {
            return Some((point, system.residuals_m, system.latest_clock_bias_m));
        }
        for (component, delta) in point.iter_mut().zip(step) {
            *component += delta;
        }
        if point.iter().any(|v| !v.is_finite()) || distance(point, coarse) > search_radius_m {
            result.reason = "联合位置解超出公里级辅助范围";
            return None;
        }
    }
    result.reason = "联合伪距估计未收敛";
    None
}

pub(crate) fn fit(
    windows: &[Vec<RangeObservation>],
    coarse: Vector3,
    search_radius_m: f64,
    robust: bool,
) -> Solution {
    let mut result = Solution {
        position_ecef_m: None,
        status: "underdetermined",
        reason: "缺少至少两个包含独立伪距的有效历元",
        rank: 0,
        identifiable_2d: false,
        uncertainty: Uncertainty::default(),
        missing_inputs: vec!["independent_multi_epoch_code_ranges"],
        provenance: "unavailable",
        epochs: 0,
        observations: 0,
        latest_clock_bias_m: None,
        clock_provenance: "unavailable",
    };
    if windows.len() > MAX_EPOCHS || !windows.iter().all(|w| valid_ranges(w)) {
        result.status = "unavailable";
        result.reason = "观测窗长度或伪距字段无效";
        return result;
    }
    let epochs: Vec<_> = windows
        .iter()
        .map(Vec::as_slice)
        .filter(|w| w.len() > 1)
        .collect();
    let mut weights: Vec<_> = epochs
        .iter()
        .flat_map(|w| w.iter().map(|o| o.sigma_m.recip().powi(2)))
        .collect();
    result.epochs = epochs.len();
    result.observations = weights.len();
    if !weights
        .iter()
        .all(|weight| weight.is_finite() && *weight > 0.0)
    {
        result.status = "unavailable";
        result.reason = "伪距权重无效";
        return result;
    }
    if epochs.len() < 2 {
        return result;
    }
    let Some((mut point, residuals, mut clock)) = converge(
        &epochs,
        &weights,
        coarse,
        coarse,
        search_radius_m,
        &mut result,
    ) else {
        return result;
    };
    if robust {
        let mut absolute: Vec<_> = residuals.iter().map(|error| error.abs()).collect();
        absolute.sort_unstable_by(f64::total_cmp);
        let median = absolute[absolute.len() / 2];
        let cutoff_m = (3.0 * median / 0.674_489_75).max(0.5);
        for (weight, residual) in weights.iter_mut().zip(residuals) {
            *weight *= (cutoff_m / residual.abs()).min(1.0);
        }
        let Some((refined, _, fitted_clock)) = converge(
            &epochs,
            &weights,
            point,
            coarse,
            search_radius_m,
            &mut result,
        ) else {
            return result;
        };
        point = refined;
        clock = fitted_clock;
    }
    result.position_ecef_m = Some(point);
    result.status = "available";
    result.reason = "静止天线的多历元 IQ 伪距联合解";
    result.identifiable_2d = true;
    result.missing_inputs.clear();
    result.provenance = "derived";
    // A clock for a missing latest slot must not be labelled current.
    if windows.last().is_some_and(|w| w.len() > 1) {
        result.latest_clock_bias_m = Some(clock);
        result.clock_provenance = "fitted_nuisance";
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geodesy::WGS84_A;

    #[test]
    fn estimates_one_position_with_independent_clocks_and_withholds_degenerate_geometry() {
        let truth = [WGS84_A + 32.0, -15.0, 19.0];
        let sites = [
            [26e6, 0.0, 0.0],
            [21e6, 16e6, 0.0],
            [17e6, -20e6, 0.0],
            [23e6, 0.0, 12e6],
            [16e6, 0.0, -21e6],
        ];
        let windows: Vec<Vec<_>> = [500.0, -72.0, 6000.0]
            .into_iter()
            .map(|clock| {
                sites
                    .iter()
                    .map(|&satellite_m| RangeObservation {
                        satellite_m,
                        pseudorange_m: stationary_range(satellite_m, truth, true).unwrap().0
                            + clock,
                        sigma_m: 1.0,
                    })
                    .collect()
            })
            .collect();
        let coarse = [WGS84_A + 1200.0, -3500.0, 1000.0];
        let joint = fit(&windows, coarse, 12_000.0, true);
        assert!(distance(joint.position_ecef_m.unwrap(), truth) < 1e-4);
        assert!((joint.latest_clock_bias_m.unwrap() - 6000.0).abs() < 1e-4);
        assert_eq!(joint.rank, 3);
        let rotating_subsets: Vec<_> = windows
            .iter()
            .enumerate()
            .map(|(i, window)| {
                (0..3)
                    .map(|offset| window[(i + offset) % window.len()])
                    .collect()
            })
            .collect();
        let joint = fit(&rotating_subsets, coarse, 12_000.0, true);
        assert!(distance(joint.position_ecef_m.unwrap(), truth) < 1e-4);
        let mut with_outlier = windows.clone();
        with_outlier[1][0].pseudorange_m += 25.0;
        let unweighted = fit(&with_outlier, coarse, 12_000.0, false);
        let robust = fit(&with_outlier, coarse, 12_000.0, true);
        assert!(
            distance(robust.position_ecef_m.unwrap(), truth)
                < distance(unweighted.position_ecef_m.unwrap(), truth)
        );
        let degenerate: Vec<_> = windows.iter().map(|w| w[..1].to_vec()).collect();
        let withheld = fit(&degenerate, coarse, 12_000.0, true);
        assert!(withheld.position_ecef_m.is_none());
        assert!(withheld.latest_clock_bias_m.is_none());
    }
}
