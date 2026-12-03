//! Estimate displacement from unbroken, time-differenced carrier phase.
use super::super::{carrier, observations, propagation, rinex, Vector, C};
use super::{checked_ecef, norm, velocity::ClockDrift, Fix, Range, MAX_GEOMETRY_DOP};
use crate::{navigation::rates, simulation::numerics::dot};
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_INTERVAL_S: f64 = 1.0;

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) residual_m: f64,
    pub(super) doppler_difference_m: Option<f64>,
}

#[derive(Serialize)]
pub(super) struct Solution {
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    rank: usize,
    identifiable_2d: bool,
    condition_number: Option<f64>,
    velocity_dop: Option<f64>,
    uncertainty: Uncertainty,
    missing_inputs: Vec<&'static str>,
    previous_gps_seconds: Option<i64>,
    previous_gps_picoseconds: Option<u64>,
    interval_s: Option<f64>,
    displacement_ecef_m: Option<Vector>,
    average_velocity_ecef_m_s: Option<Vector>,
    clock_drifts: Vec<ClockDrift>,
    paired_counts: [usize; 2],
    residual_degrees_of_freedom: Option<usize>,
    residual_sigma_m: Option<f64>,
    reference_velocity_error_m_s: Option<f64>,
}

#[derive(Default, Serialize)]
struct Uncertainty {
    axes: Vec<f64>,
}

#[derive(Serialize)]
pub(super) struct Summary {
    residual_limit_m: f64,
    doppler_difference_limit_m: Option<f64>,
    available_intervals: usize,
    reference_intervals: usize,
    reference_velocity_rmse_m_s: Option<f64>,
}

impl Solution {
    fn unavailable() -> Self {
        Self {
            status: "unavailable",
            reason: "缺少上一观测历元",
            provenance: "unavailable",
            rank: 0,
            identifiable_2d: false,
            condition_number: None,
            velocity_dop: None,
            uncertainty: Uncertainty::default(),
            missing_inputs: vec!["consecutive_carrier_phase_and_code_geometry"],
            previous_gps_seconds: None,
            previous_gps_picoseconds: None,
            interval_s: None,
            displacement_ecef_m: None,
            average_velocity_ecef_m_s: None,
            clock_drifts: Vec::new(),
            paired_counts: [0; 2],
            residual_degrees_of_freedom: None,
            residual_sigma_m: None,
            reference_velocity_error_m_s: None,
        }
    }
}

struct Pair {
    range_index: usize,
    satellite_at_end_m: Vector,
    initial_range_m: f64,
    corrected_phase_change_m: f64,
}

fn pair(
    range_index: usize,
    previous: &Range,
    current: &mut Range,
    anchor_m: Vector,
    interval_s: f64,
    doppler_limit_m: Option<f64>,
) -> Result<(usize, Pair), &'static str> {
    let (Some(old_phase), Some(phase)) = (
        previous.observed_carrier_phase,
        current.observed_carrier_phase,
    ) else {
        return Err("两端缺少同频载波相位");
    };
    if old_phase
        .loss_of_lock_indicator
        .is_some_and(|flag| flag & 2 != 0)
        || phase
            .loss_of_lock_indicator
            .is_some_and(|flag| flag & 3 != 0)
    {
        return Err("相位失锁或半周标记");
    }
    if !previous.used || !current.used {
        return Err("卫星未通过两端伪距解算");
    }
    if current.nav_record_index.is_none() || current.nav_record_index != previous.nav_record_index {
        return Err("两端使用的广播星历记录不同");
    }
    let system = if current.id.starts_with('G') {
        rinex::System::Gps
    } else {
        rinex::System::Bds
    };
    let group = usize::from(system == rinex::System::Bds);
    let (Some(initial_satellite), Some(satellite_at_end_m), Some(old_clock), Some(clock)) = (
        previous.satellite_ecef_at_emission_m,
        current.satellite_ecef_at_emission_m,
        previous.satellite_clock_s,
        current.satellite_clock_s,
    ) else {
        return Err("缺少发射端星位或钟差");
    };
    let (initial_range_m, _) = propagation::stationary_range(initial_satellite, anchor_m, true)
        .ok_or("上一历元光行时不可用")?;
    let wavelength_m = C / carrier(system) as f64;
    let phase_change_cycles = phase.cycles - old_phase.cycles;
    // RINEX Doppler is positive for approach. The trapezoid integrates the
    // two instantaneous rates over the same interval as the phase change.
    current.tdcp_doppler_difference_m = previous
        .observed_doppler_hz
        .zip(current.observed_doppler_hz)
        .map(|(old, now)| wavelength_m * (phase_change_cycles + (old + now) * 0.5 * interval_s))
        .filter(|difference| difference.is_finite());
    if let Some(limit_m) = doppler_limit_m {
        match current.tdcp_doppler_difference_m {
            Some(difference) if difference.abs() <= limit_m => {}
            Some(_) => return Err("载波相位变化与两端多普勒积分不一致"),
            None => return Err("缺少两端多普勒以复核相位变化"),
        }
    }
    Ok((
        group,
        Pair {
            range_index,
            satellite_at_end_m,
            initial_range_m,
            corrected_phase_change_m: wavelength_m * phase_change_cycles + C * (clock - old_clock),
        },
    ))
}

fn linearized_rows(
    pairs: &[Pair],
    candidate_m: Vector,
    interval_s: f64,
) -> Option<Vec<rates::Observation>> {
    pairs
        .iter()
        .map(|pair| {
            let (final_range_m, projection) =
                propagation::stationary_range(pair.satellite_at_end_m, candidate_m, true)?;
            Some(rates::Observation {
                projection,
                corrected_rate_m_s: (pair.corrected_phase_change_m
                    - (final_range_m - pair.initial_range_m))
                    / interval_s,
            })
        })
        .collect()
}

pub(super) fn solve(
    current: &mut Fix,
    epoch: &observations::RecordedEpoch,
    previous: Option<(&Fix, &observations::RecordedEpoch)>,
    declared_interval_s: Option<f64>,
    limits: Limits,
) -> Solution {
    let mut solution = Solution::unavailable();
    let Some((previous, previous_epoch)) = previous else {
        return solution;
    };
    let interval_s = observations::interval_s(previous_epoch, epoch);
    solution.previous_gps_seconds = Some(previous_epoch.gps_seconds);
    solution.previous_gps_picoseconds = Some(previous_epoch.gps_picoseconds);
    solution.interval_s = Some(interval_s);
    if epoch.phase_break_before {
        solution.reason = "两历元间有断电或 RINEX 事件，暂停相位差分";
        return solution;
    }
    if !(0.0 < interval_s && interval_s <= MAX_INTERVAL_S)
        || declared_interval_s.is_some_and(|nominal| interval_s > 1.5 * nominal)
    {
        solution.reason = "两历元间隔超出载波相位差分门限";
        return solution;
    }
    let (Some(anchor_m), Some(endpoint_m)) = (previous.position_ecef_m, current.position_ecef_m)
    else {
        solution.reason = "缺少两端通过质量门限的伪距位置";
        return solution;
    };
    let previous_by_satellite: BTreeMap<_, _> = previous
        .ranges
        .iter()
        .map(|range| (range.id.as_str(), range))
        .collect();
    let mut pairs = [Vec::new(), Vec::new()];
    for (index, range) in current.ranges.iter_mut().enumerate() {
        let result = previous_by_satellite
            .get(range.id.as_str())
            .ok_or("前一历元缺少同一卫星")
            .and_then(|previous| {
                pair(
                    index,
                    previous,
                    range,
                    anchor_m,
                    interval_s,
                    limits.doppler_difference_m,
                )
            });
        match result {
            Ok((group, pair)) => pairs[group].push(pair),
            Err(reason) => range.tdcp_reason = Some(reason),
        }
    }
    solution.paired_counts = std::array::from_fn(|index| pairs[index].len());
    if pairs.iter().all(Vec::is_empty) {
        solution.reason = "两历元缺少连续的同星同频相位对";
        return solution;
    }

    let mut velocity_m_s = std::array::from_fn(|i| (endpoint_m[i] - anchor_m[i]) / interval_s);
    for _ in 0..6 {
        let candidate_m = std::array::from_fn(|i| anchor_m[i] + velocity_m_s[i] * interval_s);
        let Some(rows) = linearized_rows(&pairs[0], candidate_m, interval_s)
            .zip(linearized_rows(&pairs[1], candidate_m, interval_s))
            .map(|(gps, bds)| [gps, bds])
        else {
            solution.reason = "当前历元光行时不可用";
            return solution;
        };
        let fit = rates::fit(&rows);
        solution.rank = fit.rank;
        solution.condition_number = fit.condition;
        solution.velocity_dop = fit.unit_axes.map(norm);
        let (Some(step), Some(axes)) = (fit.velocity_m_s, fit.unit_axes) else {
            solution.status = "underdetermined";
            solution.reason = "相位对不足以约束三维位移和各星座钟差变化";
            return solution;
        };
        if norm(axes) > MAX_GEOMETRY_DOP {
            solution.reason = "相位差分几何未通过门限";
            return solution;
        }
        velocity_m_s = std::array::from_fn(|i| velocity_m_s[i] + step[i]);
        if !(norm(velocity_m_s) < C)
            || !checked_ecef(std::array::from_fn(|i| {
                anchor_m[i] + velocity_m_s[i] * interval_s
            }))
        {
            solution.reason = "相位差分位移超出物理或近地范围";
            return solution;
        }
        if norm(step) * interval_s < 1.0e-4 {
            let residuals = rows
                .iter()
                .zip(&fit.biases_m_s)
                .map(|(group, bias)| {
                    let Some(bias) = bias else {
                        return Vec::new();
                    };
                    group
                        .iter()
                        .map(|row| {
                            (row.corrected_rate_m_s - dot(row.projection, step) - bias) * interval_s
                        })
                        .collect()
                })
                .collect::<Vec<Vec<f64>>>();
            let used: usize = residuals.iter().map(Vec::len).sum();
            let dof = used - 3 - fit.biases_m_s.iter().flatten().count();
            solution.residual_degrees_of_freedom = Some(dof);
            if dof == 0 {
                solution.reason = "相位对缺少冗余，无法检验相位跳变";
                return solution;
            }
            let sigma_m = (residuals
                .iter()
                .flatten()
                .map(|error| error.powi(2))
                .sum::<f64>()
                / dof as f64)
                .sqrt();
            solution.residual_sigma_m = Some(sigma_m);
            if sigma_m > limits.residual_m {
                solution.reason = "相位差分残差超限";
                return solution;
            }
            for (index, ((pairs, residuals), bias)) in
                pairs.iter().zip(residuals).zip(fit.biases_m_s).enumerate()
            {
                if let Some(bias) = bias {
                    solution.clock_drifts.push(ClockDrift {
                        system: [rinex::System::Gps, rinex::System::Bds][index],
                        drift_m_s: bias,
                        provenance: "fitted_nuisance",
                    });
                    for (pair, residual_m) in pairs.iter().zip(residuals) {
                        current.ranges[pair.range_index].tdcp_residual_m = Some(residual_m);
                    }
                }
            }
            if sigma_m > 0.0 {
                solution.uncertainty.axes = axes.map(|axis| axis * sigma_m / interval_s).to_vec();
            }
            solution.status = "available";
            solution.reason = "相邻历元载波相位差分平均速度";
            solution.provenance = "derived";
            solution.identifiable_2d = true;
            solution.missing_inputs.clear();
            solution.displacement_ecef_m = Some(velocity_m_s.map(|value| value * interval_s));
            solution.average_velocity_ecef_m_s = Some(velocity_m_s);
            solution.reference_velocity_error_m_s = previous
                .reference_error
                .as_ref()
                .zip(current.reference_error.as_ref())
                .map(|(old, new)| {
                    norm(std::array::from_fn(|i| {
                        velocity_m_s[i]
                            - (new.reference_ecef_m[i] - old.reference_ecef_m[i]) / interval_s
                    }))
                });
            return solution;
        }
    }
    solution.reason = "相位差分位移迭代未收敛";
    solution
}

pub(super) fn summarize(limits: Limits, epochs: &[Fix]) -> Summary {
    let mut available_intervals = 0;
    let mut reference_intervals = 0;
    let mut sum_squares = 0.0;
    for solution in epochs.iter().filter_map(|epoch| epoch.tdcp.as_ref()) {
        available_intervals += usize::from(solution.average_velocity_ecef_m_s.is_some());
        if let Some(error) = solution.reference_velocity_error_m_s {
            reference_intervals += 1;
            sum_squares += error.powi(2);
        }
    }
    Summary {
        residual_limit_m: limits.residual_m,
        doppler_difference_limit_m: limits.doppler_difference_m,
        available_intervals,
        reference_intervals,
        reference_velocity_rmse_m_s: (reference_intervals > 0)
            .then(|| (sum_squares / reference_intervals as f64).sqrt()),
    }
}
