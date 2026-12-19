//! Check reported delivery times and link qualifying observations to recorded IQ samples.
use super::{invalid, json, Deserialize, Result, Value};
use crate::iq::{
    sigmf::{Recording, VerifiedSampleTimeline},
    station_pair::pss_observation_address,
};
use crate::navigation::{cadence, inertial::position_covariance, paced::PERIOD_MS};
use crate::simulation::checked_ecef;
use sha2::{Digest, Sha512};
use std::{fs::File, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    source: String,
    clock_source: String,
    capture_sha512: String,
    capture_metadata_sha256: Option<String>,
    relative_clock_bound_ms: f64,
    max_publish_age_ms: f64,
    period_count: u32,
    windows: Vec<Window>,
    consumer_source: Option<String>,
    deadline_after_window_ms: Option<f64>,
    consumer_clock_window: Option<ConsumerClockWindow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsumerClockWindow {
    start_ms: f64,
    end_ms: f64,
    receipt_timestamp_bound_ms: f64,
}

impl ConsumerClockWindow {
    fn interval_ns(&self) -> Option<[u64; 2]> {
        cadence::receipt_bounds_ns(0.0, self.receipt_timestamp_bound_ms)?;
        let [_, from] = cadence::receipt_bounds_ns(self.start_ms, 0.0)?;
        let [until, _] = cadence::receipt_bounds_ns(self.end_ms, 0.0)?;
        (from < until).then_some([from, until])
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Window {
    period: u32,
    observation_ms: Option<f64>,
    observation_sample_index: Option<SampleIndex>,
    completed_ms: Option<f64>,
    publish_ms: Option<f64>,
    solver_fix_payload: Option<String>,
    consumer_fix_payload: Option<String>,
}

#[derive(Deserialize)]
struct PositionPayload {
    period: u32,
    status: String,
    diagnostic: Option<bool>,
    state_rank: Option<u32>,
    state_dimension: Option<u32>,
    condition_number: Option<f64>,
    estimated_ecef_m: Option<[f64; 3]>,
    formal_position_covariance_ecef_m2: Option<[[f64; 3]; 3]>,
    observation_ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SampleIndex {
    Integer(u64),
    Decimal(String),
}

#[derive(Clone, Copy)]
struct Receipt<K> {
    index: usize,
    observed: f64,
    published: f64,
    observation_order: K,
}

fn valid_digest(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn assess(input: Option<Input>, capture: Option<&Path>) -> Result<Value> {
    let Some(input) = input else {
        return Ok(json!({
            "status":"unavailable","reason":"no hardware publication log",
            "p95_publish_age_ms":null,"on_time_fraction":null,"longest_gap_without_on_time_fix_ms":null,
            "reported_schedule":unavailable("no hardware publication log"),
            "end_to_end":unavailable("no hardware publication log"),
        }));
    };
    if [input.source.as_str(), input.clock_source.as_str()]
        .into_iter()
        .chain(input.consumer_source.as_deref())
        .any(|name| name.trim().is_empty())
        || !valid_digest(&input.capture_sha512, 128)
        || input
            .capture_metadata_sha256
            .as_ref()
            .is_some_and(|digest| !valid_digest(digest, 64))
        || ![input.relative_clock_bound_ms, input.max_publish_age_ms]
            .into_iter()
            .chain(input.deadline_after_window_ms)
            .all(|value| value.is_finite() && value >= 0.0)
        || input.period_count == 0
        || input.windows.len() != input.period_count as usize
        || input.consumer_clock_window.as_ref().is_some_and(|window| window.interval_ns().is_none())
    {
        return Err(invalid(
            "hardware publication log needs capture identity, clock bounds and every planned period",
        ));
    }
    let mut ages = Vec::new();
    let mut reported_on_time = Vec::new();
    let mut uncertain = 0;
    let mut publications = Vec::new();
    for (index, window) in input.windows.iter().enumerate() {
        if window.period as usize != index {
            return Err(invalid(
                "hardware publication periods must be complete and ordered",
            ));
        }
        let cutoff = (f64::from(window.period) + 1.0) * PERIOD_MS;
        if window
            .observation_ms
            .is_some_and(|time| !(0.0..cutoff).contains(&time))
            || (window.observation_sample_index.is_some() && window.observation_ms.is_none())
        {
            return Err(invalid(
                "invalid hardware observation epoch or sample index without an epoch",
            ));
        }
        if let Some(completed) = window.completed_ms {
            if !completed.is_finite()
                || completed < 0.0
                || window.observation_ms.map_or(true, |observed| {
                    observed - completed > input.relative_clock_bound_ms
                })
                || window
                    .publish_ms
                    .is_some_and(|published| completed - published > input.relative_clock_bound_ms)
            {
                return Err(invalid(
                    "invalid hardware observation, completion or publication order",
                ));
            }
        }
        let Some(published) = window.publish_ms else {
            reported_on_time.push(false);
            continue;
        };
        let observed = window
            .observation_ms
            .ok_or_else(|| invalid("a publication is missing its observation epoch"))?;
        if !published.is_finite() || published < observed {
            return Err(invalid(
                "hardware publication time precedes its observation",
            ));
        }
        let age = published - observed;
        ages.push(age);
        let timely = age + input.relative_clock_bound_ms <= input.max_publish_age_ms;
        reported_on_time.push(timely);
        uncertain +=
            usize::from(!timely && age - input.relative_clock_bound_ms <= input.max_publish_age_ms);
        publications.push(Receipt {
            index,
            observed,
            published,
            observation_order: observed,
        });
    }

    let (digest, timeline) = match capture {
        Some(path) if path.extension().is_some_and(|ext| ext == "sigmf-meta") => {
            let timeline = Recording::open(path)?.verified_sample_timeline()?;
            (Some(timeline.dataset_sha512.clone()), Some(timeline))
        }
        path => (path.map(capture_digest).transpose()?, None),
    };
    let verified = digest
        .as_ref()
        .is_some_and(|hash| hash.eq_ignore_ascii_case(&input.capture_sha512));
    let metadata_verified = timeline
        .as_ref()
        .zip(input.capture_metadata_sha256.as_ref())
        .is_some_and(|(capture, hash)| capture.metadata_sha256.eq_ignore_ascii_case(hash));
    let schedule = input
        .consumer_source
        .as_deref()
        .zip(input.deadline_after_window_ms);
    let reported_schedule = match schedule {
        Some((consumer, deadline)) => {
            let mut result = score(
                &input,
                publications.clone(),
                outcomes(&input),
                consumer,
                deadline,
            );
            result["timing_scope"] = json!("reported_timestamps");
            result
        }
        None => {
            unavailable("consumer receipt source and scheduled publication deadline are missing")
        }
    };
    let end_to_end = match (verified, &digest, &timeline, metadata_verified, schedule) {
        (false, None, _, _, _) => {
            unavailable("supply the original IQ to verify the capture digest")
        }
        (false, Some(_), _, _, _) => {
            unavailable("original IQ digest differs from the publication log")
        }
        (true, _, None, _, _) => unavailable(
            "supply the original SigMF metadata and its IQ dataset to verify observation samples",
        ),
        (true, _, Some(_), false, _) => {
            unavailable("SigMF metadata digest is missing or differs from the publication log")
        }
        (true, _, Some(timeline), true, _) if timeline.diagnostic => {
            unavailable("diagnostic captures cannot verify hardware publication")
        }
        (true, _, Some(timeline), true, Some((consumer, deadline))) => {
            score_capture(&input, timeline, publications, consumer, deadline)
        }
        _ => unavailable("consumer receipt source and scheduled publication deadline are missing"),
    };
    let certain = reported_on_time.iter().filter(|&&timely| timely).count();
    let published = ages.len();
    Ok(json!({
        "status":"available","timing_scope":"reported_publication_age","provenance":"derived",
        "source":input.source,"clock_source":input.clock_source,
        "capture_sha512":input.capture_sha512,
        "capture_verification":{
            "status":if verified {"matched"} else if digest.is_some() {"mismatch"} else {"unavailable"},
            "actual_sha512":digest,
            "sample_timeline":timeline.as_ref().map(|timeline| json!({
                "actual_metadata_sha256":timeline.metadata_sha256,
                "metadata_digest_matched":metadata_verified,
                "nominal_sample_rate_hz":timeline.sample_rate_hz(),
                "channel_count":timeline.channel_count,
                "stored_sample_start":timeline.sample_start.to_string(),
                "stored_sample_end_exclusive":timeline.sample_end.to_string(),
                "nominal_capture_extent_ms":timeline.nominal_extent_ms(),
                "diagnostic":timeline.diagnostic,
            })),
        },
        "period_ms":PERIOD_MS,"period_count":input.period_count,
        "published":published,"p95_publish_age_ms":p95(ages),
        "relative_clock_bound_ms":input.relative_clock_bound_ms,
        "max_publish_age_ms":input.max_publish_age_ms,"certain_on_time":certain,"uncertain_on_time":uncertain,
        "on_time_fraction":certain as f64 / f64::from(input.period_count),
        "longest_gap_without_on_time_fix_ms":outage(reported_on_time.into_iter()),
        "reported_schedule":reported_schedule,
        "end_to_end":end_to_end,
    }))
}

fn unavailable(reason: &str) -> Value {
    json!({
        "status":"unavailable","reason":reason,
        "certain_on_time":null,"uncertain_on_time":null,"on_time_fraction":null,
        "publish_age_samples":null,"p95_publish_age_ms":null,"p95_publish_age_bounds_ms":null,
        "publish_age_reason":reason,
        "longest_gap_without_on_time_fix_ms":null,"p95_observation_to_completion_ms":null,
        "p95_completion_to_consumer_ms":null,"p95_fresh_publish_interval_ms":null,"period_outcomes":null,
        "rolling_consumer_cadence":null,"rolling_consumer_cadence_reason":reason,
    })
}

fn capture_digest(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha512::new();
    if std::io::copy(&mut file, &mut digest)? == 0 {
        return Err(invalid(
            "hardware publication verification requires a nonempty original IQ file",
        ));
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn outcomes(input: &Input) -> Vec<&'static str> {
    vec!["no_consumer_publication"; input.windows.len()]
}

fn observation_index(
    window: &Window,
    observed_ms: f64,
    timeline: &VerifiedSampleTimeline,
    bound_ms: f64,
) -> std::result::Result<u64, &'static str> {
    let index = window
        .observation_sample_index
        .as_ref()
        .ok_or("missing_observation_sample_index")?;
    let index = match index {
        SampleIndex::Integer(index) => *index,
        SampleIndex::Decimal(index) => index
            .parse()
            .map_err(|_| "invalid_observation_sample_index")?,
    };
    if !(timeline.sample_start..timeline.sample_end).contains(&index) {
        return Err("observation_sample_not_recorded");
    }
    let nominal_ms = timeline
        .nominal_sample_ms(index)
        .ok_or("observation_sample_clock_undetermined")?;
    let roundoff_ms = nominal_ms.max(observed_ms) * (4.0 * f64::EPSILON);
    if (nominal_ms - observed_ms).abs() - roundoff_ms > bound_ms {
        return Err("observation_sample_time_mismatch");
    }
    Ok(index)
}

fn position_delivered(
    window: &Window,
    timeline: &VerifiedSampleTimeline,
    storage_sample: u64,
) -> std::result::Result<(), &'static str> {
    let sent = window
        .solver_fix_payload
        .as_deref()
        .ok_or("missing_solver_fix_payload")?;
    let received = window
        .consumer_fix_payload
        .as_deref()
        .ok_or("missing_consumer_fix_payload")?;
    if sent != received {
        return Err("consumer_fix_payload_mismatch");
    }
    let payload: PositionPayload =
        serde_json::from_str(sent).map_err(|_| "invalid_solver_fix_payload")?;
    if payload.diagnostic != Some(false) {
        return Err("solver_fix_hardware_provenance_missing_or_diagnostic");
    }
    if payload.period != window.period {
        return Err("solver_fix_period_mismatch");
    }
    if !matches!(payload.status.as_str(), "fit" | "available")
        || !payload.estimated_ecef_m.is_some_and(checked_ecef)
    {
        return Err("solver_position_unavailable_or_invalid");
    }
    if !payload
        .state_dimension
        .is_some_and(|dimension| dimension >= 3 && payload.state_rank == Some(dimension))
        || !payload
            .condition_number
            .is_some_and(|condition| condition.is_finite() && condition >= 1.0)
    {
        return Err("solver_position_rank_or_condition_invalid");
    }
    if payload
        .formal_position_covariance_ecef_m2
        .and_then(position_covariance)
        .is_none()
    {
        return Err("solver_position_covariance_missing_or_invalid");
    }
    let addresses = payload
        .observation_ids
        .into_iter()
        .flatten()
        .filter_map(|id| pss_observation_address(&id, &timeline.dataset_sha512));
    let mut latest: Option<u64> = None;
    for (channel, sample) in addresses {
        if channel >= timeline.channel_count
            || !(timeline.sample_start..timeline.sample_end).contains(&sample)
        {
            return Err("solver_fix_observation_address_invalid");
        }
        latest = Some(latest.map_or(sample, |previous| previous.max(sample)));
    }
    match latest {
        None => Err("solver_fix_observation_not_bound_to_recorded_sample"),
        Some(sample) if sample != storage_sample => {
            Err("solver_fix_latest_observation_sample_mismatch")
        }
        Some(_) => Ok(()),
    }
}

fn score_capture(
    input: &Input,
    timeline: &VerifiedSampleTimeline,
    publications: Vec<Receipt<f64>>,
    consumer: &str,
    deadline_after_window_ms: f64,
) -> Value {
    let mut sample_outcomes = outcomes(input);
    let mut fix_outcomes = outcomes(input);
    let submitted = publications.len();
    let mut bound = Vec::new();
    let mut verified_samples = 0;
    for Receipt {
        index,
        observed,
        published,
        ..
    } in publications
    {
        let window = &input.windows[index];
        let observation_order =
            match observation_index(window, observed, timeline, input.relative_clock_bound_ms) {
                Ok(order) => order,
                Err(reason) => {
                    sample_outcomes[index] = reason;
                    fix_outcomes[index] = reason;
                    continue;
                }
            };
        sample_outcomes[index] = "observation_sample_verified";
        verified_samples += 1;
        match position_delivered(window, timeline, observation_order) {
            Ok(()) => {
                fix_outcomes[index] = "position_delivery_verified";
                bound.push(Receipt {
                    index,
                    observed,
                    published,
                    observation_order,
                });
            }
            Err(reason) => fix_outcomes[index] = reason,
        }
    }
    let verified_fixes = bound.len();
    let plan_end_ms = f64::from(input.period_count) * PERIOD_MS;
    let extent_ms = timeline.nominal_extent_ms();
    let position_outcomes = json!(fix_outcomes);
    let mut report = if extent_ms < plan_end_ms {
        unavailable("verified IQ sample timeline ends before the planned publication windows")
    } else if verified_samples == 0 && submitted != 0 {
        unavailable("no consumer publications have a verified observation sample")
    } else if verified_fixes == 0 && submitted != 0 {
        unavailable("no consumer publications have a verified delivered position")
    } else {
        score(
            input,
            bound,
            fix_outcomes,
            consumer,
            deadline_after_window_ms,
        )
    };
    report["timing_scope"] = json!("capture_and_position_bound_consumer_receipts");
    report["sample_outcomes"] = json!(sample_outcomes);
    report["position_outcomes"] = position_outcomes;
    report["nominal_capture_extent_ms"] = json!(extent_ms);
    report["planned_duration_ms"] = json!(plan_end_ms);
    report["sample_bound_publications"] = json!(verified_samples);
    report["publications_without_verified_sample"] = json!(submitted - verified_samples);
    report["verified_position_publications"] = json!(verified_fixes);
    report["sample_bound_publications_without_verified_position"] =
        json!(verified_samples - verified_fixes);
    report
}

fn score<K: Copy + PartialOrd>(
    input: &Input,
    publications: Vec<Receipt<K>>,
    mut outcomes: Vec<&'static str>,
    consumer: &str,
    deadline_after_window_ms: f64,
) -> Value {
    let (mut solve_times, mut consumer_delays, mut intervals) = (vec![], vec![], vec![]);
    let mut publish_ages = Vec::new();
    let mut cadence_fresh = Vec::new();
    let mut cadence_timely = Vec::new();
    let mut last_fresh_receipt = None;
    let bound = input.relative_clock_bound_ms;
    for Receipt {
        index,
        observed,
        published,
        ..
    } in confirmed_fresh_receipts(publications, &mut outcomes)
    {
        if let Some(last) = last_fresh_receipt.replace(published) {
            intervals.push(published - last);
        }
        let window = &input.windows[index];
        let Some(completed) = window.completed_ms else {
            outcomes[index] = "missing_completion";
            continue;
        };
        let solve = completed - observed;
        let delivery = published - completed;
        if solve >= bound && delivery >= bound {
            solve_times.push(solve);
            consumer_delays.push(delivery);
        }
        let scheduled_start = f64::from(window.period) * PERIOD_MS;
        let scheduled_deadline = scheduled_start + PERIOD_MS + deadline_after_window_ms;
        let opening_margin = published - scheduled_start;
        let deadline_margin = scheduled_deadline - published;
        let publish_age = published - observed;
        let age_margin = input.max_publish_age_ms - publish_age;
        let cadence_receipt = input.consumer_clock_window.as_ref().and_then(|clock| {
            cadence::receipt_bounds_ns(published, clock.receipt_timestamp_bound_ms)
        });
        // Keep late receipts in the age distribution to avoid conditioning on success.
        if opening_margin >= -bound && solve >= bound && delivery >= bound {
            publish_ages.push(publish_age);
            if let Some(receipt) = cadence_receipt {
                cadence_fresh.push(receipt);
            }
        }
        outcomes[index] = if opening_margin < -bound {
            "before_scheduled_period"
        } else if deadline_margin < -bound || age_margin < -bound {
            "late"
        } else if [opening_margin, deadline_margin, age_margin, solve, delivery]
            .into_iter()
            .any(|value| value < bound)
        {
            "timing_uncertain"
        } else {
            if let Some(receipt) = cadence_receipt {
                cadence_timely.push(receipt);
            }
            "on_time"
        };
    }
    let certain = outcomes
        .iter()
        .filter(|&&status| status == "on_time")
        .count();
    let uncertain = outcomes
        .iter()
        .filter(|&&status| status == "timing_uncertain")
        .count();
    let publish_age_samples = publish_ages.len();
    let publish_age_p95 = p95(publish_ages);
    let publish_age_bounds = publish_age_p95.and_then(|age| {
        let upper = age + bound;
        upper.is_finite().then_some([(age - bound).max(0.0), upper])
    });
    let rolling = input.consumer_clock_window.as_ref().and_then(|clock| {
        let interval = clock.interval_ns()?;
        let window_ns = (PERIOD_MS * 1e6) as u64;
        Some(json!({
            "receipt_timestamp_bound_ms":clock.receipt_timestamp_bound_ms,
            "fresh_receipts":cadence::coverage(interval, window_ns, cadence_fresh)?,
            "on_time_receipts":cadence::coverage(interval, window_ns, cadence_timely)?,
        }))
    });
    let rolling_reason = match (&rolling, &input.consumer_clock_window) {
        (Some(_), _) => None,
        (None, Some(_)) => Some("consumer_observation_interval_shorter_than_one_complete_window"),
        (None, None) => Some("measured_consumer_observation_interval_missing"),
    };
    json!({
        "status":"available","provenance":"derived","consumer_source":consumer,
        "deadline_after_window_ms":deadline_after_window_ms,
        "certain_on_time":certain,"uncertain_on_time":uncertain,
        "on_time_fraction":certain as f64 / f64::from(input.period_count),
        "publish_age_samples":publish_age_samples,
        "p95_publish_age_ms":publish_age_p95,"p95_publish_age_bounds_ms":publish_age_bounds,
        "publish_age_reason":(publish_age_samples == 0).then_some("no_fresh_consumer_receipts_with_confirmed_timing"),
        "longest_gap_without_on_time_fix_ms":outage(outcomes.iter().map(|&outcome| outcome == "on_time")),
        "p95_observation_to_completion_ms":p95(solve_times),
        "p95_completion_to_consumer_ms":p95(consumer_delays),
        "p95_fresh_publish_interval_ms":p95(intervals),
        "rolling_consumer_cadence":rolling,"rolling_consumer_cadence_reason":rolling_reason,
        "period_outcomes":outcomes,
    })
}

fn confirmed_fresh_receipts<K: Copy + PartialOrd>(
    mut publications: Vec<Receipt<K>>,
    outcomes: &mut [&'static str],
) -> Vec<Receipt<K>> {
    publications.sort_unstable_by(|a, b| {
        if a.published == b.published {
            b.observation_order
                .partial_cmp(&a.observation_order)
                .expect("validated observation order")
        } else {
            a.published.total_cmp(&b.published)
        }
    });
    let mut fresh = Vec::new();
    let mut newest_seen = None;
    for group in publications.chunk_by(|a, b| a.published == b.published) {
        let newest_in_group = group[0].observation_order;
        // At a tied receipt time only a unique latest observation is fresh
        // regardless of the physical order of receipt.
        let unique_latest = group
            .get(1)
            .is_none_or(|receipt| receipt.observation_order < newest_in_group);
        for &receipt in group {
            if newest_seen.is_some_and(|previous| receipt.observation_order <= previous) {
                outcomes[receipt.index] = "repeated_or_out_of_order_observation";
            } else if unique_latest && receipt.observation_order == newest_in_group {
                fresh.push(receipt);
            } else {
                outcomes[receipt.index] = "consumer_receipt_order_uncertain";
            }
        }
        if newest_seen.is_none_or(|previous| newest_in_group > previous) {
            newest_seen = Some(newest_in_group);
        }
    }
    fresh
}

fn outage(on_time: impl Iterator<Item = bool>) -> f64 {
    let (mut gap, mut longest_gap) = (0, 0);
    for timely in on_time {
        gap = if timely { 0 } else { gap + 1 };
        longest_gap = longest_gap.max(gap);
    }
    longest_gap as f64 * PERIOD_MS
}

fn p95(mut values: Vec<f64>) -> Option<f64> {
    values.sort_unstable_by(f64::total_cmp);
    (95 * values.len())
        .div_ceil(100)
        .checked_sub(1)
        .and_then(|index| values.get(index).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_time_source_periods_can_hide_a_consumer_rolling_gap() {
        let input = |publish_ms| serde_json::from_value(json!({
            "source":"synthetic solver","clock_source":"synthetic receipt clock",
            "capture_sha512":"f".repeat(128),"period_count":3,"consumer_source":"synthetic consumer",
            "relative_clock_bound_ms":0,"max_publish_age_ms":300,"deadline_after_window_ms":20,
            "consumer_clock_window":{"start_ms":0,"end_ms":600,"receipt_timestamp_bound_ms":0},
            "windows":[
                {"period":0,"observation_ms":0,"completed_ms":0,"publish_ms":0},
                {"period":1,"observation_ms":198,"completed_ms":210,"publish_ms":publish_ms},
                {"period":2,"observation_ms":390,"completed_ms":395,"publish_ms":400}
            ]
        })).unwrap();
        let report = assess(Some(input(398)), None).unwrap();
        let schedule = &report["reported_schedule"];
        assert_eq!(schedule["certain_on_time"], 3);
        let cadence = &schedule["rolling_consumer_cadence"]["on_time_receipts"];
        assert_eq!(cadence["every_complete_window_has_receipt"], false);
        assert_eq!(cadence["longest_certain_empty_start_span_ns"], 198_000_000);
        assert!(report["end_to_end"]["rolling_consumer_cadence"].is_null());

        let report = assess(Some(input(422)), None).unwrap();
        assert_eq!(report["reported_schedule"]["certain_on_time"], 2);
        assert_eq!(report["reported_schedule"]["period_outcomes"][1], "repeated_or_out_of_order_observation");
    }
}
