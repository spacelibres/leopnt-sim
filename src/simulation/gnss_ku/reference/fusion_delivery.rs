//! Match saved solver and consumer events to a causal fused replay endpoint.
pub(super) mod host_binding;

use super::{
    inertial_replay::ComparisonEndpoint,
    invalid, json,
    position_tracks::{Check, GpsStamp, Matrix3, Time},
    satellite_replay::Plan,
    Deserialize, Result, Value,
};
use crate::{navigation::cadence, simulation::numerics::Vector};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    solver_log_source: String,
    consumer_log_source: String,
    clock_alignment_source: String,
    solver_relative_clock_bound_ms: f64,
    consumer_relative_clock_bound_ms: f64,
    consumer_observation: Observation,
    #[serde(default)]
    consumer_observation_gaps: Vec<Observation>,
    rows: Vec<Row>,
    endpoint_matching: Option<EndpointMatching>,
    aiding_age_limits: Option<AidingAgeLimits>,
    #[serde(default)]
    require_replay_input_binding: bool,
    #[serde(default)]
    require_host_receipt_binding: bool,
    host_receipts: Option<host_binding::HostReceipts>,
    #[serde(skip)]
    expected_replay_input_sha256: Option<String>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct AidingAgeLimits {
    source: String,
    gnss_max_age_ms: f64,
    ku_max_age_ms: f64,
}

impl AidingAgeLimits {
    fn valid(&self) -> bool {
        !self.source.trim().is_empty()
            && [self.gnss_max_age_ms, self.ku_max_age_ms]
                .into_iter()
                .all(|limit| limit.is_finite() && limit >= 0.0)
    }

    fn assess(&self, ages: AidingAge) -> AidingAgeCheck {
        let classify = |[earliest, latest]: [f64; 2], limit| {
            if earliest > limit {
                "exceeded"
            } else if earliest >= 0.0 && latest <= limit {
                "within_limit"
            } else {
                "uncertain"
            }
        };
        AidingAgeCheck {
            gnss: classify(ages.gnss, self.gnss_max_age_ms),
            ku: classify(ages.ku, self.ku_max_age_ms),
        }
    }
}

#[derive(Clone, Copy, serde::Serialize)]
struct AidingAgeCheck {
    gnss: &'static str,
    ku: &'static str,
}

impl AidingAgeCheck {
    fn combined(self) -> &'static str {
        if self.gnss == "exceeded" || self.ku == "exceeded" {
            "exceeded"
        } else if self.gnss == "within_limit" && self.ku == "within_limit" {
            "within_limit"
        } else {
            "uncertain"
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EndpointMatching {
    CrossPlatformRoundoff,
}

const REPLAY_RELATIVE_ROUNDOFF: f64 = 64.0 * f64::EPSILON;

fn same_component(recorded: f64, replayed: f64, allow_roundoff: bool) -> bool {
    if !recorded.is_finite() || !replayed.is_finite() {
        return false;
    }
    recorded == replayed
        || (allow_roundoff
            && (recorded - replayed).abs()
                <= REPLAY_RELATIVE_ROUNDOFF * recorded.abs().max(replayed.abs()).max(1.0))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    from: GpsStamp,
    until: GpsStamp,
}

impl Observation {
    fn read(&self) -> Result<[Time; 2]> {
        let [from, until] = [epoch(&self.from)?, epoch(&self.until)?];
        if from >= until {
            return Err(invalid("fusion consumer observation interval is empty"));
        }
        Ok([from, until])
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    period: u32,
    solver: Option<Event>,
    consumer: Option<Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    epoch: GpsStamp,
    payload_json: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    estimate_epoch: GpsStamp,
    position_ecef_m: Vector,
    covariance_ecef_m2: Matrix3,
    last_applied_satellite_epochs: AidingEpochs,
    replay_input_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AidingEpochs {
    gnss: GpsStamp,
    ku: GpsStamp,
}

#[derive(Clone, Copy, serde::Serialize)]
struct Latency {
    estimate_to_consumer_bounds_ms: [f64; 2],
    inputs_ready_to_completion_bounds_ms: [f64; 2],
    completion_to_consumer_bounds_ms: [f64; 2],
    latest_aiding_to_consumer_bounds_ms: AidingAge,
}

#[derive(Clone, Copy, serde::Serialize)]
struct AidingAge {
    gnss: [f64; 2],
    ku: [f64; 2],
}

fn epoch(stamp: &GpsStamp) -> Result<Time> {
    Time::read(None, Some(stamp))?.ok_or_else(|| invalid("fusion delivery event lacks GPST"))
}

impl Input {
    pub(super) fn bind_replay_context(&mut self, sha256: String) {
        self.expected_replay_input_sha256 = Some(sha256);
    }

    pub(super) fn assess<'a>(
        &self,
        plan: Plan,
        candidate: impl Fn(u32, Time) -> Option<&'a ComparisonEndpoint>,
    ) -> Result<Value> {
        let solver_bound = self.solver_relative_clock_bound_ms;
        let consumer_bound = self.consumer_relative_clock_bound_ms;
        let allow_roundoff = matches!(
            self.endpoint_matching,
            Some(EndpointMatching::CrossPlatformRoundoff)
        );
        let receipt_error_ns = cadence::receipt_bounds_ns(0.0, consumer_bound)
            .ok_or_else(|| invalid("invalid fusion consumer clock bound"))?[1];
        if [
            &self.solver_log_source,
            &self.consumer_log_source,
            &self.clock_alignment_source,
        ]
        .into_iter()
        .any(|source| source.trim().is_empty())
            || cadence::receipt_bounds_ns(0.0, solver_bound).is_none()
        {
            return Err(invalid(
                "invalid fusion delivery trace source or clock bound",
            ));
        }
        let envelope @ [observed_from, observed_until] = self.consumer_observation.read()?;
        let mut gaps = Vec::new();
        let mut segments = Vec::new();
        let mut next = observed_from;
        for input_gap in &self.consumer_observation_gaps {
            let gap @ [from, until] = input_gap.read()?;
            if from < next || until > observed_until {
                return Err(invalid("fusion consumer observation gaps must be ordered, disjoint and within the observation interval"));
            }
            if from > next {
                segments.push([next, from]);
            }
            gaps.push(gap);
            next = until;
        }
        if next < observed_until {
            segments.push([next, observed_until]);
        }
        if self.aiding_age_limits.as_ref().is_some_and(|limits| !limits.valid()) {
            return Err(invalid("invalid fusion delivery aiding age limits"));
        }

        let mut by_period = BTreeMap::new();
        for row in &self.rows {
            if row.period >= plan.count || by_period.insert(row.period, row).is_some() {
                return Err(invalid(
                    "fusion delivery trace period is out of range or duplicated",
                ));
            }
        }

        let origin = plan.begin(0);
        if self.require_host_receipt_binding && self.host_receipts.is_none() {
            return Err(invalid("fusion trace requires recorded native host receipts"));
        }
        let host_binding = self.host_receipts.as_ref()
            .map(|receipts| receipts.bind(origin, envelope, [solver_bound, consumer_bound], plan.count))
            .transpose()?;
        let host_periods_without_trace = host_binding.as_ref().map(|binding| {
            binding.periods().filter(|period| !by_period.contains_key(period)).count()
        });
        let mut host_bound_pairs = 0usize;
        let mut rows = Vec::with_capacity(by_period.len());
        let mut on_time_receipts = vec![Vec::new(); segments.len()];
        let mut fresh_receipts = vec![Vec::new(); segments.len()];
        let mut latencies = Vec::new();
        let mut outcomes = BTreeMap::new();
        let mut binding_seen = self.require_replay_input_binding;
        let mut bound_payloads = 0usize;
        let (mut next_success, mut longest_gap, mut on_time) = (plan.count, 0, 0);
        let (mut next_current, mut longest_aiding_gap) = (plan.count, 0);
        let mut on_time_aiding = BTreeMap::<&str, u32>::from([
            ("within_limit", 0), ("exceeded", 0), ("uncertain", 0),
        ]);
        let mut earliest_newer_receipt: Option<Time> = None;
        for (period, row) in by_period.into_iter().rev() {
            let complete = row
                .solver
                .as_ref()
                .map(|event| epoch(&event.epoch))
                .transpose()?;
            let received = row
                .consumer
                .as_ref()
                .map(|event| epoch(&event.epoch))
                .transpose()?;
            let mut latency = None;
            let mut evaluate = || -> Check<(Time, usize)> {
                let complete = complete.ok_or("solver_event_missing")?;
                let received = received.ok_or("consumer_event_missing")?;
                let observation_segment = observed_segment(received, envelope, &segments, consumer_bound)?;
                let solver = row.solver.as_ref().ok_or("solver_event_missing")?;
                let consumer = row.consumer.as_ref().ok_or("consumer_event_missing")?;
                if solver.payload_json != consumer.payload_json {
                    return Err("consumer_payload_does_not_match_solver_bytes");
                }
                let payload: Payload = serde_json::from_str(&solver.payload_json)
                    .map_err(|_| "invalid_solver_payload")?;
                let input_bound = match payload.replay_input_sha256.as_deref() {
                    Some(actual) => {
                        binding_seen = true;
                        let expected = self.expected_replay_input_sha256.as_deref()
                            .ok_or("fusion_replay_input_digest_unavailable")?;
                        if !actual.eq_ignore_ascii_case(expected) {
                            return Err("solver_payload_replay_input_digest_mismatch");
                        }
                        true
                    }
                    None if self.require_replay_input_binding => {
                        return Err("solver_payload_replay_input_digest_missing");
                    }
                    None => false,
                };
                if let Some(binding) = &host_binding {
                    binding.agrees(period, (complete, solver), (received, consumer))?;
                    host_bound_pairs += 1;
                }
                let estimate =
                    epoch(&payload.estimate_epoch).map_err(|_| "invalid_solver_payload")?;
                let aids = [
                    &payload.last_applied_satellite_epochs.gnss,
                    &payload.last_applied_satellite_epochs.ku,
                ]
                .map(|stamp| epoch(stamp).ok());
                let [Some(gnss), Some(ku)] = aids else {
                    return Err("invalid_solver_payload");
                };
                let endpoint =
                    candidate(period, estimate).ok_or("no_matching_admitted_fused_endpoint")?;
                let match_numeric =
                    |(recorded, replayed)| same_component(recorded, replayed, allow_roundoff);
                let position_matches = payload
                    .position_ecef_m
                    .into_iter()
                    .zip(endpoint.point)
                    .all(match_numeric);
                let covariance_matches = payload
                    .covariance_ecef_m2
                    .into_iter()
                    .flatten()
                    .zip(endpoint.covariance.into_iter().flatten())
                    .all(match_numeric);
                if !position_matches
                    || !covariance_matches
                    || aids != endpoint.latest_satellite_epochs
                {
                    return Err("solver_payload_does_not_match_fused_endpoint");
                }
                bound_payloads += usize::from(input_bound);
                let mut ready_to_complete = [f64::INFINITY; 2];
                let [Some(imu), Some(initial), Some(gnss_ready), Some(ku_ready)] =
                    endpoint.input_receipts
                else {
                    return Err("fusion_input_readiness_missing");
                };
                for (ready, bound) in [imu, initial, gnss_ready, ku_ready] {
                    let relative_bound_ms = solver_bound + bound;
                    after(
                        complete,
                        ready,
                        relative_bound_ms,
                        "completion_before_input_ready",
                    )?;
                    // Completion minus the last input time equals the smallest
                    // elapsed time across the individual input clocks.
                    let elapsed = elapsed_bounds(complete, ready, relative_bound_ms);
                    ready_to_complete = [
                        ready_to_complete[0].min(elapsed[0]),
                        ready_to_complete[1].min(elapsed[1]),
                    ];
                }
                after(
                    received,
                    complete,
                    consumer_bound + solver_bound,
                    "receipt_before_completion",
                )?;
                // Keep causal late receipts in the latency distribution.
                let stages = Latency {
                    estimate_to_consumer_bounds_ms: elapsed_bounds(
                        received,
                        estimate,
                        consumer_bound + endpoint.estimate_clock_bound_ms,
                    ),
                    inputs_ready_to_completion_bounds_ms: ready_to_complete,
                    completion_to_consumer_bounds_ms: elapsed_bounds(
                        received,
                        complete,
                        consumer_bound + solver_bound,
                    ),
                    // A track's GPST bound applies to both its solution epoch and
                    // its availability timestamp. Use the latest applied epoch.
                    latest_aiding_to_consumer_bounds_ms: AidingAge {
                        gnss: elapsed_bounds(received, gnss, consumer_bound + gnss_ready.1),
                        ku: elapsed_bounds(received, ku, consumer_bound + ku_ready.1),
                    },
                };
                latency = Some(stages);
                latencies.push(stages);

                // Each later period has a strictly newer estimate. The earliest
                // validated receipt among them decides whether this one can be fresh.
                let newer = earliest_newer_receipt;
                earliest_newer_receipt = Some(newer.map_or(received, |time| time.min(received)));
                if let Some(newer) = newer {
                    let receipt_difference_ms = received.since(newer) * 1e-6;
                    let order_bound_ms = 2.0 * consumer_bound;
                    if receipt_difference_ms > order_bound_ms {
                        return Err("repeated_or_out_of_order_observation");
                    }
                    if receipt_difference_ms >= -order_bound_ms {
                        return Err("consumer_receipt_order_uncertain");
                    }
                }

                Ok((received, observation_segment))
            };
            let result = evaluate();
            let aiding = self.aiding_age_limits.as_ref().zip(latency)
                .map(|(limits, timings)| limits.assess(timings.latest_aiding_to_consumer_bounds_ms));
            let outcome = match result {
                Ok((received, observation_segment)) => {
                    let [floor, ceil] = relative_ns(received, origin).ok_or_else(|| {
                        invalid("confirmed fusion receipt precedes schedule origin")
                    })?;
                    let bounds = [
                        floor.saturating_sub(receipt_error_ns),
                        ceil.saturating_add(receipt_error_ns),
                    ];
                    fresh_receipts[observation_segment].push(bounds);
                    match plan.admit_input(period, received, consumer_bound) {
                        Ok(()) => {
                            on_time += 1;
                            longest_gap = longest_gap.max(next_success - period - 1);
                            next_success = period;
                            on_time_receipts[observation_segment].push(bounds);
                            if let Some(aiding) = aiding {
                                let combined = aiding.combined();
                                *on_time_aiding.entry(combined).or_default() += 1;
                                if combined == "within_limit" {
                                    longest_aiding_gap = longest_aiding_gap.max(next_current - period - 1);
                                    next_current = period;
                                }
                            }
                            "on_time"
                        }
                        Err("solution_arrived_after_deadline") => "receipt_after_deadline",
                        Err(_) => "delivery_timing_uncertain",
                    }
                }
                Err(reason) => reason,
            };
            *outcomes.entry(outcome).or_insert(0u32) += 1;
            rows.push(json!({"period":period,"outcome":outcome,
                "solver_completed_epoch":complete.map(Time::json),"consumer_received_epoch":received.map(Time::json),
                "causal_latency":latency,"aiding_age_assessment":aiding}));
        }
        longest_gap = longest_gap.max(next_success);
        longest_aiding_gap = longest_aiding_gap.max(next_current);
        rows.reverse();

        // Restrict rolling starts to complete windows inside each certified segment.
        let rolling_intervals: Vec<_> = segments.iter().map(|&[from, until]| {
            let from = from.max(origin);
            let [_, from_ns] = relative_ns(from, origin)?;
            let until = until.min(plan.begin(plan.count));
            let until_ns = until.elapsed_whole_ns(origin)?;
            (from_ns < until_ns).then_some([from_ns, until_ns])
        }).collect();
        let summarize_cadence = |receipts: &[Vec<[u64; 2]>]| {
            if gaps.is_empty() {
                cadence::coverage(rolling_intervals[0]?, plan.period_ns, receipts[0].iter().copied())
                    .map(|coverage| json!(coverage))
            } else {
                cadence::segmented_coverage(rolling_intervals.iter().zip(receipts)
                    .filter_map(|(interval, events)| Some(((*interval)?, events.as_slice()))), plan.period_ns)
            }
        };
        let fresh_count: usize = fresh_receipts.iter().map(Vec::len).sum();
        let rolling = summarize_cadence(&on_time_receipts);
        let rolling_fresh = summarize_cadence(&fresh_receipts);
        let delay_samples = latencies.len();
        let delay_p95 = p95_bounds(
            latencies
                .iter()
                .map(|row| row.completion_to_consumer_bounds_ms),
        );
        let estimate_p95 = p95_bounds(
            latencies
                .iter()
                .map(|row| row.estimate_to_consumer_bounds_ms),
        );
        let ready_p95 = p95_bounds(
            latencies
                .iter()
                .map(|row| row.inputs_ready_to_completion_bounds_ms),
        );
        let aiding_p95 = |select: fn(AidingAge) -> [f64; 2]| {
            p95_bounds(latencies.iter().map(|row| select(row.latest_aiding_to_consumer_bounds_ms)))
        };
        let mut report = json!({
            "schema":"leopnt.fusion-delivery-trace/v1","diagnostic":true,
            "scope":"recorded_solver_consumer_events_bound_to_replay",
            "provenance":"derived","event_epoch_provenance":"decoded",
            "solver_log_source":self.solver_log_source,"consumer_log_source":self.consumer_log_source,
            "clock_alignment_source":self.clock_alignment_source,
            "solver_relative_clock_bound_ms":solver_bound,"consumer_relative_clock_bound_ms":consumer_bound,
            "consumer_observation_gps":{"from":observed_from.json(),"until":observed_until.json()},
            "planned_windows":plan.count,"on_time_periods":on_time,
            "on_time_fraction":f64::from(on_time) / f64::from(plan.count),
            "windows_without_log_record":plan.count as usize - rows.len(),
            "longest_run_without_confirmed_delivery_ns":u64::from(longest_gap) * plan.period_ns,
            "recorded_outcomes":outcomes,
            "completion_to_consumer_samples":delay_samples,"p95_completion_to_consumer_bounds_ms":delay_p95,
            "completion_to_consumer_reason":delay_p95.is_none().then_some("no_matching_receipt_with_confirmed_causality"),
            "causal_latency":{
                "sample_count":delay_samples,
                "p95_estimate_to_consumer_bounds_ms":estimate_p95,
                "p95_inputs_ready_to_completion_bounds_ms":ready_p95,
                "p95_latest_aiding_to_consumer_bounds_ms":{
                    "gnss":aiding_p95(|ages| ages.gnss),"ku":aiding_p95(|ages| ages.ku),
                },
                "reason":estimate_p95.is_none().then_some("no_matching_receipt_with_confirmed_causality"),
                "provenance":"derived",
            },
            "rolling_origin_epoch":origin.json(),
            "rolling_on_time_consumer_cadence_reason":rolling.is_none().then_some("consumer_observation_overlap_shorter_than_one_complete_window"),
            "rolling_on_time_consumer_cadence":rolling,
            "confirmed_fresh_receipts":fresh_count,
            "rolling_fresh_consumer_cadence_reason":rolling_fresh.is_none().then_some("consumer_observation_overlap_shorter_than_one_complete_window"),
            "rolling_fresh_consumer_cadence":rolling_fresh,
            "aiding_freshness":self.aiding_age_limits.as_ref().map(|limits| json!({
                "limits":limits,
                "on_time_periods_by_aiding_age":on_time_aiding,
                "longest_run_without_on_time_dual_fresh_aiding_ns":u64::from(longest_aiding_gap) * plan.period_ns,
                "provenance":"derived",
            })),
            "rows":rows,
        });
        if allow_roundoff {
            report["endpoint_matching"] = json!({
                "mode":"cross_platform_roundoff",
                "max_scaled_component_difference":REPLAY_RELATIVE_ROUNDOFF,
                "provenance":"derived",
            });
        }
        if binding_seen {
            report["replay_input_binding"] = json!({
                "required":self.require_replay_input_binding,
                "replay_input_sha256":self.expected_replay_input_sha256,
                "matching_solver_and_consumer_payloads":bound_payloads,
                "provenance":"derived",
            });
        }
        if let Some(host_periods_without_trace) = host_periods_without_trace {
            report["host_receipt_binding"] = json!({
                "required":self.require_host_receipt_binding,
                "matching_solver_and_consumer_records":host_bound_pairs,
                "recorded_host_periods_without_trace":host_periods_without_trace,
                "provenance":"derived",
            });
        }
        if !gaps.is_empty() {
            let intervals = |intervals: &[[Time; 2]]| intervals.iter()
                .map(|&[from, until]| json!({"from":from.json(),"until":until.json()})).collect::<Vec<_>>();
            let observed_duration_ns: u64 = rolling_intervals.iter().flatten().map(|[from, until]| until - from).sum();
            report["consumer_observation_segmentation"] = json!({
                "gaps_gps":intervals(&gaps),"observed_segments_gps":intervals(&segments),
                "planned_duration_ns":u64::from(plan.count) * plan.period_ns,
                "observed_planned_duration_lower_bound_ns":observed_duration_ns,
            });
        }
        Ok(report)
    }
}

fn observed_segment(received: Time, envelope: [Time; 2], segments: &[[Time; 2]], clock_bound_ms: f64) -> Check<usize> {
    let index = segments.partition_point(|[_, until]| received.since(*until) >= clock_bound_ms * 1e6);
    if let Some(&[from, until]) = segments.get(index) {
        match verify_observation(received, from, until, clock_bound_ms) {
            Err("consumer_event_outside_observation_interval") => {}
            result => return result.map(|()| index),
        }
    }
    if verify_observation(received, envelope[0], envelope[1], clock_bound_ms)
        == Err("consumer_event_outside_observation_interval")
    {
        Err("consumer_event_outside_observation_interval")
    } else {
        Err("consumer_event_in_observation_gap")
    }
}

fn verify_observation(received: Time, from: Time, until: Time, clock_bound_ms: f64) -> Check<()> {
    let bound_ns = clock_bound_ms * 1e6;
    let since_start = received.since(from);
    let since_end = received.since(until);
    // The start is included; neither a point on the exclusive end nor a bound
    // that reaches it can establish that the receipt was observed.
    if since_start < -bound_ns || since_end >= bound_ns {
        Err("consumer_event_outside_observation_interval")
    } else if since_start < bound_ns || since_end >= -bound_ns {
        Err("consumer_event_observation_boundary_uncertain")
    } else {
        Ok(())
    }
}

fn after(later: Time, earlier: Time, bound_ms: f64, reversed: &'static str) -> Check<()> {
    let difference_ms = later.since(earlier) * 1e-6;
    if difference_ms < -bound_ms {
        Err(reversed)
    } else if difference_ms < bound_ms {
        Err("delivery_timing_uncertain")
    } else {
        Ok(())
    }
}

fn elapsed_bounds(later: Time, earlier: Time, bound_ms: f64) -> [f64; 2] {
    let difference_ms = later.since(earlier) * 1e-6;
    [difference_ms - bound_ms, difference_ms + bound_ms]
}

fn relative_ns(time: Time, origin: Time) -> Option<[u64; 2]> {
    let floor = time.elapsed_whole_ns(origin)?;
    let ceil = floor.checked_add(u64::from(origin.checked_add_ns(floor)? < time))?;
    Some([floor, ceil])
}

fn p95_bounds(samples: impl Iterator<Item = [f64; 2]>) -> Option<[f64; 2]> {
    let (mut lower, mut upper): (Vec<_>, Vec<_>) =
        samples.map(|[lower, upper]| (lower, upper)).unzip();
    let rank = ((lower.len() as u64 * 95).div_ceil(100) as usize).checked_sub(1)?;
    Some([
        *lower.select_nth_unstable_by(rank, f64::total_cmp).1,
        *upper.select_nth_unstable_by(rank, f64::total_cmp).1,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_support_is_half_open_and_keeps_boundary_uncertainty() {
        let from = Time::from(1_000);
        let until = Time::from(4_000);
        let check = |nanoseconds, bound| verify_observation(Time::from(nanoseconds), from, until, bound);
        let outside = Err("consumer_event_outside_observation_interval");
        let uncertain = Err("consumer_event_observation_boundary_uncertain");
        assert_eq!(check(999, 0.0), outside);
        assert_eq!(check(1_000, 0.0), Ok(()));
        assert_eq!(check(3_999, 0.0), Ok(()));
        assert_eq!(check(4_000, 0.0), outside);
        assert_eq!(check(500, 0.0005), uncertain);
        assert_eq!(check(1_499, 0.0005), uncertain);
        assert_eq!(check(1_500, 0.0005), Ok(()));
        assert_eq!(check(3_499, 0.0005), Ok(()));
        assert_eq!(check(3_500, 0.0005), uncertain);
        assert_eq!(check(4_499, 0.0005), uncertain);
        assert_eq!(check(4_500, 0.0005), outside);
    }

    #[test]
    fn confirms_receipts_against_the_segment_on_each_side_of_a_gap() {
        let envelope = [1_000.into(), 4_000.into()];
        let segments = [[1_000.into(), 2_000.into()], [3_000.into(), 4_000.into()]];
        let check = |ns, bound| observed_segment(Time::from(ns), envelope, &segments, bound);
        let gap = Err("consumer_event_in_observation_gap");
        let uncertain = Err("consumer_event_observation_boundary_uncertain");
        assert_eq!(check(1_999, 0.0), Ok(0));
        assert_eq!(check(2_000, 0.0), gap);
        assert_eq!(check(2_500, 0.0), gap);
        assert_eq!(check(3_000, 0.0), Ok(1));
        assert_eq!(check(1_999, 0.00001), uncertain);
        assert_eq!(check(2_999, 0.00001), uncertain);
        assert_eq!(check(4_000, 0.0), Err("consumer_event_outside_observation_interval"));
    }
}
