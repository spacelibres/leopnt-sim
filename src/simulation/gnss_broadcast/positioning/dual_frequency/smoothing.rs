//! Causal, finite-window smoothing of the ionosphere-free code and carrier.
use super::super::{
    carrier_smoothing::{age_s, gps_stamp, Arc, SmoothedRange, Stamp},
    Fix, C,
};
use super::{combine, frequencies_hz, observations::RecordedEpoch, p95, used_geometry, Pair};
use serde::Serialize;
use std::collections::BTreeMap;

pub(super) struct Trial {
    window_s: f64,
    arcs: BTreeMap<String, SmoothingArc>,
    startup: Option<StartupSummary>,
    code_screen: Option<CodeScreenSummary>,
    available_epochs: usize,
    same_geometry_epochs: usize,
    errors: [Vec<[f64; 3]>; 2],
}

#[derive(Clone, Copy)]
struct CodeCarrierSample {
    stamp: Stamp,
    rinex_epoch_index: usize,
    code_m: f64,
    phase_m: f64,
}

impl CodeCarrierSample {
    fn offset_m(self) -> f64 {
        self.code_m - self.phase_m
    }
}

#[derive(Default)]
enum Startup {
    #[default]
    First,
    One(CodeCarrierSample),
    Two([CodeCarrierSample; 2]),
    Complete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StartupDecision {
    AwaitingThirdSample,
    ExcludedInitialSample,
    InitialSampleExpired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CodeScreenDecision {
    CurrentCodeHeld,
    PersistentShiftRestart,
}

#[derive(Default)]
struct SmoothingArc {
    arc: Arc,
    startup: Startup,
    held_code: Option<CodeCarrierSample>,
}

impl SmoothingArc {
    fn screen_code(
        &mut self,
        current: CodeCarrierSample,
        window_s: f64,
        limit_m: f64,
    ) -> Option<(SmoothedRange, CodeScreenDecision)> {
        let pending = self.held_code.take();
        let center = self
            .arc
            .recent_code_minus_phase_m(current.stamp, window_s)?;
        let current_offset = current.offset_m();
        if (current_offset - center).abs() <= limit_m {
            return None;
        }
        if let Some(previous) = pending.filter(|sample| {
            age_s(current.stamp, sample.stamp) <= window_s
                && (sample.offset_m() - center).abs() > limit_m
                && (current_offset - sample.offset_m()).abs() <= limit_m
        }) {
            self.arc = Arc::default();
            self.append(previous, window_s);
            let result = self.append(current, window_s)?;
            return Some((result, CodeScreenDecision::PersistentShiftRestart));
        }
        self.held_code = Some(current);
        let result =
            self.arc
                .carrier_only(current.stamp, current.phase_m, current.rinex_epoch_index)?;
        Some((result, CodeScreenDecision::CurrentCodeHeld))
    }

    fn push(
        &mut self,
        current: CodeCarrierSample,
        window_s: f64,
        startup_limit_m: Option<f64>,
    ) -> (Option<SmoothedRange>, Option<StartupDecision>) {
        let Some(limit) = startup_limit_m else {
            return (self.append(current, window_s), None);
        };
        let mut decision = None;
        match std::mem::take(&mut self.startup) {
            Startup::First => {
                self.startup = Startup::One(current);
                return (None, None);
            }
            Startup::One(first) => {
                if age_s(current.stamp, first.stamp) > window_s {
                    self.startup = Startup::One(current);
                    return (None, Some(StartupDecision::InitialSampleExpired));
                }
                if (first.offset_m() - current.offset_m()).abs() > limit {
                    self.startup = Startup::Two([first, current]);
                    return (None, Some(StartupDecision::AwaitingThirdSample));
                }
                self.append(first, window_s);
            }
            Startup::Two([first, second]) => {
                if age_s(current.stamp, first.stamp) > window_s {
                    decision = Some(StartupDecision::InitialSampleExpired);
                } else {
                    let lower = second.offset_m().min(current.offset_m());
                    let upper = second.offset_m().max(current.offset_m());
                    let first_offset = first.offset_m();
                    if upper - lower <= limit
                        && (lower - first_offset > limit || first_offset - upper > limit)
                    {
                        decision = Some(StartupDecision::ExcludedInitialSample);
                    } else {
                        self.append(first, window_s);
                    }
                }
                if age_s(current.stamp, second.stamp) <= window_s {
                    self.append(second, window_s);
                }
            }
            Startup::Complete => {}
        }
        self.startup = Startup::Complete;
        (self.append(current, window_s), decision)
    }

    fn append(&mut self, sample: CodeCarrierSample, window_s: f64) -> Option<SmoothedRange> {
        self.arc.push(
            sample.stamp,
            sample.code_m,
            sample.phase_m,
            window_s,
            None,
            Some(sample.rinex_epoch_index),
        )
    }
}

#[derive(Serialize)]
struct StartupSummary {
    limit_m: f64,
    awaiting_third_sample: usize,
    excluded_initial_samples: usize,
    expired_initial_samples: usize,
}

#[derive(Serialize)]
struct CodeScreenSummary {
    limit_m: f64,
    held_code_samples: usize,
    persistent_shift_restarts: usize,
}

#[derive(Serialize)]
pub(super) struct Summary {
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    window_s: f64,
    total_epochs: usize,
    available_epochs: usize,
    same_geometry_epochs: usize,
    common_reference_epochs: usize,
    raw_p95_m: Option<[f64; 3]>,
    smoothed_p95_m: Option<[f64; 3]>,
    raw_3d_rmse_m: Option<f64>,
    smoothed_3d_rmse_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup_check: Option<StartupSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code_screen: Option<CodeScreenSummary>,
}

impl Trial {
    pub(super) fn new(
        window_s: f64,
        startup_limit_m: Option<f64>,
        code_screen_limit_m: Option<f64>,
    ) -> Self {
        Self {
            window_s,
            arcs: BTreeMap::new(),
            startup: startup_limit_m.map(|limit_m| StartupSummary {
                limit_m,
                awaiting_third_sample: 0,
                excluded_initial_samples: 0,
                expired_initial_samples: 0,
            }),
            code_screen: code_screen_limit_m.map(|limit_m| CodeScreenSummary {
                limit_m,
                held_code_samples: 0,
                persistent_shift_restarts: 0,
            }),
            available_epochs: 0,
            same_geometry_epochs: 0,
            errors: [Vec::new(), Vec::new()],
        }
    }

    pub(super) fn reset(&mut self) {
        self.arcs.clear();
    }

    pub(super) fn prepare(&mut self, epoch: &RecordedEpoch, index: usize, pairs: &mut [Pair]) {
        let mut prior = std::mem::take(&mut self.arcs);
        let stamp = gps_stamp(epoch.gps_seconds, epoch.gps_picoseconds);
        for pair in pairs.iter_mut().filter(|pair| pair.ionosphere_free_used) {
            let (Some(code_m), [Some(first), Some(second)]) =
                (pair.raw_ionosphere_free_m, pair.observed_phase)
            else {
                continue;
            };
            if [first, second]
                .iter()
                .any(|phase| phase.loss_of_lock_indicator.unwrap_or(0) & 2 != 0)
            {
                continue;
            }
            let [f1, f2] = frequencies_hz(pair.signal);
            let phase_m = combine(
                pair.signal,
                [first.cycles * (C / f1), second.cycles * (C / f2)],
            );
            if !phase_m.is_finite() {
                continue;
            }
            let mut arc = if pair.code_multipath_change.supports_smoothing() {
                prior.remove(&pair.satellite).unwrap_or_default()
            } else {
                SmoothingArc::default()
            };
            let sample = CodeCarrierSample {
                stamp,
                rinex_epoch_index: index,
                code_m,
                phase_m,
            };
            let screened = self.code_screen.as_mut().and_then(|summary| {
                let (smoothed, decision) =
                    arc.screen_code(sample, self.window_s, summary.limit_m)?;
                match decision {
                    CodeScreenDecision::CurrentCodeHeld => summary.held_code_samples += 1,
                    CodeScreenDecision::PersistentShiftRestart => {
                        summary.persistent_shift_restarts += 1
                    }
                }
                pair.smoothing_code_screen = Some(decision);
                Some(smoothed)
            });
            let (smoothed, decision) = screened.map_or_else(
                || {
                    arc.push(
                        sample,
                        self.window_s,
                        self.startup.as_ref().map(|summary| summary.limit_m),
                    )
                },
                |result| (Some(result), None),
            );
            pair.smoothed_ionosphere_free = smoothed
                .filter(|result| result.pseudorange_m.is_finite() && result.pseudorange_m > 0.0);
            pair.smoothing_startup_check = decision;
            if let Some((summary, decision)) = self.startup.as_mut().zip(decision) {
                match decision {
                    StartupDecision::AwaitingThirdSample => summary.awaiting_third_sample += 1,
                    StartupDecision::ExcludedInitialSample => summary.excluded_initial_samples += 1,
                    StartupDecision::InitialSampleExpired => summary.expired_initial_samples += 1,
                }
            }
            self.arcs.insert(pair.satellite.clone(), arc);
        }
    }

    pub(super) fn record(
        &mut self,
        raw: &Fix,
        smoothed: &Fix,
        used_smoothed: usize,
        weather_supported: bool,
    ) {
        if used_smoothed == 0 || smoothed.position_ecef_m.is_none() {
            return;
        }
        self.available_epochs += 1;
        if raw.position_ecef_m.is_none() || !used_geometry(raw).eq(used_geometry(smoothed)) {
            return;
        }
        self.same_geometry_epochs += 1;
        if !weather_supported {
            return;
        }
        if let Some((raw, smoothed)) = raw
            .reference_error
            .as_ref()
            .zip(smoothed.reference_error.as_ref())
        {
            for (errors, error) in self.errors.iter_mut().zip([raw, smoothed]) {
                errors.push([error.horizontal_m, error.up_m.abs(), error.spatial_m]);
            }
        }
    }

    pub(super) fn finish(self, total_epochs: usize) -> Summary {
        let common = self.errors[0].len();
        let rms = |errors: &[[f64; 3]]| {
            (common > 0).then(|| {
                let sum = errors.iter().map(|error| error[2].powi(2)).sum::<f64>();
                (sum / common as f64).sqrt()
            })
        };
        let reason = if self.available_epochs == 0 {
            "缺少经双频载波平滑的有效位置"
        } else if self.same_geometry_epochs == 0 {
            "缺少参与星及星历一致的原始双频解和平滑解"
        } else if common == 0 {
            "缺少匹配的独立参考或已应用的气象改正"
        } else {
            "已评分同星及星历、同参考历元的原始和平滑双频位置"
        };
        Summary {
            status: if common > 0 {
                "available"
            } else {
                "unavailable"
            },
            reason,
            provenance: "derived",
            window_s: self.window_s,
            total_epochs,
            available_epochs: self.available_epochs,
            same_geometry_epochs: self.same_geometry_epochs,
            common_reference_epochs: common,
            raw_p95_m: p95(&self.errors[0]),
            smoothed_p95_m: p95(&self.errors[1]),
            raw_3d_rmse_m: rms(&self.errors[0]),
            smoothed_3d_rmse_m: rms(&self.errors[1]),
            startup_check: self.startup,
            code_screen: self.code_screen,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(seconds: i64, offset_m: f64) -> CodeCarrierSample {
        let phase_m = 21_000_000.0 + 128.0 * seconds as f64;
        CodeCarrierSample {
            stamp: gps_stamp(seconds, 0),
            rinex_epoch_index: usize::try_from(seconds).unwrap(),
            phase_m,
            code_m: phase_m + offset_m,
        }
    }

    #[test]
    fn an_unconfirmed_start_does_not_enter_output_and_only_an_isolated_first_sample_is_dropped() {
        let run = |offsets: [f64; 3]| {
            let mut arc = SmoothingArc::default();
            assert!(arc.push(sample(0, offsets[0]), 5.0, Some(2.0)).0.is_none());
            let (second, decision) = arc.push(sample(1, offsets[1]), 5.0, Some(2.0));
            assert!(second.is_none());
            assert_eq!(decision, Some(StartupDecision::AwaitingThirdSample));
            arc.push(sample(2, offsets[2]), 5.0, Some(2.0))
        };
        let (isolated, decision) = run([20.0, 8.0, 8.0]);
        assert_eq!(decision, Some(StartupDecision::ExcludedInitialSample));
        let isolated = isolated.unwrap();
        assert_eq!(isolated.pseudorange_m, sample(2, 8.0).code_m);
        assert_eq!(isolated.rinex_epoch_spans, Some(vec![[1, 2]]));
        let (alternating, decision) = run([20.0, 8.0, 20.0]);
        assert_eq!(decision, None);
        let alternating = alternating.unwrap();
        assert_eq!(alternating.pseudorange_m, sample(2, 16.0).code_m);
        assert_eq!(alternating.rinex_epoch_spans, Some(vec![[0, 2]]));
    }

    #[test]
    fn an_expired_start_does_not_count_as_an_excluded_outlier() {
        let mut arc = SmoothingArc::default();
        arc.push(sample(0, 20.0), 1.0, Some(2.0));
        arc.push(sample(1, 8.0), 1.0, Some(2.0));
        let (smoothed, decision) = arc.push(sample(2, 8.0), 1.0, Some(2.0));
        assert_eq!(decision, Some(StartupDecision::InitialSampleExpired));
        let smoothed = smoothed.unwrap();
        assert_eq!(smoothed.pseudorange_m, sample(2, 8.0).code_m);
        assert_eq!(smoothed.rinex_epoch_spans, Some(vec![[1, 2]]));
    }

    #[test]
    fn code_screen_uses_current_phase_and_removes_isolated_code_from_later_history() {
        let mut arc = SmoothingArc::default();
        for index in 0..3 {
            assert!(arc.screen_code(sample(index, 8.0), 5.0, 2.0).is_none());
            arc.push(sample(index, 8.0), 5.0, None);
        }
        let (held, decision) = arc.screen_code(sample(3, 20.0), 5.0, 2.0).unwrap();
        assert_eq!(decision, CodeScreenDecision::CurrentCodeHeld);
        assert_eq!(held.pseudorange_m, sample(3, 8.0).code_m);
        assert_eq!(serde_json::to_value(&held).unwrap()["sample_count"], 3);
        assert_eq!(held.rinex_epoch_spans, Some(vec![[0, 3]]));

        assert!(arc.screen_code(sample(4, 8.0), 5.0, 2.0).is_none());
        let clean = arc.push(sample(4, 8.0), 5.0, None).0.unwrap();
        assert_eq!(clean.pseudorange_m, sample(4, 8.0).code_m);
        assert_eq!(clean.rinex_epoch_spans, Some(vec![[0, 2], [4, 4]]));
    }

    #[test]
    fn consistent_code_shift_restarts_the_arc_and_expired_support_cannot_hold_code() {
        let mut arc = SmoothingArc::default();
        for index in 0..3 {
            arc.push(sample(index, 8.0), 5.0, None);
        }
        arc.screen_code(sample(3, 20.0), 5.0, 2.0).unwrap();
        let (restarted, decision) = arc.screen_code(sample(4, 21.0), 5.0, 2.0).unwrap();
        assert_eq!(decision, CodeScreenDecision::PersistentShiftRestart);
        assert_eq!(restarted.pseudorange_m, sample(4, 20.5).code_m);
        assert_eq!(restarted.rinex_epoch_spans, Some(vec![[3, 4]]));

        assert!(arc.screen_code(sample(12, 2.0), 5.0, 2.0).is_none());
        assert!(arc.push(sample(12, 2.0), 5.0, None).0.is_none());
    }
}
