//! Post-processing against independently acquired RTKLIB GPST/ECEF fixes.

use super::{super::distance, PERIOD_MS};
use crate::simulation::{checked_ecef, rtk_reference};
use rtk_reference::Epoch;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const PS_PER_S: i128 = 1_000_000_000_000;

#[derive(Deserialize)]
pub(crate) struct Request {
    replay_text: String,
    rtk_text: String,
    limits: Limits,
}

#[derive(Deserialize, Serialize)]
struct Limits {
    max_skew_ms: f64,
    max_speed_m_s: f64,
    reference_position_bound_m: f64,
    relative_clock_bound_ms: f64,
}

impl Limits {
    fn position_allowance(&self, skew_ms: f64) -> f64 {
        self.reference_position_bound_m
            + self.max_speed_m_s * (skew_ms + self.relative_clock_bound_ms) * 1e-3
    }

    fn valid(&self) -> bool {
        [
            self.max_skew_ms,
            self.max_speed_m_s,
            self.reference_position_bound_m,
            self.relative_clock_bound_ms,
        ]
        .into_iter()
        .all(|x| x.is_finite() && x >= 0.0)
            && self.max_speed_m_s < crate::doppler::SPEED_OF_LIGHT_M_S
            && (2.0 * self.position_allowance(self.max_skew_ms)).is_finite()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    WallReplay,
    DeadlineEvaluation,
}

#[derive(Deserialize)]
struct Replay {
    observation_source: String,
    observation_diagnostic: bool,
    mode: Mode,
    origin_gps_ns: Option<String>,
    periods: usize,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    period: u32,
    observation_ms: Option<f64>,
    estimated_ecef_m: Option<[f64; 3]>,
    publication: Option<String>,
    deadline_outcome: Option<String>,
}

fn picoseconds(epoch: Epoch) -> i128 {
    i128::from(epoch.0) * PS_PER_S + i128::from(epoch.1)
}

fn serialize_epoch(epoch: Epoch) -> Value {
    json!({"gps_seconds":epoch.0.to_string(), "picoseconds":epoch.1})
}

fn epoch_for_row(row: &Row, origin_ns: u64) -> Option<Epoch> {
    let time = row.observation_ms?;
    let start = f64::from(row.period) * PERIOD_MS;
    if !(start..start + PERIOD_MS).contains(&time) {
        return None;
    }
    let ps = i128::from(origin_ns) * 1000 + (time * 1e9).round() as i128;
    Some(((ps / PS_PER_S).try_into().ok()?, (ps % PS_PER_S) as u64))
}

fn distance_ms(a: Epoch, b: Epoch) -> f64 {
    (picoseconds(a) - picoseconds(b)).abs() as f64 * 1e-9
}

fn score_row(
    position: [f64; 3],
    epoch: Epoch,
    track: &rtk_reference::Track,
    limits: &Limits,
) -> Result<([f64; 2], Vec<Value>), &'static str> {
    let nearby = track
        .around(epoch)
        .map(|fix| fix.filter(|(other, _)| distance_ms(epoch, *other) <= limits.max_skew_ms));
    if nearby == [None, None] {
        return Err("no_fixed_reference_within_skew");
    }
    if let [Some((a, p)), Some((b, q))] = nearby {
        let reach = limits.position_allowance(distance_ms(a, epoch))
            + limits.position_allowance(distance_ms(b, epoch));
        if distance(p, q) > reach {
            return Err("fixed_references_exceed_declared_motion_bound");
        }
    }
    let mut band = [0.0_f64, f64::INFINITY];
    let mut refs = Vec::new();
    for (other, reference) in nearby.into_iter().flatten() {
        let gap = distance_ms(epoch, other);
        let margin = limits.position_allowance(gap);
        let delta = distance(reference, position);
        band[0] = band[0].max(delta - margin);
        band[1] = band[1].min(delta + margin);
        refs.push(json!({
            "epoch":serialize_epoch(other),
            "reference_ecef_m":reference,
            "absolute_time_difference_ms":gap,
            "distance_to_recorded_reference_m":delta,
            "reference_and_motion_allowance_m":margin,
        }));
    }
    if band[0] > band[1] {
        return Err("fixed_references_exceed_declared_motion_bound");
    }
    Ok((band, refs))
}

pub(crate) fn compare(input: Request) -> Result<Value, String> {
    if !input.limits.valid() {
        return Err("参考对照界限需为可表示的非负数，速度须低于光速".into());
    }
    let replay: Replay = serde_json::from_str(&input.replay_text)
        .map_err(|e| format!("Ku 节拍发布日志格式错误（{e}）"))?;
    if !matches!(
        replay.observation_source.as_str(),
        "qualified_recording_pairs" | "qualified_recording_pairs_with_measured_replay_delays"
    ) {
        return Err("独立参考对照需要基于已校准录波配对的 Ku 节拍发布日志".into());
    }
    let origin = replay
        .origin_gps_ns
        .as_deref()
        .and_then(|ns| ns.parse::<u64>().ok())
        .ok_or("Ku 节拍日志缺少绝对 GPS 起始历元")?;
    if replay.periods == 0 || replay.rows.len() != replay.periods {
        return Err("Ku 节拍日志缺少完整周期记录".into());
    }
    let track = rtk_reference::read(&input.rtk_text)?;
    let mut rows = Vec::with_capacity(replay.periods);
    let mut bounds = [Vec::new(), Vec::new()];
    let mut statuses = BTreeMap::new();
    let mut accepted = 0usize;
    let mut consecutive = 0usize;
    let mut longest = 0usize;
    for (index, row) in replay.rows.iter().enumerate() {
        if usize::try_from(row.period).ok() != Some(index) {
            return Err("Ku 节拍日志的周期缺失、重复或顺序错误".into());
        }
        let (state, accepted_label) = match replay.mode {
            Mode::WallReplay => (row.publication.as_deref(), "published"),
            Mode::DeadlineEvaluation => (row.deadline_outcome.as_deref(), "fit_at_deadline"),
        };
        let state = state.ok_or("Ku 节拍日志缺少发布或截止结果")?;
        let mut result = json!({
            "period":row.period, "replay_outcome":state, "observation_epoch":null,
            "reference_samples":[], "position_error_band_3d_m":null,
        });
        let status = if state == accepted_label {
            accepted += 1;
            consecutive = 0;
            let epoch = epoch_for_row(row, origin).ok_or("已出解周期缺少有效的窗内观测历元")?;
            let position = row
                .estimated_ecef_m
                .filter(|p| checked_ecef(*p))
                .ok_or("已出解周期缺少有效的 ECEF 位置")?;
            result["observation_epoch"] = serialize_epoch(epoch);
            match score_row(position, epoch, &track, &input.limits) {
                Ok((band, references)) => {
                    for (values, edge) in bounds.iter_mut().zip(band) {
                        values.push(edge);
                    }
                    result["reference_samples"] = json!(references);
                    result["position_error_band_3d_m"] = json!(band);
                    "scored"
                }
                Err(reason) => reason,
            }
        } else {
            consecutive += 1;
            longest = longest.max(consecutive);
            "no_admitted_fix"
        };
        *statuses.entry(status).or_insert(0usize) += 1;
        result["status"] = json!(status);
        rows.push(result);
    }
    let scored = bounds[0].len();
    let p95 = (scored > 0).then(|| {
        bounds.each_mut().map(|values| {
            values.sort_by(f64::total_cmp);
            values[(scored as f64 * 0.95).ceil() as usize - 1]
        })
    });
    Ok(json!({
        "schema":"leopnt.ku-paced-reference/v1",
        "status":if scored > 0 { "conditional_reference_comparison" } else { "unavailable" },
        "mode":replay.mode, "observation_source":replay.observation_source,
        "diagnostic":replay.observation_diagnostic,
        "replay_text_sha256":crate::bits::sha256_hex(input.replay_text.as_bytes()),
        "reference_text_sha256":crate::bits::sha256_hex(input.rtk_text.as_bytes()),
        "declared_limits":input.limits,
        "periods":replay.periods, "admitted_fixes":accepted, "scored_fixes":scored,
        "fixed_reference_epochs":track.fixed_count(), "nonfixed_reference_rows":track.nonfixed_rows,
        "longest_run_without_admitted_fix_ms":longest as f64 * PERIOD_MS,
        "status_counts":statuses, "p95_position_error_band_3d_m":p95,
        "rows":rows,
        "provenance":{
            "measured":"reference positions and time tags as reported by the supplied RTKLIB fixed solutions",
            "derived":"Ku observation epoch, association gaps, conditional geometric error bounds, and coverage from the imported replay",
            "fitted_nuisance":[],
            "unavailable":"independent verification of the reference receiver, antenna offset, declared bounds and actual error",
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: f64 = crate::geodesy::WGS84_A;
    const HEADER: &str = "% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q\n";

    fn replay_row(period: u32, state: &str, ms: f64, x: f64) -> Value {
        json!({"period":period,"publication":state,"observation_ms":ms,"estimated_ecef_m":[x,0,0]})
    }

    fn request() -> Request {
        let seconds = 2300_u64 * 604_800 + 100;
        let rows = [
            replay_row(0, "published", 100.0, X + 3.0),
            replay_row(1, "expired", 300.0, X + 8.0),
            replay_row(2, "published", 450.123456, X + 10.0),
            json!({"period":3, "publication":"skipped"}),
            replay_row(4, "published", 900.0, X + 18.0),
        ];
        Request {
            replay_text: json!({
                "observation_source":"qualified_recording_pairs", "observation_diagnostic":true,
                "origin_gps_ns":(seconds * 1_000_000_000).to_string(),
                "mode":"wall_replay","periods":rows.len(),"rows":rows,
            }).to_string(),
            rtk_text: format!(
                "{HEADER}2300 100.0 {X} 0 0 1\n2300 100.2 {} 0 0 1\n2300 100.450123456 {} 0 0 1\n2300 100.9 {} 0 0 2\n",
                X + 4.0, X + 9.0, X + 18.0
            ),
            limits: Limits {
                max_skew_ms: 120.0,
                max_speed_m_s: 20.0,
                reference_position_bound_m: 0.0,
                relative_clock_bound_ms: 0.0,
            },
        }
    }

    #[test]
    fn brackets_offset_fixes_and_never_scores_expired_or_nonfixed_records() {
        let report = compare(request()).unwrap();
        assert_eq!(report["admitted_fixes"], 3);
        assert_eq!(report["scored_fixes"], 2);
        assert_eq!(report["nonfixed_reference_rows"], 1);
        assert_eq!(report["longest_run_without_admitted_fix_ms"], json!(200.0));
        assert_eq!(
            report["rows"][0]["position_error_band_3d_m"],
            json!([1.0, 3.0])
        );
        assert_eq!(report["rows"][1]["status"], "no_admitted_fix");
        assert!(report["rows"][1]["position_error_band_3d_m"].is_null());
        assert_eq!(
            report["rows"][2]["position_error_band_3d_m"],
            json!([1.0, 1.0])
        );
        assert_eq!(
            report["rows"][2]["observation_epoch"]["picoseconds"],
            450_123_456_000u64
        );
        assert_eq!(
            report["rows"][4]["status"],
            "no_fixed_reference_within_skew"
        );
        assert_eq!(report["p95_position_error_band_3d_m"], json!([1.0, 3.0]));
    }

    #[test]
    fn propagates_declared_clock_uncertainty_and_rejects_implausible_motion() {
        let mut input = request();
        input.limits.max_speed_m_s = 5.0;
        input.limits.relative_clock_bound_ms = 20.0;
        input.limits.reference_position_bound_m = 0.2;
        let report = compare(input).unwrap();
        assert_eq!(
            report["rows"][0]["status"],
            "fixed_references_exceed_declared_motion_bound"
        );
        assert_eq!(report["scored_fixes"], 1);
        let bounds = &report["p95_position_error_band_3d_m"];
        assert!((bounds[0].as_f64().unwrap() - 0.7).abs() < 1e-10);
        assert!((bounds[1].as_f64().unwrap() - 1.3).abs() < 1e-10);
    }

    #[test]
    fn rejects_simulated_or_incomplete_replay() {
        let mut input = request();
        input.replay_text = input
            .replay_text
            .replace("qualified_recording_pairs", "simulated_archive");
        assert!(compare(input).is_err());
        let mut input = request();
        let mut replay: Value = serde_json::from_str(&input.replay_text).unwrap();
        replay["rows"][2]["period"] = json!(3);
        input.replay_text = replay.to_string();
        assert!(compare(input).is_err());
    }
}
