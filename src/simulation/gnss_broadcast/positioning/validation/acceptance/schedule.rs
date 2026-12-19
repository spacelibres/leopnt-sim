//! Count planned receiver epochs on the externally declared GPST grid.
use super::super::super::carrier_smoothing::{gps_stamp, Stamp};
use super::super::{error_components, Fix, PositionErrors};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const PICOSECONDS_PER_SECOND: u64 = 1_000_000_000_000;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Schedule {
    first_gps_seconds: i64,
    first_gps_picoseconds: u64,
    interval_picoseconds: u64,
    epoch_count: u32,
    tolerance_picoseconds: u64,
}

#[derive(Serialize)]
pub(super) struct Coverage {
    schedule: Schedule,
    unique_observation_slots: u32,
    empty_observation_slots: u32,
    ambiguous_observation_slots: u32,
    observations_outside_schedule: usize,
    observations_without_reference_time: usize,
    position_fixes: u32,
    pub(super) fix_fraction: f64,
    pub(super) scored_reference_fraction: f64,
    longest_unserved_run_epochs: u32,
    pub(super) longest_unserved_s: f64,
    pub(super) position_errors: PositionErrors,
}

struct SlotObservation {
    has_fix: bool,
    reference_error: Option<[f64; 3]>,
}

impl Schedule {
    pub(super) fn valid(self) -> bool {
        self.first_gps_seconds >= 0
            && self.first_gps_picoseconds < PICOSECONDS_PER_SECOND
            && self.epoch_count > 0
            && i128::from(self.tolerance_picoseconds) * 2 < i128::from(self.interval_picoseconds)
            && self.first_stamp() + i128::from(self.epoch_count.saturating_sub(1)) * self.interval()
                <= gps_stamp(i64::MAX, PICOSECONDS_PER_SECOND - 1)
    }

    fn first_stamp(self) -> Stamp {
        gps_stamp(self.first_gps_seconds, self.first_gps_picoseconds)
    }

    fn interval(self) -> Stamp {
        i128::from(self.interval_picoseconds)
    }

    fn index(self, time: Stamp) -> Option<u32> {
        let offset = time - self.first_stamp();
        let interval = self.interval();
        let index = (offset + interval / 2).div_euclid(interval);
        let index = u32::try_from(index)
            .ok()
            .filter(|index| *index < self.epoch_count)?;
        let error = offset - i128::from(index) * interval;
        (error.abs() <= i128::from(self.tolerance_picoseconds)).then_some(index)
    }

    pub(super) fn summarize(self, epochs: &[Fix]) -> Coverage {
        self.match_observations(epochs.iter().map(|fix| {
            let time = fix
                .reference_epoch
                .map(|epoch| gps_stamp(epoch.gps_seconds, epoch.gps_picoseconds));
            let observation = SlotObservation {
                has_fix: fix.position_ecef_m.is_some(),
                reference_error: fix.reference_error.as_ref().map(error_components),
            };
            (time, observation)
        }))
    }

    fn match_observations(
        self,
        epochs: impl IntoIterator<Item = (Option<Stamp>, SlotObservation)>,
    ) -> Coverage {
        let mut slots = BTreeMap::new();
        let mut without_time = 0;
        let mut outside = 0;
        for (time, observation) in epochs {
            let Some(time) = time else {
                without_time += 1;
                continue;
            };
            let Some(index) = self.index(time) else {
                outside += 1;
                continue;
            };
            // An ambiguous slot supplies no score, even if one of its records has a fix.
            slots
                .entry(index)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(observation));
        }

        let occupied_slots = slots.len() as u32;
        let mut unique_slots = 0;
        let mut position_fixes = 0;
        let mut next_unserved = 0;
        let mut longest_unserved = 0;
        let errors =
            PositionErrors::from_samples(slots.into_iter().filter_map(|(index, observation)| {
                let observation = observation?;
                unique_slots += 1;
                if !observation.has_fix {
                    return None;
                }
                position_fixes += 1;
                longest_unserved = longest_unserved.max(index - next_unserved);
                next_unserved = index + 1;
                observation.reference_error
            }));
        longest_unserved = longest_unserved.max(self.epoch_count - next_unserved);

        Coverage {
            schedule: self,
            unique_observation_slots: unique_slots,
            empty_observation_slots: self.epoch_count - occupied_slots,
            ambiguous_observation_slots: occupied_slots - unique_slots,
            observations_outside_schedule: outside,
            observations_without_reference_time: without_time,
            position_fixes,
            fix_fraction: f64::from(position_fixes) / f64::from(self.epoch_count),
            scored_reference_fraction: errors.epochs as f64 / f64::from(self.epoch_count),
            longest_unserved_run_epochs: longest_unserved,
            longest_unserved_s: (i128::from(longest_unserved) * self.interval()) as f64
                / PICOSECONDS_PER_SECOND as f64,
            position_errors: errors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule() -> Schedule {
        Schedule {
            first_gps_seconds: 42,
            first_gps_picoseconds: 999_999_999_993,
            interval_picoseconds: 20,
            epoch_count: 8,
            tolerance_picoseconds: 3,
        }
    }

    #[test]
    fn counts_missing_edges_duplicates_and_off_grid_epochs_without_selecting_a_fix() {
        let schedule = schedule();
        assert!(schedule.valid());
        let start = schedule.first_stamp();
        let record = |offset: Option<i128>, has_fix, error| {
            (
                offset.map(|offset| start + offset),
                SlotObservation {
                    has_fix,
                    reference_error: error,
                },
            )
        };
        let coverage = schedule.match_observations([
            record(Some(102), true, None),
            record(Some(61), true, Some([999.0; 3])),
            record(Some(17), true, Some([1.0, -2.0, 3.0])),
            record(Some(59), false, None),
            record(Some(40), false, None),
            record(Some(-4), true, Some([999.0; 3])),
            record(Some(36), true, Some([999.0; 3])),
            record(None, true, Some([999.0; 3])),
        ]);
        assert_eq!(coverage.unique_observation_slots, 3);
        assert_eq!(coverage.empty_observation_slots, 4);
        assert_eq!(coverage.ambiguous_observation_slots, 1);
        assert_eq!(coverage.observations_outside_schedule, 2);
        assert_eq!(coverage.observations_without_reference_time, 1);
        assert_eq!(coverage.position_fixes, 2);
        assert_eq!(coverage.fix_fraction, 2.0 / 8.0);
        assert_eq!(coverage.scored_reference_fraction, 1.0 / 8.0);
        assert_eq!(coverage.position_errors.p95_m, Some([1.0, 2.0, 3.0]));
        assert_eq!(coverage.longest_unserved_run_epochs, 3);
        assert_eq!(coverage.longest_unserved_s, 60.0e-12);
    }

    #[test]
    fn rejects_ambiguous_slot_tolerances_and_handles_an_empty_capture_without_allocating_the_grid()
    {
        let mut schedule = schedule();
        schedule.tolerance_picoseconds = 10;
        assert!(!schedule.valid());
        schedule.tolerance_picoseconds = 0;
        schedule.interval_picoseconds = 0;
        assert!(!schedule.valid());
        schedule.interval_picoseconds = 1;
        schedule.epoch_count = u32::MAX;
        assert!(schedule.valid());
        let coverage = schedule.match_observations([]);
        assert_eq!(coverage.empty_observation_slots, u32::MAX);
        assert_eq!(coverage.longest_unserved_run_epochs, u32::MAX);
        assert_eq!(coverage.position_errors.p95_m, None);
    }
}
