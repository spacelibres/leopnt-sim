//! Score calibrated pieces on one absolute 5 Hz schedule without sharing solver history.
use super::{evaluate_from_period, Delivery, Evaluation, Model, Observation, PaceClock, PERIOD_MS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const PERIOD_NS: u64 = 200_000_000;

#[derive(Deserialize)]
pub(crate) struct Input {
    model: Model,
    delivery: Delivery,
    max_age_ms: f64,
    tracks: Vec<Track>,
    schedule: Option<Schedule>,
}

#[derive(Deserialize)]
struct Track {
    origin_gps_ns: String,
    segments: [String; 2],
    clock: Option<PaceClock>,
    period_count: Option<u32>,
    samples: Vec<Observation>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Schedule {
    capture_segments: [String; 2],
    source: String,
    first_epoch_gps_ns: String,
    period_count: u32,
}

fn aligned_gps(text: &str) -> Result<u64, &'static str> {
    text.parse::<u64>()
        .ok()
        .filter(|ns| ns % PERIOD_NS == 0)
        .ok_or("差分计划起点须为对齐到 200 ms 的 GPST 纳秒")
}

fn shift_times(row: &mut Value, offset_ms: f64, keys: &[&str]) {
    for key in keys {
        if let Some(value) = row.get_mut(*key) {
            if let Some(ms) = value.as_f64() {
                *value = json!(ms + offset_ms);
            }
        }
    }
}

enum Window {
    Single(Value),
    Ambiguous,
}

pub(crate) fn compare(input: Input) -> Result<Value, &'static str> {
    let capture_segments = input
        .tracks
        .first()
        .ok_or("缺少同次录波的标定段")?
        .segments
        .clone();
    if input
        .tracks
        .iter()
        .any(|track| track.segments != capture_segments)
    {
        return Err("同一整段评估须使用同一对 ADC 采集段");
    }
    let tracks = input
        .tracks
        .into_iter()
        .map(|track| aligned_gps(&track.origin_gps_ns).map(|origin| (origin, track)))
        .collect::<Result<Vec<_>, _>>()?;
    let first_track = tracks.iter().map(|(origin, _)| *origin).min().unwrap();
    let (origin, declared_periods, schedule_source) = if let Some(schedule) = input.schedule {
        if schedule.capture_segments != capture_segments
            || schedule.source.trim().is_empty()
            || schedule.period_count == 0
        {
            return Err("整段评估计划须匹配 ADC 采集段并提供时间来源和正周期数");
        }
        (
            aligned_gps(&schedule.first_epoch_gps_ns)?,
            Some(schedule.period_count),
            schedule.source,
        )
    } else {
        (
            first_track,
            None,
            "bounded_by_recorded_replay_tracks".to_owned(),
        )
    };

    let mut occupied = BTreeMap::new();
    let mut intervals = Vec::new();
    let mut latest = 0;
    for (index, (start, track)) in tracks.into_iter().enumerate() {
        let offset = start
            .checked_sub(origin)
            .and_then(|ns| u32::try_from(ns / PERIOD_NS).ok())
            .ok_or("标定段起点超出整段计划")?;
        let mut report = evaluate_from_period(
            Evaluation {
                model: Model {
                    clock: track.clock,
                    ..input.model
                },
                delivery: input.delivery,
                max_age_ms: input.max_age_ms,
                period_count: track.period_count,
                observations: track.samples,
                scoring_truth: None,
            },
            offset,
        )?;
        let Value::Array(rows) = report["rows"].take() else {
            return Err("标定段缺少逐窗结果");
        };
        let count = u32::try_from(rows.len()).map_err(|_| "标定段的周期数超出范围")?;
        let end = offset.checked_add(count).ok_or("整段计划周期数超出范围")?;
        if declared_periods.is_some_and(|limit| end > limit) {
            return Err("标定段末端超出整段计划");
        }
        latest = latest.max(end);
        intervals.push(json!({"track":index,"origin_gps_ns":start.to_string(),
            "first_period":offset,"end_period_exclusive":end}));
        let offset_ms = f64::from(offset) * PERIOD_MS;
        for (period, mut row) in (offset..end).zip(rows) {
            row["track"] = json!(index);
            row["track_period"] = row["period"].clone();
            row["period"] = json!(period);
            shift_times(
                &mut row,
                offset_ms,
                &["deadline_ms", "observation_ms", "latest_delivery_ms"],
            );
            if let Some(motion) = row.get_mut("motion_check") {
                shift_times(
                    motion,
                    offset_ms,
                    &["reference_epoch_ms", "reference_available_ms"],
                );
            }
            for key in ["used", "used_rates"] {
                if let Some(samples) = row[key].as_array_mut() {
                    for sample in samples {
                        shift_times(
                            sample,
                            offset_ms,
                            &["rover_ms", "reference_ms", "delivery_ms"],
                        );
                    }
                }
            }
            occupied
                .entry(period)
                .and_modify(|window| *window = Window::Ambiguous)
                .or_insert(Window::Single(row));
        }
    }

    let count = declared_periods.unwrap_or(latest);
    let mut rows = Vec::new();
    rows.try_reserve_exact(count as usize)
        .map_err(|_| "整段计划超出可用内存")?;
    let mut statuses = BTreeMap::new();
    let mut ages = Vec::new();
    let (mut gap, mut longest_gap) = (0u32, 0u32);
    for period in 0..count {
        let unavailable = |reason| {
            json!({
                "period":period, "deadline_ms":(f64::from(period) + 1.0) * PERIOD_MS + input.delivery.wait_ms,
                "status":reason, "deadline_outcome":reason, "estimated_ecef_m":null,
                "observation_ms":null, "age_at_deadline_ms":null, "track":null,
            })
        };
        let row = match occupied.remove(&period) {
            Some(Window::Single(row)) => row,
            Some(Window::Ambiguous) => unavailable("overlapping_calibration_tracks"),
            None => unavailable("no_calibrated_track"),
        };
        let outcome = row["deadline_outcome"]
            .as_str()
            .ok_or("标定段缺少截止结果")?;
        *statuses.entry(outcome.to_owned()).or_insert(0usize) += 1;
        if outcome == "fit_at_deadline" {
            ages.extend(row["age_at_deadline_ms"].as_f64());
            gap = 0;
        } else {
            gap += 1;
            longest_gap = longest_gap.max(gap);
        }
        rows.push(row);
    }
    ages.sort_unstable_by(f64::total_cmp);
    let fits = statuses.get("fit_at_deadline").copied().unwrap_or(0);
    Ok(json!({
        "mode":"deadline_evaluation", "timing_scope":"offline_segmented_deadline_evaluation",
        "schedule_source":schedule_source, "schedule_independently_declared":declared_periods.is_some(),
        "origin_gps_ns":origin.to_string(), "capture_segments":capture_segments, "track_intervals":intervals,
        "periods":count, "period_ms":PERIOD_MS, "close_wait_ms":input.delivery.wait_ms,
        "max_position_age_ms":input.max_age_ms, "status_counts":statuses, "fits_at_deadline":fits,
        "fit_at_deadline_fraction":fits as f64 / f64::from(count),
        "p95_age_at_deadline_ms":(!ages.is_empty()).then(|| ages[(95 * ages.len()).div_ceil(100) - 1]),
        "longest_gap_without_deadline_fit_ms":f64::from(longest_gap) * PERIOD_MS,
        "hardware_publication":null, "published":null, "p95_publish_age_ms":null,
        "scored_periods":0,"simulation_position_rmse_m":null,"simulation_position_p95_m":null,
        "simulation_velocity_p95_m_s":null,"rows":rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: u64 = 1_400_000_000_000_000_000;

    fn fixture() -> Value {
        let track = |offset: u64| {
            json!({
                "origin_gps_ns":(FIRST + offset * PERIOD_NS).to_string(),
                "segments":["0","0"],"period_count":1,"samples":[{
                    "rover_ms":100.0,"reference_ms":100.0,"fleet":5,
                    "satellite_ecef_m":[6_978_000.0,0.0,0.0],"range_m":599_689.0,
                }],
            })
        };
        json!({
            "max_age_ms":280,
            "model":{"seed_ecef_m":[6_378_310.0,0.0,0.0],"radius_m":3000,
                "sigma_m":1,"window_ms":1000,"acceleration":false},
            "delivery":{"rover_delay_ms":0,"reference_delay_ms":0,"reference_burst_delay_ms":450,
                "burst_every_periods":2,"wait_ms":50},
            "tracks":[track(3),track(0)],
        })
    }

    #[test]
    fn keeps_missing_and_overlapping_windows_on_the_declared_timeline() {
        let mut raw = fixture();
        let run = |value| compare(serde_json::from_value(value).unwrap()).unwrap();
        let envelope = run(raw.clone());
        assert_eq!(envelope["periods"], 4);
        assert_eq!(envelope["status_counts"]["no_calibrated_track"], 2);
        assert_eq!(envelope["rows"][3]["late_current_candidates"], 1);
        assert_eq!(envelope["rows"][3]["deadline_ms"], 850.0);
        assert!(envelope["hardware_publication"].is_null());

        raw["schedule"] = json!({
            "source":"synthetic independent schedule",
            "capture_segments":["0","0"],
            "first_epoch_gps_ns":(FIRST - PERIOD_NS).to_string(),
            "period_count":6,
        });
        let scheduled = run(raw.clone());
        assert_eq!(scheduled["periods"], 6);
        assert_eq!(scheduled["status_counts"]["no_calibrated_track"], 4);
        assert_eq!(scheduled["rows"][4]["late_current_candidates"], 0);
        assert_eq!(scheduled["rows"][4]["used"][0]["rover_ms"], 900.0);

        raw["tracks"][0]["origin_gps_ns"] = json!(FIRST.to_string());
        let overlapping = run(raw.clone());
        assert_eq!(
            overlapping["rows"][1]["status"],
            "overlapping_calibration_tracks"
        );
        assert!(overlapping["rows"][1]["estimated_ecef_m"].is_null());
        raw["tracks"][1]["segments"][0] = json!("1");
        assert!(compare(serde_json::from_value(raw).unwrap()).is_err());
    }
}
