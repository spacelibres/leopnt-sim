//! Identify retained RINEX satellite records without expanding every smoothing window.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// Zero-based indices into the parsed observation epochs, with inclusive ends.
pub(super) type EpochSpan = [usize; 2];

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RinexObservations {
    pub(super) observation_sha256: String,
    pub(super) epochs_by_satellite: BTreeMap<String, Vec<EpochSpan>>,
}

impl RinexObservations {
    pub(super) fn valid(&self) -> bool {
        self.observation_sha256.len() == 64
            && self.observation_sha256.bytes().all(|ch| matches!(ch, b'0'..=b'9' | b'a'..=b'f'))
            && !self.epochs_by_satellite.is_empty()
            && self.epochs_by_satellite.iter().all(|(satellite, epochs)| {
                let id = satellite.as_bytes();
                id.len() == 3
                    && id[0].is_ascii_uppercase()
                    && id[1..].iter().all(u8::is_ascii_digit)
                    && !epochs.is_empty()
                    && epochs.iter().all(|[first, last]| first <= last)
                    && epochs.windows(2).all(|pair| pair[0][1] < pair[1][0])
            })
    }
}

#[derive(Clone, Default)]
pub(super) struct RinexObservationHistory {
    recordings: BTreeMap<String, BTreeMap<String, Vec<EpochSpan>>>,
}

impl RinexObservationHistory {
    pub(super) fn overlaps(&self, observations: &RinexObservations) -> bool {
        let Some(recording) = self.recordings.get(&observations.observation_sha256) else {
            return false;
        };
        observations.epochs_by_satellite.iter().any(|(satellite, epochs)| {
            recording.get(satellite).is_some_and(|seen| {
                epochs.iter().any(|&[first, last]| {
                    let index = seen.partition_point(|span| span[1] < first);
                    seen.get(index).is_some_and(|span| span[0] <= last)
                })
            })
        })
    }

    pub(super) fn include(&mut self, observations: &RinexObservations) {
        let recording = self.recordings.entry(observations.observation_sha256.clone()).or_default();
        for (satellite, epochs) in &observations.epochs_by_satellite {
            let seen = recording.entry(satellite.clone()).or_default();
            for &[first, last] in epochs {
                let begin = seen.partition_point(|span| span[1].saturating_add(1) < first);
                let end = seen.partition_point(|span| span[0] <= last.saturating_add(1));
                let combined = if begin < end {
                    [first.min(seen[begin][0]), last.max(seen[end - 1][1])]
                } else {
                    [first, last]
                };
                seen.splice(begin..end, [combined]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn support(digest: char, satellite: &str, epochs: Vec<EpochSpan>) -> RinexObservations {
        RinexObservations {
            observation_sha256: digest.to_string().repeat(64),
            epochs_by_satellite: BTreeMap::from([(satellite.to_owned(), epochs)]),
        }
    }

    #[test]
    fn overlap_keeps_holes_and_checks_capture_and_satellite() {
        let mut history = RinexObservationHistory::default();
        history.include(&support('a', "G01", vec![[0, 5], [8, 11]]));
        assert!(history.overlaps(&support('a', "G01", vec![[5, 5]])));
        assert!(!history.overlaps(&support('a', "G01", vec![[6, 7]])));
        assert!(!history.overlaps(&support('a', "G02", vec![[0, 5]])));
        assert!(!history.overlaps(&support('b', "G01", vec![[0, 5]])));
        history.include(&support('a', "G01", vec![[5, 8], [12, 13]]));
        assert_eq!(history.recordings[&"a".repeat(64)]["G01"], [[0, 13]]);
        assert!(history.overlaps(&support('a', "G01", vec![[7, 7]])));
        assert!(!history.overlaps(&support('a', "G01", vec![[14, 14]])));
        assert!(!support('g', "G01", vec![[0, 5]]).valid());
        assert!(!support('a', "G01", vec![[0, 5], [5, 7]]).valid());
        assert!(support('a', "C24", vec![[0, 5], [6, 7]]).valid());
    }
}
