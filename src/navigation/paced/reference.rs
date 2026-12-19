//! Post-processing against independently acquired RTKLIB GPST/ECEF fixes.

use super::{super::distance, PERIOD_MS};
use crate::geodesy::ecef_vector_to_enu;
use crate::simulation::{checked_ecef, rtk_reference};
use rtk_reference::Epoch;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const PS_PER_S: i128 = 1_000_000_000_000;
pub(crate) const AXES: [&str; 3] = ["horizontal", "absolute_up", "spatial"];
pub(crate) type Bands = [[f64; 2]; 3];

#[derive(Deserialize)]
pub(crate) struct Request {
    replay_text: String,
    candidate_replay_text: Option<String>,
    rtk_text: String,
    limits: Limits,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Limits {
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

    pub(crate) fn valid(&self) -> bool {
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

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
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
    recording_inputs: Option<Value>,
    capture_segments: Option<Value>,
    period_ms: Option<Value>,
    delivery: Option<Value>,
    max_position_age_ms: Option<Value>,
}

#[derive(Deserialize)]
struct RecordingInputs {
    reference: CaptureInput,
    rover: CaptureInput,
    reference_log_sha256: Option<String>,
    rover_log_sha256: Option<String>,
}

#[derive(Deserialize)]
struct CaptureInput {
    metadata_sha256: String,
    dataset_sha512: String,
}

fn digest_matches(a: &str, b: &str, digits: usize) -> bool {
    a.len() == digits && a.bytes().all(|c| c.is_ascii_hexdigit()) && a.eq_ignore_ascii_case(b)
}

impl CaptureInput {
    fn matches(&self, other: &Self) -> bool {
        digest_matches(&self.metadata_sha256, &other.metadata_sha256, 64)
            && digest_matches(&self.dataset_sha512, &other.dataset_sha512, 128)
    }
}

#[derive(Deserialize, PartialEq)]
struct RangeDelivery {
    rover_delay_ms: f64,
    reference_delay_ms: f64,
    reference_burst_delay_ms: f64,
    burst_every_periods: u32,
    wait_ms: f64,
}

impl RangeDelivery {
    fn valid(&self) -> bool {
        [
            self.rover_delay_ms,
            self.reference_delay_ms,
            self.reference_burst_delay_ms,
            self.wait_ms,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v >= 0.0)
    }
}

#[derive(Deserialize)]
struct Row {
    period: u32,
    observation_ms: Option<f64>,
    estimated_ecef_m: Option<[f64; 3]>,
    publication: Option<String>,
    deadline_outcome: Option<String>,
    used: Option<Value>,
}

#[derive(Deserialize, PartialEq)]
struct RangeObservation {
    fleet: u64,
    rover_ms: f64,
    reference_ms: f64,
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

pub(crate) struct Score {
    pub(crate) bands: Bands,
    pub(crate) references: Vec<Value>,
    pub(crate) enu_origin: Value,
}

fn score_row(
    position: [f64; 3],
    epoch: Epoch,
    track: &rtk_reference::Track,
    limits: &Limits,
) -> Result<Score, &'static str> {
    score_fixes(position, epoch, track.around(epoch)?, limits, distance_ms, serialize_epoch)
}

pub(crate) fn score_fixes<T: Copy>(
    position: [f64; 3],
    epoch: T,
    nearby: [Option<(T, [f64; 3])>; 2],
    limits: &Limits,
    distance_ms: impl Fn(T, T) -> f64,
    serialize_epoch: impl Fn(T) -> Value,
) -> Result<Score, &'static str> {
    let nearby =
        nearby.map(|fix| fix.filter(|(other, _)| distance_ms(epoch, *other) <= limits.max_skew_ms));
    let (enu_origin, enu_ecef) = nearby
        .into_iter()
        .flatten()
        .min_by(|(a, _), (b, _)| distance_ms(epoch, *a).total_cmp(&distance_ms(epoch, *b)))
        .ok_or("no_fixed_reference_within_skew")?;
    if let [Some((a, p)), Some((b, q))] = nearby {
        let reach = limits.position_allowance(distance_ms(a, epoch))
            + limits.position_allowance(distance_ms(b, epoch));
        if distance(p, q) > reach {
            return Err("fixed_references_exceed_declared_motion_bound");
        }
    }
    // Each reference constrains the same true position in the tangent frame
    // of the closest recorded fix, even when the receiver moves between fixes.
    let mut bands = [[0.0_f64, f64::INFINITY]; 3];
    let mut refs = Vec::new();
    for (other, reference) in nearby.into_iter().flatten() {
        let gap = distance_ms(epoch, other);
        let margin = limits.position_allowance(gap);
        let delta = distance(reference, position);
        let [east, north, up] = ecef_vector_to_enu(
            enu_ecef,
            std::array::from_fn(|i| position[i] - reference[i]),
        );
        for (band, error) in bands.iter_mut().zip([east.hypot(north), up.abs(), delta]) {
            band[0] = band[0].max(error - margin);
            band[1] = band[1].min(error + margin);
        }
        refs.push(json!({
            "epoch":serialize_epoch(other),
            "reference_ecef_m":reference,
            "absolute_time_difference_ms":gap,
            "distance_to_recorded_reference_m":delta,
            "reference_and_motion_allowance_m":margin,
        }));
    }
    if bands.iter().any(|[lower, upper]| lower > upper) {
        return Err("fixed_references_exceed_declared_motion_bound");
    }
    Ok(Score {
        bands,
        references: refs,
        enu_origin: serialize_epoch(enu_origin),
    })
}

fn read_replay(text: &str) -> Result<(Replay, u64), String> {
    let replay: Replay =
        serde_json::from_str(text).map_err(|e| format!("Ku 节拍发布日志格式错误（{e}）"))?;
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
    Ok((replay, origin))
}

#[derive(Serialize)]
pub(crate) struct Quantiles {
    pub(crate) p50_position_error_bands_m: Option<Bands>,
    pub(crate) p95_position_error_bands_m: Option<Bands>,
}

pub(crate) fn quantiles(samples: impl IntoIterator<Item = Bands>) -> Quantiles {
    let mut values: [[Vec<f64>; 2]; 3] = std::array::from_fn(|_| [Vec::new(), Vec::new()]);
    for sample in samples {
        for (axis, edges) in values.iter_mut().zip(sample) {
            for (edge, value) in axis.iter_mut().zip(edges) {
                edge.push(value);
            }
        }
    }
    let size = values[0][0].len();
    for edge in values.iter_mut().flatten() {
        edge.sort_unstable_by(f64::total_cmp);
    }
    let percentile = |percent: usize| {
        (size > 0).then(|| {
            let rank = (size * percent).div_ceil(100) - 1;
            std::array::from_fn(|axis| std::array::from_fn(|edge| values[axis][edge][rank]))
        })
    };
    Quantiles {
        p50_position_error_bands_m: percentile(50),
        p95_position_error_bands_m: percentile(95),
    }
}

struct Evaluation {
    periods: usize,
    admitted_fixes: usize,
    longest_gap_ms: f64,
    status_counts: BTreeMap<&'static str, usize>,
    rows: Vec<Value>,
    bounds: Vec<Option<Bands>>,
}

impl Evaluation {
    fn totals(&self) -> Value {
        let scored = self.bounds.iter().flatten().count();
        let quantiles = quantiles(self.bounds.iter().copied().flatten());
        json!({
            "periods":self.periods, "admitted_fixes":self.admitted_fixes,
            "admitted_fraction":self.admitted_fixes as f64 / self.periods as f64,
            "scored_fixes":scored,
            "longest_run_without_admitted_fix_ms":self.longest_gap_ms,
            "status_counts":self.status_counts,
            "p50_position_error_bands_m":quantiles.p50_position_error_bands_m,
            "p95_position_error_bands_m":quantiles.p95_position_error_bands_m,
        })
    }
}

fn evaluate(
    replay: &Replay,
    origin: u64,
    track: &rtk_reference::Track,
    limits: &Limits,
) -> Result<Evaluation, String> {
    let mut rows = Vec::with_capacity(replay.periods);
    let mut bounds = Vec::with_capacity(replay.periods);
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
            "reference_samples":[], "enu_origin_epoch":null,
            "position_error_band_3d_m":null, "position_error_bands_m":null,
        });
        let mut bands = None;
        let status = if state == accepted_label {
            accepted += 1;
            consecutive = 0;
            let epoch = epoch_for_row(row, origin).ok_or("已出解周期缺少有效的窗内观测历元")?;
            let position = row
                .estimated_ecef_m
                .filter(|p| checked_ecef(*p))
                .ok_or("已出解周期缺少有效的 ECEF 位置")?;
            result["observation_epoch"] = serialize_epoch(epoch);
            match score_row(position, epoch, track, limits) {
                Ok(score) => {
                    result["reference_samples"] = json!(score.references);
                    result["enu_origin_epoch"] = score.enu_origin;
                    result["position_error_bands_m"] = json!(score.bands);
                    result["position_error_band_3d_m"] = json!(score.bands[2]);
                    bands = Some(score.bands);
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
        bounds.push(bands);
    }
    Ok(Evaluation {
        periods: replay.periods,
        admitted_fixes: accepted,
        longest_gap_ms: longest as f64 * PERIOD_MS,
        status_counts: statuses,
        rows,
        bounds,
    })
}

fn common_setup(
    a: &Replay,
    b: &Replay,
    origin: u64,
    candidate_origin: u64,
) -> Result<(), &'static str> {
    if a.mode != b.mode
        || a.observation_source != b.observation_source
        || a.observation_diagnostic != b.observation_diagnostic
    {
        return Err("replay_modes_or_sources_differ");
    }
    let captures =
        |replay: &Replay| RecordingInputs::deserialize(replay.recording_inputs.as_ref()?).ok();
    let [Some(a_inputs), Some(b_inputs)] = [captures(a), captures(b)] else {
        return Err("dual_recording_bindings_unavailable");
    };
    let period = |replay: &Replay| replay.period_ms.as_ref().and_then(Value::as_f64);
    let age = |replay: &Replay| replay.max_position_age_ms.as_ref().and_then(Value::as_f64);
    let delivery = |replay: &Replay| {
        RangeDelivery::deserialize(replay.delivery.as_ref()?)
            .ok()
            .filter(RangeDelivery::valid)
    };
    let a_delivery = delivery(a);
    if origin != candidate_origin
        || a.periods != b.periods
        || period(a) != Some(PERIOD_MS)
        || period(b) != Some(PERIOD_MS)
        || !age(a).is_some_and(|v| v.is_finite() && v >= 0.0)
        || age(a) != age(b)
        || a_delivery.is_none()
        || a_delivery != delivery(b)
    {
        return Err("replay_schedules_or_range_delivery_differ");
    }
    let segments = |replay: &Replay| {
        <[String; 2]>::deserialize(replay.capture_segments.as_ref()?)
            .ok()
            .filter(|segments| segments.iter().all(|id| id.parse::<u64>().is_ok()))
    };
    let a_segments = segments(a);
    if !a_inputs.reference.matches(&b_inputs.reference)
        || !a_inputs.rover.matches(&b_inputs.rover)
        || a_inputs
            .reference
            .dataset_sha512
            .eq_ignore_ascii_case(&a_inputs.rover.dataset_sha512)
        || a_segments.is_none()
        || a_segments != segments(b)
    {
        return Err("dual_recordings_or_capture_segments_differ");
    }
    if a.observation_source == "qualified_recording_pairs_with_measured_replay_delays" {
        let same_log = |left: &Option<String>, right: &Option<String>| {
            left.as_deref()
                .zip(right.as_deref())
                .is_some_and(|(l, r)| digest_matches(l, r, 64))
        };
        if !same_log(
            &a_inputs.reference_log_sha256,
            &b_inputs.reference_log_sha256,
        ) || !same_log(&a_inputs.rover_log_sha256, &b_inputs.rover_log_sha256)
        {
            return Err("native_delivery_logs_missing_or_differ");
        }
    }
    Ok(())
}

fn paired_epoch(
    a: &Row,
    b: &Row,
    a_bounds: Option<Bands>,
    b_bounds: Option<Bands>,
    origin: u64,
) -> Result<[Bands; 2], &'static str> {
    let [Some(a_bounds), Some(b_bounds)] = [a_bounds, b_bounds] else {
        return Err("both_fixes_and_reference_required");
    };
    if a.observation_ms != b.observation_ms || epoch_for_row(a, origin) != epoch_for_row(b, origin)
    {
        return Err("observation_epochs_differ");
    }
    let keys = |observations: &Option<Value>| {
        let mut pairs = Vec::<RangeObservation>::deserialize(observations.as_ref()?)
            .ok()
            .filter(|pairs| !pairs.is_empty())?;
        if pairs
            .iter()
            .any(|p| !p.rover_ms.is_finite() || !p.reference_ms.is_finite())
        {
            return None;
        }
        pairs.sort_unstable_by(|a, b| {
            a.fleet
                .cmp(&b.fleet)
                .then_with(|| a.rover_ms.total_cmp(&b.rover_ms))
                .then_with(|| a.reference_ms.total_cmp(&b.reference_ms))
        });
        (!pairs.windows(2).any(|pair| pair[0] == pair[1])).then_some(pairs)
    };
    let [Some(a_keys), Some(b_keys)] = [keys(&a.used), keys(&b.used)] else {
        return Err("used_range_observations_unavailable");
    };
    if a_keys != b_keys {
        return Err("used_range_observations_differ");
    }
    Ok([a_bounds, b_bounds])
}

fn paired_comparison(
    baseline: &Replay,
    candidate: &Replay,
    origin: u64,
    candidate_origin: u64,
    a: &Evaluation,
    b: &Evaluation,
) -> Value {
    let setup = common_setup(baseline, candidate, origin, candidate_origin);
    let mut rows = Vec::new();
    let mut samples = [Vec::new(), Vec::new()];
    let mut statuses = BTreeMap::new();
    if setup.is_ok() {
        for ((left, right), (left_bounds, right_bounds)) in baseline
            .rows
            .iter()
            .zip(&candidate.rows)
            .zip(a.bounds.iter().copied().zip(b.bounds.iter().copied()))
        {
            let result = paired_epoch(left, right, left_bounds, right_bounds, origin);
            let status = result.as_ref().map_or_else(|&reason| reason, |_| "scored");
            *statuses.entry(status).or_insert(0usize) += 1;
            if let Ok([before, after]) = result {
                samples[0].push(before);
                samples[1].push(after);
            }
            rows.push(json!({"period":left.period, "status":status}));
        }
    }
    let count = samples[0].len();
    let [before, after] = samples.map(quantiles);
    let gain = before
        .p95_position_error_bands_m
        .zip(after.p95_position_error_bands_m)
        .map(|(a, b)| std::array::from_fn::<_, 3, _>(|i| [a[i][0] - b[i][1], a[i][1] - b[i][0]]));
    let outcome = gain.map(|bands| {
        bands.map(|[lower, upper]| {
            if lower > 0.0 {
                "improvement_exceeds_reference_bounds"
            } else if upper < 0.0 {
                "degradation_exceeds_reference_bounds"
            } else if lower == 0.0 && upper == 0.0 {
                "no_improvement"
            } else {
                "inconclusive_within_reference_bounds"
            }
        })
    });
    json!({
        "status":if count > 0 {"conditional_paired_comparison"} else {"unavailable"},
        "reason":setup.err().or((count == 0).then_some("no_common_qualified_epochs")),
        "common_scored_epochs":count,
        "baseline_common_errors":before, "candidate_common_errors":after,
        "p95_gain_bands_m":gain, "p95_gain_outcome":outcome,
        "status_counts":statuses, "rows":rows,
    })
}

pub(crate) fn compare(input: Request) -> Result<Value, String> {
    if !input.limits.valid() {
        return Err("参考对照界限需为可表示的非负数，速度须低于光速".into());
    }
    let (replay, origin) = read_replay(&input.replay_text)?;
    let track = rtk_reference::read(&input.rtk_text)?;
    let baseline = evaluate(&replay, origin, &track, &input.limits)?;
    let candidate = input
        .candidate_replay_text
        .as_ref()
        .map(|text| {
            let (candidate, candidate_origin) = read_replay(text)?;
            let score = evaluate(&candidate, candidate_origin, &track, &input.limits)?;
            let comparison = paired_comparison(
                &replay,
                &candidate,
                origin,
                candidate_origin,
                &baseline,
                &score,
            );
            Ok::<_, String>(json!({
                "replay_text_sha256":crate::bits::sha256_hex(text.as_bytes()),
                "mode":candidate.mode, "diagnostic":candidate.observation_diagnostic,
                "coverage":score.totals(), "rows":score.rows, "paired_comparison":comparison,
            }))
        })
        .transpose()?;
    let mut summary = baseline.totals();
    let scored = baseline.bounds.iter().flatten().count();
    let spatial_p95 = summary["p95_position_error_bands_m"][2].clone();
    let Value::Object(context) = json!({
        "schema":"leopnt.ku-paced-reference/v1",
        "status":if scored > 0 { "conditional_reference_comparison" } else { "unavailable" },
        "mode":replay.mode, "observation_source":replay.observation_source,
        "diagnostic":replay.observation_diagnostic,
        "replay_text_sha256":crate::bits::sha256_hex(input.replay_text.as_bytes()),
        "reference_text_sha256":crate::bits::sha256_hex(input.rtk_text.as_bytes()),
        "declared_limits":input.limits,
        "position_error_axis_order":AXES,
        "fixed_reference_epochs":track.fixed_count(), "nonfixed_reference_rows":track.nonfixed_rows,
        "conflicting_reference_quality_epochs":track.conflicting_quality_epochs,
        "p95_position_error_band_3d_m":spatial_p95,
        "rows":baseline.rows, "candidate":candidate,
        "provenance":{
            "measured":"reference positions and time tags as reported by the supplied RTKLIB fixed solutions",
            "derived":"Ku observation epoch, association gaps, conditional geometric error bounds, and coverage from the imported replay",
            "fitted_nuisance":[],
            "unavailable":"independent verification of the reference receiver, antenna offset, declared bounds and actual error",
        },
    }) else {
        unreachable!("reference report context is an object")
    };
    summary.as_object_mut().unwrap().extend(context);
    Ok(summary)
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
            candidate_replay_text: None,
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
            "reference_epoch_explicitly_unusable"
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

    #[test]
    fn pairs_only_bound_equal_epoch_and_range_sets_with_one_reference() {
        let mut input = request();
        let mut baseline: Value = serde_json::from_str(&input.replay_text).unwrap();
        baseline["recording_inputs"] = json!({
            "reference":{"dataset_sha512":"a".repeat(128),"metadata_sha256":"c".repeat(64)},
            "rover":{"dataset_sha512":"b".repeat(128),"metadata_sha256":"d".repeat(64)}
        });
        baseline["capture_segments"] = json!(["25", "60"]);
        baseline["period_ms"] = json!(200.0);
        baseline["max_position_age_ms"] = json!(300.0);
        baseline["delivery"] = json!({"rover_delay_ms":0.0,"reference_delay_ms":0.0,
            "reference_burst_delay_ms":0.0,"burst_every_periods":0,"wait_ms":50.0});
        let rows: Vec<_> = (0..5)
            .map(|p| {
                let time = 100.0 + f64::from(p) * 200.0;
                let shift = if p == 1 { 50.0 } else { 4.0 };
                let mut row = replay_row(p, "published", time, X + shift);
                row["used"] = json!([
                    {"fleet":10,"rover_ms":time,"reference_ms":time-0.01},
                    {"fleet":11,"rover_ms":time-40.0,"reference_ms":time-40.01}
                ]);
                row
            })
            .collect();
        baseline["rows"] = json!(rows);
        baseline["rows"][0]["estimated_ecef_m"] = json!([X + 4.0, 3.0, 0.0]);
        let mut candidate = baseline.clone();
        candidate["rows"][0]["estimated_ecef_m"] = json!([X + 2.0, 1.0, 0.0]);
        candidate["rows"][0]["used"]
            .as_array_mut()
            .unwrap()
            .reverse();
        candidate["rows"][1] = json!({"period":1,"publication":"skipped"});
        candidate["rows"][2]["used"][0]["fleet"] = json!(12);
        candidate["rows"][3]["observation_ms"] = json!(700.01);
        input.rtk_text = format!("{HEADER}2300 100.1 {X} 0 0 1\n2300 100.3 {X} 0 0 1\n2300 100.5 {X} 0 0 1\n2300 100.7 {X} 0 0 1\n2300 100.9 {X} 0 0 2\n");
        input.limits.max_skew_ms = 10.0;
        input.limits.max_speed_m_s = 0.0;
        input.replay_text = baseline.to_string();
        input.candidate_replay_text = Some(candidate.to_string());

        let report = compare(input).unwrap();
        let trial = &report["candidate"];
        let paired = &trial["paired_comparison"];
        assert_eq!(report["admitted_fixes"], 5);
        assert_eq!(report["scored_fixes"], 4);
        assert_eq!(trial["coverage"]["admitted_fixes"], 4);
        assert_eq!(trial["coverage"]["admitted_fraction"], 0.8);
        assert_eq!(
            trial["coverage"]["longest_run_without_admitted_fix_ms"],
            200.0
        );
        assert_eq!(paired["common_scored_epochs"], 1);
        assert_eq!(
            paired["rows"][1]["status"],
            "both_fixes_and_reference_required"
        );
        assert_eq!(
            paired["rows"][2]["status"],
            "used_range_observations_differ"
        );
        assert_eq!(paired["rows"][3]["status"], "observation_epochs_differ");
        assert_eq!(
            paired["rows"][4]["status"],
            "both_fixes_and_reference_required"
        );
        assert_eq!(
            paired["baseline_common_errors"]["p95_position_error_bands_m"],
            json!([[3.0, 3.0], [4.0, 4.0], [5.0, 5.0]])
        );
        assert_eq!(paired["p95_gain_bands_m"][0], json!([2.0, 2.0]));
        assert_eq!(paired["p95_gain_bands_m"][1], json!([2.0, 2.0]));
        let gain = 5.0 - 5.0_f64.sqrt();
        assert!((paired["p95_gain_bands_m"][2][0].as_f64().unwrap() - gain).abs() < 1e-10);
        assert_eq!(
            paired["p95_gain_outcome"][2],
            "improvement_exceeds_reference_bounds"
        );

        let mut input = request();
        input.replay_text = baseline.to_string();
        input.candidate_replay_text = Some(candidate.to_string());
        input.rtk_text = format!("{HEADER}2300 100.1 {X} 0 0 1\n");
        input.limits.max_skew_ms = 10.0;
        input.limits.reference_position_bound_m = 3.0;
        let result = compare(input).unwrap();
        let paired = &result["candidate"]["paired_comparison"];
        assert_eq!(
            paired["p95_gain_outcome"][2],
            "inconclusive_within_reference_bounds"
        );

        let mut input = request();
        candidate["recording_inputs"]["reference"]["metadata_sha256"] = json!("f".repeat(64));
        input.replay_text = baseline.to_string();
        input.candidate_replay_text = Some(candidate.to_string());
        let result = compare(input).unwrap();
        assert_eq!(result["candidate"]["coverage"]["admitted_fixes"], 4);
        let paired = &result["candidate"]["paired_comparison"];
        assert_eq!(
            paired["reason"],
            "dual_recordings_or_capture_segments_differ"
        );
        assert_eq!(paired["common_scored_epochs"], 0);
        assert!(paired["p95_gain_bands_m"].is_null());
    }
}
