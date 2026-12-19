//! Summaries of the observed closure, with separate same-emission coverage.
use super::closure_statistics;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const BAND_LABELS: [&str; 4] = ["below_horizon", "0_to_15", "15_to_30", "30_to_90"];

#[derive(Default)]
pub(super) struct ElevationProfile {
    candidates: [Vec<f64>; 4],
    corroborated: [Vec<f64>; 4],
    candidates_without_geometry: usize,
    corroborated_without_geometry: usize,
}

fn band(degrees: f64) -> usize {
    [0.0, 15.0, 30.0].partition_point(|boundary| degrees >= *boundary)
}

#[derive(Serialize)]
pub(super) struct Elevation {
    reference_deg: Option<f64>,
    second_station_deg: Option<f64>,
    lower_deg: Option<f64>,
    band: Option<&'static str>,
}

impl Elevation {
    pub(super) fn from_paths([reference_deg, second_station_deg]: [Option<f64>; 2]) -> Self {
        let lower_deg = reference_deg.zip(second_station_deg).map(|(a, b)| a.min(b));
        Self {
            reference_deg,
            second_station_deg,
            lower_deg,
            band: lower_deg.map(|degrees| BAND_LABELS[band(degrees)]),
        }
    }
}

impl ElevationProfile {
    pub(super) fn observe(&mut self, elevation: &Elevation, closure_ns: f64, corroborated: bool) {
        if let Some(degrees) = elevation.lower_deg {
            let index = band(degrees);
            self.candidates[index].push(closure_ns);
            if corroborated {
                self.corroborated[index].push(closure_ns);
            }
        } else {
            self.candidates_without_geometry += 1;
            self.corroborated_without_geometry += usize::from(corroborated);
        }
    }

    pub(super) fn report(self, evidence_verified: bool) -> Value {
        let bands: Vec<_> = BAND_LABELS
            .into_iter()
            .zip(self.candidates)
            .zip(self.corroborated)
            .map(|((band, candidates), corroborated)| {
                json!({
                    "band":band, "candidate_closure":closure_statistics(candidates),
                    "corroborated_closure":closure_statistics(corroborated),
                })
            })
            .collect();
        json!({
            "basis":"lower_of_two_rotating_vacuum_elevations", "bands":bands,
            "candidate_count_without_geometry":self.candidates_without_geometry,
            "corroborated_count_without_geometry":evidence_verified.then_some(self.corroborated_without_geometry),
        })
    }
}

/// Limits are declared by the user for the sampling and stability under test.
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeSettings {
    maximum_interval_s: f64,
    alert_absolute_change_ns: Option<f64>,
}

impl ChangeSettings {
    pub(super) fn valid(self) -> bool {
        self.maximum_interval_s.is_finite()
            && self.maximum_interval_s > 0.0
            && self
                .alert_absolute_change_ns
                .map_or(true, |limit| limit.is_finite() && limit >= 0.0)
    }

    pub(super) fn classify(
        self,
        reference_ns: f64,
        second_ns: f64,
        increasing_message_epoch: bool,
        calibration_changed: bool,
        change_ns: f64,
    ) -> ChangeAssessment {
        let reference_s = reference_ns * 1e-9;
        let pair_interval_s = reference_s.max(second_ns * 1e-9);
        if !increasing_message_epoch {
            return ChangeAssessment::unavailable("nonincreasing_message_epoch", pair_interval_s);
        }
        if pair_interval_s > self.maximum_interval_s {
            return ChangeAssessment::unavailable(
                "comparison_interval_exceeds_limit",
                pair_interval_s,
            );
        }
        if calibration_changed {
            return ChangeAssessment::unavailable("receiver_calibration_changed", pair_interval_s);
        }
        let slope = change_ns / reference_s;
        if !slope.is_finite() {
            return ChangeAssessment::unavailable("closure_slope_unavailable", pair_interval_s);
        }
        ChangeAssessment {
            reason: None,
            pair_interval_s,
            mean_slope_ns_s: Some(slope),
            alert_threshold_exceeded: self
                .alert_absolute_change_ns
                .map(|limit| change_ns.abs() > limit),
        }
    }
}

#[derive(Serialize)]
pub(super) struct ChangeAssessment {
    reason: Option<&'static str>,
    pair_interval_s: f64,
    mean_slope_ns_s: Option<f64>,
    alert_threshold_exceeded: Option<bool>,
}

impl ChangeAssessment {
    fn unavailable(reason: &'static str, pair_interval_s: f64) -> Self {
        Self {
            reason: Some(reason),
            pair_interval_s,
            mean_slope_ns_s: None,
            alert_threshold_exceeded: None,
        }
    }
}

#[derive(Default)]
pub(super) struct ChangeProfile {
    assessed: Vec<f64>,
    maximum_observed_interval_s: Option<f64>,
    intervals_exceeding_limit: usize,
    unordered_message_intervals: usize,
    changed_calibration_intervals: usize,
    alert_count: usize,
}

impl ChangeProfile {
    pub(super) fn observe(&mut self, result: &ChangeAssessment) {
        let interval = result.pair_interval_s;
        self.maximum_observed_interval_s = Some(
            self.maximum_observed_interval_s
                .map_or(interval, |old| old.max(interval)),
        );
        self.intervals_exceeding_limit +=
            usize::from(result.reason == Some("comparison_interval_exceeds_limit"));
        self.unordered_message_intervals +=
            usize::from(result.reason == Some("nonincreasing_message_epoch"));
        self.changed_calibration_intervals +=
            usize::from(result.reason == Some("receiver_calibration_changed"));
        if let Some(slope) = result.mean_slope_ns_s {
            self.assessed.push(slope);
        }
        self.alert_count += usize::from(result.alert_threshold_exceeded == Some(true));
    }

    pub(super) fn report(mut self, settings: ChangeSettings) -> Value {
        self.assessed.sort_by(f64::total_cmp);
        let median = (!self.assessed.is_empty()).then(|| super::median(&self.assessed));
        json!({
            "assessed_interval_count":self.assessed.len(),
            "maximum_observed_interval_s":self.maximum_observed_interval_s,
            "intervals_exceeding_limit":self.intervals_exceeding_limit,
            "unordered_message_intervals":self.unordered_message_intervals,
            "changed_calibration_intervals":self.changed_calibration_intervals,
            "median_interval_slope_ns_s":median,
            "alert_count":settings.alert_absolute_change_ns.map(|_| self.alert_count),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_elevation_edges_missing_geometry_and_the_evidence_subset() {
        let values = [
            (-0.01, "below_horizon"),
            (0.0, "0_to_15"),
            (15.0, "15_to_30"),
            (90.0, "30_to_90"),
        ];
        let mut profile = ElevationProfile::default();
        for (angle, label) in values {
            let elevation = Elevation::from_paths([Some(90.0), Some(angle)]);
            assert_eq!(elevation.band, Some(label));
            profile.observe(&elevation, 12.0, angle == 15.0);
        }
        let unknown = Elevation::from_paths([None, Some(45.0)]);
        assert!(unknown.lower_deg.is_none());
        profile.observe(&unknown, 999.0, true);
        let profile = profile.report(true);
        assert_eq!(profile["candidate_count_without_geometry"], 1);
        assert_eq!(profile["corroborated_count_without_geometry"], 1);
        assert_eq!(
            profile["bands"][2]["corroborated_closure"]["abs_p95_ns"],
            12.0
        );
        assert!(profile["bands"][3]["corroborated_closure"].is_null());
    }

    #[test]
    fn qualifies_both_station_intervals_and_checks_calibration_continuity() {
        let settings = ChangeSettings {
            maximum_interval_s: 0.5,
            alert_absolute_change_ns: Some(6.0),
        };
        assert!(settings.valid());
        let cases = [
            ((200e6, 210e6, true, false, -7.0), None),
            (
                (200e6, 700e6, true, false, 7.0),
                Some("comparison_interval_exceeds_limit"),
            ),
            (
                (200e6, 210e6, false, false, 7.0),
                Some("nonincreasing_message_epoch"),
            ),
            (
                (200e6, 210e6, true, true, 7.0),
                Some("receiver_calibration_changed"),
            ),
        ];
        let mut profile = ChangeProfile::default();
        for ((reference, second, ordered, changed, delta), expected) in cases {
            let result = settings.classify(reference, second, ordered, changed, delta);
            assert_eq!(result.reason, expected);
            profile.observe(&result);
        }
        let report = profile.report(settings);
        assert_eq!(report["assessed_interval_count"], 1);
        assert_eq!(report["median_interval_slope_ns_s"], -35.0);
        assert_eq!(report["intervals_exceeding_limit"], 1);
        assert_eq!(report["unordered_message_intervals"], 1);
        assert_eq!(report["changed_calibration_intervals"], 1);
        assert_eq!(report["alert_count"], 1);
        let at_limit = settings.classify(500e6, 500e6, true, false, 6.0);
        assert_eq!(at_limit.alert_threshold_exceeded, Some(false));
        assert!(!ChangeSettings {
            maximum_interval_s: 0.0,
            alert_absolute_change_ns: None
        }
        .valid());
    }
}
