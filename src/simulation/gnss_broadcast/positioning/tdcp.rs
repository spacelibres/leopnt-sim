//! Estimate displacement from unbroken, time-differenced carrier phase.
use super::super::{carrier, observations, orbit, propagation, rinex, Orbit, Vector, C};
use super::{
    checked_ecef, code_emission_time, navigation_receipt_cutoff, norm, velocity::ClockDrift, Fix,
    NavIndex, Range, MAX_GEOMETRY_DOP,
};
use crate::{
    navigation::rates,
    simulation::numerics::{dot, sub},
};
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_INTERVAL_S: f64 = 1.0;
// A recorded 1 Hz pair can gain a few nanoseconds when independently
// recorded receiver clock offsets are removed. Preserve the corrected
// duration in the rate equations and only relax the boundary check.
const MAX_CLOCK_CORRECTION_MARGIN_S: f64 = 1e-6;

pub(super) fn supported_interval(interval_s: f64, clock_qualified_recorded_s: Option<f64>) -> bool {
    0.0 < interval_s
        && (interval_s <= MAX_INTERVAL_S
            || clock_qualified_recorded_s.is_some_and(|recorded| {
                0.0 < recorded
                    && recorded <= MAX_INTERVAL_S
                    && interval_s - recorded <= MAX_CLOCK_CORRECTION_MARGIN_S
            }))
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) residual_m: f64,
    pub(super) doppler_difference_m: Option<f64>,
    pub(super) ephemeris_overlap_m: Option<f64>,
    pub(super) exclude_single_fault: bool,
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
    pub(super) average_velocity_ecef_m_s: Option<Vector>,
    #[serde(skip)]
    pub(super) formal_covariance_ecef_m2_s2: Option<rates::Covariance3>,
    clock_drifts: Vec<ClockDrift>,
    paired_counts: [usize; 2],
    residual_degrees_of_freedom: Option<usize>,
    residual_sigma_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fault_exclusion: Option<FaultAudit>,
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
    reference_velocity_p50_m_s: Option<f64>,
    reference_velocity_p95_m_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ephemeris_overlap: Option<OverlapSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fault_exclusion_outcomes: Option<BTreeMap<&'static str, usize>>,
}

#[derive(Serialize)]
struct FaultAudit {
    status: &'static str,
    baseline_residual_sigma_m: Option<f64>,
    baseline_degrees_of_freedom: usize,
    excluded_satellite: Option<String>,
    excluded_prediction_error_m: Option<f64>,
}

#[derive(Serialize)]
struct OverlapSummary {
    limit_m: f64,
    checked_pairs: usize,
    used_pairs: usize,
    outcomes: BTreeMap<&'static str, usize>,
}

#[derive(Serialize)]
pub(super) struct EphemerisOverlap {
    status: &'static str,
    previous_toe_gps_s: Option<f64>,
    selected_toe_gps_s: Option<f64>,
    orbit_difference_m: Option<f64>,
    clock_difference_m: Option<f64>,
    combined_difference_m: Option<f64>,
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
            formal_covariance_ecef_m2_s2: None,
            clock_drifts: Vec::new(),
            paired_counts: [0; 2],
            residual_degrees_of_freedom: None,
            residual_sigma_m: None,
            fault_exclusion: None,
            reference_velocity_error_m_s: None,
        }
    }

    fn set_geometry(&mut self, geometry: &Geometry) {
        self.rank = geometry.rank;
        self.condition_number = geometry.condition;
        self.velocity_dop = geometry.dop;
    }
}

#[derive(Clone, Copy)]
struct Pair {
    range_index: usize,
    satellite_at_end_m: Vector,
    initial_range_m: f64,
    corrected_phase_change_m: f64,
}

struct PairContext<'a> {
    anchor_m: Vector,
    interval_s: f64,
    limits: Limits,
    nav: &'a NavIndex,
    rx_tag_gps: f64,
    cutoff_gps: Option<f64>,
}

fn overlapping_orbit(
    previous: &Range,
    current: &Range,
    context: &PairContext<'_>,
    audit: &mut EphemerisOverlap,
    limit: f64,
) -> Result<Orbit, &'static str> {
    let cutoff = context
        .cutoff_gps
        .ok_or("navigation_receipt_time_missing")?;
    let first_tx = previous.emission_gps_s.ok_or("transmission_time_missing")?;
    let current_tx = current.emission_gps_s.ok_or("transmission_time_missing")?;
    let records = context
        .nav
        .orbits
        .get(&current.id)
        .ok_or("previous_broadcast_missing")?;
    let old = *records
        .get(
            previous
                .nav_record_index
                .ok_or("previous_broadcast_missing")?,
        )
        .ok_or("previous_broadcast_missing")?;
    let observed_code = current.observed_pseudorange_m.ok_or("code_time_missing")?;
    let aligned_tx = code_emission_time(old, context.rx_tag_gps - observed_code / C, old.tgd);
    if aligned_tx <= first_tx
        || !old.available(first_tx, current_tx.max(aligned_tx))
        || old
            .available_gps_s
            .is_some_and(|available| available > cutoff)
    {
        return Err("previous_broadcast_does_not_cover_both_epochs");
    }
    if context
        .nav
        .unhealthy
        .get(&current.id)
        .and_then(|notices| rinex::latest_unhealthy(notices, current_tx.max(aligned_tx), cutoff))
        .is_some_and(|notice| notice.supersedes(old))
    {
        return Err("previous_broadcast_superseded_by_health_notice");
    }
    let selected_position = current
        .satellite_ecef_at_emission_m
        .ok_or("current_broadcast_state_missing")?;
    let selected_clock = current
        .satellite_clock_s
        .ok_or("current_broadcast_state_missing")?;
    let same_time = orbit(old, current_tx);
    let orbit_difference = norm(sub(same_time.position, selected_position));
    let clock_difference = C * (same_time.clock_s - selected_clock).abs();
    let combined = orbit_difference + clock_difference;
    if !combined.is_finite() {
        return Err("overlap_comparison_nonfinite");
    }
    audit.orbit_difference_m = Some(orbit_difference);
    audit.clock_difference_m = Some(clock_difference);
    audit.combined_difference_m = Some(combined);
    if combined > limit {
        return Err("orbit_and_clock_difference_above_limit");
    }
    let aligned = orbit(old, aligned_tx);
    if !aligned.clock_s.is_finite() || !aligned.position.iter().all(|value| value.is_finite()) {
        return Err("previous_broadcast_state_nonfinite");
    }
    Ok(aligned)
}

pub(super) fn phase_doppler_difference_m(
    wavelength_m: f64,
    phase_change_cycles: f64,
    doppler_hz: [Option<f64>; 2],
    interval_s: f64,
) -> Option<f64> {
    let [old, now] = doppler_hz;
    // RINEX Doppler is positive for approach. Integrate the instantaneous
    // rates over the same interval as the phase change.
    let difference = wavelength_m * (phase_change_cycles + (old? + now?) * 0.5 * interval_s);
    difference.is_finite().then_some(difference)
}

fn pair(
    range_index: usize,
    previous: &Range,
    current: &mut Range,
    context: &PairContext<'_>,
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
    let changed =
        current.nav_record_index.is_none() || current.nav_record_index != previous.nav_record_index;
    if changed && context.limits.ephemeris_overlap_m.is_none() {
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
    let (initial_range_m, _) =
        propagation::stationary_range(initial_satellite, context.anchor_m, true)
            .ok_or("上一历元光行时不可用")?;
    let wavelength_m = C / carrier(system) as f64;
    let phase_change_cycles = phase.cycles - old_phase.cycles;
    current.tdcp_doppler_difference_m = phase_doppler_difference_m(
        wavelength_m,
        phase_change_cycles,
        [previous.observed_doppler_hz, current.observed_doppler_hz],
        context.interval_s,
    );
    if let Some(limit_m) = context.limits.doppler_difference_m {
        match current.tdcp_doppler_difference_m {
            Some(difference) if difference.abs() <= limit_m => {}
            Some(_) => return Err("载波相位变化与两端多普勒积分不一致"),
            None => return Err("缺少两端多普勒以复核相位变化"),
        }
    }
    let phase_delay = current.phase_atmosphere_delta(previous)?.unwrap_or(0.0);
    let (satellite_at_end_m, clock) =
        if let Some(limit) = context.limits.ephemeris_overlap_m.filter(|_| changed) {
            let mut audit = EphemerisOverlap {
                status: "accepted",
                previous_toe_gps_s: previous.ephemeris_toe_gps_s,
                selected_toe_gps_s: current.ephemeris_toe_gps_s,
                orbit_difference_m: None,
                clock_difference_m: None,
                combined_difference_m: None,
            };
            let result = overlapping_orbit(previous, current, context, &mut audit, limit);
            if let Err(reason) = result.as_ref() {
                audit.status = reason;
            }
            current.tdcp_ephemeris_overlap = Some(audit);
            let aligned = result.map_err(|_| "两端广播星历未通过轨道与钟差重叠复核")?;
            (aligned.position, aligned.clock_s)
        } else {
            (satellite_at_end_m, clock)
        };
    Ok((
        group,
        Pair {
            range_index,
            satellite_at_end_m,
            initial_range_m,
            corrected_phase_change_m: wavelength_m * phase_change_cycles + C * (clock - old_clock)
                - phase_delay,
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
                weight: 1.0,
            })
        })
        .collect()
}

#[derive(Default)]
struct Geometry {
    rank: usize,
    condition: Option<f64>,
    dop: Option<f64>,
}

struct FitFailure {
    status: &'static str,
    reason: &'static str,
}

impl FitFailure {
    fn unavailable(reason: &'static str) -> Self {
        Self {
            status: "unavailable",
            reason,
        }
    }
}

struct PhaseFit {
    velocity_m_s: Vector,
    axes: Vector,
    biases_m_s: [Option<f64>; 2],
    residuals: [Vec<f64>; 2],
    dof: usize,
    sigma_m: Option<f64>,
    formal_covariance_ecef_m2_s2: Option<rates::Covariance3>,
}

fn fit_phase(
    pairs: &[Vec<Pair>; 2],
    anchor_m: Vector,
    interval_s: f64,
    mut velocity_m_s: Vector,
    geometry: &mut Geometry,
) -> Result<PhaseFit, FitFailure> {
    for _ in 0..6 {
        let candidate_m = std::array::from_fn(|i| anchor_m[i] + velocity_m_s[i] * interval_s);
        let (gps, bds) = linearized_rows(&pairs[0], candidate_m, interval_s)
            .zip(linearized_rows(&pairs[1], candidate_m, interval_s))
            .ok_or_else(|| FitFailure::unavailable("当前历元光行时不可用"))?;
        let rows = [gps, bds];
        let fit = rates::fit(&rows);
        *geometry = Geometry {
            rank: fit.rank,
            condition: fit.condition,
            dop: fit.unit_axes.map(norm),
        };
        let (Some(step), Some(axes)) = (fit.velocity_m_s, fit.unit_axes) else {
            return Err(FitFailure {
                status: "underdetermined",
                reason: "相位对不足以约束三维位移和各星座钟差变化",
            });
        };
        if norm(axes) > MAX_GEOMETRY_DOP {
            return Err(FitFailure::unavailable("相位差分几何未通过门限"));
        }
        velocity_m_s = std::array::from_fn(|i| velocity_m_s[i] + step[i]);
        let endpoint = std::array::from_fn(|i| anchor_m[i] + velocity_m_s[i] * interval_s);
        if !(norm(velocity_m_s) < C) || !checked_ecef(endpoint) {
            return Err(FitFailure::unavailable("相位差分位移超出物理或近地范围"));
        }
        if norm(step) * interval_s < 1.0e-4 {
            let biases_m_s = [fit.biases_m_s[0], fit.biases_m_s[1]];
            let residuals = std::array::from_fn(|i| {
                let Some(bias) = biases_m_s[i] else {
                    return Vec::new();
                };
                rows[i]
                    .iter()
                    .map(|row| {
                        (row.corrected_rate_m_s - dot(row.projection, step) - bias) * interval_s
                    })
                    .collect::<Vec<_>>()
            });
            let used = residuals.iter().map(Vec::len).sum::<usize>();
            let dof = used - 3 - biases_m_s.iter().flatten().count();
            let sigma_m = (dof > 0).then(|| {
                (residuals
                    .iter()
                    .flatten()
                    .map(|error| error.powi(2))
                    .sum::<f64>()
                    / dof as f64)
                    .sqrt()
            });
            if sigma_m.is_some_and(|sigma| !sigma.is_finite()) {
                return Err(FitFailure::unavailable("相位差分残差不可用"));
            }
            return Ok(PhaseFit {
                velocity_m_s,
                axes,
                biases_m_s,
                residuals,
                dof,
                sigma_m,
                formal_covariance_ecef_m2_s2: sigma_m.and_then(|sigma| fit.covariance(sigma / interval_s)),
            });
        }
    }
    Err(FitFailure::unavailable("相位差分位移迭代未收敛"))
}

struct Exclusion {
    group: usize,
    index: usize,
    fit: PhaseFit,
    geometry: Geometry,
    prediction_error_m: f64,
}

fn isolate_single_fault(
    pairs: &[Vec<Pair>; 2],
    anchor_m: Vector,
    interval_s: f64,
    seed: Vector,
    limit_m: f64,
    baseline_dof: usize,
) -> Result<Exclusion, &'static str> {
    if baseline_dof < 2 {
        return Err("insufficient_redundancy_to_isolate");
    }
    if pairs.iter().any(|group| group.len() == 2) {
        return Err("constellation_clock_would_be_lost_in_some_candidates");
    }
    let mut subset = pairs.clone();
    let mut accepted = None;
    for (group, rows) in pairs.iter().enumerate().filter(|(_, rows)| rows.len() >= 3) {
        for index in 0..rows.len() {
            let omitted = subset[group].remove(index);
            let mut geometry = Geometry::default();
            let result = fit_phase(&subset, anchor_m, interval_s, seed, &mut geometry);
            subset[group].insert(index, omitted);
            let Ok(fit) = result else { continue };
            if !fit.sigma_m.is_some_and(|sigma| sigma <= limit_m) {
                continue;
            }
            let endpoint = std::array::from_fn(|i| anchor_m[i] + fit.velocity_m_s[i] * interval_s);
            let Some(((final_range_m, _), bias_m_s)) =
                propagation::stationary_range(omitted.satellite_at_end_m, endpoint, true)
                    .zip(fit.biases_m_s[group])
            else {
                continue;
            };
            let prediction_error_m = omitted.corrected_phase_change_m
                - (final_range_m - omitted.initial_range_m)
                - bias_m_s * interval_s;
            if !prediction_error_m.is_finite() || prediction_error_m.abs() <= limit_m {
                continue;
            }
            if accepted.is_some() {
                return Err("ambiguous_exclusion");
            }
            accepted = Some(Exclusion {
                group,
                index,
                fit,
                geometry,
                prediction_error_m,
            });
        }
    }
    accepted.ok_or("no_passing_exclusion")
}

pub(super) fn solve(
    current: &mut Fix,
    epoch: &observations::RecordedEpoch,
    previous: Option<(&Fix, &observations::RecordedEpoch)>,
    declared_interval_s: Option<f64>,
    limits: Limits,
    nav: &NavIndex,
) -> Solution {
    let mut solution = Solution::unavailable();
    let Some((previous, previous_epoch)) = previous else {
        return solution;
    };
    let recorded_interval_s = observations::interval_s(previous_epoch, epoch);
    let reference_epochs = current.reference_epoch.zip(previous.reference_epoch);
    let interval_s = reference_epochs.map_or(recorded_interval_s, |(current, previous)| {
        current.interval_s_since(previous)
    });
    solution.previous_gps_seconds = Some(previous_epoch.gps_seconds);
    solution.previous_gps_picoseconds = Some(previous_epoch.gps_picoseconds);
    solution.interval_s = Some(interval_s);
    if epoch.phase_break_before {
        solution.reason = "两历元间有断电或 RINEX 事件，暂停相位差分";
        return solution;
    }
    if !supported_interval(interval_s, reference_epochs.map(|_| recorded_interval_s))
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
    let rx_tag_gps = epoch.gps_seconds as f64 + epoch.gps_picoseconds as f64 * 1e-12;
    let context = PairContext {
        anchor_m,
        interval_s,
        limits,
        nav,
        rx_tag_gps,
        cutoff_gps: navigation_receipt_cutoff(nav, current.reference_epoch, rx_tag_gps),
    };
    let mut pairs = [Vec::new(), Vec::new()];
    for (index, range) in current.ranges.iter_mut().enumerate() {
        let result = previous_by_satellite
            .get(range.id.as_str())
            .ok_or("前一历元缺少同一卫星")
            .and_then(|previous| pair(index, previous, range, &context));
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

    let seed = std::array::from_fn(|i| (endpoint_m[i] - anchor_m[i]) / interval_s);
    let mut geometry = Geometry::default();
    let baseline = fit_phase(&pairs, anchor_m, interval_s, seed, &mut geometry);
    solution.set_geometry(&geometry);
    let mut fit = match baseline {
        Ok(fit) => fit,
        Err(failure) => {
            solution.status = failure.status;
            solution.reason = failure.reason;
            return solution;
        }
    };
    solution.residual_degrees_of_freedom = Some(fit.dof);
    solution.residual_sigma_m = fit.sigma_m;
    let Some(baseline_sigma_m) = fit.sigma_m else {
        solution.reason = "相位对缺少冗余，无法检验相位跳变";
        if limits.exclude_single_fault {
            solution.fault_exclusion = Some(FaultAudit {
                status: "no_residual_redundancy",
                baseline_residual_sigma_m: None,
                baseline_degrees_of_freedom: fit.dof,
                excluded_satellite: None,
                excluded_prediction_error_m: None,
            });
        }
        return solution;
    };
    if limits.exclude_single_fault {
        let mut audit = FaultAudit {
            status: "consistent",
            baseline_residual_sigma_m: Some(baseline_sigma_m),
            baseline_degrees_of_freedom: fit.dof,
            excluded_satellite: None,
            excluded_prediction_error_m: None,
        };
        if baseline_sigma_m > limits.residual_m {
            let candidate = isolate_single_fault(
                &pairs,
                anchor_m,
                interval_s,
                seed,
                limits.residual_m,
                fit.dof,
            );
            let result = match candidate {
                Ok(exclusion) => exclusion,
                Err(reason) => {
                    solution.reason = "相位差分残差超限，未能唯一隔离异常星";
                    audit.status = reason;
                    solution.fault_exclusion = Some(audit);
                    return solution;
                }
            };
            let removed = pairs[result.group].remove(result.index);
            let range = &mut current.ranges[removed.range_index];
            range.tdcp_reason = Some("相位差分残差检验隔离该星");
            audit.status = "excluded";
            audit.excluded_satellite = Some(range.id.clone());
            audit.excluded_prediction_error_m = Some(result.prediction_error_m);
            fit = result.fit;
            solution.set_geometry(&result.geometry);
            solution.paired_counts = pairs.each_ref().map(Vec::len);
            solution.residual_degrees_of_freedom = Some(fit.dof);
            solution.residual_sigma_m = fit.sigma_m;
        }
        solution.fault_exclusion = Some(audit);
    } else if baseline_sigma_m > limits.residual_m {
        solution.reason = "相位差分残差超限";
        return solution;
    }

    for (index, ((pairs, residuals), bias)) in pairs
        .iter()
        .zip(fit.residuals)
        .zip(fit.biases_m_s)
        .enumerate()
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
    if let Some(sigma_m) = fit.sigma_m.filter(|value| *value > 0.0) {
        solution.uncertainty.axes = fit.axes.map(|axis| axis * sigma_m / interval_s).to_vec();
    }
    let velocity_m_s = fit.velocity_m_s;
    solution.status = "available";
    solution.reason = "相邻历元载波相位差分平均速度";
    solution.provenance = "derived";
    solution.identifiable_2d = true;
    solution.missing_inputs.clear();
    solution.displacement_ecef_m = Some(velocity_m_s.map(|value| value * interval_s));
    solution.average_velocity_ecef_m_s = Some(velocity_m_s);
    solution.formal_covariance_ecef_m2_s2 = fit.formal_covariance_ecef_m2_s2;
    solution.reference_velocity_error_m_s = previous
        .reference_error
        .as_ref()
        .zip(current.reference_error.as_ref())
        .map(|(old, new)| {
            norm(std::array::from_fn(|i| {
                velocity_m_s[i] - (new.reference_ecef_m[i] - old.reference_ecef_m[i]) / interval_s
            }))
        });
    solution
}

pub(super) fn summarize(limits: Limits, epochs: &[Fix]) -> Summary {
    let mut available_intervals = 0;
    let mut errors = Vec::new();
    for solution in epochs.iter().filter_map(|epoch| epoch.tdcp.as_ref()) {
        available_intervals += usize::from(solution.average_velocity_ecef_m_s.is_some());
        if let Some(error) = solution.reference_velocity_error_m_s {
            errors.push(error);
        }
    }
    errors.sort_unstable_by(f64::total_cmp);
    let reference_intervals = errors.len();
    let sum_squares = errors.iter().map(|error| error.powi(2)).sum::<f64>();
    Summary {
        residual_limit_m: limits.residual_m,
        doppler_difference_limit_m: limits.doppler_difference_m,
        available_intervals,
        reference_intervals,
        reference_velocity_rmse_m_s: (reference_intervals > 0)
            .then(|| (sum_squares / reference_intervals as f64).sqrt()),
        reference_velocity_p50_m_s: super::validation::percentile(&errors, 50),
        reference_velocity_p95_m_s: super::validation::percentile(&errors, 95),
        ephemeris_overlap: limits.ephemeris_overlap_m.map(|limit_m| {
            let mut summary = OverlapSummary {
                limit_m,
                checked_pairs: 0,
                used_pairs: 0,
                outcomes: BTreeMap::new(),
            };
            for range in epochs.iter().flat_map(|epoch| &epoch.ranges) {
                if let Some(audit) = &range.tdcp_ephemeris_overlap {
                    summary.checked_pairs += 1;
                    summary.used_pairs += usize::from(range.tdcp_residual_m.is_some());
                    *summary.outcomes.entry(audit.status).or_default() += 1;
                }
            }
            summary
        }),
        fault_exclusion_outcomes: limits.exclude_single_fault.then(|| {
            let mut outcomes = BTreeMap::new();
            for audit in epochs
                .iter()
                .filter_map(|epoch| epoch.tdcp.as_ref()?.fault_exclusion.as_ref())
            {
                *outcomes.entry(audit.status).or_default() += 1;
            }
            outcomes
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{solve_epoch, tests::fixture};
    use super::*;

    #[test]
    fn preserves_documented_clock_correction_at_the_one_second_boundary() {
        assert!(supported_interval(1.0, None));
        assert!(supported_interval(1.000_000_002, Some(1.0)));
        assert!(!supported_interval(1.000_000_002, None));
        assert!(!supported_interval(1.000_000_002, Some(1.000_000_002)));
        assert!(!supported_interval(1.000_000_002, Some(0.9)));
        assert!(!supported_interval(1.000_002, Some(1.0)));
        assert!(!supported_interval(30.0, Some(30.0)));
        assert!(!supported_interval(0.0, Some(1.0)));
    }

    #[test]
    fn refits_phase_for_one_fault_and_withholds_on_multiple_faults_or_missing_clock_support() {
        let anchor = [6_378_237., 0., 0.];
        let speed = [1.25, -2.5, 0.75];
        let endpoint = std::array::from_fn(|i| anchor[i] + speed[i]);
        let directions = [
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [-1., 0., 0.],
            [0., -1., 0.],
            [0., 0., -1.],
            [0.6, 0.8, 0.],
            [0.6, 0., 0.8],
        ];
        let pairs = directions
            .into_iter()
            .enumerate()
            .map(|(range_index, direction)| {
                let satellite_at_end_m = std::array::from_fn(|i| anchor[i] + 23e6 * direction[i]);
                let initial_range_m =
                    propagation::stationary_range(satellite_at_end_m, anchor, true)
                        .unwrap()
                        .0;
                let final_range_m =
                    propagation::stationary_range(satellite_at_end_m, endpoint, true)
                        .unwrap()
                        .0;
                Pair {
                    range_index,
                    satellite_at_end_m,
                    initial_range_m,
                    corrected_phase_change_m: final_range_m - initial_range_m + 4.0,
                }
            })
            .collect::<Vec<_>>();
        let mut groups = [pairs.clone(), Vec::new()];
        let seed = [0.; 3];
        groups[0][2].corrected_phase_change_m += 1.7;
        let baseline = fit_phase(&groups, anchor, 1., seed, &mut Geometry::default())
            .unwrap_or_else(|failure| panic!("{}", failure.reason));
        assert!(baseline.sigma_m.unwrap() > 0.08);
        let isolated = isolate_single_fault(&groups, anchor, 1., seed, 0.08, baseline.dof).unwrap();
        assert_eq!((isolated.group, isolated.index), (0, 2));
        assert!((isolated.prediction_error_m - 1.7).abs() < 1e-6);
        assert!(norm(sub(isolated.fit.velocity_m_s, speed)) < 1e-6);

        groups[0][4].corrected_phase_change_m -= 2.4;
        assert!(matches!(
            isolate_single_fault(&groups, anchor, 1., seed, 0.08, baseline.dof),
            Err("no_passing_exclusion")
        ));
        groups[1] = pairs[..2].to_vec();
        assert!(matches!(
            isolate_single_fault(&groups, anchor, 1., seed, 0.08, baseline.dof),
            Err("constellation_clock_would_be_lost_in_some_candidates")
        ));
        assert!(matches!(
            isolate_single_fault(&groups, anchor, 1., seed, 0.08, 1),
            Err("insufficient_redundancy_to_isolate")
        ));
    }

    #[test]
    fn overlap_uses_old_clock_and_refuses_jumps_expiry_and_new_health_notices() {
        let (input, mut nav, receiver) = fixture(None);
        let epoch = &input.epochs[0];
        let fix = || {
            solve_epoch(
                epoch,
                &input,
                &nav,
                Some(receiver),
                None,
                [None; 2],
                None,
                None,
            )
        };
        let mut previous = fix().ranges.into_iter().find(|row| row.used).unwrap();
        let mut current = fix()
            .ranges
            .into_iter()
            .find(|row| row.id == previous.id)
            .unwrap();
        let current_tx = current.emission_gps_s.unwrap();
        previous.emission_gps_s = Some(current_tx - 1.);
        let old = nav.orbits[&previous.id][0];
        let mut update = old;
        update.clock[0] += 2.0 / C;
        current.nav_record_index = Some(1);
        current.satellite_clock_s = Some(orbit(update, current_tx).clock_s);
        nav.orbits.get_mut(&previous.id).unwrap().push(update);
        fn context(nav: &NavIndex, receiver: Vector, gps: f64) -> PairContext<'_> {
            PairContext {
                anchor_m: receiver,
                interval_s: 1.,
                limits: Limits {
                    residual_m: 0.15,
                    doppler_difference_m: None,
                    ephemeris_overlap_m: Some(5.),
                    exclude_single_fault: false,
                },
                nav,
                rx_tag_gps: gps,
                cutoff_gps: Some(gps),
            }
        }
        let gps = epoch.gps_seconds as f64;
        let mut audit = EphemerisOverlap {
            status: "accepted",
            previous_toe_gps_s: None,
            selected_toe_gps_s: None,
            orbit_difference_m: None,
            clock_difference_m: None,
            combined_difference_m: None,
        };
        let aligned = overlapping_orbit(
            &previous,
            &current,
            &context(&nav, receiver, gps),
            &mut audit,
            5.,
        )
        .unwrap();
        assert!((aligned.clock_s - orbit(old, current_tx).clock_s).abs() < 1e-12);
        assert!((audit.combined_difference_m.unwrap() - 2.).abs() < 1e-5);
        assert!(matches!(
            overlapping_orbit(
                &previous,
                &current,
                &context(&nav, receiver, gps),
                &mut audit,
                1.
            ),
            Err("orbit_and_clock_difference_above_limit")
        ));

        nav.orbits.get_mut(&previous.id).unwrap()[0].fit_half_s = 0.01;
        assert!(matches!(
            overlapping_orbit(
                &previous,
                &current,
                &context(&nav, receiver, gps),
                &mut audit,
                5.
            ),
            Err("previous_broadcast_does_not_cover_both_epochs")
        ));
        nav.orbits.get_mut(&previous.id).unwrap()[0] = old;
        nav.unhealthy.insert(
            previous.id.clone(),
            vec![rinex::UnhealthyBroadcast {
                system: old.system,
                prn: old.prn,
                health_code: 1,
                gps_cnav_alert: false,
                transmission_gps_s: current_tx - 0.5,
                file_available_gps_s: None,
            }],
        );
        assert!(matches!(
            overlapping_orbit(
                &previous,
                &current,
                &context(&nav, receiver, gps),
                &mut audit,
                5.
            ),
            Err("previous_broadcast_superseded_by_health_notice")
        ));
    }
}
