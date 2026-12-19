//! Measure native fused replay timing on one host monotonic clock.
pub(in crate::simulation::gnss_ku) mod process_consumer;
use super::{
    dynamic_comparison::admit_endpoint,
    fusion_delivery::{self, host_binding},
    inertial_replay::{self, ComparisonEndpoint, PacedReplayObserver},
    invalid, json,
    position_tracks::Time,
    satellite_replay::Plan,
    ReferenceInput, Result, Value,
};
use crate::host_receipts::Clock;
use std::{
    collections::BTreeMap,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

struct Event {
    at: Moment,
    payload: String,
}

struct Consumer {
    events: BTreeMap<u32, Event>,
    stopped_at: Moment,
}

#[derive(Clone, Copy)]
enum Moment {
    Queue(Instant),
    Host(u64),
}

enum Transport {
    Queue(Sender<(u32, String)>, JoinHandle<Consumer>),
    Process(process_consumer::Process),
}

struct Capture {
    plan: Plan,
    replay_input_sha256: String,
    origin: Option<Moment>,
    next_period: u32,
    solver: BTreeMap<u32, Event>,
    clock: Option<Clock>,
    transport: Transport,
}

impl Capture {
    fn new(plan: Plan, replay_input_sha256: String, process: bool) -> Result<Self> {
        let clock = process.then(process_consumer::new_clock).transpose()?;
        let transport = if let Some(clock) = &clock {
            Transport::Process(process_consumer::Process::start(clock)?)
        } else {
            let (send, receive) = mpsc::channel();
            let consumer = thread::Builder::new()
                .name("fusion-replay-consumer".into())
                .spawn(move || {
                    let mut events = BTreeMap::new();
                    for (period, payload) in receive {
                        let at = Moment::Queue(Instant::now());
                        events.insert(period, Event { at, payload });
                    }
                    Consumer {
                        events,
                        stopped_at: Moment::Queue(Instant::now()),
                    }
                })?;
            Transport::Queue(send, consumer)
        };
        Ok(Self {
            plan,
            replay_input_sha256,
            origin: None,
            next_period: 0,
            solver: BTreeMap::new(),
            clock,
            transport,
        })
    }

    fn now(&self) -> Result<Moment> {
        Ok(if let Some(clock) = &self.clock {
            Moment::Host(process_consumer::counter(clock)?)
        } else {
            Moment::Queue(Instant::now())
        })
    }

    fn finish(self) -> Result<(Option<Value>, Option<Value>)> {
        let Self {
            plan,
            origin,
            solver,
            clock,
            transport,
            ..
        } = self;
        if let Some(origin) = origin {
            let duration = Duration::from_nanos(u64::from(plan.count) * plan.period_ns);
            wait_until(clock.as_ref(), origin, duration)?;
        }
        let (mut consumer, process) = match transport {
            Transport::Queue(send, consumer) => {
                drop(send);
                let consumer = consumer
                    .join()
                    .map_err(|_| invalid("native fusion replay consumer stopped unexpectedly"))?;
                (consumer, None)
            }
            Transport::Process(process) => {
                let (consumer, evidence, start_tick) = process.finish()?;
                (consumer, Some((evidence, start_tick)))
            }
        };
        let Some(origin) = origin else {
            return Ok((None, None));
        };
        let first = plan.begin(0);
        let stamp = |moment| replay_stamp(first, clock.as_ref(), origin, moment);
        let event = |event: Event| -> Result<Value> {
            Ok(json!({"epoch":stamp(event.at)?,"payload_json":event.payload}))
        };
        let host_evidence = match (process, clock.as_ref(), origin, consumer.stopped_at) {
            (
                Some((mut evidence, consumer_started)),
                Some(clock),
                Moment::Host(origin),
                Moment::Host(end),
            ) => {
                if consumer_started > origin {
                    return Err(invalid("fusion consumer was not observing at replay start"));
                }
                let mut header = clock.header();
                header["start_tick"] = json!(origin.to_string());
                evidence["solver_host_monotonic"] = header;
                evidence["consumer_end_tick"] = json!(end.to_string());
                let tick = |moment| {
                    if let Moment::Host(value) = moment {
                        Some(value.to_string())
                    } else {
                        None
                    }
                };
                evidence["rows"] = json!(solver.iter().map(|(&period, row)| {
                    let receipt = consumer.events.get(&period);
                    json!({"period":period,
                        "solver_completed_tick":tick(row.at),
                        "solver_payload_sha256":crate::bits::sha256_hex(row.payload.as_bytes()),
                        "consumer_received_tick":receipt.and_then(|event| tick(event.at)),
                        "consumer_payload_sha256":receipt.and_then(|event| crate::bits::sha256_hex(event.payload.as_bytes())),
                    })
                }).collect::<Vec<_>>());
                Some(evidence)
            }
            (None, None, Moment::Queue(_), Moment::Queue(_)) => None,
            _ => return Err(invalid("fusion producer and consumer clock domains differ")),
        };
        let bound_ms = clock.as_ref().map_or(json!(0), |clock| {
            json!(host_binding::minimum_bound_ms(clock.frequency()))
        });
        let consumer_source = if host_evidence.is_some() {
            "independent native consumer process, Windows host counter after a complete pipe record"
        } else {
            "independent native consumer thread, monotonic timestamp on dequeue"
        };
        let rows = solver
            .into_iter()
            .map(|(period, published)| {
                Ok(json!({"period":period,"solver":event(published)?,
                    "consumer":consumer.events.remove(&period).map(event).transpose()?}))
            })
            .collect::<Result<Vec<_>>>()?;
        if !consumer.events.is_empty() {
            return Err(invalid(
                "fusion consumer recorded periods without a producer event",
            ));
        }
        let mut trace = json!({
                "solver_log_source":"native paced fusion replay, monotonic timestamp at solver output",
                "consumer_log_source":consumer_source,
                "clock_alignment_source":"same host monotonic clock mapped to the diagnostic replay timeline",
                "solver_relative_clock_bound_ms":bound_ms,
                "consumer_relative_clock_bound_ms":bound_ms,
                "endpoint_matching":"cross_platform_roundoff",
                "require_replay_input_binding":true,
                "consumer_observation":{"from":first.json(),"until":stamp(consumer.stopped_at)?},
                "rows":rows,
            });
        if let Some(evidence) = &host_evidence {
            trace["require_host_receipt_binding"] = json!(true);
            trace["host_receipts"] = evidence.clone();
        }
        Ok((Some(trace), host_evidence))
    }
}

impl PacedReplayObserver for Capture {
    fn wait_for_inputs(&mut self, end: Time, receipts: &[(Time, f64)]) -> Result<()> {
        if end >= self.plan.begin(self.plan.count) {
            return Ok(());
        }
        let first = self.plan.begin(0);
        let ready_ns = receipts
            .iter()
            .map(|&(time, bound_ms)| time.since(first) + bound_ms * 1e6)
            .fold(0.0, f64::max)
            .ceil();
        if !ready_ns.is_finite() || ready_ns >= u64::MAX as f64 {
            return Err(invalid(
                "fusion replay readiness exceeds the host timer range",
            ));
        }
        let origin = match self.origin {
            Some(origin) => origin,
            None => *self.origin.insert(self.now()?),
        };
        wait_until(
            self.clock.as_ref(),
            origin,
            Duration::from_nanos(ready_ns as u64),
        )
    }

    fn submit(&mut self, endpoint: &ComparisonEndpoint) -> Result<()> {
        let completed = self.now()?;
        let Some(period) = self.plan.period(endpoint.epoch) else {
            return Ok(());
        };
        if period < self.next_period || admit_endpoint(endpoint, self.plan, period).is_err() {
            return Ok(());
        }
        let payload = json!({
            "replay_input_sha256":self.replay_input_sha256,
            "estimate_epoch":endpoint.epoch.json(),"position_ecef_m":endpoint.point,
            "covariance_ecef_m2":endpoint.covariance,
            "last_applied_satellite_epochs":{
                "gnss":endpoint.latest_satellite_epochs[0].map(Time::json),
                "ku":endpoint.latest_satellite_epochs[1].map(Time::json),
            },
        })
        .to_string();
        self.solver.insert(
            period,
            Event {
                at: completed,
                payload: payload.clone(),
            },
        );
        match &mut self.transport {
            Transport::Queue(send, _) => send
                .send((period, payload))
                .map_err(|_| invalid("native fusion replay consumer disconnected"))?,
            Transport::Process(process) => process.send(period, payload)?,
        }
        self.next_period = period + 1;
        Ok(())
    }
}

fn wait_until(clock: Option<&Clock>, origin: Moment, offset: Duration) -> Result<()> {
    if let (Some(clock), Moment::Host(start)) = (clock, origin) {
        loop {
            let elapsed = host_elapsed_ns(clock, start, process_consumer::counter(clock)?)?;
            let remaining = offset.saturating_sub(Duration::from_nanos(elapsed));
            if remaining.is_zero() {
                return Ok(());
            }
            thread::sleep(remaining);
        }
    }
    let Moment::Queue(origin) = origin else {
        return Err(invalid("fusion replay clock domain mismatch"));
    };
    let target = origin
        .checked_add(offset)
        .ok_or_else(|| invalid("fusion replay deadline exceeds the host timer range"))?;
    while let Some(remaining) = target.checked_duration_since(Instant::now()) {
        if remaining.is_zero() {
            break;
        }
        thread::sleep(remaining);
    }
    Ok(())
}

fn host_elapsed_ns(clock: &Clock, start: u64, time: u64) -> Result<u64> {
    host_binding::elapsed_ns(clock.frequency(), start, time)
        .ok_or_else(|| invalid("fusion replay counter outside the capture timeline"))
}

fn replay_stamp(
    first: Time,
    clock: Option<&Clock>,
    origin: Moment,
    instant: Moment,
) -> Result<Value> {
    let elapsed = match (clock, origin, instant) {
        (Some(clock), Moment::Host(start), Moment::Host(time)) => {
            Some(host_elapsed_ns(clock, start, time)?)
        }
        (None, Moment::Queue(start), Moment::Queue(time)) => time
            .checked_duration_since(start)
            .and_then(|elapsed| u64::try_from(elapsed.as_nanos()).ok()),
        _ => return Err(invalid("fusion replay clock domain mismatch")),
    };
    elapsed
        .and_then(|elapsed| first.checked_add_ns(elapsed))
        .map(Time::json)
        .ok_or_else(|| invalid("native fusion replay timestamp outside the replay clock"))
}

pub(super) fn run(
    input: ReferenceInput,
    manifest_sha256: String,
    replay_input_sha256: String,
    process: bool,
) -> Result<Value> {
    let satellite = input
        .satellite_replay
        .filter(|input| input.inertial_comparison.is_some())
        .ok_or_else(|| invalid("paced fusion requires a satellite replay comparison schedule"))?;
    let shared = satellite.shared_tracks()?.map_err(invalid)?;
    let inertial = input
        .inertial_replay
        .ok_or_else(|| invalid("paced fusion requires an inertial replay"))?;
    inertial.supports_shared_tracks(shared).map_err(invalid)?;
    let prepared = input
        .raw_imu
        .as_ref()
        .map(super::ImuInput::prepare)
        .transpose()?;
    let imu = prepared.as_ref().and_then(|(timed, _)| timed.as_ref());
    let mut capture = Capture::new(shared.plan, replay_input_sha256.clone(), process)?;
    let replay =
        inertial_replay::assess(inertial, imu, None, Some(shared), false, Some(&mut capture))?;
    let (trace, host_receipts) = capture.finish()?;
    let assessment = trace
        .as_ref()
        .map(|trace| {
            let mut trace: fusion_delivery::Input = serde_json::from_value(trace.clone())
                .map_err(|error| invalid(error.to_string()))?;
            trace.bind_replay_context(replay_input_sha256.clone());
            trace.assess(shared.plan, |period, estimate| {
                if shared.plan.period(estimate) != Some(period) {
                    return None;
                }
                let index = replay
                    .endpoints
                    .binary_search_by_key(&estimate, |point| point.epoch)
                    .ok()?;
                let point = &replay.endpoints[index];
                admit_endpoint(point, shared.plan, period).ok()?;
                Some(point)
            })
        })
        .transpose()?;
    let published = trace
        .as_ref()
        .and_then(|trace| trace["rows"].as_array())
        .map_or(0, Vec::len);
    let mut report = json!({
        "schema":"leopnt.fusion-paced-replay/v1","diagnostic":true,
        "status":if published>0 {"available"} else {"unavailable"},
        "reason":replay.reason.or_else(|| (published==0).then_some("no_fused_endpoint_admitted_in_schedule")),
        "timing_scope":"native_monotonic_clock_replay",
        "receipt_timestamp_provenance":"measured",
        "replay_epoch_mapping_provenance":"derived",
        "hardware_publication":null,
        "hardware_publication_reason":"replay has no timing link to the original hardware acquisition clock",
        "planned_period_ns":shared.plan.period_ns,
        "planned_windows":shared.plan.count,
        "manifest_sha256":manifest_sha256,
        "replay_input_sha256":replay_input_sha256,
        "inertial_replay_reason":replay.reason,
        "delivery_trace_input":trace,
        "delivery_trace":assessment,
    });
    if process {
        report["timing_scope"] = json!("native_cross_process_pipe_replay");
        report["host_receipts"] = json!(host_receipts);
    }
    Ok(report)
}
