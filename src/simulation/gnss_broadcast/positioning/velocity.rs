//! Rate fit at the accepted code position and its broadcast emission states.
pub(super) mod cn0;
pub(super) mod dual;
mod integrity;

use super::super::{carrier, orbit_rates, propagation, rinex, Vector, C};
use super::{norm, Range, MAX_GEOMETRY_DOP};
use crate::navigation::rates;
use serde::Serialize;

#[derive(Clone, Copy, Default)]
pub(super) struct Policy {
    pub(super) residual_limit_m_s: Option<f64>,
    pub(super) compare_cn0: bool,
    pub(super) apply_cn0: bool,
}

#[derive(Clone, Serialize)]
pub(super) struct Velocity {
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    rank: usize,
    identifiable_2d: bool,
    condition_number: Option<f64>,
    velocity_dop: Option<f64>,
    uncertainty: Uncertainty,
    missing_inputs: Vec<&'static str>,
    pub(super) ecef_m_s: Option<Vector>,
    speed_m_s: Option<f64>,
    clock_drifts: Vec<ClockDrift>,
    used_counts: [usize; 2],
    residual_degrees_of_freedom: Option<usize>,
    range_rate_residual_rms_m_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    residual_check: Option<integrity::Audit>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) uses_cn0_weights: bool,
}

#[derive(Clone, Default, Serialize)]
struct Uncertainty {
    axes: Vec<f64>,
    range_rate_residual_sigma_m_s: Option<f64>,
    #[serde(skip)]
    formal_covariance_ecef_m2_s2: Option<rates::Covariance3>,
}

#[derive(Clone, Serialize)]
pub(super) struct ClockDrift {
    pub(super) system: rinex::System,
    pub(super) drift_m_s: f64,
    pub(super) provenance: &'static str,
}

impl Velocity {
    pub(super) fn awaiting_position() -> Self {
        Self {
            status: "unavailable",
            reason: "缺少同历元位置以建立多普勒几何",
            provenance: "unavailable",
            rank: 0,
            identifiable_2d: false,
            condition_number: None,
            velocity_dop: None,
            uncertainty: Uncertainty::default(),
            missing_inputs: vec!["same_epoch_code_position"],
            ecef_m_s: None,
            speed_m_s: None,
            clock_drifts: Vec::new(),
            used_counts: [0; 2],
            residual_degrees_of_freedom: None,
            range_rate_residual_rms_m_s: None,
            residual_check: None,
            uses_cn0_weights: false,
        }
    }

    fn awaiting_rates() -> Self {
        Self {
            reason: "缺少配对的同历元多普勒",
            missing_inputs: vec!["matched_doppler_for_code_satellites"],
            ..Self::awaiting_position()
        }
    }

    pub(super) fn residual_check_status(&self) -> &'static str {
        self.residual_check
            .as_ref()
            .map_or("missing_code_position", |check| check.status)
    }

    pub(super) fn formal_covariance(&self) -> Option<rates::Covariance3> {
        self.uncertainty.formal_covariance_ecef_m2_s2
    }
}

fn rate_observation(
    range: &Range,
    eph: rinex::Ephemeris,
    point: Vector,
    doppler_over_frequency: f64,
) -> Option<rates::Observation> {
    let tx = range.emission_gps_s?;
    let satellite = range.satellite_ecef_at_emission_m?;
    let (distance, _) = propagation::stationary_range(satellite, point, true)?;
    let transit = distance / C;
    let emitted = propagation::rotate_to_receive(satellite, transit);
    let (satellite_velocity, clock_rate) = orbit_rates(eph, tx);
    let (constant, projection) =
        propagation::range_rate_terms(emitted, point, distance, transit, satellite_velocity)?;
    let corrected_rate_m_s = C * (clock_rate - doppler_over_frequency)
        - constant
        - range.atmospheric_range_rate_m_s.unwrap_or(0.0);
    corrected_rate_m_s
        .is_finite()
        .then_some(rates::Observation {
            projection,
            corrected_rate_m_s,
            weight: 1.0,
        })
}

pub(super) fn solve(
    ranges: &mut [Range],
    ephemerides: &[Option<rinex::Ephemeris>],
    point: Vector,
    policy: Policy,
) -> (Velocity, Option<cn0::Comparison>) {
    let mut groups = [Vec::new(), Vec::new()];
    let mut indices = [Vec::new(), Vec::new()];
    for (i, (range, eph)) in ranges.iter_mut().zip(ephemerides).enumerate() {
        range.doppler_used = false;
        range.range_rate_residual_m_s = None;
        if !range.used {
            continue;
        }
        range.doppler_reason = None;
        let Some(eph) = eph else { continue };
        let Some(doppler) = range.observed_doppler_hz else {
            range.doppler_reason = Some("该信号缺少多普勒");
            continue;
        };
        let Some(observation) =
            rate_observation(range, *eph, point, doppler / carrier(eph.system) as f64)
        else {
            range.doppler_reason = Some("多普勒测距率无效");
            continue;
        };
        let group = usize::from(eph.system == rinex::System::Bds);
        groups[group].push(observation);
        indices[group].push(i);
    }
    for (group, group_indices) in groups.iter().zip(&indices) {
        if group.len() == 1 {
            ranges[group_indices[0]].doppler_reason = Some("该星座仅有一条多普勒，无法约束速度");
        }
    }
    let baseline = fit_rates(&groups, Velocity::awaiting_rates());
    let mut result = if let Some(limit) = policy.residual_limit_m_s {
        integrity::screen(&mut groups, &mut indices, ranges, baseline, limit)
    } else {
        baseline
    };
    let comparison = (policy.compare_cn0 || policy.apply_cn0).then(|| {
        let mut comparison = cn0::compare(&result, groups.clone(), &indices, ranges);
        if policy.apply_cn0 {
            comparison.select_primary(&mut result, policy.residual_limit_m_s);
        }
        comparison
    });
    if let Some(velocity) = result.ecef_m_s {
        for clock in &result.clock_drifts {
            let group = usize::from(clock.system == rinex::System::Bds);
            for (row, &index) in groups[group].iter().zip(&indices[group]) {
                let range = &mut ranges[index];
                range.doppler_used = true;
                range.range_rate_residual_m_s = Some(rate_residual(row, velocity, clock.drift_m_s));
            }
        }
    }
    (result, comparison)
}

fn rate_residual(row: &rates::Observation, velocity: Vector, drift_m_s: f64) -> f64 {
    row.corrected_rate_m_s
        - (crate::simulation::numerics::dot(row.projection, velocity) + drift_m_s)
}

fn fit_rates(groups: &[Vec<rates::Observation>; 2], mut result: Velocity) -> Velocity {
    if groups.iter().all(Vec::is_empty) {
        return result;
    }
    result.status = "underdetermined";
    result.reason = "多普勒几何不足以同时估计三维速度和各星座钟漂";
    result.missing_inputs = vec!["independent_range_rate_geometry"];
    let fit = rates::fit(groups);
    result.rank = fit.rank;
    result.condition_number = fit.condition;
    result.velocity_dop = fit.unit_axes.map(norm);
    let (Some(velocity), Some(axes)) = (fit.velocity_m_s, fit.unit_axes) else {
        return result;
    };
    if norm(axes) > MAX_GEOMETRY_DOP {
        result.reason = "速度几何条件未通过门限";
        return result;
    }
    let speed = norm(velocity);
    if !speed.is_finite() || speed >= C {
        result.reason = "多普勒速度解超出物理范围";
        return result;
    }

    let mut ss = 0.0;
    let mut weighted_ss = 0.0;
    for (i, (group, &bias)) in groups.iter().zip(&fit.biases_m_s).enumerate() {
        let Some(bias) = bias else { continue };
        result.clock_drifts.push(ClockDrift {
            system: [rinex::System::Gps, rinex::System::Bds][i],
            drift_m_s: bias,
            provenance: "fitted_nuisance",
        });
        result.used_counts[i] = group.len();
        for row in group {
            let residual = rate_residual(row, velocity, bias);
            ss += residual * residual;
            weighted_ss += row.weight * residual * residual;
        }
    }
    let used = result.used_counts.iter().sum::<usize>();
    let dof = used - 3 - result.clock_drifts.len();
    if let Some(sigma) = (dof > 0)
        .then(|| (weighted_ss / dof as f64).sqrt())
        .filter(|sigma| *sigma > 0.0)
    {
        result.uncertainty.range_rate_residual_sigma_m_s = Some(sigma);
        result.uncertainty.axes = axes.map(|axis| axis * sigma).to_vec();
        result.uncertainty.formal_covariance_ecef_m2_s2 = fit.covariance(sigma);
    }
    result.residual_degrees_of_freedom = Some(dof);
    result.range_rate_residual_rms_m_s = (dof > 0).then(|| (ss / used as f64).sqrt());
    result.status = "available";
    result.reason = "同历元多普勒速度解";
    result.provenance = "derived";
    result.identifiable_2d = true;
    result.ecef_m_s = Some(velocity);
    result.speed_m_s = Some(speed);
    result.missing_inputs.clear();
    result
}
