//! Re-run the navigation stage with observations extracted by the trial receiver.
use super::{
    checked_ecef, coarse_grid, isolation, moving_fit, quality, quality_fit, receiver, static_fit,
    timed_ranges, Vector, Window, SHORT_RECOVERY_STEPS,
};
use crate::{
    geodesy::local_enu,
    navigation::stationary::{WindowOptions, MAX_AXIS_M},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const HZ: u32 = 5;
const MAX_EPOCHS: u32 = 600 * HZ;
const MAX_LOG_BYTES: usize = 40 * 1024 * 1024;
const GATES_M: [f64; 3] = [MAX_AXIS_M, 75.0, 50.0];
const RECOVERY_STEPS: [u32; 3] = [SHORT_RECOVERY_STEPS, 10, 15];
const ACCELERATION_RECOVERY_STEPS: [u32; 2] = [10, 15];
const MAX_RECOVERY_STEPS: u32 = 15;

#[derive(Deserialize, Serialize)]
pub(super) struct Epoch {
    pub(super) ranges: Vec<receiver::RangeSample>,
    pub(super) simulation_reference_ecef_m: Option<Vector>,
}

#[derive(Deserialize)]
struct Start {
    schema_version: u32,
    mode: String,
    cadence_hz: u32,
    window_s: u32,
}

#[derive(Deserialize)]
struct Ready {
    replay_origin_ecef_m: Vector,
    planned: u32,
}

#[derive(Deserialize)]
struct LogEpoch {
    step: u32,
    outcome: String,
    observation_replay: Option<Epoch>,
}

#[derive(Serialize)]
struct Metrics {
    method: &'static str,
    single_max_major_sigma_m: Option<f64>,
    recovery_window_s: Option<f64>,
    fixes: usize,
    joint_fixes: usize,
    withheld_single_fixes: usize,
    scored: usize,
    spatial_rmse_m: Option<f64>,
    height_rmse_m: Option<f64>,
    height_p99_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    isolated_observations: Option<usize>,
    spatial_p95_m: Option<f64>,
    spatial_p99_m: Option<f64>,
    max_spatial_m: Option<f64>,
    above_3m: Option<usize>,
}

struct Scores {
    metrics: Metrics,
    spatial_m: Vec<f64>,
    absolute_height_m: Vec<f64>,
}

impl Scores {
    fn new(method: &'static str, single_max_major_sigma_m: Option<f64>) -> Self {
        Self {
            metrics: Metrics {
                method,
                single_max_major_sigma_m,
                recovery_window_s: None,
                fixes: 0,
                joint_fixes: 0,
                withheld_single_fixes: 0,
                scored: 0,
                spatial_rmse_m: None,
                height_rmse_m: None,
                height_p99_m: None,
                isolated_observations: None,
                spatial_p95_m: None,
                spatial_p99_m: None,
                max_spatial_m: None,
                above_3m: None,
            },
            spatial_m: Vec::new(),
            absolute_height_m: Vec::new(),
        }
    }

    fn add(&mut self, joint: Option<Vector>, single: &receiver::Solution, truth: Option<Vector>) {
        let withheld = joint.is_none()
            && single.position_ecef_m.is_some()
            && self
                .metrics
                .single_max_major_sigma_m
                .is_some_and(|limit| single.major_sigma_m().map_or(true, |sigma| sigma > limit));
        self.metrics.withheld_single_fixes += usize::from(withheld);
        let Some(point) = joint.or_else(|| (!withheld).then_some(single.position_ecef_m).flatten())
        else {
            return;
        };
        self.metrics.fixes += 1;
        self.metrics.joint_fixes += usize::from(joint.is_some());
        if let Some(reference) = truth {
            let error = local_enu(reference, point);
            self.spatial_m.push(error.range_m);
            self.absolute_height_m.push(error.up_m.abs());
        }
    }

    fn finish(mut self) -> Metrics {
        let n = self.spatial_m.len();
        self.metrics.scored = n;
        if n != 0 {
            self.spatial_m.sort_unstable_by(f64::total_cmp);
            let percentile = |p: usize| self.spatial_m[(n * p).div_ceil(100) - 1];
            let squared: f64 = self.spatial_m.iter().map(|value| value.powi(2)).sum();
            self.metrics.spatial_rmse_m = Some((squared / n as f64).sqrt());
            let height_squared: f64 = self.absolute_height_m.iter().map(|value| value.powi(2)).sum();
            self.metrics.height_rmse_m = Some((height_squared / n as f64).sqrt());
            self.absolute_height_m.sort_unstable_by(f64::total_cmp);
            self.metrics.height_p99_m = Some(self.absolute_height_m[(n * 99).div_ceil(100) - 1]);
            self.metrics.spatial_p95_m = Some(percentile(95));
            self.metrics.spatial_p99_m = Some(percentile(99));
            self.metrics.max_spatial_m = self.spatial_m.last().copied();
            self.metrics.above_3m = Some(self.spatial_m.iter().filter(|&&v| v > 3.0).count());
        }
        self.metrics
    }
}

#[derive(Serialize)]
struct Comparison {
    source: &'static str,
    planned_epochs: u32,
    replayed_epochs: usize,
    publication_eligible_epochs: usize,
    late_observation_epochs: usize,
    methods: Vec<Metrics>,
}

fn valid_epoch(epoch: &Epoch) -> bool {
    let mut ids = BTreeSet::new();
    epoch.simulation_reference_ecef_m.map_or(true, checked_ecef)
        && epoch.ranges.len() <= 128
        && epoch.ranges.iter().all(|range| {
            let observation = range.observation;
            matches!(range.id.as_bytes(), [b'G' | b'C', b'0'..=b'9', b'0'..=b'9'])
                && ids.insert(&range.id)
                && range.raw_pseudorange_m.is_finite()
                && range.raw_pseudorange_m > 0.0
                && range.psr_peak_ratio.is_finite()
                && range.psr_peak_ratio > 0.0
                && observation.satellite_m.iter().all(|v| v.is_finite())
                && observation.pseudorange_m.is_finite()
                && observation.pseudorange_m > 0.0
                && observation.sigma_m.is_finite()
                && observation.sigma_m > 0.0
        })
}

fn preceding_quality(history: &[Window]) -> Vec<quality::PreviousEpoch> {
    history
        .iter()
        .map(|window| quality::PreviousEpoch {
            elapsed_s: f64::from(window.step) / f64::from(HZ),
            residuals: window
                .ranges
                .iter()
                .map(|range| quality::PreviousResidual {
                    id: range.id.clone(),
                    single_residual_m: range.single_residual_m,
                })
                .collect(),
        })
        .collect()
}

pub(in crate::simulation) fn compare(jsonl: &str) -> Result<Value, String> {
    if jsonl.len() > MAX_LOG_BYTES {
        return Err("运行日志超过 40 MiB".into());
    }
    let mut start = None;
    let mut ready: Option<Ready> = None;
    let mut epochs = BTreeMap::new();
    for (index, line) in jsonl
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
    {
        let mut entry: Value = serde_json::from_str(line)
            .map_err(|error| format!("日志第 {} 行无法解析：{error}", index + 1))?;
        match entry["event"].as_str() {
            Some("start") if start.is_none() => {
                let setup: Start =
                    serde_json::from_value(entry["details"].take()).map_err(|e| e.to_string())?;
                if !matches!(setup.schema_version, 3 | 4) || setup.cadence_hz != HZ {
                    return Err("日志缺少可重放的逐星观测，请用新版 5 Hz 试验重新记录".into());
                }
                start = Some(setup);
            }
            Some("ready") if ready.is_none() => {
                ready = Some(
                    serde_json::from_value(entry["details"].take()).map_err(|e| e.to_string())?,
                );
            }
            Some("epoch") => {
                let epoch: LogEpoch =
                    serde_json::from_value(entry["details"].take()).map_err(|e| e.to_string())?;
                if let Some(observation) = epoch.observation_replay {
                    if epoch.step >= MAX_EPOCHS || !valid_epoch(&observation) {
                        return Err(format!("第 {index} 行的可重放观测无效", index = index + 1));
                    }
                    if epochs
                        .insert(epoch.step, (observation, epoch.outcome == "missed"))
                        .is_some()
                    {
                        return Err(format!("第 {} 窗的可重放观测重复", epoch.step + 1));
                    }
                }
            }
            Some("start" | "ready") => return Err("日志包含多份试验配置".into()),
            _ => {}
        }
    }
    let start = start.ok_or("缺少日志试验配置")?;
    let ready = ready.ok_or("缺少解算所用的公里级辅助位置")?;
    if !matches!(start.mode.as_str(), "flight" | "stationary")
        || !checked_ecef(ready.replay_origin_ecef_m)
        || !(1..=MAX_EPOCHS).contains(&ready.planned)
        || epochs
            .last_key_value()
            .is_some_and(|(&step, _)| step >= ready.planned)
    {
        return Err("运行日志的试验设置或历元范围无效".into());
    }
    if epochs.is_empty() {
        return Err("该运行日志没有可重放的观测历元".into());
    }
    let origin = ready.replay_origin_ecef_m;
    let coarse = coarse_grid(origin);
    let stationary = start.mode == "stationary";
    let window_epochs = if stationary {
        if !matches!(start.window_s, 0 | 1 | 3 | 5) {
            return Err("静止试验窗口配置无效".into());
        }
        start.window_s * HZ
    } else {
        HZ
    };
    let robust = WindowOptions {
        robust: true,
        ..Default::default()
    };
    let mut history: Vec<Window> = Vec::new();
    let mut screened_history: Vec<Window> = Vec::new();
    let mut previous_moving = None;
    let mut screened_scores = (!stationary).then(|| {
        let mut scores = Scores::new("moving_quality_isolation", Some(MAX_AXIS_M));
        scores.metrics.isolated_observations = Some(0);
        scores
    });
    let mut scores = vec![Scores::new("single", None)];
    if stationary {
        if window_epochs > 0 {
            scores.push(Scores::new("static_robust", None));
        }
    } else {
        scores.extend([
            Scores::new("moving_robust", None),
            Scores::new("moving_quality", None),
        ]);
        scores.extend(GATES_M.map(|limit| Scores::new("moving_quality_gated", Some(limit))));
        scores.extend(RECOVERY_STEPS.map(|width| {
            let mut score = Scores::new("moving_quality_recovery", Some(MAX_AXIS_M));
            score.metrics.recovery_window_s = Some(f64::from(width) / f64::from(HZ));
            score
        }));
        scores.extend(ACCELERATION_RECOVERY_STEPS.map(|width| {
            let mut score = Scores::new("moving_acceleration_recovery", Some(MAX_AXIS_M));
            score.metrics.recovery_window_s = Some(f64::from(width) / f64::from(HZ));
            score
        }));
    }
    let mut late_observation_epochs = 0;
    let replayed_epochs = epochs.len();
    for (step, (epoch, late)) in epochs {
        let keep = if stationary {
            window_epochs
        } else {
            MAX_RECOVERY_STEPS
        };
        history.retain(|window| step - window.step < keep);
        let single = receiver::solve_ranges(&epoch.ranges, coarse);
        let preceding = (!stationary).then(|| preceding_quality(&history));
        let ranges = single.corrected_ranges(
            coarse,
            f64::from(step) / f64::from(HZ),
            preceding.as_deref(),
        );
        let fit_current = window_epochs > 0 && ranges.len() > 1;
        if fit_current {
            history.push(Window { step, ranges });
        }
        if let Some(score) = &mut screened_scores {
            screened_history.retain(|window| step - window.step < HZ);
            let mut joint = None;
            if fit_current {
                let elapsed = f64::from(step) / f64::from(HZ);
                let ranges = single.corrected_ranges(
                    coarse, elapsed, Some(&preceding_quality(&screened_history)),
                );
                screened_history.push(Window { step, ranges });
                if step + 1 >= HZ {
                    let result = isolation::fit(
                        origin, &screened_history, step, robust, false, previous_moving,
                    )?;
                    if let Some(rejected) = result.isolated_satellite {
                        if let Some(window) = screened_history.last_mut() {
                            window.ranges.retain(|range| range.id != rejected.id);
                        }
                        if !late {
                            score.metrics.isolated_observations =
                                score.metrics.isolated_observations.map(|count| count + 1);
                        }
                    }
                    joint = result.fit.joint_fit.position();
                    if !late {
                        previous_moving = isolation::PreviousFix::from_solution(step, &result.fit.joint_fit);
                    }
                }
            }
            if !late {
                score.add(joint, &single, epoch.simulation_reference_ecef_m);
            }
        }
        if late {
            late_observation_epochs += 1;
            continue;
        }
        let reference = epoch.simulation_reference_ecef_m;
        scores[0].add(None, &single, reference);
        let fit_now = fit_current && step + 1 >= window_epochs;
        if stationary && window_epochs > 0 {
            let joint = if fit_now {
                let windows: Vec<_> = timed_ranges(&history, false)
                    .into_iter()
                    .map(|window| window.ranges)
                    .collect();
                static_fit(origin, &windows, true)?.position_ecef_m
            } else {
                None
            };
            scores[1].add(joint, &single, reference);
        } else if !stationary {
            let (unweighted, quality) = if fit_now {
                (
                    moving_fit(origin, &timed_ranges(&history, false), step, robust)?.position(),
                    quality_fit(origin, &history, step, robust)?
                        .joint_fit
                        .position(),
                )
            } else {
                (None, None)
            };
            scores[1].add(unweighted, &single, reference);
            let (baselines, alternatives) = scores[2..].split_at_mut(1 + GATES_M.len());
            for score in baselines {
                score.add(quality, &single, reference);
            }
            let candidates = RECOVERY_STEPS
                .map(|width| (width, false))
                .into_iter()
                .chain(ACCELERATION_RECOVERY_STEPS.map(|width| (width, true)));
            for (score, (width, estimate_acceleration)) in alternatives.iter_mut().zip(candidates) {
                let joint = if quality.is_none() && fit_now && step + 1 >= width {
                    quality_fit(
                        origin,
                        &history,
                        step,
                        WindowOptions {
                            window_steps: Some(width),
                            estimate_acceleration,
                            ..robust
                        },
                    )?
                    .joint_fit
                    .position()
                } else {
                    quality
                };
                score.add(joint, &single, reference);
            }
        }
    }
    scores.extend(screened_scores);
    serde_json::to_value(Comparison {
        source: "software_adc_code_observations",
        planned_epochs: ready.planned,
        replayed_epochs,
        publication_eligible_epochs: replayed_epochs - late_observation_epochs,
        late_observation_epochs,
        methods: scores.into_iter().map(Scores::finish).collect(),
    })
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const START: &str = r#"{"event":"start","details":{"schema_version":3,"mode":"flight","cadence_hz":5,"window_s":1}}"#;
    const READY: &str =
        r#"{"event":"ready","details":{"replay_origin_ecef_m":[6370000,0,0],"planned":50}}"#;

    fn entry(step: u32, outcome: &str, ranges: Value) -> Value {
        json!({
            "event": "epoch",
            "details": {
                "step": step, "outcome": outcome,
                "observation_replay": {"ranges": ranges, "simulation_reference_ecef_m": null},
            },
        })
    }

    #[test]
    fn rejects_legacy_or_empty_observation_logs() {
        assert!(compare(&START.replace("version\":3", "version\":2"))
            .unwrap_err()
            .contains("缺少可重放的逐星观测"));
        assert!(compare(&format!("{START}\n{READY}"))
            .unwrap_err()
            .contains("没有可重放的观测历元"));
    }

    #[test]
    fn no_measurements_or_reference_produce_no_fix_or_error_summary() {
        let late = entry(3, "missed", json!([]));
        let no_fix = entry(4, "no_fix", json!([]));
        let report = compare(&format!("{START}\n{READY}\n{no_fix}\n{late}")).unwrap();
        assert_eq!(report["replayed_epochs"], 2);
        assert_eq!(report["publication_eligible_epochs"], 1);
        assert_eq!(report["late_observation_epochs"], 1);
        for method in report["methods"].as_array().unwrap() {
            assert_eq!(method["fixes"], 0);
            assert!(method["spatial_rmse_m"].is_null());
            assert!(method["above_3m"].is_null());
        }
        assert!(compare(&format!("{START}\n{READY}\n{no_fix}\n{no_fix}"))
            .unwrap_err()
            .contains("重复"));
    }
}
