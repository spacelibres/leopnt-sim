//! Pseudorange window fits with one receiver clock bias per ADC epoch.
use super::{
    distance, empirical_range_sigma_m, norm, position_ellipsoid, valid_ranges, vertical_sigma_m,
    Jacobi, Matrix3, RangeObservation, Vector3,
};
use crate::simulation::propagation::stationary_range;
use serde::{Deserialize, Serialize};

const MAX_EPOCHS: usize = 25;
const MAX_CONDITION: f64 = 1e8;
pub(crate) const MAX_AXIS_M: f64 = 100.0;
const SHORT_STEPS: u32 = 5;
const LONG_STEPS: u32 = 15;
pub(crate) const SHORT_RECOVERY_STEPS: u32 = 8;
const AGREEMENT_M: f64 = 0.5;
const AGE_HALF_LIFE_S: f64 = 0.8;
const SCREEN_MIN_RESIDUAL_M: f64 = 2.0;
const SCREEN_RESIDUAL_RATIO: f64 = 2.0;

pub(crate) fn coarse_grid(origin: Vector3) -> Vector3 {
    origin.map(|v| (v / 10_000.0).round() * 10_000.0)
}

#[derive(Serialize, Default)]
struct Uncertainty {
    axes: Vec<f64>,
    condition_number: Option<f64>,
    vertical_sigma_m: Option<f64>,
}

#[derive(Serialize)]
pub(crate) struct Solution {
    pub(crate) position_ecef_m: Option<Vector3>,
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

#[derive(Clone, Copy)]
struct Epoch<'a> {
    offset_s: f64,
    ranges: &'a [RangeObservation],
    weight: f64,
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
        let offset = epoch.offset_s;
        let acceleration_factor = 0.5 * offset * offset;
        let point = std::array::from_fn(|i| {
            state[i] + state.get(i + 3).map_or(0.0, |v| v * offset)
                + state.get(i + 6).map_or(0.0, |a| a * acceleration_factor)
        });
        let start = result.rows.len();
        let mut total_weight = 0.0;
        let mut mean_gradient = [0.0; N];
        let mut mean_residual = 0.0;
        for (i, observation) in epoch.ranges.iter().enumerate() {
            let (range, gradient) = stationary_range(observation.satellite_m, point, true)?;
            let gradient: [f64; N] = std::array::from_fn(|i| {
                gradient[i % 3] * [1.0, offset, acceleration_factor][i / 3]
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
            weight: 1.0,
        })
        .collect();
    fit_epochs(&epochs, coarse, coarse, search_radius_m, robust, 2)
}

/// Result of fitting one position and an independent clock per range group.
/// Unit axes describe geometry alone. Weighted axes use the supplied range sigmas.
pub(crate) struct CodeEpochFit {
    pub(crate) position: Option<Vector3>,
    pub(crate) spatial_rank: usize,
    pub(crate) condition: Option<f64>,
    pub(crate) unit_axes: Vec<f64>,
    pub(crate) weighted_axes_m: Vec<f64>,
    pub(crate) unit_covariance: Option<Matrix3>,
    pub(crate) weighted_covariance_m2: Option<Matrix3>,
    pub(crate) reason: &'static str,
}

pub(crate) fn fit_code_epoch(groups: &[Vec<RangeObservation>], seed: Vector3) -> CodeEpochFit {
    let epochs: Vec<_> = groups
        .iter()
        .map(|ranges| Epoch { offset_s: 0.0, ranges, weight: 1.0 })
        .collect();
    let fit = fit_epochs(&epochs, seed, seed, f64::INFINITY, false, 1);
    let position = fit.position_ecef_m;
    let mut unit_axes = Vec::new();
    let mut weighted_axes_m = Vec::new();
    let mut unit_covariance = None;
    let mut weighted_covariance_m2 = None;
    if let Some(position) = position {
        let active: Vec<_> = epochs.into_iter().filter(|group| group.ranges.len() > 1).collect();
        let weights: Vec<_> = active.iter().flat_map(|group| group.ranges.iter()
            .map(|range| range.sigma_m.recip().powi(2))).collect();
        let uncertainty = |weights: &[f64]| {
            let Some(system) = linearize(&active, weights, position) else {
                return (Vec::new(), None);
            };
            let svd = Jacobi::new(system.rows);
            let axes = svd.descending().into_iter().rev().filter(|&i| svd.resolved[i])
                .map(|i| svd.values[i].recip()).collect();
            let covariance = (svd.rank == 3).then(|| {
                std::array::from_fn(|i| std::array::from_fn(|j| {
                    (0..3).map(|k| svd.vectors[i][k] * svd.vectors[j][k] / svd.values[k].powi(2)).sum()
                }))
            }).and_then(super::inertial::position_covariance);
            (axes, covariance)
        };
        (unit_axes, unit_covariance) = uncertainty(&vec![1.0; weights.len()]);
        (weighted_axes_m, weighted_covariance_m2) = if weights.iter().all(|&weight| weight == 1.0) {
            (unit_axes.clone(), unit_covariance)
        } else {
            uncertainty(&weights)
        };
    }
    CodeEpochFit {
        position,
        spatial_rank: fit.rank,
        condition: fit.uncertainty.condition_number,
        unit_axes,
        weighted_axes_m,
        unit_covariance,
        weighted_covariance_m2,
        reason: fit.reason,
    }
}

fn fit_epochs<const N: usize>(
    windows: &[Epoch<'_>],
    seed: [f64; N],
    coarse: Vector3,
    search_radius_m: f64,
    robust: bool,
    minimum_groups: usize,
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
            weight: w.weight,
        })
        .collect();
    let mut weights: Vec<_> = epochs
        .iter()
        .flat_map(|w| {
            w.ranges
                .iter()
                .map(|o| w.weight * o.sigma_m.recip().powi(2))
        })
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
    if epochs.len() < minimum_groups {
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
    result.reason = if N >= 6 {
        "最新历元的动点 IQ 伪距联合解"
    } else {
        "静止天线的多历元 IQ 伪距联合解"
    };
    result.velocity_ecef_m_s = point.get(3..6).map(|v| [v[0], v[1], v[2]]);
    result.identifiable_2d = true;
    result.missing_inputs.clear();
    result.provenance = "derived";
    // Empirical sigma calibration: the fixed per-range prior (≈21 m) overstates
    // the observed scatter, so rescale the reported covariance to the post-fit
    // residual RMS. The position point is unchanged because every accepted
    // range shares the same prior sigma.
    let prior_sigma_m = representative_sigma_m(&epochs);
    if let Some(empirical) = empirical_range_sigma_m(&residuals, N) {
        if prior_sigma_m > 0.0 {
            let scale = empirical / prior_sigma_m;
            for axis in &mut result.uncertainty.axes {
                *axis *= scale;
            }
            if let Some(vertical) = &mut result.uncertainty.vertical_sigma_m {
                *vertical *= scale;
            }
        }
    }
    // A clock for a missing latest slot must not be labelled current.
    if let Some(latest) = windows.last().filter(|w| w.ranges.len() > 1) {
        result.latest_clock_bias_m = Some(clock);
        result.clock_provenance = "fitted_nuisance";
        result.latest_residuals_m =
            Some(residuals.split_off(residuals.len() - latest.ranges.len()));
    }
    result
}

/// Root-mean-square of the per-range prior sigma across the fitted epochs.
/// Used as the denominator when rescaling the prior-scaled covariance to the
/// empirical post-fit residual sigma.
fn representative_sigma_m(epochs: &[Epoch]) -> f64 {
    let mut count = 0.0;
    let mut sum_sq = 0.0;
    for epoch in epochs {
        for observation in epoch.ranges {
            sum_sq += observation.sigma_m * observation.sigma_m;
            count += 1.0;
        }
    }
    if count == 0.0 {
        return 0.0;
    }
    (sum_sq / count).sqrt()
}

#[derive(Deserialize)]
pub(crate) struct TimedRanges {
    pub(crate) step: u32,
    #[serde(default)]
    pub(crate) adc_sample: Option<u64>,
    pub(crate) ranges: Vec<RangeObservation>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WindowOptions {
    pub(crate) adaptive: bool,
    pub(crate) robust: bool,
    pub(crate) screen: bool,
    pub(crate) age_weight: bool,
    pub(crate) fixed_position: bool,
    pub(crate) window_steps: Option<u32>,
    #[serde(skip)]
    pub(crate) estimate_acceleration: bool,
}

#[derive(Serialize)]
pub(crate) struct WindowSolution {
    #[serde(flatten)]
    solution: Solution,
    window_s: f64,
    observation_step: u32,
    screening: Option<&'static str>,
    rejected_step: Option<u32>,
    epoch_weights: Vec<(u32, f64)>,
}

impl WindowSolution {
    pub(crate) fn position(&self) -> Option<Vector3> {
        self.solution.position_ecef_m
    }

    pub(crate) fn reason(&self) -> &'static str {
        self.solution.reason
    }

    pub(crate) fn velocity(&self) -> Option<Vector3> {
        self.solution.velocity_ecef_m_s
    }

    pub(crate) fn vertical_sigma(&self) -> Option<f64> {
        self.solution.uncertainty.vertical_sigma_m
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let mid = values.len() / 2;
    (values[(values.len() - 1) / 2] + values[mid]) / 2.0
}

// Compare each epoch against the same position model fitted without that epoch.
fn isolated_epoch<const N: usize>(
    epochs: &[(u32, Epoch<'_>)],
    seed: [f64; N],
    coarse: Vector3,
    radius: f64,
) -> Option<usize> {
    let mut scores = Vec::new();
    for (i, (_, epoch)) in epochs.iter().enumerate() {
        if epoch.ranges.len() < 4 {
            continue;
        }
        let support: Vec<_> = epochs
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, (_, window))| *window)
            .collect();
        let model = fit_epochs(&support, seed, coarse, radius, false, 2);
        let Some(point) = model.position_ecef_m else {
            continue;
        };
        let prediction = model.velocity_ecef_m_s.map_or(point, |velocity|
            std::array::from_fn(|j| point[j] + velocity[j] * epoch.offset_s));
        let Some(mut residuals) = epoch
            .ranges
            .iter()
            .map(|observation| {
                stationary_range(observation.satellite_m, prediction, true)
                    .map(|(range, _)| observation.pseudorange_m - range)
            })
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let clock = median(&mut residuals);
        for value in &mut residuals {
            *value = (*value - clock).abs();
        }
        scores.push((i, median(&mut residuals)));
    }
    if scores.len() < 3 {
        return None;
    }
    scores.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    let (index, largest) = scores.pop()?;
    let mut others: Vec<_> = scores.iter().map(|(_, score)| *score).collect();
    let cutoff = SCREEN_MIN_RESIDUAL_M.max(SCREEN_RESIDUAL_RATIO * median(&mut others));
    (largest > cutoff && largest > 1.5 * scores.last()?.1).then_some(index)
}

pub(crate) fn fit_window(
    windows: &[TimedRanges],
    step: u32,
    coarse: Vector3,
    search_radius_m: f64,
    options: WindowOptions,
) -> Result<WindowSolution, &'static str> {
    let terminal_sample = windows.last().and_then(|w| w.adc_sample);
    let max_window = if options.fixed_position { MAX_EPOCHS as u32 } else { LONG_STEPS };
    if windows.len() > max_window as usize
        || windows.windows(2).any(|w| w[0].step >= w[1].step)
        || windows.iter().any(|w| w.step > step)
    {
        return Err("联合观测历元必须按时间排序且不晚于当前窗");
    }
    if terminal_sample.is_some() && windows.last().is_some_and(|w| w.step != step)
        || windows.iter().any(|w| w.adc_sample.is_some() != terminal_sample.is_some())
        || windows.windows(2).any(|w| w[0].adc_sample > w[1].adc_sample
            || w[0].adc_sample.is_some() && w[0].adc_sample == w[1].adc_sample)
    {
        return Err("Ku 联合观测须提供严格递增的 ADC 样点及当前观测窗");
    }
    let seed = [coarse[0], coarse[1], coarse[2], 0.0, 0.0, 0.0];
    let fit_for = |width: u32, minimum: usize| {
        let mut epochs: Vec<_> = windows
            .iter()
            .filter(|w| step - w.step < width && w.ranges.len() >= 2)
            .map(|w| {
                (
                    w.step,
                    Epoch {
                        offset_s: terminal_sample.zip(w.adc_sample).map_or(
                            -f64::from(step - w.step) / 5.0,
                            |(terminal, sample)| -((terminal - sample) as f64) / f64::from(crate::iq::SAMPLE_RATE_HZ),
                        ),
                        ranges: &w.ranges,
                        weight: 1.0,
                    },
                )
            })
            .collect();
        let ready = step >= width - 1
            && epochs.len() >= minimum
            && epochs.last().is_some_and(|(latest, _)| *latest == step);
        let can_screen = ready && epochs.len() > minimum && options.screen;
        let rejected_step = if can_screen && epochs.iter().all(|(_, w)| valid_ranges(w.ranges)) {
            let excluded = if options.fixed_position {
                isolated_epoch(&epochs, coarse, coarse, search_radius_m)
            } else {
                isolated_epoch(&epochs, seed, coarse, search_radius_m)
            };
            excluded.map(|index| epochs.remove(index).0)
        } else {
            None
        };
        let screening = options.screen.then_some(match rejected_step {
            Some(rejected) if rejected == step => "rejected_current",
            Some(_) => "rejected_historical",
            None if can_screen => "no_rejection",
            None => "insufficient_history",
        });
        if options.age_weight {
            for (_, epoch) in &mut epochs {
                epoch.weight = (epoch.offset_s / AGE_HALF_LIFE_S).exp2();
            }
        }
        // A prediction from earlier windows is useful for screening only.
        let accepted: Vec<_> = if ready && rejected_step != Some(step) {
            epochs.iter().map(|(_, epoch)| *epoch).collect()
        } else {
            Vec::new()
        };
        let mut solution = if options.fixed_position {
            fit_epochs(&accepted, coarse, coarse, search_radius_m, options.robust, 2)
        } else if options.estimate_acceleration {
            let initial = [seed[0], seed[1], seed[2], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            fit_epochs(&accepted, initial, coarse, search_radius_m, options.robust, 2)
        } else {
            fit_epochs(&accepted, seed, coarse, search_radius_m, options.robust, 2)
        };
        if rejected_step == Some(step) {
            solution.reason = "当前观测窗未通过跨历元一致性筛选";
            solution.missing_inputs = vec!["consistent_current_epoch"];
        }
        WindowSolution {
            solution,
            window_s: f64::from(width) / 5.0,
            observation_step: step,
            screening,
            rejected_step,
            epoch_weights: if accepted.is_empty() {
                Vec::new()
            } else {
                epochs
                    .iter()
                    .map(|(step, epoch)| (*step, epoch.weight))
                    .collect()
            },
        }
    };
    if let Some(width) = options.window_steps {
        if !(SHORT_STEPS..=max_window).contains(&width) {
            return Err("联合拟合窗口超出支持范围");
        }
        // Retain the static receiver's two-epoch minimum for a configured window.
        // A recovery window must still cover at least half of its eight periods.
        let minimum = if options.fixed_position && width != SHORT_RECOVERY_STEPS {
            2
        } else {
            (width as usize).div_ceil(2)
        };
        return Ok(fit_for(width, minimum));
    }
    let short = fit_for(SHORT_STEPS, if options.fixed_position { 2 } else { 3 });
    if options.adaptive && step >= LONG_STEPS - 1 {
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

#[derive(Serialize)]
pub(crate) struct QualityFit {
    pub(crate) joint_fit: WindowSolution,
    quality_estimator: &'static str,
    quality_rejection_reason: Option<&'static str>,
    recovery_trigger: Option<&'static str>,
}

pub(crate) fn fit_weighted_window(
    windows: &[TimedRanges],
    weighted: &[TimedRanges],
    step: u32,
    coarse: Vector3,
    search_radius_m: f64,
    options: WindowOptions,
    recover_short: bool,
) -> Result<QualityFit, &'static str> {
    let fit = |options| -> Result<QualityFit, &'static str> {
        let joint_fit = fit_window(weighted, step, coarse, search_radius_m, options)?;
        if joint_fit.position().is_some() {
            return Ok(QualityFit {
                joint_fit,
                quality_estimator: "weighted",
                quality_rejection_reason: None,
                recovery_trigger: None,
            });
        }
        let quality_rejection_reason = Some(joint_fit.reason());
        let joint_fit = fit_window(windows, step, coarse, search_radius_m, options)?;
        Ok(QualityFit {
            quality_estimator: if joint_fit.position().is_some() { "robust_fallback" } else { "unavailable" },
            joint_fit,
            quality_rejection_reason,
            recovery_trigger: None,
        })
    };
    let nominal = fit(options)?;
    if !recover_short || options.screen || nominal.joint_fit.position().is_some() || step < SHORT_RECOVERY_STEPS - 1 {
        return Ok(nominal);
    }
    let mut recovery = fit(WindowOptions { window_steps: Some(SHORT_RECOVERY_STEPS), ..options })?;
    if recovery.joint_fit.position().is_none() {
        return Ok(nominal);
    }
    recovery.recovery_trigger = Some(nominal.joint_fit.reason());
    Ok(recovery)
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
                        adc_sample: None,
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
        let fit = fit_window(
            &windows,
            14,
            origin,
            12_000.0,
            WindowOptions {
                adaptive: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(fit.window_s, 3.0);
        assert_eq!(fit.observation_step, 14);
        assert!(
            distance(
                fit.solution.position_ecef_m.unwrap(),
                [origin[0], 56.0, 5.6]
            ) < 1e-4
        );
        assert!(distance(fit.solution.velocity_ecef_m_s.unwrap(), [0.0, 20.0, 2.0]) < 1e-4);
        let turning = fit_window(
            &make(true),
            14,
            origin,
            12_000.0,
            WindowOptions {
                adaptive: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(turning.window_s, 1.0);
        assert!(turning.solution.position_ecef_m.is_some());
        let recovery = WindowOptions {
            window_steps: Some(15),
            estimate_acceleration: true,
            ..Default::default()
        };
        let accelerating = make(true);
        let current = fit_window(&accelerating, 14, origin, 12_000.0, recovery).unwrap();
        assert_eq!(current.observation_step, 14);
        assert_eq!(current.solution.rank, 9);
        assert!(
            distance(
                current.solution.position_ecef_m.unwrap(),
                [origin[0] + 4.0 * 2.8_f64.powi(2), 56.0, 5.6],
            ) < 1e-4
        );
        let gap = fit_window(&accelerating, 15, origin, 12_000.0, recovery).unwrap();
        assert!(gap.solution.position_ecef_m.is_none());
        let gap = fit_window(
            &windows,
            15,
            origin,
            12_000.0,
            WindowOptions {
                adaptive: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(gap.solution.position_ecef_m.is_none());
        assert!(fit_window(
            &windows,
            13,
            origin,
            12_000.0,
            WindowOptions {
                adaptive: true,
                ..Default::default()
            }
        )
        .is_err());

        let mut contaminated = make(false);
        contaminated[14].ranges[1].pseudorange_m += 25.0;
        let regular = fit_window(
            &contaminated,
            14,
            origin,
            12_000.0,
            WindowOptions::default(),
        )
        .unwrap();
        let robust = fit_window(
            &contaminated,
            14,
            origin,
            12_000.0,
            WindowOptions {
                robust: true,
                ..Default::default()
            },
        )
        .unwrap();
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
    fn screens_whole_epochs_without_publishing_a_prediction() {
        let origin = [WGS84_A, 0.0, 0.0];
        let satellites = [
            [26e6, 0.0, 0.0],
            [21e6, 16e6, 0.0],
            [17e6, -20e6, 0.0],
            [23e6, 0.0, 12e6],
            [16e6, 0.0, -21e6],
        ];
        let make = |corrupt, accelerating| -> Vec<_> {
            (0..5)
                .map(|step| {
                    let t = f64::from(step) / 5.0;
                    let mut point = [origin[0], 20.0 * t, 2.0 * t];
                    if accelerating {
                        point[0] += 4.0 * t * t;
                    }
                    if corrupt == Some(step) {
                        point[0] += 18.0;
                        point[1] += 12.0;
                    }
                    TimedRanges {
                        step,
                        adc_sample: None,
                        ranges: satellites
                            .iter()
                            .map(|&satellite_m| RangeObservation {
                                satellite_m,
                                pseudorange_m: stationary_range(satellite_m, point, true)
                                    .unwrap()
                                    .0
                                    + 1000.0 * t,
                                sigma_m: 1.0,
                            })
                            .collect(),
                    }
                })
                .collect()
        };
        let options = WindowOptions {
            screen: true,
            age_weight: true,
            ..Default::default()
        };
        let clean = fit_window(&make(None, true), 4, origin, 12_000.0, options).unwrap();
        assert_eq!(clean.screening, Some("no_rejection"));
        assert_eq!(clean.epoch_weights.first(), Some(&(0, 0.5)));
        assert_eq!(clean.epoch_weights.last(), Some(&(4, 1.0)));
        let mut single = make(None, false);
        single[2].ranges[0].pseudorange_m += 25.0;
        let single_fault = fit_window(&single, 4, origin, 12_000.0, options).unwrap();
        assert_eq!(single_fault.rejected_step, None);
        let historical = fit_window(&make(Some(2), false), 4, origin, 12_000.0, options).unwrap();
        assert_eq!(historical.rejected_step, Some(2));
        assert_eq!(historical.solution.epochs, 4);
        assert!(
            distance(
                historical.solution.position_ecef_m.unwrap(),
                [origin[0], 16.0, 1.6]
            ) < 1e-4
        );
        let current = fit_window(&make(Some(4), false), 4, origin, 12_000.0, options).unwrap();
        assert_eq!(current.screening, Some("rejected_current"));
        assert!(current.solution.position_ecef_m.is_none());
        assert!(current.solution.latest_residuals_m.is_none());
    }

    #[test]
    fn fixed_windows_use_one_position_across_clocks_and_hold_back_a_rejected_current_epoch() {
        let origin = [WGS84_A, 0.0, 0.0];
        let truth = [WGS84_A + 14.0, 19.0, -7.0];
        let satellites = [
            [26e6, 0.0, 0.0], [21e6, 16e6, 0.0], [17e6, -20e6, 0.0],
            [23e6, 0.0, 12e6], [16e6, 0.0, -21e6],
        ];
        let windows: Vec<_> = (0..25).map(|step| TimedRanges {
            step,
            adc_sample: None,
            ranges: satellites.iter().map(|&satellite_m| RangeObservation {
                satellite_m,
                pseudorange_m: stationary_range(satellite_m, truth, true).unwrap().0
                    + 11.0 * f64::from(step),
                sigma_m: 1.0,
            }).collect(),
        }).collect();
        let fixed = WindowOptions { fixed_position: true, robust: true, ..Default::default() };
        let full = fit_window(&windows, 24, origin, 12_000.0,
            WindowOptions { window_steps: Some(25), ..fixed }).unwrap();
        assert_eq!(full.solution.rank, 3);
        assert!(full.solution.velocity_ecef_m_s.is_none());
        assert_eq!(full.window_s, 5.0);
        assert!(distance(full.position().unwrap(), truth) < 1e-5);
        assert!((full.solution.latest_clock_bias_m.unwrap() - 264.0).abs() < 1e-5);

        let adaptive = fit_window(&windows[..15], 14, origin, 12_000.0,
            WindowOptions { adaptive: true, ..fixed }).unwrap();
        assert_eq!(adaptive.window_s, 3.0);
        let age = fit_window(&windows[..5], 4, origin, 12_000.0,
            WindowOptions { age_weight: true, ..fixed }).unwrap();
        assert_eq!(age.epoch_weights.first(), Some(&(0, 0.5)));
        let mut fault: Vec<_> = windows.into_iter().take(5).collect();
        for observation in &mut fault[4].ranges {
            observation.pseudorange_m = stationary_range(
                observation.satellite_m, [truth[0] + 18.0, truth[1] + 12.0, truth[2]], true,
            ).unwrap().0;
        }
        let screened = fit_window(&fault, 4, origin, 12_000.0,
            WindowOptions { screen: true, ..fixed }).unwrap();
        assert_eq!(screened.screening, Some("rejected_current"));
        assert!(screened.position().is_none());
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
