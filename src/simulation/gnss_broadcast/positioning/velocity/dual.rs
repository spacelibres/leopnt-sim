//! Compare two Doppler rate fits on exactly the same accepted code geometry.
use super::{
    super::{dual_frequency, observations, validation::percentile},
    fit_rates, integrity, norm, rate_observation, rates, rinex, Range, Serialize, Vector, Velocity,
    C,
};
use std::collections::BTreeMap;

#[derive(Serialize)]
struct SignalPair {
    satellite: String,
    signal: observations::DualSignal,
    observed_doppler_hz: [f64; 2],
    primary_range_rate_m_s: f64,
    ionosphere_free_range_rate_m_s: f64,
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct EpochComparison {
    paired_satellites: Vec<SignalPair>,
    primary: Velocity,
    ionosphere_free: Velocity,
    #[serde(skip_serializing_if = "Option::is_none")]
    residual_check: Option<ResidualCheck>,
}

#[derive(Serialize)]
struct ResidualCheck {
    status: &'static str,
    limit_m_s: f64,
    baseline_sigma_m_s: [Option<f64>; 2],
    accepted_sigma_m_s: [Option<f64>; 2],
    baseline_redundancy: [Option<usize>; 2],
    excluded_satellite: Option<String>,
    excluded_prediction_errors_m_s: Option<[f64; 2]>,
}

fn check_residuals(
    groups: [&[Vec<rates::Observation>; 2]; 2],
    pair_indices: &[Vec<usize>; 2],
    pairs: &[SignalPair],
    fits: &mut [Velocity; 2],
    limit: f64,
) -> ResidualCheck {
    let mut check = ResidualCheck {
        status: "no_velocity_geometry",
        limit_m_s: limit,
        baseline_sigma_m_s: std::array::from_fn(|i| integrity::sigma(&fits[i])),
        accepted_sigma_m_s: [None; 2],
        baseline_redundancy: std::array::from_fn(|i| fits[i].residual_degrees_of_freedom),
        excluded_satellite: None,
        excluded_prediction_errors_m_s: None,
    };
    let excess = check
        .baseline_sigma_m_s
        .map(|sigma| sigma.is_some_and(|s| s > limit));
    if !excess.contains(&true) {
        if check.baseline_sigma_m_s.iter().all(Option::is_some) {
            check.status = "consistent";
            check.accepted_sigma_m_s = check.baseline_sigma_m_s;
        } else if check.baseline_redundancy == [Some(0); 2] {
            check.status = "unchecked_no_redundancy";
        }
        return check;
    }

    let exclusion = if check
        .baseline_redundancy
        .iter()
        .all(|dof| dof.is_some_and(|n| n >= 2))
    {
        integrity::isolate(groups, excess, limit)
    } else {
        Err("insufficient_redundancy_to_isolate")
    };
    match exclusion {
        Ok(exclusion) => {
            check.status = "excluded";
            check.accepted_sigma_m_s =
                std::array::from_fn(|i| integrity::sigma(&exclusion.velocities[i]));
            check.excluded_satellite = Some(
                pairs[pair_indices[exclusion.group][exclusion.row]]
                    .satellite
                    .clone(),
            );
            check.excluded_prediction_errors_m_s = Some(exclusion.errors_m_s);
            *fits = exclusion.velocities;
        }
        Err(status) => {
            check.status = status;
            for fit in fits {
                *fit = integrity::withheld(
                    fit,
                    "多普勒残差超限，两组测速无法唯一隔离同一观测",
                    "unambiguous_shared_doppler_fault_isolation",
                );
            }
        }
    }
    check
}

pub(in crate::simulation::gnss_broadcast::positioning) fn compare(
    epoch: &observations::RecordedEpoch,
    ranges: &[Range],
    ephemerides: &[Option<rinex::Ephemeris>],
    point: Vector,
    limit_m_s: Option<f64>,
) -> EpochComparison {
    let mut primary = [Vec::new(), Vec::new()];
    let mut ionosphere_free = [Vec::new(), Vec::new()];
    let mut pair_indices = [Vec::new(), Vec::new()];
    let mut paired_satellites = Vec::new();
    // Regular code selection produces exactly one row per recorded satellite.
    for ((source, range), eph) in epoch.observations.iter().zip(ranges).zip(ephemerides) {
        if !range.used {
            continue;
        }
        let (Some(pair), Some(eph)) = (source.dual_code, *eph) else {
            continue;
        };
        let [Some(first), Some(second)] = pair.doppler_hz else {
            continue;
        };
        let [f1, f2] = dual_frequency::frequencies_hz(pair.signal);
        // RINEX Doppler is positive when approaching, so phase range rate is -c D/f.
        let normalized = [first / f1, second / f2];
        let combined = dual_frequency::combine(pair.signal, normalized);
        let Some(row) = rate_observation(range, eph, point, normalized[0]) else {
            continue;
        };
        let combined_row = rates::Observation {
            corrected_rate_m_s: row.corrected_rate_m_s - C * (combined - normalized[0]),
            ..row
        };
        if !combined_row.corrected_rate_m_s.is_finite() {
            continue;
        }
        let group = usize::from(eph.system == rinex::System::Bds);
        primary[group].push(row);
        ionosphere_free[group].push(combined_row);
        pair_indices[group].push(paired_satellites.len());
        paired_satellites.push(SignalPair {
            satellite: range.id.clone(),
            signal: pair.signal,
            observed_doppler_hz: [first, second],
            primary_range_rate_m_s: -C * normalized[0],
            ionosphere_free_range_rate_m_s: -C * combined,
        });
    }
    let fit = |groups| {
        let pending = Velocity {
            reason: "缺少同星两频多普勒",
            missing_inputs: vec!["paired_dual_frequency_doppler"],
            ..Velocity::awaiting_rates()
        };
        fit_rates(groups, pending)
    };
    let mut fits = [fit(&primary), fit(&ionosphere_free)];
    let residual_check = limit_m_s.map(|limit| {
        check_residuals(
            [&primary, &ionosphere_free],
            &pair_indices,
            &paired_satellites,
            &mut fits,
            limit,
        )
    });
    let [primary, ionosphere_free] = fits;
    EpochComparison {
        paired_satellites,
        primary,
        ionosphere_free,
        residual_check,
    }
}

#[derive(Serialize)]
struct Scores {
    epochs: usize,
    p95_3d_m_s: [f64; 2],
    rmse_3d_m_s: [f64; 2],
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Summary {
    order: [&'static str; 2],
    reference_source: &'static str,
    observation_epochs: usize,
    epochs_with_dual_doppler: usize,
    paired_velocity_fixes: usize,
    scores: Option<Scores>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    residual_status_counts: BTreeMap<&'static str, usize>,
}

#[derive(Default)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Accumulator {
    epochs_with_dual_doppler: usize,
    paired_velocity_fixes: usize,
    errors: [Vec<f64>; 2],
    residual_status_counts: BTreeMap<&'static str, usize>,
}

impl Accumulator {
    pub(in crate::simulation::gnss_broadcast::positioning) fn observe(
        &mut self,
        epoch: &EpochComparison,
        reference_velocity: Option<Vector>,
    ) {
        self.epochs_with_dual_doppler += usize::from(!epoch.paired_satellites.is_empty());
        if let Some(check) = &epoch.residual_check {
            *self.residual_status_counts.entry(check.status).or_default() += 1;
        }
        let (Some(primary), Some(ionosphere_free)) =
            (epoch.primary.ecef_m_s, epoch.ionosphere_free.ecef_m_s)
        else {
            return;
        };
        self.paired_velocity_fixes += 1;
        if let Some(reference) = reference_velocity {
            for (errors, velocity) in self.errors.iter_mut().zip([primary, ionosphere_free]) {
                errors.push(norm(std::array::from_fn(|axis| {
                    velocity[axis] - reference[axis]
                })));
            }
        }
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn finish(
        self,
        observation_epochs: usize,
        reference_source: &'static str,
    ) -> Summary {
        let count = self.errors[0].len();
        let scores = (count > 0).then(|| {
            let [mut primary, mut dual] = self.errors;
            primary.sort_unstable_by(f64::total_cmp);
            dual.sort_unstable_by(f64::total_cmp);
            let p95_3d_m_s = [&primary, &dual].map(|row| percentile(row, 95).unwrap());
            let rmse_3d_m_s = [primary, dual].map(|row| {
                (row.iter().map(|error| error * error).sum::<f64>() / count as f64).sqrt()
            });
            Scores {
                epochs: count,
                p95_3d_m_s,
                rmse_3d_m_s,
            }
        });
        Summary {
            order: ["paired_primary", "ionosphere_free"],
            reference_source,
            observation_epochs,
            epochs_with_dual_doppler: self.epochs_with_dual_doppler,
            paired_velocity_fixes: self.paired_velocity_fixes,
            scores,
            residual_status_counts: self.residual_status_counts,
        }
    }
}
