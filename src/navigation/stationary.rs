//! Pseudorange window fits with one receiver clock bias per ADC epoch.
use super::{
    distance, norm, position_ellipsoid, valid_ranges, vertical_sigma_m, Jacobi, RangeObservation,
    Vector3,
};
use crate::simulation::propagation::stationary_range;
use serde::{Deserialize, Serialize};

const MAX_EPOCHS: usize = 25;
const MAX_CONDITION: f64 = 1e8;
const MAX_AXIS_M: f64 = 100.0;
const SHORT_STEPS: u32 = 5;
const LONG_STEPS: u32 = 15;
const AGREEMENT_M: f64 = 0.5;

#[derive(Serialize, Default)]
struct Uncertainty {
    axes: Vec<f64>,
    condition_number: Option<f64>,
    vertical_sigma_m: Option<f64>,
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
    latest_residuals_m: Option<Vec<f64>>,
    downweighted_observations: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    velocity_ecef_m_s: Option<Vector3>,
}

struct Epoch<'a> {
    offset_s: f64,
    ranges: &'a [RangeObservation],
}

struct Linearization<const N: usize> {
    rows: Vec<[f64; N]>,
    residuals: Vec<f64>,
    residuals_m: Vec<f64>,
    latest_clock_bias_m: f64,
}

fn linearize<const N: usize>(
    epochs: &[Epoch<'_>],
    weights: &[f64],
    state: [f64; N],
) -> Option<Linearization<N>> {
    let mut result = Linearization {
        rows: Vec::with_capacity(weights.len()),
        residuals: Vec::with_capacity(weights.len()),
        residuals_m: Vec::with_capacity(weights.len()),
        latest_clock_bias_m: 0.0,
    };
    for epoch in epochs {
        let point = std::array::from_fn(|i| {
            state[i] + state.get(i + 3).map_or(0.0, |v| v * epoch.offset_s)
        });
        let start = result.rows.len();
        let mut total_weight = 0.0;
        let mut mean_gradient = [0.0; N];
        let mut mean_residual = 0.0;
        for (i, observation) in epoch.ranges.iter().enumerate() {
            let (range, gradient) = stationary_range(observation.satellite_m, point, true)?;
            let gradient: [f64; N] = std::array::from_fn(|i| {
                if i < 3 {
                    gradient[i]
                } else {
                    gradient[i - 3] * epoch.offset_s
                }
            });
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

fn converge<const N: usize>(
    epochs: &[Epoch<'_>],
    weights: &[f64],
    mut state: [f64; N],
    coarse: Vector3,
    search_radius_m: f64,
    result: &mut Solution,
) -> Option<([f64; N], Vec<f64>, f64)> {
    for _ in 0..16 {
        let Some(system) = linearize(epochs, weights, state) else {
            result.reason = "测距方向无效";
            return None;
        };
        let svd = Jacobi::new(system.rows);
        result.rank = svd.rank;
        result.uncertainty.condition_number = svd.observable_condition;
        result.uncertainty.axes.clear();
        result.uncertainty.vertical_sigma_m = None;
        if svd.rank != N || !svd.observable_condition.is_some_and(|c| c <= MAX_CONDITION) {
            if N == 3 {
                result.uncertainty.axes = svd
                    .descending()
                    .into_iter()
                    .rev()
                    .filter(|&i| svd.resolved[i])
                    .map(|i| 1.0 / svd.values[i])
                    .collect();
            }
            result.reason = "联合观测几何不足以稳定确定定位状态";
            return None;
        }
        let covariance = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                (0..N)
                    .map(|k| svd.vectors[i][k] * svd.vectors[j][k] / svd.values[k].powi(2))
                    .sum()
            })
        });
        let axes = position_ellipsoid(covariance)?.axes;
        result.uncertainty.axes = axes.to_vec();
        if axes[0] > MAX_AXIS_M {
            result.reason = "联合位置不确定度超过发布门限";
            return None;
        }
        let step = svd.step(&system.residuals);
        if norm(step.into_iter()) < 1e-5 {
            result.uncertainty.vertical_sigma_m =
                Some(vertical_sigma_m([state[0], state[1], state[2]], covariance));
            return Some((state, system.residuals_m, system.latest_clock_bias_m));
        }
        for (component, delta) in state.iter_mut().zip(step) {
            *component += delta;
        }
        if state.iter().any(|v| !v.is_finite())
            || distance([state[0], state[1], state[2]], coarse) > search_radius_m
        {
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
    let epochs: Vec<_> = windows
        .iter()
        .map(|ranges| Epoch {
            offset_s: 0.0,
            ranges,
        })
        .collect();
    fit_epochs(&epochs, coarse, coarse, search_radius_m, robust)
}

fn fit_epochs<const N: usize>(
    windows: &[Epoch<'_>],
    seed: [f64; N],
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
        latest_residuals_m: None,
        downweighted_observations: None,
        velocity_ecef_m_s: None,
    };
    if windows.len() > MAX_EPOCHS || !windows.iter().all(|w| valid_ranges(w.ranges)) {
        result.status = "unavailable";
        result.reason = "观测窗长度或伪距字段无效";
        return result;
    }
    let epochs: Vec<_> = windows
        .iter()
        .filter(|w| w.ranges.len() > 1)
        .map(|w| Epoch {
            offset_s: w.offset_s,
            ranges: w.ranges,
        })
        .collect();
    let mut weights: Vec<_> = epochs
        .iter()
        .flat_map(|w| w.ranges.iter().map(|o| o.sigma_m.recip().powi(2)))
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
    let Some((mut point, mut residuals, mut clock)) = converge(
        &epochs,
        &weights,
        seed,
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
        let mut downweighted = 0;
        for (weight, residual) in weights.iter_mut().zip(&residuals) {
            downweighted += usize::from(residual.abs() > cutoff_m);
            *weight *= (cutoff_m / residual.abs()).min(1.0);
        }
        if downweighted > 0 {
            let Some(refined) = converge(
                &epochs,
                &weights,
                point,
                coarse,
                search_radius_m,
                &mut result,
            ) else {
                return result;
            };
            (point, residuals, clock) = refined;
        }
        result.downweighted_observations = Some(downweighted);
    }
    result.position_ecef_m = Some([point[0], point[1], point[2]]);
    result.status = "available";
    result.reason = if N == 6 {
        "最新历元的动点 IQ 伪距联合解"
    } else {
        "静止天线的多历元 IQ 伪距联合解"
    };
    result.velocity_ecef_m_s = point.get(3..6).map(|v| [v[0], v[1], v[2]]);
    result.identifiable_2d = true;
    result.missing_inputs.clear();
    result.provenance = "derived";
    // A clock for a missing latest slot must not be labelled current.
    if let Some(latest) = windows.last().filter(|w| w.ranges.len() > 1) {
        result.latest_clock_bias_m = Some(clock);
        result.clock_provenance = "fitted_nuisance";
        result.latest_residuals_m =
            Some(residuals.split_off(residuals.len() - latest.ranges.len()));
    }
    result
}

#[derive(Deserialize)]
pub(crate) struct TimedRanges {
    step: u32,
    ranges: Vec<RangeObservation>,
}

#[derive(Serialize)]
pub(crate) struct MovingSolution {
    #[serde(flatten)]
    solution: Solution,
    window_s: f64,
    observation_step: u32,
}

pub(crate) fn fit_moving(
    windows: &[TimedRanges],
    step: u32,
    coarse: Vector3,
    search_radius_m: f64,
    adaptive: bool,
    robust: bool,
) -> Result<MovingSolution, &'static str> {
    if windows.len() > LONG_STEPS as usize
        || windows.windows(2).any(|w| w[0].step >= w[1].step)
        || windows.iter().any(|w| w.step > step)
    {
        return Err("动点观测历元必须按时间排序且不晚于当前窗");
    }
    let seed = [coarse[0], coarse[1], coarse[2], 0.0, 0.0, 0.0];
    let fit_for = |width: u32, minimum: usize| {
        let epochs: Vec<_> = windows
            .iter()
            .filter(|w| step - w.step < width && w.ranges.len() >= 2)
            .map(|w| Epoch {
                offset_s: -f64::from(step - w.step) / 5.0,
                ranges: &w.ranges,
            })
            .collect();
        let ready = step >= width - 1
            && epochs.len() >= minimum
            && epochs.last().is_some_and(|w| w.offset_s == 0.0);
        let solution = fit_epochs(
            if ready { &epochs } else { &[] },
            seed,
            coarse,
            search_radius_m,
            robust,
        );
        MovingSolution {
            solution,
            window_s: f64::from(width) / 5.0,
            observation_step: step,
        }
    };
    let short = fit_for(SHORT_STEPS, 3);
    if adaptive && step >= LONG_STEPS - 1 {
        if let Some(short_position) = short.solution.position_ecef_m {
            let long = fit_for(LONG_STEPS, 12);
            if long
                .solution
                .position_ecef_m
                .is_some_and(|p| distance(p, short_position) <= AGREEMENT_M)
            {
                return Ok(long);
            }
        }
    }
    Ok(short)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geodesy::WGS84_A;

    #[test]
    fn moving_fit_uses_the_latest_epoch_and_falls_back_when_models_disagree() {
        let origin = [WGS84_A, 0.0, 0.0];
        let sites = [
            [26e6, 0.0, 0.0],
            [21e6, 16e6, 0.0],
            [17e6, -20e6, 0.0],
            [23e6, 0.0, 12e6],
            [16e6, 0.0, -21e6],
        ];
        let make = |accelerating| -> Vec<TimedRanges> {
            (0..15)
                .map(|step| {
                    let t = f64::from(step) / 5.0;
                    let point = [
                        origin[0] + if accelerating { 4.0 * t * t } else { 0.0 },
                        20.0 * t,
                        2.0 * t,
                    ];
                    TimedRanges {
                        step,
                        ranges: sites
                            .iter()
                            .map(|&satellite_m| RangeObservation {
                                satellite_m,
                                pseudorange_m: stationary_range(satellite_m, point, true)
                                    .unwrap()
                                    .0
                                    + (t * 800.0).sin() * 200.0,
                                sigma_m: 1.0,
                            })
                            .collect(),
                    }
                })
                .collect()
        };
        let windows = make(false);
        let fit = fit_moving(&windows, 14, origin, 12_000.0, true, false).unwrap();
        assert_eq!(fit.window_s, 3.0);
        assert_eq!(fit.observation_step, 14);
        assert!(
            distance(
                fit.solution.position_ecef_m.unwrap(),
                [origin[0], 56.0, 5.6]
            ) < 1e-4
        );
        assert!(distance(fit.solution.velocity_ecef_m_s.unwrap(), [0.0, 20.0, 2.0]) < 1e-4);
        let turning = fit_moving(&make(true), 14, origin, 12_000.0, true, false).unwrap();
        assert_eq!(turning.window_s, 1.0);
        assert!(turning.solution.position_ecef_m.is_some());
        let gap = fit_moving(&windows, 15, origin, 12_000.0, true, false).unwrap();
        assert!(gap.solution.position_ecef_m.is_none());
        assert!(fit_moving(&windows, 13, origin, 12_000.0, true, false).is_err());

        let mut contaminated = make(false);
        contaminated[14].ranges[1].pseudorange_m += 25.0;
        let regular = fit_moving(&contaminated, 14, origin, 12_000.0, false, false).unwrap();
        let robust = fit_moving(&contaminated, 14, origin, 12_000.0, false, true).unwrap();
        let expected = [origin[0], 56.0, 5.6];
        assert!(
            distance(robust.solution.position_ecef_m.unwrap(), expected)
                < distance(regular.solution.position_ecef_m.unwrap(), expected)
        );
        assert!(robust.solution.downweighted_observations.unwrap() > 0);
        assert!(robust.solution.uncertainty.vertical_sigma_m.unwrap() > 0.0);
        assert_eq!(
            robust.solution.latest_residuals_m.unwrap().len(),
            sites.len()
        );
        assert!(gap.solution.latest_residuals_m.is_none());
    }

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
