//! Native timed consumer for the local GNSS event stream.
use super::{
    request, write_line, Audit, BridgeSnapshot, Fix, PositionSource, PERIOD_US, RESPONSE_LIMIT,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use starlink_downlink::ephemeris::ocm::Epoch;
use starlink_downlink::host_receipts;
use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const RECONNECT_US: u64 = 500_000;

#[derive(Serialize)]
struct ClockProbe {
    session: String,
    request_started_us: u64,
    bridge_snapshot_us: u64,
    response_read_us: u64,
}

impl ClockProbe {
    fn offset_bounds(&self) -> [i128; 2] {
        let bridge = i128::from(self.bridge_snapshot_us);
        // All three elapsed times are sampled to whole microseconds.
        [
            i128::from(self.request_started_us) - bridge - 1,
            i128::from(self.response_read_us) - bridge + 1,
        ]
    }

    fn bounds(&self, event_us: u64, sent_us: u64, received_us: u64) -> Option<[f64; 2]> {
        let [offset_lo, offset_hi] = self.offset_bounds();
        let bridge_elapsed = sent_us.checked_sub(event_us)?.saturating_sub(1);
        let observed_delta = i128::from(received_us) - i128::from(event_us);
        let lower = (observed_delta - offset_hi - 1).max(i128::from(bridge_elapsed));
        let upper = observed_delta - offset_lo + 1;
        (lower <= upper).then_some([lower as f64 / 1000.0, upper as f64 / 1000.0])
    }
}

#[derive(Default)]
struct Frame {
    kind: String,
    id: String,
    data: String,
}

fn read_frame(reader: &mut impl BufRead) -> io::Result<Option<Frame>> {
    let mut frame = Frame::default();
    let mut line = String::new();
    let mut size = 0;
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take(RESPONSE_LIMIT + 1)
            .read_line(&mut line)?;
        if n == 0 {
            // A partial event at EOF has no dispatch boundary.
            return Ok(None);
        }
        size += n as u64;
        if size > RESPONSE_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversize GNSS event",
            ));
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            if !frame.kind.is_empty() && !frame.data.is_empty() {
                return Ok(Some(frame));
            }
            frame = Frame::default();
            size = 0;
        } else if let Some((name, value)) = line.split_once(':') {
            let value = value.strip_prefix(' ').unwrap_or(value);
            match name {
                "event" => frame.kind = value.to_owned(),
                "id" => frame.id = value.to_owned(),
                "data" => {
                    if !frame.data.is_empty() {
                        frame.data.push('\n');
                    }
                    frame.data.push_str(value);
                }
                _ => {}
            }
        }
    }
}

#[derive(Deserialize)]
struct StreamFix {
    session: String,
    sequence: u64,
    bridge_ready_us: u64,
    bridge_sent_us: u64,
    fix: Fix,
}

fn open_stream(
    agent: &ureq::Agent,
    url: &str,
    cursor: Option<&str>,
) -> Result<BufReader<Box<dyn Read + Send + Sync + 'static>>, Box<dyn std::error::Error>> {
    let mut request = agent.get(url).set("Accept", "text/event-stream");
    if let Some(cursor) = cursor {
        request = request.set("Last-Event-ID", cursor);
    }
    let response = request.call()?;
    if response.status() != 200 || response.content_type() != "text/event-stream" {
        return Err("GNSS bridge returned no event stream".into());
    }
    Ok(BufReader::new(response.into_reader()))
}

fn record_fix(
    audit: &mut Audit,
    frame: &Frame,
    probe: Option<&ClockProbe>,
    started_us: u64,
    received_us: u64,
    periods: u64,
) -> Option<Value> {
    let event: StreamFix = serde_json::from_str(&frame.data).ok()?;
    let fix = &event.fix;
    let epoch = Epoch::parse_utc(fix.utc.as_deref()?).ok()?;
    let (source, read_us, date_us) = fix.timing.read_times()?;
    let date_us = date_us?;
    let height_available = fix.dimension == Some(3) && fix.ellipsoid_m.is_some_and(f64::is_finite);
    if event.sequence == 0
        || frame.id != format!("{}:{}", event.session, event.sequence)
        || fix.status != "available"
        || !height_available
        || event.bridge_ready_us < read_us.max(date_us)
        || event.bridge_sent_us < event.bridge_ready_us
    {
        return None;
    }
    audit.bridge_sessions.insert(event.session.clone());
    let probe = probe.filter(|probe| probe.session == event.session);
    let known_already_ready = probe.and_then(|probe| {
        let [low, high] = probe.offset_bounds();
        let ready = i128::from(event.bridge_ready_us);
        let start = i128::from(started_us);
        if ready + high + 1 < start {
            Some(true)
        } else if ready + low - 1 >= start {
            Some(false)
        } else {
            None
        }
    });
    let mut row = json!({
        "event":"fix","event_id":frame.id,"bridge_session":event.session,"source_epoch_utc":epoch.raw,
        "source_epoch_provenance":source.epoch_provenance(),"fix_source":source.label(),"source_epoch_to_consumer_ms":null,
        "bridge_ready_us":event.bridge_ready_us,"bridge_sent_us":event.bridge_sent_us,
        "gga_bridge_read_us":(source == PositionSource::Gga).then_some(read_us),
        "nav_sol_bridge_read_us":(source == PositionSource::NavSol).then_some(read_us),
        "gst_bridge_read_us":fix.timing.gst.as_ref().map(|receipt| receipt.bridge_received_us),
        "receiver_position_quality":fix.receiver_position_quality,
        "date_ready_bridge_us":date_us,"utc_status":fix.timing.utc_status,
        "consumer_received_us":received_us-started_us,"ready_before_measurement_start":known_already_ready,
        "receiver_solution_completed_us":null,
    });
    let outcome = if known_already_ready == Some(true) {
        audit.outcome("bridge_fix_already_ready_before_measurement")
    } else {
        audit.record_epoch(
            epoch,
            &event.session,
            received_us - started_us,
            periods,
            height_available,
        )
    };
    row["outcome"] = json!(outcome);
    if outcome == "new_source_epoch" {
        let bounds = |read_us| {
            probe.and_then(|probe| probe.bounds(read_us, event.bridge_sent_us, received_us))
        };
        let packet = bounds(read_us);
        let inputs = bounds(read_us.max(date_us));
        row["consumer_period"] = json!((received_us - started_us) / PERIOD_US);
        row["gga_read_to_consumer_bounds_ms"] =
            json!((source == PositionSource::Gga).then_some(packet).flatten());
        row["nav_sol_read_to_consumer_bounds_ms"] = json!((source == PositionSource::NavSol)
            .then_some(packet)
            .flatten());
        row["dated_inputs_read_to_consumer_bounds_ms"] = json!(inputs);
        row["transport_bounds_reason"] = json!(match (probe, packet) {
            (None, _) => Some("no_clock_probe_in_fix_session"),
            (Some(_), None) => Some("contradictory_bridge_consumer_clock_bounds"),
            _ => None,
        });
        audit.record_transport(source, packet, inputs);
    }
    Some(row)
}

pub(crate) fn measure_stream(port: u16, periods: u32, trace: &Path) -> io::Result<Value> {
    if port == 0 || periods == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "port and period count must be positive",
        ));
    }
    let periods = u64::from(periods);
    let host_clock = host_receipts::Clock::from_environment()?;
    let mut output = BufWriter::new(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(trace)?,
    );
    let base = format!("http://127.0.0.1:{port}");
    let url = format!("{base}/gnss-fixes");
    let ticks = Instant::now();
    let now = || super::super::tick(ticks);
    let http = || {
        ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout_connect(Duration::from_millis(150))
    };
    let snapshots = http().timeout(Duration::from_millis(180)).build();
    let request_started_us = now();
    let probe = request(&snapshots, &format!("{base}/gnss")).ok().map(
        |BridgeSnapshot {
             session,
             bridge_snapshot_us,
             ..
         }| ClockProbe {
            session,
            request_started_us,
            bridge_snapshot_us,
            response_read_us: now(),
        },
    );
    let agent = http().timeout_read(Duration::from_millis(2400)).build();
    let started_us = now();
    let end_us = started_us + periods * PERIOD_US;
    write_line(
        &mut output,
        &json!({
            "event":"start","schema":"leopnt.gnss-stream-consumer/v1","source":url,
            "consumer_source":"starlink-attitude native SSE consumer",
            "timing_scope":"gnss_serial_read_to_sse_consumer","period_ms":PERIOD_US/1000,"period_count":periods,
            "consumer_clock":"host_monotonic_elapsed_us","plan_start_elapsed_us":started_us,
            "host_monotonic":host_clock.as_ref().map(host_receipts::Clock::header),
            "clock_probe":probe,"clock_probe_reason":probe.is_none().then_some("no_bridge_snapshot_clock_sample"),
        }),
    )?;
    let mut audit = Audit::default();
    let mut cursor = None;
    while now() < end_us {
        let result = open_stream(&agent, &url, cursor.as_deref());
        let reason = match result {
            Ok(mut stream) => loop {
                if now() >= end_us {
                    break None;
                }
                let frame = match read_frame(&mut stream) {
                    Ok(Some(frame)) => frame,
                    Ok(None) => break Some("stream_closed".to_owned()),
                    Err(error) => break Some(error.to_string()),
                };
                let received_us = now();
                let received_tick = host_clock.as_ref().and_then(host_receipts::Clock::tick);
                if received_us >= end_us {
                    break None;
                }
                let mut row = match frame.kind.as_str() {
                    "fix" => record_fix(&mut audit, &frame, probe.as_ref(), started_us, received_us, periods)
                        .unwrap_or_else(|| json!({"event":"stream_error","outcome":audit.outcome("invalid_fix_event")})),
                    "ready" | "gap" => {
                        let data: Value = serde_json::from_str(&frame.data).unwrap_or(Value::Null);
                        if frame.kind == "gap" { audit.outcome("server_reported_stream_gap"); }
                        json!({"event":frame.kind,"event_id":frame.id,"consumer_received_us":received_us-started_us,"data":data})
                    }
                    _ => continue,
                };
                if host_clock.is_some() {
                    row["host_monotonic_tick"] = json!(received_tick);
                    if row["event"] == "fix" {
                        row["received_event_payload_json"] = json!(frame.data);
                    }
                }
                if row["event"] != "stream_error" {
                    if let Some((session, sequence)) = frame.id.split_once(':') {
                        if session.parse::<u128>().is_ok() && sequence.parse::<u64>().is_ok() {
                            cursor = Some(frame.id);
                        }
                    }
                }
                write_line(&mut output, &row)?;
            },
            Err(error) => Some(error.to_string()),
        };
        if let Some(reason) = reason {
            write_line(
                &mut output,
                &json!({
                    "event":"stream_error","outcome":audit.outcome("stream_interrupted"),"reason":reason,
                    "consumer_elapsed_us":now()-started_us,
                }),
            )?;
            std::thread::sleep(Duration::from_micros(
                RECONNECT_US.min(end_us.saturating_sub(now())),
            ));
        }
    }
    let mut summary = audit.summary(periods, now().saturating_sub(started_us));
    summary["timing_scope"] = json!("gnss_serial_read_to_sse_consumer");
    summary["host_monotonic_tick"] = json!(host_clock.as_ref().and_then(host_receipts::Clock::tick));
    write_line(&mut output, &summary)?;
    output.flush()?;
    Ok(json!({"trace":trace,"summary":summary}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_and_incomplete_event_do_not_produce_a_fix() {
        let mut input = BufReader::new(
            b": keep-alive\n\nretry: 500\n\n\
            event: ready\r\nid: 10:1\r\ndata: {\"session\":\"10\"}\r\n\r\n\
            event: fix\nid: 10:2\ndata: {}"
                .as_slice(),
        );
        let ready = read_frame(&mut input).unwrap().unwrap();
        assert_eq!((ready.kind.as_str(), ready.id.as_str()), ("ready", "10:1"));
        assert!(read_frame(&mut input).unwrap().is_none());
    }

    #[test]
    fn local_clock_probe_bounds_a_receipt_and_rejects_inconsistent_times() {
        let probe = ClockProbe {
            session: "10".into(),
            request_started_us: 1000,
            bridge_snapshot_us: 400,
            response_read_us: 1014,
        };
        assert_eq!(probe.bounds(480, 500, 1120), Some([0.024, 0.042]));
        assert!(probe.bounds(480, 500, 1080).is_none());
        assert!(probe.bounds(510, 500, 1120).is_none());
    }

    #[test]
    fn nav_sol_stream_scoring_uses_its_own_serial_receipt() {
        let frame = Frame {
            kind: "fix".into(),
            id: "10:1".into(),
            data: json!({"session":"10","sequence":1,"bridge_ready_us":490,"bridge_sent_us":500,
                "fix":{"status":"available","utc":"2026-12-15T05:30:00.000Z","dimension":3,"ellipsoid_m":15.0,
                    "timing":{"nav_sol":{"bridge_received_us":480},"utc_status":"casic_nav_sol_gps_time"}}}).to_string(),
        };
        let probe = ClockProbe {
            session: "10".into(),
            request_started_us: 1000,
            bridge_snapshot_us: 400,
            response_read_us: 1014,
        };
        let mut audit = Audit::default();
        let row = record_fix(&mut audit, &frame, Some(&probe), 1000, 1120, 4).unwrap();
        assert_eq!(row["outcome"], "new_source_epoch");
        assert_eq!(
            row["nav_sol_read_to_consumer_bounds_ms"],
            json!([0.024, 0.042])
        );
        assert!(row["gga_bridge_read_us"].is_null());
        let summary = audit.summary(4, 4 * PERIOD_US);
        assert_eq!(summary["periods_with_new_fix"], 1);
        assert_eq!(summary["new_nav_sol_epochs"], 1);
        assert_eq!(
            summary["p95_nav_sol_read_to_consumer_bounds_ms"],
            json!([0.024, 0.042])
        );
        assert!(summary["periods_with_new_gga"].is_null());
        assert!(summary["hardware_publication"].is_null());
    }

    #[test]
    fn a_stream_fix_without_a_clock_probe_only_scores_consumer_cadence() {
        let frame = Frame {
            kind: "fix".into(),
            id: "10:1".into(),
            data: json!({"session":"10","sequence":1,"bridge_ready_us":900,"bridge_sent_us":910,
                "fix":{"status":"available","utc":"2026-12-15T05:30:00.000Z","dimension":3,"ellipsoid_m":15.0,
                    "timing":{"gga":{"bridge_received_us":800},"date_ready_bridge_us":890,"utc_status":"same_second_zda"}}}).to_string(),
        };
        let mut audit = Audit::default();
        let row = record_fix(&mut audit, &frame, None, 1000, 1200, 4).unwrap();
        assert_eq!(row["outcome"], "new_source_epoch");
        assert!(row["ready_before_measurement_start"].is_null());
        assert!(row["gga_read_to_consumer_bounds_ms"].is_null());
        assert_eq!(
            row["transport_bounds_reason"],
            "no_clock_probe_in_fix_session"
        );
        let replay = record_fix(&mut audit, &frame, None, 1000, 1500, 4).unwrap();
        assert_eq!(replay["outcome"], "duplicate_source_epoch");
        let summary = audit.summary(4, 4 * PERIOD_US);
        assert_eq!(summary["periods_with_exactly_one_new_gga"], 1);
        assert!(summary["hardware_publication"].is_null());
    }
}
