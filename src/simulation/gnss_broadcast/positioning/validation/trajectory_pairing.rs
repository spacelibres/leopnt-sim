//! Pair recorded observation and independent reference epochs without reusing or interpolating samples.
use super::super::rtk_reference::Epoch;
use serde::Serialize;

const PS_PER_SECOND: i128 = 1_000_000_000_000;

fn tick((seconds, picoseconds): Epoch) -> i128 {
    i128::from(seconds) * PS_PER_SECOND + i128::from(picoseconds)
}

#[derive(Clone, Copy, Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Timing {
    gps_seconds: i64,
    gps_picoseconds: u64,
    absolute_separation_picoseconds: u64,
}

#[derive(Clone, Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Coverage {
    tolerance_picoseconds: u64,
    relative_clock_bound_picoseconds: u64,
    exact_matches: usize,
    nonexact_matches: usize,
    ambiguous_observation_epochs: usize,
    no_reference_in_window_epochs: usize,
    unusable_reference_in_window_epochs: usize,
    maximum_separation_picoseconds: Option<u64>,
}

pub(in crate::simulation::gnss_broadcast::positioning) struct Pairing {
    pairs: Vec<Option<Timing>>,
    pub(in crate::simulation::gnss_broadcast::positioning) coverage: Coverage,
}

impl Timing {
    pub(in crate::simulation::gnss_broadcast::positioning) fn epoch(self) -> Epoch {
        (self.gps_seconds, self.gps_picoseconds)
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn separation_picoseconds(self) -> u64 {
        self.absolute_separation_picoseconds
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn is_exact(self) -> bool {
        self.absolute_separation_picoseconds == 0
    }
}

impl Pairing {
    pub(in crate::simulation::gnss_broadcast::positioning) fn new(
        observations: impl Iterator<Item = Option<Epoch>>,
        reference: impl Iterator<Item = (Epoch, bool)>,
        tolerance_picoseconds: u64,
        relative_clock_bound_picoseconds: u64,
    ) -> Self {
        let epochs: Vec<_> = observations.map(|epoch| epoch.map(tick)).collect();
        let mut ordered_observations: Vec<_> = epochs.iter().flatten().copied().collect();
        ordered_observations.sort_unstable();
        let mut reference: Vec<_> = reference
            .map(|(epoch, usable)| (tick(epoch), epoch, usable))
            .collect();
        reference.sort_unstable_by_key(|&(time, _, _)| time);
        let uniqueness_window =
            i128::from(tolerance_picoseconds) + i128::from(relative_clock_bound_picoseconds);
        let mut coverage = Coverage {
            tolerance_picoseconds,
            relative_clock_bound_picoseconds,
            exact_matches: 0,
            nonexact_matches: 0,
            ambiguous_observation_epochs: 0,
            no_reference_in_window_epochs: 0,
            unusable_reference_in_window_epochs: 0,
            maximum_separation_picoseconds: None,
        };
        let pairs = epochs
            .into_iter()
            .map(|epoch| {
                let epoch = epoch?;
                let start =
                    reference.partition_point(|&(time, _, _)| time < epoch - uniqueness_window);
                let end =
                    reference.partition_point(|&(time, _, _)| time <= epoch + uniqueness_window);
                let &(time, (gps_seconds, gps_picoseconds), usable) = match &reference[start..end] {
                    [] => {
                        coverage.no_reference_in_window_epochs += 1;
                        return None;
                    }
                    [sample] => sample,
                    _ => {
                        coverage.ambiguous_observation_epochs += 1;
                        return None;
                    }
                };
                let distance = epoch.abs_diff(time);
                if distance > u128::from(tolerance_picoseconds) {
                    coverage.no_reference_in_window_epochs += 1;
                    return None;
                }
                if !usable {
                    coverage.unusable_reference_in_window_epochs += 1;
                    return None;
                }
                let before =
                    ordered_observations.partition_point(|&obs| obs < time - uniqueness_window);
                let after =
                    ordered_observations.partition_point(|&obs| obs <= time + uniqueness_window);
                if after - before != 1 {
                    coverage.ambiguous_observation_epochs += 1;
                    return None;
                }
                let separation = u64::try_from(distance).ok()?;
                coverage.exact_matches += usize::from(separation == 0);
                coverage.nonexact_matches += usize::from(separation != 0);
                coverage.maximum_separation_picoseconds = coverage
                    .maximum_separation_picoseconds
                    .max(Some(separation));
                Some(Timing {
                    gps_seconds,
                    gps_picoseconds,
                    absolute_separation_picoseconds: separation,
                })
            })
            .collect();
        Self { pairs, coverage }
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn at(
        &self,
        index: usize,
    ) -> Option<Timing> {
        self.pairs[index]
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn maximum_separation_picoseconds(
        &self,
    ) -> u64 {
        self.coverage
            .maximum_separation_picoseconds
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_a_unique_pair_in_both_directions_without_a_clock_guess() {
        let epochs = [
            Some((99, 999_999_999_998)),
            Some((101, 0)),
            Some((101, 4)),
            Some((102, 20)),
            Some((103, 0)),
            Some((104, 8)),
            None,
        ];
        let reference = [
            (100, 0),
            (101, 2),
            (102, 19),
            (102, 21),
            (103, 0),
            (104, 11),
        ];
        let report = Pairing::new(
            epochs.into_iter(),
            reference.into_iter().map(|epoch| (epoch, true)),
            2,
            0,
        );
        let first = report.at(0).unwrap();
        assert_eq!(first.epoch(), (100, 0));
        assert_eq!(first.separation_picoseconds(), 2);
        for index in [1, 2, 3, 5, 6] {
            assert!(report.at(index).is_none());
        }
        assert!(report.at(4).unwrap().is_exact());
        assert_eq!(report.coverage.exact_matches, 1);
        assert_eq!(report.coverage.nonexact_matches, 1);
        assert_eq!(report.coverage.ambiguous_observation_epochs, 3);
        assert_eq!(report.coverage.no_reference_in_window_epochs, 1);
        assert_eq!(report.coverage.maximum_separation_picoseconds, Some(2));

        let uncertain = Pairing::new(
            [Some((100, 0))].into_iter(),
            [((100, 0), true), ((100, 3), false)].into_iter(),
            2,
            1,
        );
        assert!(uncertain.at(0).is_none());
        assert_eq!(uncertain.coverage.ambiguous_observation_epochs, 1);
        let outage = Pairing::new(
            [Some((100, 0)), Some((101, 0)), Some((102, 0))].into_iter(),
            [
                ((100, 0), false),
                ((101, 0), false),
                ((101, 2), true),
                ((102, 2), true),
            ]
            .into_iter(),
            2,
            0,
        );
        assert!(outage.at(0).is_none() && outage.at(1).is_none());
        assert_eq!(outage.coverage.unusable_reference_in_window_epochs, 1);
        assert_eq!(outage.coverage.ambiguous_observation_epochs, 1);
        assert_eq!(outage.at(2).unwrap().separation_picoseconds(), 2);
    }
}
