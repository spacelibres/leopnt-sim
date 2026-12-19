//! Optional satellite exclusion against a user-supplied code residual limit.
use super::{
    checked_ecef, fit_code_epoch, pdop, propagation, CodeEpochFit, RangeObservation, Vector,
    MAX_GEOMETRY_DOP,
};
use serde::Serialize;

pub(super) struct Residuals {
    pub groups: [Option<ResidualGroup>; 2],
    pub sum_squares: f64,
    pub standardized_sum_squares: f64,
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
            standardized_sum_squares: 0.0,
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
            let precision = group.iter().map(|range| range.sigma_m.recip().powi(2));
            let clock_m = errors_m
                .iter()
                .zip(precision.clone())
                .map(|(error, weight)| error * weight)
                .sum::<f64>()
                / precision.sum::<f64>();
            for (error, range) in errors_m.iter_mut().zip(group) {
                *error -= clock_m;
                result.sum_squares += error.powi(2);
                result.standardized_sum_squares += (*error / range.sigma_m).powi(2);
            }
            result.observations += errors_m.len();
            clocks += 1;
            *slot = Some(ResidualGroup { clock_m, errors_m });
        }
        result.degrees_of_freedom = result.observations.checked_sub(3 + clocks)?;
        (result.sum_squares.is_finite() && result.standardized_sum_squares.is_finite())
            .then_some(result)
    }

    pub(super) fn sigma_m(&self) -> Option<f64> {
        let dof = self.degrees_of_freedom;
        (dof > 0).then(|| (self.sum_squares / dof as f64).sqrt())
    }

    pub(super) fn standardized_sigma(&self) -> Option<f64> {
        let dof = self.degrees_of_freedom;
        (dof > 0).then(|| (self.standardized_sum_squares / dof as f64).sqrt())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Limit {
    Meters(f64),
    Standardized(f64),
}

#[derive(Serialize)]
pub(super) struct ResidualTest {
    scale: &'static str,
    sigma: f64,
    limit: f64,
    pub(super) anomaly_detected: bool,
}

impl Limit {
    fn test(self, residuals: &Residuals) -> Option<ResidualTest> {
        let (scale, sigma, limit) = match self {
            Self::Meters(limit) => ("meters", residuals.sigma_m()?, limit),
            Self::Standardized(limit) => ("standardized", residuals.standardized_sigma()?, limit),
        };
        Some(ResidualTest {
            scale,
            sigma,
            limit,
            anomaly_detected: sigma > limit,
        })
    }

    pub(super) fn passes(self, residuals: &Residuals) -> Option<bool> {
        self.test(residuals).map(|test| !test.anomaly_detected)
    }

    fn excludes(self, range: RangeObservation, point: Vector, clock_m: f64) -> bool {
        let Some((distance_m, _)) = propagation::stationary_range(range.satellite_m, point, true)
        else {
            return false;
        };
        let error_m = (range.pseudorange_m - distance_m - clock_m).abs();
        match self {
            Self::Meters(limit) => error_m > limit,
            Self::Standardized(limit) => error_m / range.sigma_m > limit,
        }
    }
}

type SatelliteIndex = (usize, usize);

pub(super) struct Exclusion {
    pub first: SatelliteIndex,
    pub second: Option<SatelliteIndex>,
    pub point: Vector,
    pub fit: CodeEpochFit,
    pub residuals: Residuals,
}

pub(super) enum Check {
    Unchecked,
    Consistent,
    Excluded(Box<Exclusion>),
    Unresolved(IsolationFailure),
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum IsolationFailure {
    InsufficientRedundancy,
    AmbiguousCandidates,
    NoPassingCandidate,
    InsufficientRedundancyForPair,
    NoPassingPair,
}

impl IsolationFailure {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::InsufficientRedundancy => "伪距残差超限，只有一条冗余观测，无法隔离异常星",
            Self::AmbiguousCandidates => "伪距残差超限，存在多种可通过检验的剔除选择",
            Self::NoPassingCandidate => "伪距残差超限，未找到同时通过几何及残差门限的单星剔除",
            Self::InsufficientRedundancyForPair => {
                "单星检验未能隔离粗差，剩余冗余不足以复核双星剔除"
            }
            Self::NoPassingPair => "伪距残差超限，未找到同时通过几何及残差门限的双星剔除",
        }
    }
}

pub(super) fn check(
    groups: &[Vec<RangeObservation>; 2],
    point: Vector,
    baseline: &Residuals,
    limit: Limit,
    try_double_exclusion: bool,
) -> (Option<ResidualTest>, Check) {
    let Some(test) = limit.test(baseline) else {
        return (None, Check::Unchecked);
    };
    let outcome = if !test.anomaly_detected {
        Check::Consistent
    } else if baseline.degrees_of_freedom < 2 {
        Check::Unresolved(IsolationFailure::InsufficientRedundancy)
    } else {
        let satellites: Vec<_> = groups
            .iter()
            .enumerate()
            .filter(|(_, ranges)| ranges.len() >= 2)
            .flat_map(|(group, ranges)| (0..ranges.len()).map(move |index| (group, index)))
            .collect();
        let single = isolate(
            groups,
            point,
            limit,
            satellites.iter().copied().map(|first| (first, None)),
        );
        match single {
            Check::Unresolved(IsolationFailure::NoPassingCandidate) if try_double_exclusion => {
                if baseline.degrees_of_freedom < 3 {
                    Check::Unresolved(IsolationFailure::InsufficientRedundancyForPair)
                } else {
                    let pairs = satellites
                        .iter()
                        .copied()
                        .enumerate()
                        .flat_map(|(i, first)| {
                            satellites[i + 1..]
                                .iter()
                                .copied()
                                .map(move |second| (first, Some(second)))
                        });
                    match isolate(groups, point, limit, pairs) {
                        Check::Unresolved(IsolationFailure::NoPassingCandidate) => {
                            Check::Unresolved(IsolationFailure::NoPassingPair)
                        }
                        result => result,
                    }
                }
            }
            result => result,
        }
    };
    (Some(test), outcome)
}

fn isolate(
    groups: &[Vec<RangeObservation>; 2],
    point: Vector,
    limit: Limit,
    candidates: impl Iterator<Item = (SatelliteIndex, Option<SatelliteIndex>)>,
) -> Check {
    let mut accepted = None;
    let mut subset = groups.clone();
    for (first, second) in candidates {
        if let Some((group, index)) = second {
            subset[group].remove(index);
        }
        subset[first.0].remove(first.1);
        let fit = fit_code_epoch(&subset, point);
        let candidate = fit
            .position
            .filter(|&position| checked_ecef(position))
            .filter(|_| pdop(&fit).is_some_and(|dop| dop <= MAX_GEOMETRY_DOP))
            .and_then(|position| Some((position, Residuals::evaluate(&subset, position)?)))
            .filter(|(_, residuals)| limit.passes(residuals) == Some(true));
        let lost_clock = groups
            .iter()
            .zip(&subset)
            .any(|(before, after)| before.len() >= 2 && after.len() < 2);
        subset[first.0].insert(first.1, groups[first.0][first.1]);
        if let Some((group, index)) = second {
            subset[group].insert(index, groups[group][index]);
        }
        let Some((point, residuals)) = candidate else {
            continue;
        };
        if lost_clock {
            return Check::Unresolved(IsolationFailure::AmbiguousCandidates);
        }
        if let Some(second) = second {
            let incompatible = |(group, index): SatelliteIndex| {
                residuals.groups[group].as_ref().is_some_and(|result| {
                    limit.excludes(groups[group][index], point, result.clock_m)
                })
            };
            if !incompatible(first) || !incompatible(second) {
                continue;
            }
        }
        if accepted.is_some() {
            return Check::Unresolved(IsolationFailure::AmbiguousCandidates);
        }
        accepted = Some(Box::new(Exclusion {
            first,
            second,
            point,
            fit,
            residuals,
        }));
    }
    accepted.map_or(
        Check::Unresolved(IsolationFailure::NoPassingCandidate),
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
        check(groups, point, &baseline, Limit::Meters(2.0), false).1
    }

    #[test]
    fn isolates_one_bad_range_and_recovers_position_with_independent_clocks() {
        let mut groups = fixture();
        assert!(matches!(assess(&groups), Check::Consistent));
        groups[0][4].pseudorange_m += 100.0;
        let Check::Excluded(result) = assess(&groups) else {
            panic!("expected single exclusion");
        };
        assert_eq!(result.first, (0, 4));
        assert_eq!(result.second, None);
        assert!(norm(std::array::from_fn(|i| result.point[i] - RECEIVER[i])) < 1.0e-3);
        assert!(result.residuals.sigma_m().unwrap() < 1.0e-3);
    }

    #[test]
    fn refuses_to_identify_a_fault_with_insufficient_redundancy_or_ambiguous_pair() {
        let mut groups = fixture();
        groups[1].truncate(2);
        groups[1][0].pseudorange_m += 100.0;
        assert!(matches!(
            assess(&groups),
            Check::Unresolved(IsolationFailure::AmbiguousCandidates)
        ));
        groups[1].clear();
        groups[0].truncate(5);
        groups[0][4].pseudorange_m += 100.0;
        assert!(matches!(
            assess(&groups),
            Check::Unresolved(IsolationFailure::InsufficientRedundancy)
        ));
    }

    #[test]
    fn refuses_a_two_fault_epoch_when_no_single_exclusion_passes() {
        let mut groups = fixture();
        groups[0][4].pseudorange_m += 100.0;
        groups[1][4].pseudorange_m += 100.0;
        assert!(matches!(
            assess(&groups),
            Check::Unresolved(IsolationFailure::NoPassingCandidate)
        ));
    }

    #[test]
    fn double_exclusion_recovers_two_incompatible_ranges_with_same_or_independent_clocks() {
        for second in [(0, 6), (1, 4)] {
            let mut groups = fixture();
            groups[0][4].pseudorange_m += 100.0;
            groups[second.0][second.1].pseudorange_m -= 125.0;
            let point = fit_code_epoch(&groups, RECEIVER).position.unwrap();
            let baseline = Residuals::evaluate(&groups, point).unwrap();
            for limit in [Limit::Meters(2.0), Limit::Standardized(2.0)] {
                let Check::Excluded(result) = check(&groups, point, &baseline, limit, true).1
                else {
                    panic!("expected to isolate the two injected faults");
                };
                assert_eq!(result.first, (0, 4));
                assert_eq!(result.second, Some(second));
                assert!(result.residuals.degrees_of_freedom > 0);
                assert!(
                    norm(std::array::from_fn(
                        |axis| result.point[axis] - RECEIVER[axis]
                    )) < 1e-3
                );
            }
        }
    }

    #[test]
    fn competing_double_exclusions_do_not_publish_either_position() {
        let mut gps = ranges(
            &[
                (90.0, 15.0),
                (270.0, 25.0),
                (90.0, 70.0),
                (10.0, 35.0),
                (315.0, 45.0),
                (170.0, 50.0),
                (215.0, 27.0),
            ],
            120.0,
        );
        // Both reflected positions agree on the first three equatorial paths.
        // Each then agrees with a different pair of non-equatorial observations.
        for (i, range) in gps.iter_mut().enumerate() {
            let mut receiver = RECEIVER;
            receiver[2] = if i < 5 { 100.0 } else { -100.0 };
            range.pseudorange_m = propagation::stationary_range(range.satellite_m, receiver, true)
                .unwrap()
                .0
                + 120.0;
        }
        let groups = [gps, Vec::new()];
        let point = fit_code_epoch(&groups, RECEIVER).position.unwrap();
        let baseline = Residuals::evaluate(&groups, point).unwrap();
        assert!(matches!(
            check(&groups, point, &baseline, Limit::Meters(0.2), false).1,
            Check::Unresolved(IsolationFailure::NoPassingCandidate)
        ));
        assert!(matches!(
            check(&groups, point, &baseline, Limit::Meters(0.2), true).1,
            Check::Unresolved(IsolationFailure::AmbiguousCandidates)
        ));
    }

    #[test]
    fn double_exclusion_requires_residual_redundancy_and_does_not_resolve_ambiguous_single_faults()
    {
        let mut groups = fixture();
        groups[0].truncate(6);
        groups[1].clear();
        groups[0][4].pseudorange_m += 100.0;
        groups[0][5].pseudorange_m -= 125.0;
        let point = fit_code_epoch(&groups, RECEIVER).position.unwrap();
        let residual = Residuals::evaluate(&groups, point).unwrap();
        assert!(matches!(
            check(&groups, point, &residual, Limit::Meters(2.0), true).1,
            Check::Unresolved(IsolationFailure::InsufficientRedundancyForPair)
        ));
        let mut groups = fixture();
        groups[1].truncate(2);
        groups[1][0].pseudorange_m += 100.0;
        let point = fit_code_epoch(&groups, RECEIVER).position.unwrap();
        let residual = Residuals::evaluate(&groups, point).unwrap();
        assert!(matches!(
            check(&groups, point, &residual, Limit::Meters(2.0), true).1,
            Check::Unresolved(IsolationFailure::AmbiguousCandidates)
        ));
    }
}
