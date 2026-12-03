//! Optional single-satellite exclusion against a user-supplied code residual limit.
use super::{
    checked_ecef, fit_code_epoch, pdop, propagation, CodeEpochFit, RangeObservation, Vector,
    MAX_GEOMETRY_DOP,
};

pub(super) struct Residuals {
    pub groups: [Option<ResidualGroup>; 2],
    pub sum_squares: f64,
    pub observations: usize,
    pub degrees_of_freedom: usize,
}

pub(super) struct ResidualGroup {
    pub clock_m: f64,
    pub errors_m: Vec<f64>,
}

impl Residuals {
    pub(super) fn evaluate(groups: &[Vec<RangeObservation>; 2], point: Vector) -> Option<Self> {
        let mut result = Self {
            groups: [None, None],
            sum_squares: 0.0,
            observations: 0,
            degrees_of_freedom: 0,
        };
        let mut clocks = 0;
        for (slot, group) in result.groups.iter_mut().zip(groups) {
            if group.len() < 2 {
                continue;
            }
            let mut errors_m = group
                .iter()
                .map(|range| {
                    propagation::stationary_range(range.satellite_m, point, true)
                        .map(|(distance_m, _)| range.pseudorange_m - distance_m)
                })
                .collect::<Option<Vec<_>>>()?;
            let clock_m = errors_m.iter().sum::<f64>() / errors_m.len() as f64;
            for error in &mut errors_m {
                *error -= clock_m;
                result.sum_squares += error.powi(2);
            }
            result.observations += errors_m.len();
            clocks += 1;
            *slot = Some(ResidualGroup { clock_m, errors_m });
        }
        result.degrees_of_freedom = result.observations.checked_sub(3 + clocks)?;
        Some(result)
    }

    pub(super) fn sigma_m(&self) -> Option<f64> {
        let dof = self.degrees_of_freedom;
        (dof > 0).then(|| (self.sum_squares / dof as f64).sqrt())
    }
}

pub(super) struct Exclusion {
    pub group: usize,
    pub index: usize,
    pub point: Vector,
    pub fit: CodeEpochFit,
    pub residuals: Residuals,
}

pub(super) enum Check {
    Unchecked,
    Consistent,
    Excluded(Box<Exclusion>),
    Unresolved(&'static str),
}

pub(super) fn check(
    groups: &[Vec<RangeObservation>; 2],
    point: Vector,
    baseline: &Residuals,
    limit_m: f64,
) -> Check {
    match baseline.sigma_m() {
        None => return Check::Unchecked,
        Some(sigma_m) if sigma_m <= limit_m => return Check::Consistent,
        Some(_) if baseline.degrees_of_freedom < 2 => {
            return Check::Unresolved("伪距残差超限，只有一条冗余观测，无法隔离异常星");
        }
        Some(_) => {}
    }

    let mut accepted = None;
    let mut subset = groups.clone();
    for (group, ranges) in groups
        .iter()
        .enumerate()
        .filter(|(_, ranges)| ranges.len() >= 2)
    {
        for (index, range) in ranges.iter().enumerate() {
            subset[group].remove(index);
            let fit = fit_code_epoch(&subset, point);
            let candidate = fit
                .position
                .filter(|&position| checked_ecef(position))
                .filter(|_| pdop(&fit).is_some_and(|dop| dop <= MAX_GEOMETRY_DOP))
                .and_then(|position| Some((position, Residuals::evaluate(&subset, position)?)))
                .filter(|(_, residuals)| residuals.sigma_m().is_some_and(|sigma| sigma <= limit_m));
            subset[group].insert(index, *range);
            if let Some((point, residuals)) = candidate {
                if accepted.is_some() || ranges.len() == 2 {
                    return Check::Unresolved("伪距残差超限，存在多种可通过检验的剔除选择");
                }
                accepted = Some(Box::new(Exclusion {
                    group,
                    index,
                    point,
                    fit,
                    residuals,
                }));
            }
        }
    }
    accepted.map_or(
        Check::Unresolved("伪距残差超限，未找到同时通过几何及残差门限的单星剔除"),
        Check::Excluded,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::numerics::norm;

    const RECEIVER: Vector = [6_378_237.0, 0.0, 0.0];

    // Synthetic visible directions around an equatorial receiver.
    fn ranges(angles_deg: &[(f64, f64)], clock_m: f64) -> Vec<RangeObservation> {
        angles_deg
            .iter()
            .map(|&(azimuth, elevation)| {
                let (sin_az, cos_az) = azimuth.to_radians().sin_cos();
                let (sin_el, cos_el) = elevation.to_radians().sin_cos();
                let direction = [sin_el, cos_el * sin_az, cos_el * cos_az];
                let satellite_m =
                    std::array::from_fn(|i| RECEIVER[i] + 23_000_000.0 * direction[i]);
                let distance_m = propagation::stationary_range(satellite_m, RECEIVER, true)
                    .unwrap()
                    .0;
                RangeObservation {
                    satellite_m,
                    pseudorange_m: distance_m + clock_m,
                    sigma_m: 1.0,
                }
            })
            .collect()
    }

    fn fixture() -> [Vec<RangeObservation>; 2] {
        [
            ranges(
                &[
                    (10.0, 39.0),
                    (51.0, 23.0),
                    (77.0, 62.0),
                    (110.0, 33.0),
                    (164.0, 73.0),
                    (208.0, 21.0),
                    (250.0, 36.0),
                    (293.0, 54.0),
                    (343.0, 16.0),
                ],
                120.0,
            ),
            ranges(
                &[
                    (25.0, 15.0),
                    (84.0, 45.0),
                    (182.0, 39.0),
                    (261.0, 14.0),
                    (324.0, 66.0),
                ],
                -420.0,
            ),
        ]
    }

    fn assess(groups: &[Vec<RangeObservation>; 2]) -> Check {
        let point = fit_code_epoch(groups, RECEIVER).position.unwrap();
        let baseline = Residuals::evaluate(groups, point).unwrap();
        check(groups, point, &baseline, 2.0)
    }

    #[test]
    fn isolates_one_bad_range_and_recovers_position_with_independent_clocks() {
        let mut groups = fixture();
        assert!(matches!(assess(&groups), Check::Consistent));
        groups[0][4].pseudorange_m += 100.0;
        let Check::Excluded(result) = assess(&groups) else {
            panic!("expected single exclusion");
        };
        assert_eq!((result.group, result.index), (0, 4));
        assert!(norm(std::array::from_fn(|i| result.point[i] - RECEIVER[i])) < 1.0e-3);
        assert!(result.residuals.sigma_m().unwrap() < 1.0e-3);
    }

    #[test]
    fn refuses_to_identify_a_fault_with_insufficient_redundancy_or_ambiguous_pair() {
        let mut groups = fixture();
        groups[1].truncate(2);
        groups[1][0].pseudorange_m += 100.0;
        assert!(matches!(assess(&groups), Check::Unresolved(reason) if reason.contains("多种")));
        groups[1].clear();
        groups[0].truncate(5);
        groups[0][4].pseudorange_m += 100.0;
        assert!(
            matches!(assess(&groups), Check::Unresolved(reason) if reason.contains("一条冗余"))
        );
    }

    #[test]
    fn refuses_a_two_fault_epoch_when_no_single_exclusion_passes() {
        let mut groups = fixture();
        groups[0][4].pseudorange_m += 100.0;
        groups[1][4].pseudorange_m += 100.0;
        assert!(matches!(assess(&groups), Check::Unresolved(reason) if reason.contains("未找到")));
    }
}
