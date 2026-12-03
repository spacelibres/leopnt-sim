//! Bounded-time replay of already qualified differential observations.
//! Wall pacing and publication remain at the receiver's host.

use super::endpoint::{self, ClockPrior, Options, Range};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) const PERIOD_MS: f64 = 200.0;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Observation {
    pub(crate) rover_ms: f64,
    pub(crate) reference_ms: f64,
    pub(crate) fleet: u64,
    pub(crate) satellite_ecef_m: [f64; 3],
    pub(crate) range_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sigma_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) link_bias_sigma_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) replay_delay_ms: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct PaceClock {
    pub(crate) sample_ms: f64,
    pub(crate) valid_through_ms: f64,
    pub(crate) offset_m: f64,
    pub(crate) drift_m_s: f64,
    pub(crate) offset_sigma_m: f64,
    pub(crate) drift_sigma_m_s: f64,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Model {
    pub(crate) seed_ecef_m: [f64; 3],
    pub(crate) radius_m: f64,
    pub(crate) sigma_m: f64,
    pub(crate) window_ms: f64,
    pub(crate) acceleration: bool,
    pub(crate) clock: Option<PaceClock>,
}

#[derive(Serialize)]
pub(crate) struct Track {
    pub(crate) origin_gps_ns: Option<String>,
    pub(crate) segments: Option<[String; 2]>,
    pub(crate) clock: Option<PaceClock>,
    pub(crate) samples: Vec<Observation>,
}

#[derive(Serialize)]
pub(crate) struct Plan {
    pub(crate) source: &'static str,
    pub(crate) diagnostic: bool,
    pub(crate) source_digest: Option<String>,
    pub(crate) model: Model,
    pub(crate) tracks: Vec<Track>,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Delivery {
    pub(crate) rover_delay_ms: f64,
    pub(crate) reference_delay_ms: f64,
    pub(crate) reference_burst_delay_ms: f64,
    pub(crate) burst_every_periods: u32,
    pub(crate) wait_ms: f64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ScoringPoint {
    pub(crate) rover_ms: f64,
    pub(crate) ecef_m: [f64; 3],
}

#[derive(Deserialize)]
pub(crate) struct Evaluation {
    model: Model,
    delivery: Delivery,
    period_count: Option<u32>,
    max_age_ms: f64,
    observations: Vec<Observation>,
    scoring_truth: Option<Vec<ScoringPoint>>,
}

impl Delivery {
    fn available(self, p: Observation) -> f64 {
        let period = (p.rover_ms / PERIOD_MS).floor() as u64;
        let burst = u64::from(self.burst_every_periods);
        let extra = if burst > 0 && (period + 1) % burst == 0 {
            self.reference_burst_delay_ms
        } else {
            0.0
        };
        let [reference, rover] = p.replay_delay_ms.unwrap_or([0.0, 0.0]);
        (p.rover_ms + rover + self.rover_delay_ms)
            .max(p.reference_ms + reference + self.reference_delay_ms + extra)
    }
}

fn hold(c: Option<&PaceClock>, endpoint: f64) -> Option<ClockPrior> {
    let c = c?;
    if !(c.sample_ms..=c.valid_through_ms).contains(&endpoint) {
        return None;
    }
    Some(ClockPrior {
        time_from_endpoint_s: (c.sample_ms - endpoint) * 1e-3,
        offset_m: c.offset_m,
        drift_m_s: c.drift_m_s,
        offset_sigma_m: c.offset_sigma_m,
        drift_sigma_m_s: c.drift_sigma_m_s,
    })
}

pub(crate) fn tick(
    period: u32,
    model: Model,
    delivery: Delivery,
    observations: &[Observation],
) -> Result<Value, &'static str> {
    if ![
        delivery.rover_delay_ms,
        delivery.reference_delay_ms,
        delivery.reference_burst_delay_ms,
        delivery.wait_ms,
    ]
    .iter()
    .all(|v| v.is_finite() && *v >= 0.0)
        || !model.window_ms.is_finite()
        || model.window_ms <= 0.0
        || !observations.iter().all(|o| {
            o.rover_ms.is_finite()
                && o.rover_ms >= 0.0
                && o.reference_ms.is_finite()
                && o.replay_delay_ms
                    .is_none_or(|delays| delays.into_iter().all(|v| v.is_finite() && v >= 0.0))
        })
    {
        return Err("差分回放时间参数无效");
    }
    if observations.iter().any(|o| {
        [o.sigma_m, o.link_bias_sigma_m]
            .into_iter()
            .flatten()
            .any(|s| !s.is_finite() || s <= 0.0)
    }) {
        return Err("差分回放测距标准差无效");
    }

    let start = f64::from(period) * PERIOD_MS;
    let cutoff = start + PERIOD_MS;
    let deadline = cutoff + delivery.wait_ms;
    if !deadline.is_finite() {
        return Err("差分回放截止时刻超出范围");
    }
    let mut eligible: BTreeMap<(u32, u64), (Observation, f64)> = BTreeMap::new();
    let mut current = 0;
    let mut late = 0;
    for &sample in observations
        .iter()
        .filter(|p| p.rover_ms < cutoff && p.rover_ms >= start - model.window_ms)
    {
        let ready = delivery.available(sample);
        if sample.rover_ms >= start {
            current += 1;
            late += usize::from(ready > deadline);
        }
        if ready > deadline {
            continue;
        }
        let key = ((sample.rover_ms / PERIOD_MS).floor() as u32, sample.fleet);
        let kept = eligible.entry(key).or_insert((sample, ready));
        if sample.rover_ms > kept.0.rover_ms {
            *kept = (sample, ready);
        }
    }

    let endpoint = eligible
        .values()
        .filter(|p| p.0.rover_ms >= start)
        .map(|p| p.0.rover_ms)
        .reduce(f64::max);
    let Some(endpoint) = endpoint else {
        return Ok(json!({
            "status":if current == 0 { "no_current_observation" } else { "current_pairs_late" },
            "period":period, "deadline_ms":deadline, "current_candidates":current,
            "late_current_candidates":late, "observation_ms":null, "estimated_ecef_m":null,
            "used":[], "latest_delivery_ms":null
        }));
    };
    let used: Vec<_> = eligible
        .values()
        .filter(|p| p.0.rover_ms >= endpoint - model.window_ms)
        .collect();
    let measurements: Vec<_> = used
        .iter()
        .map(|(p, _)| Range {
            time_from_endpoint_s: (p.rover_ms - endpoint) * 1e-3,
            satellite_ecef_m: p.satellite_ecef_m,
            range_m: p.range_m,
            sigma_m: p.sigma_m.unwrap_or(model.sigma_m),
        })
        .collect();
    let link_bias = if used.iter().any(|(p, _)| p.link_bias_sigma_m.is_some()) {
        used.iter()
            .map(|(p, _)| p.link_bias_sigma_m.map(|sigma| (p.fleet, sigma)))
            .collect()
    } else {
        Vec::new()
    };
    let fit = endpoint::fit_with_link_bias(
        &measurements,
        model.seed_ecef_m,
        Options {
            acceleration: model.acceleration,
            max_axis_m: 100.0,
            radius_m: model.radius_m,
            max_residual_sigma: 4.0,
            clock: hold(model.clock.as_ref(), endpoint),
        },
        &link_bias,
    );
    let receipt = used.iter().map(|p| p.1).reduce(f64::max);
    Ok(json!({
        "period":period, "deadline_ms":deadline, "status":fit.status,
        "current_candidates":current, "late_current_candidates":late,
        "observation_ms":endpoint, "position_axis_m":fit.longest_axis_m, "state_rank":fit.rank,
        "state_dimension":if model.acceleration {11} else {8},
        "condition_number":fit.condition,"residual_sigma":fit.residual_sigma,
        "estimated_ecef_m":fit.position_ecef_m, "latest_delivery_ms":receipt,
        "used":used.iter().map(|(p, ready)| json!({
            "fleet":p.fleet,"rover_ms":p.rover_ms,"reference_ms":p.reference_ms,"delivery_ms":ready,
            "replay_delay_ms":p.replay_delay_ms,
            "range_sigma_m":p.sigma_m.unwrap_or(model.sigma_m).hypot(p.link_bias_sigma_m.unwrap_or(0.0)),
            "link_bias_sigma_m":p.link_bias_sigma_m,
        })).collect::<Vec<_>>()
    }))
}

pub(crate) fn evaluate(mut trial: Evaluation) -> Result<Value, &'static str> {
    if !trial.max_age_ms.is_finite() || trial.max_age_ms < 0.0 {
        return Err("最大位置年龄无效");
    }
    trial
        .observations
        .sort_by(|a, b| a.rover_ms.total_cmp(&b.rover_ms));
    let periods = trial
        .period_count
        .or_else(|| {
            let endpoint = trial.observations.last()?.rover_ms / PERIOD_MS;
            (0.0..f64::from(u32::MAX))
                .contains(&endpoint)
                .then(|| endpoint.floor() as u32 + 1)
        })
        .filter(|&n| n > 0)
        .ok_or("缺少可评估的接收周期")?;
    if !trial
        .observations
        .iter()
        .all(|sample| (0.0..f64::from(periods) * PERIOD_MS).contains(&sample.rover_ms))
    {
        return Err("差分观测历元超出评估时间轴");
    }
    let mut truth = trial.scoring_truth.unwrap_or_default();
    truth.sort_by(|a, b| a.rover_ms.total_cmp(&b.rover_ms));
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let mut statuses = BTreeMap::new();
    let (mut low, mut high) = (0, 0);
    for index in 0..periods {
        let start = f64::from(index) * PERIOD_MS;
        let end = start + PERIOD_MS;
        while low < trial.observations.len()
            && trial.observations[low].rover_ms < start - trial.model.window_ms
        {
            low += 1;
        }
        while high < trial.observations.len() && trial.observations[high].rover_ms < end {
            high += 1;
        }
        let mut row = tick(
            index,
            trial.model,
            trial.delivery,
            &trial.observations[low.min(high)..high],
        )?;
        let mut status = row["status"].as_str().unwrap_or("unavailable");
        let mut error = None;
        let age = row["observation_ms"]
            .as_f64()
            .map(|t| end + trial.delivery.wait_ms - t);
        if status == "fit" {
            if age.is_some_and(|m| m > trial.max_age_ms) {
                status = "stale_at_deadline";
            } else {
                status = "fit_at_deadline";
                if let (Some(time), Ok(point)) = (
                    row["observation_ms"].as_f64(),
                    serde_json::from_value::<[f64; 3]>(row["estimated_ecef_m"].clone()),
                ) {
                    if let Ok(i) = truth.binary_search_by(|p| p.rover_ms.total_cmp(&time)) {
                        let offset: [f64; 3] =
                            std::array::from_fn(|k| point[k] - truth[i].ecef_m[k]);
                        let distance = offset[0].hypot(offset[1]).hypot(offset[2]);
                        if distance.is_finite() {
                            errors.push(distance);
                            error = Some(distance);
                        }
                    }
                }
            }
        }
        *statuses.entry(status.to_owned()).or_insert(0usize) += 1;
        row["deadline_outcome"] = json!(status);
        row["age_at_deadline_ms"] = json!(age);
        row["simulation_position_error_m"] = json!(error);
        rows.push(row);
    }
    errors.sort_unstable_by(f64::total_cmp);
    let rmse = (!errors.is_empty())
        .then(|| (errors.iter().map(|v| v * v).sum::<f64>() / errors.len() as f64).sqrt());
    let p95 =
        (!errors.is_empty()).then(|| errors[(errors.len() as f64 * 0.95).ceil() as usize - 1]);
    Ok(json!({
        "mode":"deadline_evaluation",
        "periods":periods,"status_counts":statuses,
        "fits_at_deadline":statuses.get("fit_at_deadline").copied().unwrap_or(0),
        "published":null,"p95_publish_age_ms":null,
        "scored_periods":errors.len(),"simulation_position_rmse_m":rmse,"simulation_position_p95_m":p95,
        "rows":rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay(period: u32, rows: &[Observation]) -> Value {
        tick(
            period,
            Model {
                seed_ecef_m: [6_378_310.0, 0.0, 0.0],
                radius_m: 3000.0,
                sigma_m: 1.0,
                acceleration: false,
                window_ms: 1000.0,
                clock: None,
            },
            Delivery {
                rover_delay_ms: 40.0,
                reference_delay_ms: 30.0,
                reference_burst_delay_ms: 450.0,
                burst_every_periods: 2,
                wait_ms: 50.0,
            },
            rows,
        )
        .unwrap()
    }

    fn pair(t: f64, fleet: u64) -> Observation {
        Observation {
            rover_ms: t,
            reference_ms: t,
            fleet,
            satellite_ecef_m: [6_978_000.0, 0.0, 0.0],
            range_m: 599_689.0,
            sigma_m: None,
            link_bias_sigma_m: None,
            replay_delay_ms: None,
        }
    }

    #[test]
    fn late_reference_never_reopens_a_period_but_can_join_later_history() {
        let rows = [
            pair(50.0, 1),
            pair(250.0, 1),
            pair(450.0, 1),
            pair(650.0, 1),
            pair(850.0, 1),
        ];
        let failed = replay(1, &rows);
        assert_eq!(failed["status"], "current_pairs_late");
        assert!(failed["observation_ms"].is_null());

        let next = replay(2, &rows);
        assert_eq!(next["observation_ms"], 450.0);
        assert_eq!(next["used"].as_array().unwrap().len(), 2);

        let resumed = replay(4, &rows);
        let used = resumed["used"].as_array().unwrap();
        assert!(used.iter().any(|p| p["rover_ms"] == 250.0));
        assert!(used.iter().all(|p| p["rover_ms"].as_f64().unwrap() <= 850.0
            && p["delivery_ms"].as_f64().unwrap() <= 1050.0));
    }

    #[test]
    fn absent_current_pairs_do_not_republish_old_epoch() {
        let out = replay(4, &[pair(450.0, 1), pair(1050.0, 1)]);
        assert_eq!(out["status"], "no_current_observation");
        assert!(out["estimated_ecef_m"].is_null());
    }
}
