//! Bounded-time replay of already qualified differential observations.
//! Wall pacing and publication remain at the receiver's host.

use super::endpoint::{self, ClockPrior, Options, Range, TimedRate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod motion;
pub(crate) mod reference;
pub(crate) mod segmented;

pub(crate) const PERIOD_MS: f64 = 200.0;
const RESIDUAL_TAIL_RISK: f64 = 0.001;

fn chi_square_upper_bound(dof: usize) -> f64 {
    let n = dof as f64;
    let x = -RESIDUAL_TAIL_RISK.ln();
    n + 2.0 * (n * x).sqrt() + 2.0 * x
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Observation {
    pub(crate) rover_ms: f64,
    pub(crate) reference_ms: f64,
    pub(crate) fleet: u64,
    pub(crate) satellite_ecef_m: [f64; 3],
    pub(crate) range_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sigma_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rover_atmosphere: Option<crate::simulation::atmosphere::NeutralAtmosphere>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) link_bias_sigma_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) replay_delay_ms: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rate: Option<endpoint::Rate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rate_acquisition_ms: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rate_auxiliary_ready_after_rover_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) observation_ids: Option<[String; 2]>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct PaceClock {
    pub(crate) sample_ms: f64,
    pub(crate) valid_through_ms: f64,
    pub(crate) offset_m: f64,
    pub(crate) drift_m_s: f64,
    pub(crate) offset_sigma_m: f64,
    pub(crate) drift_sigma_m_s: f64,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Model {
    pub(crate) seed_ecef_m: [f64; 3],
    pub(crate) radius_m: f64,
    pub(crate) sigma_m: f64,
    pub(crate) window_ms: f64,
    pub(crate) acceleration: bool,
    #[serde(default)]
    pub(crate) exclude_one_link: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) preserve_ranges_on_rate_fault: bool,
    #[serde(default)]
    pub(crate) use_range_rate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) motion_limits: Option<motion::Limits>,
    pub(crate) clock: Option<PaceClock>,
}

#[derive(Serialize)]
pub(crate) struct Track {
    pub(crate) origin_gps_ns: Option<String>,
    pub(crate) segments: Option<[String; 2]>,
    pub(crate) clock: Option<PaceClock>,
    pub(crate) samples: Vec<Observation>,
}

#[derive(Serialize)]
pub(crate) struct Plan {
    pub(crate) source: &'static str,
    pub(crate) diagnostic: bool,
    pub(crate) source_digest: Option<String>,
    pub(crate) model: Model,
    pub(crate) tracks: Vec<Track>,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Delivery {
    pub(crate) rover_delay_ms: f64,
    pub(crate) reference_delay_ms: f64,
    pub(crate) reference_burst_delay_ms: f64,
    pub(crate) burst_every_periods: u32,
    pub(crate) wait_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rate: Option<RateDelivery>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub(crate) struct RateDelivery {
    pub(crate) rover_extra_ms: f64,
    pub(crate) reference_extra_ms: f64,
    #[serde(default)]
    pub(crate) reference_burst_extra_ms: f64,
    #[serde(default)]
    pub(crate) burst_every_periods: u32,
}

impl RateDelivery {
    fn valid(self) -> bool {
        [
            self.rover_extra_ms,
            self.reference_extra_ms,
            self.reference_burst_extra_ms,
        ]
        .into_iter()
        .all(|ms| ms.is_finite() && ms >= 0.0)
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ScoringPoint {
    pub(crate) rover_ms: f64,
    pub(crate) ecef_m: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) velocity_ecef_m_s: Option<[f64; 3]>,
}

#[derive(Deserialize)]
pub(crate) struct Evaluation {
    model: Model,
    delivery: Delivery,
    period_count: Option<u32>,
    max_age_ms: f64,
    observations: Vec<Observation>,
    scoring_truth: Option<Vec<ScoringPoint>>,
}

impl Delivery {
    fn available(self, p: &Observation, period_offset: u32) -> [f64; 2] {
        let period = (p.rover_ms / PERIOD_MS).floor() as u64 + u64::from(period_offset);
        let burst_delay = |every: u32, ms: f64| {
            if every > 0 && (period + 1) % u64::from(every) == 0 {
                ms
            } else {
                0.0
            }
        };
        let [reference, rover] = p.replay_delay_ms.unwrap_or([0.0, 0.0]);
        let rover = p.rover_ms + rover + self.rover_delay_ms;
        let reference = p.reference_ms
            + reference
            + self.reference_delay_ms
            + burst_delay(self.burst_every_periods, self.reference_burst_delay_ms);
        let rate = self.rate.unwrap_or_default();
        let [reference_support, rover_support] = p.rate_acquisition_ms.unwrap_or([0.0; 2]);
        let rate_delivery = (rover.max(p.rover_ms + rover_support) + rate.rover_extra_ms).max(
            reference.max(p.reference_ms + reference_support)
                + rate.reference_extra_ms
                + burst_delay(rate.burst_every_periods, rate.reference_burst_extra_ms),
        );
        [
            rover.max(reference),
            p.rate_auxiliary_ready_after_rover_ms
                .map_or(rate_delivery, |support| rate_delivery.max(p.rover_ms + support)),
        ]
    }
}

fn hold(c: Option<&PaceClock>, endpoint: f64) -> Option<ClockPrior> {
    let c = c?;
    if !(c.sample_ms..=c.valid_through_ms).contains(&endpoint) {
        return None;
    }
    Some(ClockPrior {
        time_from_endpoint_s: (c.sample_ms - endpoint) * 1e-3,
        offset_m: c.offset_m,
        drift_m_s: c.drift_m_s,
        offset_sigma_m: c.offset_sigma_m,
        drift_sigma_m_s: c.drift_sigma_m_s,
    })
}

fn fit_observations(
    used: &[(&Observation, f64)],
    used_rates: &[(&Observation, f64)],
    endpoint: f64,
    model: Model,
) -> (endpoint::Endpoint, f64) {
    let measurements: Vec<_> = used
        .iter()
        .map(|(p, _)| Range {
            time_from_endpoint_s: (p.rover_ms - endpoint) * 1e-3,
            satellite_ecef_m: p.satellite_ecef_m,
            range_m: p.range_m,
            sigma_m: p.sigma_m.unwrap_or(model.sigma_m),
            rover_atmosphere: p.rover_atmosphere,
        })
        .collect();
    let rates: Vec<_> = used_rates
        .iter()
        .filter_map(|(p, _)| {
            Some(TimedRate {
                time_from_endpoint_s: (p.rover_ms - endpoint) * 1e-3,
                satellite_ecef_m: p.satellite_ecef_m,
                rate: p.rate?,
            })
        })
        .collect();
    let link_bias = if used.iter().any(|(p, _)| p.link_bias_sigma_m.is_some()) {
        used.iter()
            .map(|(p, _)| p.link_bias_sigma_m.map(|sigma| (p.fleet, sigma)))
            .collect()
    } else {
        Vec::new()
    };
    let clock = hold(model.clock.as_ref(), endpoint);
    let rate_count = rates.len();
    let dimension = state_dimension(model, rate_count);
    let dof = (measurements.len() + rate_count + 2 * usize::from(clock.is_some()))
        .saturating_sub(dimension);
    let gate = if model.exclude_one_link && dof > 0 {
        // One-sided upper bound for the chi-square norm of the whitened residual.
        (chi_square_upper_bound(dof) / dof as f64).sqrt().min(4.0)
    } else {
        4.0
    };
    let estimate = endpoint::fit_joint(
        &measurements,
        &rates,
        model.seed_ecef_m,
        Options {
            acceleration: model.acceleration,
            max_axis_m: 100.0,
            radius_m: model.radius_m,
            max_residual_sigma: gate,
            clock,
        },
        &link_bias,
    );
    (estimate, gate)
}

fn state_dimension(model: Model, rate_count: usize) -> usize {
    8 + 3 * usize::from(model.acceleration) + usize::from(rate_count > 0)
}

fn separation_is_consistent(full: &endpoint::Endpoint, reduced: &endpoint::Endpoint) -> bool {
    let (Some(a), Some(b), Some(pa), Some(pb)) = (
        full.position_ecef_m,
        reduced.position_ecef_m,
        full.position_covariance_m2,
        reduced.position_covariance_m2,
    ) else {
        return false;
    };
    separation_within_covariance(a, b, pa, pb)
}

fn velocity_separation_is_consistent(
    full: &endpoint::Endpoint,
    reduced: &endpoint::Endpoint,
) -> bool {
    let (Some(a), Some(b), Some(pa), Some(pb)) = (
        full.velocity_ecef_m_s,
        reduced.velocity_ecef_m_s,
        full.kinematic_covariance,
        reduced.kinematic_covariance,
    ) else {
        return false;
    };
    let block =
        |cov: [[f64; 6]; 6]| std::array::from_fn(|i| std::array::from_fn(|j| cov[i + 3][j + 3]));
    separation_within_covariance(a, b, block(pa), block(pb))
}

fn separation_within_covariance(
    a: [f64; 3],
    b: [f64; 3],
    pa: [[f64; 3]; 3],
    pb: [[f64; 3]; 3],
) -> bool {
    let delta: [f64; 3] = std::array::from_fn(|j| b[j] - a[j]);
    let distance = delta[0].hypot(delta[1]).hypot(delta[2]);
    if distance < 1e-4 {
        return true;
    }
    let unit = delta.map(|v| v / distance);
    // A nested fit at the same endpoint and noise model has separation
    // covariance P_reduced - P_full in the linearized model.
    let mut variance = 0.0;
    for i in 0..3 {
        for j in 0..3 {
            variance += unit[i] * (pb[i][j] - pa[i][j]) * unit[j];
        }
    }
    variance.is_finite() && distance * distance <= chi_square_upper_bound(3) * variance
}

fn check_restored_ranges(
    ranges: &[(&Observation, f64)],
    reduced_ranges: &[(&Observation, f64)],
    rates: &[(&Observation, f64)],
    epoch: f64,
    model: Model,
    (baseline, baseline_epoch): (&endpoint::Endpoint, f64),
) -> Result<(endpoint::Endpoint, f64), &'static str> {
    let remaining: BTreeSet<_> = rates.iter().map(|(p, _)| p.fleet).collect();
    if remaining.len() < 3 {
        return Err("insufficient_independent_rates");
    }
    let (restored, limit) = fit_observations(ranges, rates, epoch, model);
    if restored.position_ecef_m.is_none() {
        return Err("range_retaining_fit_unavailable");
    }
    // Compare nested fits at the same epoch and with an identical set of rates.
    let refitted =
        (baseline_epoch != epoch).then(|| fit_observations(reduced_ranges, rates, epoch, model).0);
    let check = refitted.as_ref().unwrap_or(baseline);
    if !separation_is_consistent(&restored, check)
        || !velocity_separation_is_consistent(&restored, check)
    {
        return Err("range_retaining_fit_separates");
    }
    Ok((restored, limit))
}

pub(crate) fn tick(
    period: u32,
    model: Model,
    delivery: Delivery,
    observations: &[Observation],
    motion_reference: Option<motion::Reference>,
) -> Result<Value, &'static str> {
    tick_from_period(period, 0, model, delivery, observations, motion_reference)
}

fn tick_from_period(
    period: u32,
    period_offset: u32,
    model: Model,
    delivery: Delivery,
    observations: &[Observation],
    motion_reference: Option<motion::Reference>,
) -> Result<Value, &'static str> {
    if ![
        delivery.rover_delay_ms,
        delivery.reference_delay_ms,
        delivery.reference_burst_delay_ms,
        delivery.wait_ms,
    ]
    .iter()
    .all(|v| v.is_finite() && *v >= 0.0)
        || !model.window_ms.is_finite()
        || model.window_ms <= 0.0
        || delivery.rate.is_some_and(|rate| !rate.valid())
        || !observations.iter().all(|o| {
            o.rover_ms.is_finite()
                && o.rover_ms >= 0.0
                && o.reference_ms.is_finite()
                && o.replay_delay_ms
                    .is_none_or(|delays| delays.into_iter().all(|v| v.is_finite() && v >= 0.0))
                && o.rate_acquisition_ms
                    .is_none_or(|support| support.into_iter().all(|v| v.is_finite() && v >= 0.0))
                && o.rate_auxiliary_ready_after_rover_ms.is_none_or(|support| support.is_finite() && support >= 0.0)
        })
    {
        return Err("差分回放时间参数无效");
    }
    if observations.iter().any(|o| {
        [o.sigma_m, o.link_bias_sigma_m]
            .into_iter()
            .flatten()
            .any(|s| !s.is_finite() || s <= 0.0)
    }) {
        return Err("差分回放测距标准差无效");
    }
    if model.use_range_rate
        && observations
            .iter()
            .any(|o| o.rate.is_some_and(|r| !r.valid()))
    {
        return Err("差分回放测距率观测或标准差无效");
    }
    if model.motion_limits.is_some_and(|limits| !limits.valid()) {
        return Err("运动检查需要有限的非负加速度和正的历史时长");
    }

    let start = f64::from(period) * PERIOD_MS;
    let cutoff = start + PERIOD_MS;
    let deadline = cutoff + delivery.wait_ms;
    if !deadline.is_finite() {
        return Err("差分回放截止时刻超出范围");
    }
    let mut eligible = BTreeMap::new();
    let mut eligible_rates = BTreeMap::new();
    let mut current = 0;
    let mut late = 0;
    let mut current_rates = 0;
    let mut late_rates = 0;
    for sample in observations
        .iter()
        .filter(|p| p.rover_ms < cutoff && p.rover_ms >= start - model.window_ms)
    {
        let [ready, rate_ready] = delivery.available(sample, period_offset);
        let use_rate = model.use_range_rate && sample.rate.is_some();
        if !ready.is_finite() || (use_rate && !rate_ready.is_finite()) {
            return Err("差分观测交付时刻超出范围");
        }
        if sample.rover_ms >= start {
            current += 1;
            late += usize::from(ready > deadline);
            current_rates += usize::from(use_rate);
            late_rates += usize::from(use_rate && rate_ready > deadline);
        }
        if ready > deadline {
            continue;
        }
        let key = ((sample.rover_ms / PERIOD_MS).floor() as u32, sample.fleet);
        let kept = eligible.entry(key).or_insert((sample, ready));
        if sample.rover_ms > kept.0.rover_ms {
            *kept = (sample, ready);
        }
        if use_rate && rate_ready <= deadline {
            let kept = eligible_rates.entry(key).or_insert((sample, rate_ready));
            if sample.rover_ms > kept.0.rover_ms {
                *kept = (sample, rate_ready);
            }
        }
    }

    let endpoint = eligible
        .values()
        .filter(|p| p.0.rover_ms >= start)
        .map(|p| p.0.rover_ms)
        .reduce(f64::max);
    let Some(mut endpoint) = endpoint else {
        return Ok(json!({
            "status":if current == 0 { "no_current_observation" } else { "current_pairs_late" },
            "period":period, "deadline_ms":deadline, "current_candidates":current,
            "late_current_candidates":late, "observation_ms":null, "estimated_ecef_m":null,
            "formal_position_covariance_ecef_m2":null,"observation_ids":null,
            "observation_ids_reason":"position_unavailable",
            "initial_residual_test":null,"residual_degrees_of_freedom":null,
            "current_rate_candidates":current_rates,"late_current_rate_candidates":late_rates,
            "used_range_rates":0,"used_rates":[],
            "used":[], "latest_delivery_ms":null
        }));
    };
    let mut used: Vec<_> = eligible
        .values()
        .filter(|p| p.0.rover_ms >= endpoint - model.window_ms)
        .copied()
        .collect();
    let mut used_rates: Vec<_> = eligible_rates
        .values()
        .filter(|p| (endpoint - model.window_ms..=endpoint).contains(&p.0.rover_ms))
        .copied()
        .collect();
    let (mut fit, mut residual_limit) = fit_observations(&used, &used_rates, endpoint, model);
    let initial_status = fit.status;
    let initial_residual = fit.residual_sigma;
    let initial_degrees_of_freedom = fit.residual_degrees_of_freedom;
    let initial_limit = residual_limit;
    let mut excluded = None;
    let mut excluded_rate = None;
    let mut preserve_ranges_status = None;
    let mut tested = 0;
    let mut passed = 0;
    let mut separation_checks = 0;
    if model.exclude_one_link && fit.status == "inconsistent_observations" {
        let current_links: BTreeSet<_> = used
            .iter()
            .filter(|(p, _)| p.rover_ms >= start)
            .map(|(p, _)| p.fleet)
            .collect();
        if current_links.len() >= 6 {
            let candidates: BTreeSet<_> = used.iter().map(|(p, _)| p.fleet).collect();
            let mut unique = None;
            for fleet in candidates {
                let kept: Vec<_> = used
                    .iter()
                    .copied()
                    .filter(|(p, _)| p.fleet != fleet)
                    .collect();
                let latest = kept
                    .iter()
                    .filter(|(p, _)| p.rover_ms >= start)
                    .map(|(p, _)| p.rover_ms)
                    .fold(start, f64::max);
                let kept_rates: Vec<_> = used_rates
                    .iter()
                    .copied()
                    .filter(|p| p.0.fleet != fleet && p.0.rover_ms <= latest)
                    .collect();
                let (candidate, limit) = fit_observations(&kept, &kept_rates, latest, model);
                tested += 1;
                if candidate.position_ecef_m.is_some() {
                    passed += 1;
                    unique = Some((fleet, kept, kept_rates, latest, candidate, limit));
                }
            }
            if passed == 1 {
                let (fleet, kept, kept_rates, latest, candidate, limit) = unique.unwrap();
                let remaining: BTreeSet<_> = kept.iter().map(|(p, _)| p.fleet).collect();
                let stable = remaining.into_iter().all(|id| {
                    let reduced: Vec<_> = kept
                        .iter()
                        .copied()
                        .filter(|(p, _)| p.fleet != id)
                        .collect();
                    let reduced_rates: Vec<_> = kept_rates
                        .iter()
                        .copied()
                        .filter(|p| p.0.fleet != id)
                        .collect();
                    let (trial, _) = fit_observations(&reduced, &reduced_rates, latest, model);
                    separation_checks += 1;
                    separation_is_consistent(&candidate, &trial)
                });
                if stable {
                    if model.preserve_ranges_on_rate_fault
                        && used_rates.iter().any(|(p, _)| p.fleet == fleet)
                    {
                        let rates_without_fault: Vec<_> = used_rates
                            .iter()
                            .copied()
                            .filter(|(p, _)| p.fleet != fleet)
                            .collect();
                        match check_restored_ranges(
                            &used,
                            &kept,
                            &rates_without_fault,
                            endpoint,
                            model,
                            (&candidate, latest),
                        ) {
                            Ok((with_ranges, range_limit)) => {
                                preserve_ranges_status = Some("retained");
                                excluded_rate = Some(fleet);
                                used_rates = rates_without_fault;
                                fit = with_ranges;
                                residual_limit = range_limit;
                            }
                            Err(reason) => preserve_ranges_status = Some(reason),
                        }
                    }
                    if excluded_rate.is_none() {
                        excluded = Some(fleet);
                        used = kept;
                        used_rates = kept_rates;
                        endpoint = latest;
                        fit = candidate;
                        residual_limit = limit;
                    }
                } else {
                    fit.status = "unstable_link_exclusion";
                }
            } else if passed > 1 {
                fit.status = "ambiguous_link_fault";
            }
        }
    }
    let recovered = excluded.is_some() || excluded_rate.is_some();
    let isolation_outcome = if initial_status != "inconsistent_observations" {
        None
    } else if !model.exclude_one_link {
        Some("disabled")
    } else if recovered {
        Some("unique_exclusion")
    } else if fit.status == "unstable_link_exclusion" {
        Some("failed_solution_separation")
    } else if passed > 1 {
        Some("ambiguous_candidates")
    } else if tested == 0 {
        Some("insufficient_current_links")
    } else {
        Some("no_passing_candidate")
    };
    let mut motion_check = Value::Null;
    let mut motion_anchor_candidate = None;
    if let Some(limits) = model
        .motion_limits
        .filter(|_| fit.position_ecef_m.is_some())
    {
        if let Some(state) = motion::State::from_fit(endpoint, &fit) {
            let check = motion::check(state, motion_reference, deadline, limits, recovered);
            motion_check = json!(check);
            if let Some(reason) = check.rejection() {
                fit.status = reason;
                fit.position_ecef_m = None;
            } else if !recovered {
                motion_anchor_candidate = Some(state);
            }
        } else {
            fit.status = "motion_state_unavailable";
            fit.position_ecef_m = None;
            motion_check = json!({"status":"withheld","rejection_reason":fit.status});
        }
    }
    let receipt = used.iter().chain(&used_rates).map(|p| p.1).reduce(f64::max);
    let observation_ids = fit.position_ecef_m.and_then(|_| {
        let mut ids = BTreeSet::new();
        for (sample, _) in used.iter().chain(&used_rates) {
            ids.extend(sample.observation_ids.as_ref()?.iter().map(String::as_str));
        }
        Some(ids)
    });
    let observation_ids_reason = if fit.position_ecef_m.is_none() {
        Some("position_unavailable")
    } else {
        observation_ids.is_none().then_some("recorded_pss_sample_identity_missing")
    };
    let rate_count = used_rates.len();
    let admitted_by_key: BTreeMap<_, _> = used_rates
        .iter()
        .map(|&(p, _)| (((p.rover_ms / PERIOD_MS).floor() as u32, p.fleet), p))
        .collect();
    Ok(json!({
        "period":period, "deadline_ms":deadline, "status":fit.status,
        "current_candidates":current, "late_current_candidates":late,
        "current_rate_candidates":current_rates,"late_current_rate_candidates":late_rates,
        "observation_ms":endpoint, "position_axis_m":fit.longest_axis_m, "state_rank":fit.rank,
        "state_dimension":state_dimension(model, rate_count),
        "used_range_rates":rate_count,
        "condition_number":fit.condition,"residual_sigma":fit.residual_sigma,
        "residual_degrees_of_freedom":fit.residual_degrees_of_freedom,
        "initial_residual_test":{
            "provenance":"derived","status":initial_status,
            "degrees_of_freedom":initial_degrees_of_freedom,
            "standardized_sigma":initial_residual,"standardized_limit":initial_limit,
            "anomaly_detected":initial_residual.map(|_| initial_status == "inconsistent_observations"),
            "isolation_outcome":isolation_outcome,
        },
        "integrity":if model.exclude_one_link { json!({
            "initial_status":initial_status,"tested_removals":tested,"passed_removals":passed,
            "initial_residual_sigma":initial_residual,"initial_residual_limit":initial_limit,
            "final_residual_limit":residual_limit,
            "separation_checks":separation_checks,
            "excluded_fleet":excluded,
            "excluded_rate_fleet":excluded_rate,
            "preserve_ranges_status":preserve_ranges_status,
        }) } else { Value::Null },
        "estimated_ecef_m":fit.position_ecef_m, "latest_delivery_ms":receipt,
        "formal_position_covariance_ecef_m2":fit.position_ecef_m.and(fit.position_covariance_m2),
        "observation_ids":observation_ids,"observation_ids_reason":observation_ids_reason,
        "estimated_velocity_ecef_m_s":fit.position_ecef_m.and(fit.velocity_ecef_m_s),
        "fitted_range_rate_bias_m_s":fit.position_ecef_m.and(fit.rate_bias_m_s),
        "motion_check":motion_check,"motion_anchor_candidate":motion_anchor_candidate,
        "used_rates":used_rates.iter().map(|(p,ready)|json!({
            "fleet":p.fleet,"rover_ms":p.rover_ms,"reference_ms":p.reference_ms,
            "delivery_ms":ready,"range_rate":p.rate,
            "rate_acquisition_ms":p.rate_acquisition_ms,
            "rate_auxiliary_ready_after_rover_ms":p.rate_auxiliary_ready_after_rover_ms,
        })).collect::<Vec<_>>(),
        "used":used.iter().map(|(p, ready)| json!({
            "fleet":p.fleet,"rover_ms":p.rover_ms,"reference_ms":p.reference_ms,"delivery_ms":ready,
            "replay_delay_ms":p.replay_delay_ms,
            "range_sigma_m":p.sigma_m.unwrap_or(model.sigma_m).hypot(p.link_bias_sigma_m.unwrap_or(0.0)),
            "link_bias_sigma_m":p.link_bias_sigma_m,
            "range_rate":admitted_by_key.get(&((p.rover_ms/PERIOD_MS).floor() as u32,p.fleet))
                .filter(|r| r.rover_ms == p.rover_ms && r.reference_ms == p.reference_ms)
                .and_then(|r| r.rate),
        })).collect::<Vec<_>>()
    }))
}

pub(crate) fn evaluate(trial: Evaluation) -> Result<Value, &'static str> {
    evaluate_from_period(trial, 0)
}

fn evaluate_from_period(mut trial: Evaluation, period_offset: u32) -> Result<Value, &'static str> {
    if !trial.max_age_ms.is_finite() || trial.max_age_ms < 0.0 {
        return Err("最大位置年龄无效");
    }
    trial
        .observations
        .sort_by(|a, b| a.rover_ms.total_cmp(&b.rover_ms));
    let periods = trial
        .period_count
        .or_else(|| {
            let endpoint = trial.observations.last()?.rover_ms / PERIOD_MS;
            (0.0..f64::from(u32::MAX))
                .contains(&endpoint)
                .then(|| endpoint.floor() as u32 + 1)
        })
        .filter(|&n| n > 0)
        .ok_or("缺少可评估的接收周期")?;
    if !trial
        .observations
        .iter()
        .all(|sample| (0.0..f64::from(periods) * PERIOD_MS).contains(&sample.rover_ms))
    {
        return Err("差分观测历元超出评估时间轴");
    }
    let mut truth = trial.scoring_truth.unwrap_or_default();
    truth.sort_by(|a, b| a.rover_ms.total_cmp(&b.rover_ms));
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let mut speed_errors = Vec::new();
    let mut statuses = BTreeMap::new();
    let mut fit_ages = Vec::new();
    let (mut outage, mut longest_outage) = (0u32, 0u32);
    let (mut low, mut high) = (0, 0);
    let mut motion_reference = None;
    for index in 0..periods {
        let start = f64::from(index) * PERIOD_MS;
        let end = start + PERIOD_MS;
        while low < trial.observations.len()
            && trial.observations[low].rover_ms < start - trial.model.window_ms
        {
            low += 1;
        }
        while high < trial.observations.len() && trial.observations[high].rover_ms < end {
            high += 1;
        }
        let mut row = tick_from_period(
            index,
            period_offset,
            trial.model,
            trial.delivery,
            &trial.observations[low.min(high)..high],
            motion_reference,
        )?;
        let candidate = row
            .as_object_mut()
            .unwrap()
            .remove("motion_anchor_candidate");
        let mut status = row["status"].as_str().unwrap_or("unavailable");
        let mut error = None;
        let mut velocity_error = None;
        let age = row["observation_ms"]
            .as_f64()
            .map(|t| end + trial.delivery.wait_ms - t);
        if status == "fit" {
            if age.is_some_and(|m| m > trial.max_age_ms) {
                status = "stale_at_deadline";
            } else {
                status = "fit_at_deadline";
                if let Some(state) = candidate.and_then(|value| serde_json::from_value(value).ok())
                {
                    motion_reference = Some(motion::Reference::available(
                        state,
                        end + trial.delivery.wait_ms,
                    ));
                }
                if let (Some(time), Ok(point)) = (
                    row["observation_ms"].as_f64(),
                    serde_json::from_value::<[f64; 3]>(row["estimated_ecef_m"].clone()),
                ) {
                    if let Ok(i) = truth.binary_search_by(|p| p.rover_ms.total_cmp(&time)) {
                        let offset: [f64; 3] =
                            std::array::from_fn(|k| point[k] - truth[i].ecef_m[k]);
                        let distance = offset[0].hypot(offset[1]).hypot(offset[2]);
                        if distance.is_finite() {
                            errors.push(distance);
                            error = Some(distance);
                        }
                        if let (Some(reference), Ok(estimated)) = (
                            truth[i].velocity_ecef_m_s,
                            serde_json::from_value::<[f64; 3]>(
                                row["estimated_velocity_ecef_m_s"].clone(),
                            ),
                        ) {
                            let delta = super::distance(reference, estimated);
                            if delta.is_finite() {
                                speed_errors.push(delta);
                                velocity_error = Some(delta);
                            }
                        }
                    }
                }
            }
        }
        *statuses.entry(status.to_owned()).or_insert(0usize) += 1;
        if status == "fit_at_deadline" {
            fit_ages.extend(age);
            outage = 0;
        } else {
            outage += 1;
            longest_outage = longest_outage.max(outage);
        }
        row["deadline_outcome"] = json!(status);
        row["age_at_deadline_ms"] = json!(age);
        row["simulation_position_error_m"] = json!(error);
        row["simulation_velocity_error_m_s"] = json!(velocity_error);
        rows.push(row);
    }
    errors.sort_unstable_by(f64::total_cmp);
    let rmse = (!errors.is_empty())
        .then(|| (errors.iter().map(|v| v * v).sum::<f64>() / errors.len() as f64).sqrt());
    let p95 =
        (!errors.is_empty()).then(|| errors[(errors.len() as f64 * 0.95).ceil() as usize - 1]);
    speed_errors.sort_unstable_by(f64::total_cmp);
    let velocity_p95 = (!speed_errors.is_empty())
        .then(|| speed_errors[(speed_errors.len() as f64 * 0.95).ceil() as usize - 1]);
    fit_ages.sort_unstable_by(f64::total_cmp);
    let p95_age = (!fit_ages.is_empty()).then(|| fit_ages[(95 * fit_ages.len()).div_ceil(100) - 1]);
    let fits = statuses.get("fit_at_deadline").copied().unwrap_or(0);
    Ok(json!({
        "mode":"deadline_evaluation",
        "timing_scope":"offline_deadline_evaluation",
        "periods":periods,"period_ms":PERIOD_MS,"close_wait_ms":trial.delivery.wait_ms,
        "max_position_age_ms":trial.max_age_ms,"status_counts":statuses,
        "fits_at_deadline":fits,"fit_at_deadline_fraction":fits as f64 / f64::from(periods),
        "p95_age_at_deadline_ms":p95_age,"longest_gap_without_deadline_fit_ms":f64::from(longest_outage)*PERIOD_MS,
        "published":null,"p95_publish_age_ms":null,
        "hardware_publication":null,
        "scored_periods":errors.len(),"simulation_position_rmse_m":rmse,"simulation_position_p95_m":p95,
        "simulation_velocity_p95_m_s":velocity_p95,
        "rows":rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay(period: u32, rows: &[Observation]) -> Value {
        replay_with_isolation(period, rows, false)
    }

    fn model() -> Model {
        Model {
            seed_ecef_m: [6_378_310.0, 0.0, 0.0],
            radius_m: 3000.0,
            sigma_m: 1.0,
            acceleration: false,
            exclude_one_link: false,
            preserve_ranges_on_rate_fault: false,
            use_range_rate: false,
            motion_limits: None,
            window_ms: 1000.0,
            clock: None,
        }
    }

    fn replay_with_isolation(period: u32, rows: &[Observation], exclude_one_link: bool) -> Value {
        tick(
            period,
            Model {
                exclude_one_link,
                ..model()
            },
            Delivery {
                rover_delay_ms: 40.0,
                reference_delay_ms: 30.0,
                reference_burst_delay_ms: 450.0,
                burst_every_periods: 2,
                wait_ms: 50.0,
                rate: None,
            },
            rows,
            None,
        )
        .unwrap()
    }

    fn pair(t: f64, fleet: u64) -> Observation {
        Observation {
            rover_ms: t,
            reference_ms: t,
            fleet,
            satellite_ecef_m: [6_978_000.0, 0.0, 0.0],
            range_m: 599_689.0,
            sigma_m: None,
            rover_atmosphere: None,
            link_bias_sigma_m: None,
            replay_delay_ms: None,
            rate: None,
            rate_acquisition_ms: None,
            rate_auxiliary_ready_after_rover_ms: None,
            observation_ids: None,
        }
    }

    #[test]
    fn recorded_rate_waits_for_both_adc_supports_without_postponing_range() {
        let observed = Observation {
            reference_ms: 180.0,
            rate: Some(endpoint::Rate {
                satellite_velocity_ecef_m_s: [0.0, 7600.0, 0.0],
                value_m_s: 18.0,
                sigma_m_s: 0.25,
            }),
            rate_acquisition_ms: Some([25.0, 8.0]),
            ..pair(190.0, 1)
        };
        let d = Delivery {
            rover_delay_ms: 0.0,
            reference_delay_ms: 0.0,
            reference_burst_delay_ms: 0.0,
            burst_every_periods: 0,
            wait_ms: 0.0,
            rate: None,
        };
        let m = Model {
            use_range_rate: true,
            ..model()
        };
        let first = tick(0, m, d, std::slice::from_ref(&observed), None).unwrap();
        assert_eq!(first["used"][0]["delivery_ms"], json!(190.0));
        assert_eq!(first["late_current_rate_candidates"], 1);
        assert_eq!(first["used_rates"], json!([]));
        let next = tick(1, m, d, &[observed, pair(390.0, 1)], None).unwrap();
        assert_eq!(next["used_rates"][0]["delivery_ms"], json!(205.0));
        assert_eq!(
            next["used_rates"][0]["rate_acquisition_ms"],
            json!([25.0, 8.0])
        );
    }

    #[test]
    fn recorded_rate_waits_for_auxiliary_evidence_after_adc_support() {
        let observed = Observation {
            rate: Some(endpoint::Rate {
                satellite_velocity_ecef_m_s: [0.0, 7600.0, 0.0],
                value_m_s: 18.0,
                sigma_m_s: 0.25,
            }),
            rate_acquisition_ms: Some([5.0, 8.0]),
            rate_auxiliary_ready_after_rover_ms: Some(40.0),
            ..pair(180.0, 1)
        };
        let delivery = Delivery {
            rover_delay_ms: 3.0,
            reference_delay_ms: 2.0,
            reference_burst_delay_ms: 0.0,
            burst_every_periods: 0,
            wait_ms: 0.0,
            rate: None,
        };
        let model = Model {
            use_range_rate: true,
            ..model()
        };
        let first = tick(0, model, delivery, std::slice::from_ref(&observed), None).unwrap();
        assert_eq!(first["used"][0]["delivery_ms"], json!(183.0));
        assert_eq!(first["late_current_rate_candidates"], 1);
        assert_eq!(first["used_rates"], json!([]));
        let next = tick(1, model, delivery, &[observed, pair(390.0, 1)], None).unwrap();
        assert_eq!(next["used_rates"][0]["delivery_ms"], json!(220.0));
        assert_eq!(next["used_rates"][0]["rate_auxiliary_ready_after_rover_ms"], json!(40.0));
    }

    #[test]
    fn range_and_rate_choose_separately_and_late_rate_can_enter_later_history() {
        let sample = |t| Observation {
            rate: Some(endpoint::Rate {
                satellite_velocity_ecef_m_s: [0.0, 7600.0, 0.0],
                value_m_s: 18.0,
                sigma_m_s: 0.25,
            }),
            reference_ms: t - 5.0,
            ..pair(t, 7)
        };
        let rows = [sample(80.0), sample(170.0), sample(360.0)];
        let d = Delivery {
            rover_delay_ms: 40.0,
            reference_delay_ms: 30.0,
            reference_burst_delay_ms: 0.0,
            burst_every_periods: 0,
            wait_ms: 50.0,
            rate: Some(RateDelivery {
                rover_extra_ms: 10.0,
                reference_extra_ms: 100.0,
                ..RateDelivery::default()
            }),
        };
        let m = Model {
            use_range_rate: true,
            ..model()
        };
        let first = tick(0, m, d, &rows, None).unwrap();
        assert_eq!(first["deadline_ms"], json!(250.0));
        assert_eq!(first["observation_ms"], json!(170.0));
        assert_eq!(first["late_current_rate_candidates"], 1);
        assert_eq!(first["used"][0]["delivery_ms"], json!(210.0));
        assert!(first["used"][0]["range_rate"].is_null());
        assert_eq!(first["used_rates"][0]["rover_ms"], json!(80.0));
        assert_eq!(first["used_rates"][0]["delivery_ms"], json!(205.0));
        let second = tick(1, m, d, &rows, None).unwrap();
        assert_eq!(second["observation_ms"], json!(360.0));
        assert_eq!(second["used_rates"][0]["rover_ms"], json!(170.0));
        assert_eq!(second["used_rates"][0]["delivery_ms"], json!(295.0));
        assert_eq!(second["late_current_rate_candidates"], 1);
        let expired = tick(
            1,
            Model {
                window_ms: 100.0,
                ..m
            },
            d,
            &rows,
            None,
        )
        .unwrap();
        assert_eq!(expired["used_range_rates"], 0);
        assert_eq!(expired["used"][0]["rover_ms"], json!(360.0));
    }

    #[test]
    fn rate_delay_uses_both_paths_and_independent_burst_schedule() {
        let sample = Observation {
            reference_ms: 220.0,
            ..pair(245.0, 3)
        };
        let d = Delivery {
            rover_delay_ms: 40.0,
            reference_delay_ms: 30.0,
            reference_burst_delay_ms: 0.0,
            burst_every_periods: 0,
            wait_ms: 50.0,
            rate: Some(RateDelivery {
                rover_extra_ms: 0.0,
                reference_extra_ms: 20.0,
                reference_burst_extra_ms: 300.0,
                burst_every_periods: 3,
            }),
        };
        assert_eq!(d.available(&sample, 0), [285.0, 285.0]);
        let burst = Observation {
            reference_ms: 420.0,
            ..pair(445.0, 3)
        };
        assert_eq!(d.available(&burst, 0), [485.0, 770.0]);
    }

    #[test]
    fn late_reference_never_reopens_a_period_but_can_join_later_history() {
        let rows = [
            pair(50.0, 1),
            pair(250.0, 1),
            pair(450.0, 1),
            pair(650.0, 1),
            pair(850.0, 1),
        ];
        let failed = replay(1, &rows);
        assert_eq!(failed["status"], "current_pairs_late");
        assert!(failed["observation_ms"].is_null());

        let next = replay(2, &rows);
        assert_eq!(next["observation_ms"], 450.0);
        assert_eq!(next["used"].as_array().unwrap().len(), 2);

        let resumed = replay(4, &rows);
        let used = resumed["used"].as_array().unwrap();
        assert!(used.iter().any(|p| p["rover_ms"] == 250.0));
        assert!(used.iter().all(|p| p["rover_ms"].as_f64().unwrap() <= 850.0
            && p["delivery_ms"].as_f64().unwrap() <= 1050.0));
    }

    #[test]
    fn absent_current_pairs_do_not_republish_old_epoch() {
        let out = replay(4, &[pair(450.0, 1), pair(1050.0, 1)]);
        assert_eq!(out["status"], "no_current_observation");
        assert!(out["estimated_ecef_m"].is_null());
    }

    fn moving_links() -> Vec<Observation> {
        use crate::simulation::propagation::{range_rate, rotate_to_receive, stationary_range};
        let satellites = [
            [7_100_000.0, 0.0, 0.0],
            [6_800_000.0, 450_000.0, 500_000.0],
            [6_900_000.0, -450_000.0, 320_000.0],
            [6_700_000.0, 600_000.0, -540_000.0],
            [6_900_000.0, -470_000.0, -310_000.0],
            [6_900_000.0, 150_000.0, -610_000.0],
            [6_800_000.0, -590_000.0, -100_000.0],
            [7_100_000.0, 200_000.0, 180_000.0],
        ];
        let mut observations = Vec::new();
        for period in 0..=4 {
            for (id, satellite) in satellites.into_iter().enumerate() {
                let t = f64::from(period) * 200.0 + 50.0 + id as f64 * 8.0;
                let receiver = [6_378_310.0 + t * 0.012, t * 0.019, t * 0.008];
                let range = stationary_range(satellite, receiver, true).unwrap().0;
                let delay = range / crate::doppler::SPEED_OF_LIGHT_M_S;
                let velocity = [400.0, 4200.0, -900.0];
                let mut observation = pair(t, id as u64);
                observation.satellite_ecef_m = satellite;
                observation.range_m = range;
                observation.rate = Some(endpoint::Rate {
                    satellite_velocity_ecef_m_s: velocity,
                    value_m_s: range_rate(
                        rotate_to_receive(satellite, delay),
                        receiver,
                        range,
                        delay,
                        velocity,
                        [12.0, 19.0, 8.0],
                    )
                    .unwrap(),
                    sigma_m_s: 0.25,
                });
                observations.push(observation);
            }
        }
        observations
    }

    #[test]
    fn isolates_a_single_fault_and_uses_the_latest_retained_epoch() {
        let mut observations = moving_links();
        let clean = replay(4, &observations);
        assert_eq!(clean["status"], "fit");
        assert_eq!(clean["initial_residual_test"]["anomaly_detected"], false);
        assert!(clean["initial_residual_test"]["isolation_outcome"].is_null());
        let missing = replay(4, &[]);
        assert!(missing["initial_residual_test"].is_null());
        for p in &mut observations {
            p.observation_ids = Some([format!("synthetic:reference:{}:{}", p.fleet, p.rover_ms),
                format!("synthetic:rover:{}:{}", p.fleet, p.rover_ms)]);
            if p.fleet == 7 {
                p.range_m += 120.0;
            }
        }
        let failed = replay(4, &observations);
        assert_eq!(failed["status"], "inconsistent_observations");
        assert_eq!(failed["initial_residual_test"]["anomaly_detected"], true);
        assert_eq!(failed["initial_residual_test"]["isolation_outcome"], "disabled");
        let isolated = replay_with_isolation(4, &observations, true);
        assert_eq!(isolated["status"], "fit");
        assert_eq!(isolated["integrity"]["excluded_fleet"], 7);
        assert_eq!(isolated["integrity"]["passed_removals"], 1);
        assert_eq!(isolated["initial_residual_test"]["anomaly_detected"], true);
        assert_eq!(isolated["initial_residual_test"]["isolation_outcome"], "unique_exclusion");
        assert!(isolated["initial_residual_test"]["degrees_of_freedom"].as_u64().unwrap()
            > isolated["residual_degrees_of_freedom"].as_u64().unwrap());
        assert_eq!(isolated["observation_ms"], 898.0);
        assert!(isolated["used"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["fleet"] != 7));
        let used = isolated["used"].as_array().unwrap();
        let ids = isolated["observation_ids"].as_array().unwrap();
        assert_eq!(ids.len(), 2 * used.len());
        assert!(ids.iter().all(|id| id.as_str().unwrap().split(':').nth(2) != Some("7")));
        assert!(isolated["formal_position_covariance_ecef_m2"].is_array());
        assert_eq!(clean["observation_ids_reason"], "recorded_pss_sample_identity_missing");
        assert!(failed["observation_ids"].is_null());

        let limited: Vec<_> = observations
            .iter()
            .filter(|p| ![5, 6, 4].contains(&p.fleet))
            .cloned()
            .collect();
        let result = replay_with_isolation(4, &limited, true);
        assert_eq!(result["integrity"]["tested_removals"], 0);
        assert!(result["integrity"]["excluded_fleet"].is_null());
        assert_eq!(result["initial_residual_test"]["isolation_outcome"], "insufficient_current_links");

        for p in &mut observations {
            if p.fleet == 6 {
                p.range_m -= 120.0;
            }
        }
        let double = replay_with_isolation(4, &observations, true);
        assert!(double["estimated_ecef_m"].is_null());
        assert!(double["integrity"]["excluded_fleet"].is_null());
        assert_eq!(double["initial_residual_test"]["isolation_outcome"], "no_passing_candidate");
    }

    #[test]
    fn keeps_the_range_and_endpoint_for_a_rate_fault_but_not_a_joint_fault() {
        let mut observations = moving_links();
        let run = |rows: &[Observation], preserve| {
            tick(
                4,
                Model {
                    exclude_one_link: true,
                    use_range_rate: true,
                    preserve_ranges_on_rate_fault: preserve,
                    ..model()
                },
                Delivery {
                    rover_delay_ms: 40.0,
                    reference_delay_ms: 30.0,
                    reference_burst_delay_ms: 0.0,
                    burst_every_periods: 0,
                    wait_ms: 0.0,
                    rate: None,
                },
                rows,
                None,
            )
            .unwrap()
        };
        let baseline = run(&observations, true);
        assert_eq!(baseline["status"], "fit");
        assert_eq!(baseline["observation_ms"], 906.0);
        assert!(baseline["integrity"]["excluded_rate_fleet"].is_null());

        for p in &mut observations {
            if p.fleet == 7 {
                p.rate.as_mut().unwrap().value_m_s += 20.0;
            }
        }
        let legacy = run(&observations, false);
        assert_eq!(legacy["integrity"]["excluded_fleet"], 7);
        assert_eq!(legacy["observation_ms"], 898.0);
        let filtered = run(&observations, true);
        assert_eq!(filtered["status"], "fit");
        assert_eq!(filtered["integrity"]["excluded_rate_fleet"], 7);
        assert_eq!(filtered["integrity"]["preserve_ranges_status"], "retained");
        assert_eq!(filtered["observation_ms"], baseline["observation_ms"]);
        assert!(filtered["used"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["fleet"] == 7));
        assert!(filtered["used_rates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["fleet"] != 7));
        let position = |row: &Value| {
            row["estimated_ecef_m"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect::<Vec<_>>()
        };
        assert!(position(&baseline)
            .iter()
            .zip(position(&filtered))
            .all(|(a, b)| (a - b).abs() < 1e-4));

        // The rate-only option must still discard both observables when the
        // ranges on the same link fail the same-epoch consistency check.
        for p in &mut observations {
            if p.fleet == 7 {
                p.range_m += 120.0;
            }
        }
        let both = run(&observations, true);
        assert_eq!(both["integrity"]["excluded_fleet"], 7);
        assert!(both["integrity"]["excluded_rate_fleet"].is_null());
        assert_eq!(both["observation_ms"], 898.0);
        assert!(both["used"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["fleet"] != 7));
    }
}
