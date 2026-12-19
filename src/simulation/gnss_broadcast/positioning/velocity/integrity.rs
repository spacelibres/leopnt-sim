//! Optional single-satellite isolation for linear Doppler range rates.
use super::{fit_rates, rate_residual, rates, rinex, Range, Serialize, Velocity};

#[derive(Clone, Serialize)]
pub(super) struct Audit {
    pub(super) status: &'static str,
    limit_m_s: f64,
    baseline_sigma_m_s: Option<f64>,
    accepted_sigma_m_s: Option<f64>,
    baseline_redundancy: Option<usize>,
    excluded_satellite: Option<String>,
    excluded_prediction_error_m_s: Option<f64>,
    #[serde(skip)]
    omitted: Option<(usize, rates::Observation)>,
}

impl Audit {
    pub(super) fn check_exclusion(&self, weighted: &Velocity) -> Result<Option<f64>, &'static str> {
        let Some((group, row)) = self.omitted else {
            return Ok(None);
        };
        let system = [rinex::System::Gps, rinex::System::Bds][group];
        let drift = weighted
            .clock_drifts
            .iter()
            .find(|drift| drift.system == system);
        let Some((velocity, drift)) = weighted.ecef_m_s.zip(drift) else {
            return Err("weighted_exclusion_unconfirmed");
        };
        let error = rate_residual(&row, velocity, drift.drift_m_s);
        (error.abs() > self.limit_m_s)
            .then_some(Some(error))
            .ok_or("weighted_exclusion_unconfirmed")
    }

    pub(super) fn rechecked(
        &self,
        accepted_sigma: Option<f64>,
        excluded_error: Option<f64>,
    ) -> Self {
        Self {
            accepted_sigma_m_s: accepted_sigma,
            excluded_prediction_error_m_s: excluded_error,
            ..self.clone()
        }
    }
}

pub(super) fn sigma(velocity: &Velocity) -> Option<f64> {
    let dof = velocity.residual_degrees_of_freedom?;
    if dof == 0 {
        return None;
    }
    let used: usize = velocity.used_counts.iter().sum();
    Some(velocity.range_rate_residual_rms_m_s? * (used as f64 / dof as f64).sqrt())
}

pub(super) struct Exclusion<const N: usize> {
    pub(super) group: usize,
    pub(super) row: usize,
    pub(super) errors_m_s: [f64; N],
    pub(super) velocities: [Velocity; N],
}

// Every branch must use the same constellation and row order.
pub(super) fn isolate<const N: usize>(
    groups: [&[Vec<rates::Observation>; 2]; N],
    excess: [bool; N],
    limit: f64,
) -> Result<Exclusion<N>, &'static str> {
    let mut trial = groups.map(Clone::clone);
    let mut accepted = None;
    for (system, group) in groups[0].iter().enumerate() {
        // Preserve every constellation whose drift the baseline could estimate.
        if group.len() <= 2 {
            continue;
        }
        let target = [rinex::System::Gps, rinex::System::Bds][system];
        for row in 0..group.len() {
            let velocities = std::array::from_fn(|i| {
                let branch = &mut trial[i];
                let omitted = branch[system].remove(row);
                let fit = fit_rates(branch, Velocity::awaiting_rates());
                branch[system].insert(row, omitted);
                fit
            });
            let errors = std::array::from_fn(|i| {
                let fit = &velocities[i];
                let drift = fit
                    .clock_drifts
                    .iter()
                    .find(|clock| clock.system == target)?;
                let prediction_error =
                    rate_residual(&trial[i][system][row], fit.ecef_m_s?, drift.drift_m_s);
                (sigma(fit)? <= limit && (!excess[i] || prediction_error.abs() > limit))
                    .then_some(prediction_error)
            });
            if !errors.iter().all(Option::is_some) {
                continue;
            }
            if accepted.is_some() {
                return Err("ambiguous_exclusion");
            }
            accepted = Some(Exclusion {
                group: system,
                row,
                errors_m_s: errors.map(Option::unwrap),
                velocities,
            });
        }
    }
    accepted.ok_or("no_passing_exclusion")
}

pub(super) fn screen(
    groups: &mut [Vec<rates::Observation>; 2],
    indices: &mut [Vec<usize>; 2],
    ranges: &mut [Range],
    mut baseline: Velocity,
    limit: f64,
) -> Velocity {
    let baseline_sigma = sigma(&baseline);
    let redundancy = baseline.residual_degrees_of_freedom;
    let mut audit = Audit {
        status: "no_velocity_geometry",
        limit_m_s: limit,
        baseline_sigma_m_s: baseline_sigma,
        accepted_sigma_m_s: None,
        baseline_redundancy: redundancy,
        excluded_satellite: None,
        excluded_prediction_error_m_s: None,
        omitted: None,
    };
    if let Some(value) = baseline_sigma {
        if value <= limit {
            audit.status = "consistent";
            audit.accepted_sigma_m_s = Some(value);
        } else {
            let result = if redundancy.is_some_and(|count| count >= 2) {
                isolate([groups], [true], limit)
            } else {
                Err("insufficient_redundancy_to_isolate")
            };
            match result {
                Ok(exclusion) => {
                    let [velocity] = exclusion.velocities;
                    audit.status = "excluded";
                    audit.accepted_sigma_m_s = sigma(&velocity);
                    audit.excluded_prediction_error_m_s = Some(exclusion.errors_m_s[0]);
                    let index = indices[exclusion.group].remove(exclusion.row);
                    audit.omitted = Some((
                        exclusion.group,
                        groups[exclusion.group].remove(exclusion.row),
                    ));
                    audit.excluded_satellite = Some(ranges[index].id.clone());
                    ranges[index].doppler_reason = Some("多普勒残差检验隔离该星");
                    baseline = velocity;
                }
                Err(status) => {
                    audit.status = status;
                    baseline = withheld(
                        &baseline,
                        "多普勒残差超限，无法唯一隔离异常观测",
                        "unambiguous_doppler_fault_isolation",
                    );
                }
            }
        }
    } else if redundancy == Some(0) {
        audit.status = "unchecked_no_redundancy";
    }
    baseline.residual_check = Some(audit);
    baseline
}

pub(super) fn withheld(
    baseline: &Velocity,
    reason: &'static str,
    missing: &'static str,
) -> Velocity {
    Velocity {
        reason,
        rank: baseline.rank,
        condition_number: baseline.condition_number,
        velocity_dop: baseline.velocity_dop,
        missing_inputs: vec![missing],
        ..Velocity::awaiting_rates()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_one_biased_rate_and_detects_without_isolating_on_one_excess_row() {
        let truth = [2.0, -4.0, 1.0];
        let directions = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [-1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.6, 0.8, 0.0],
        ];
        let mut observations: Vec<_> = directions
            .into_iter()
            .map(|projection| rates::Observation {
                projection,
                corrected_rate_m_s: 3.0 + crate::simulation::numerics::dot(projection, truth),
                weight: 1.0,
            })
            .collect();
        let clean = [observations.clone(), Vec::new()];
        observations[1].corrected_rate_m_s += 12.0;
        let found = isolate([&[observations.clone(), Vec::new()]], [true], 0.05)
            .unwrap_or_else(|reason| panic!("{reason}"));
        assert_eq!((found.group, found.row), (0, 1));
        assert!((found.errors_m_s[0] - 12.0).abs() < 1e-10);
        assert!(
            super::super::norm(crate::simulation::numerics::sub(
                found.velocities[0].ecef_m_s.unwrap(),
                truth,
            )) < 1e-10
        );

        let biased = [observations.clone(), Vec::new()];
        let mut competing_branch = clean.clone();
        competing_branch[0][4].corrected_rate_m_s += 12.0;
        assert_eq!(
            isolate([&biased, &competing_branch], [true; 2], 0.05).err(),
            Some("no_passing_exclusion")
        );
        let shared = isolate([&clean, &biased], [false, true], 0.05)
            .unwrap_or_else(|reason| panic!("{reason}"));
        assert_eq!((shared.group, shared.row), (0, 1));
        assert!(shared.errors_m_s[0].abs() < 1e-10);
        assert!((shared.errors_m_s[1] - 12.0).abs() < 1e-10);

        let mut groups = [observations[..5].to_vec(), Vec::new()];
        let baseline = fit_rates(&groups, Velocity::awaiting_rates());
        assert_eq!(baseline.residual_degrees_of_freedom, Some(1));
        let withheld = screen(
            &mut groups,
            &mut [Vec::new(), Vec::new()],
            &mut [],
            baseline,
            0.05,
        );
        assert!(withheld.ecef_m_s.is_none());
        assert_eq!(
            withheld.residual_check.unwrap().status,
            "insufficient_redundancy_to_isolate"
        );
        assert_eq!(groups[0].len(), 5);

        let competing = [
            ([0.0, 1.0, 0.0], 0.0),
            ([0.0, -1.0, 0.0], 0.0),
            ([0.0, 0.0, 1.0], 0.0),
            ([0.0, 0.0, -1.0], 0.0),
            ([1.0, 0.0, 0.0], 0.0),
            ([1.0, 0.0, 0.0], 12.0),
        ]
        .into_iter()
        .map(|(projection, corrected_rate_m_s)| rates::Observation {
            projection,
            corrected_rate_m_s,
            weight: 1.0,
        })
        .collect();
        assert_eq!(
            isolate([&[competing, Vec::new()]], [true], 0.05).err(),
            Some("ambiguous_exclusion")
        );
    }
}
