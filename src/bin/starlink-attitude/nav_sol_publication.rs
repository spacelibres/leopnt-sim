//! Bind a native SSE consumer's fixes to their original CASIC serial frames.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use starlink_downlink::{
    bits::format_hex_bytes,
    gnss_serial::{CasicNavSol, NavigationRecord},
    host_receipts::Capture,
    navigation::cadence::{compare_delivery, DeliveryComparison},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

const READ_TO_CONSUMER_BUDGET_MS: f64 = 200.0;
const ROLLING_WINDOW_NS: u64 = 200_000_000;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn tick(value: &Value) -> Option<u64> {
    value.as_str()?.parse().ok()
}

fn position(value: &Value) -> Option<[f64; 3]> {
    let [x, y, z] = value.as_array()?.as_slice() else {
        return None;
    };
    Some([x.as_f64()?, y.as_f64()?, z.as_f64()?])
}

fn percentile(capture: &Capture, ordered: &[u64], percent: usize) -> Option<[f64; 2]> {
    let index = (ordered.len() * percent).div_ceil(100).checked_sub(1)?;
    let difference = ordered[index];
    Some([
        capture.ticks_to_ms(difference - 1),
        capture.ticks_to_ms(difference + 1),
    ])
}

fn advancing_receipts(
    capture: &Capture,
    records: impl IntoIterator<Item = (u64, u64)>,
) -> Option<Vec<[u64; 2]>> {
    let mut last_epoch = None;
    let mut receipts = Vec::new();
    for (epoch, counter) in records {
        if last_epoch.is_none_or(|previous| epoch > previous) {
            receipts.push(capture.relative_counter_bounds_ns(counter)?);
            last_epoch = Some(epoch);
        }
    }
    Some(receipts)
}

fn compare_rolling_windows(
    capture: &Capture,
    source: impl IntoIterator<Item = (u64, u64)>,
    consumer: Vec<(u64, u64)>,
) -> Option<DeliveryComparison> {
    let upstream = advancing_receipts(capture, source)?;
    let downstream = advancing_receipts(capture, consumer)?;
    // Only compare within the observed run of both stages. The inner bounds
    // exclude uncertain observation boundaries and connection setup/teardown.
    let start = upstream.first()?[1].max(downstream.first()?[1]);
    let end = upstream.last()?[0].min(downstream.last()?[0]);
    compare_delivery([start, end], ROLLING_WINDOW_NS, upstream, downstream)
}

pub(super) fn audit(serial: &Path, trace: &Path) -> io::Result<Value> {
    let capture = Capture::open(serial)?;
    if !capture.is_serial() {
        return Err(invalid(
            "NAV-SOL audit requires a verified serial recording",
        ));
    }
    let text = fs::read_to_string(trace)?;
    let mut lines = text.lines().map(serde_json::from_str::<Value>);
    let header = lines
        .next()
        .transpose()?
        .ok_or_else(|| invalid("consumer trace has no start"))?;
    let host = &header["host_monotonic"];
    if header["event"] != "start"
        || header["schema"] != "leopnt.gnss-stream-consumer/v1"
        || !capture.matches_clock(host)
    {
        return Err(invalid(
            "trace and capture require one coordinated host counter",
        ));
    }
    let start =
        tick(&host["start_tick"]).ok_or_else(|| invalid("consumer trace has no start tick"))?;
    let mut decoder = CasicNavSol::default();
    decoder.feed(capture.bytes());
    let mut source_fixes = BTreeMap::new();
    while let Some((end, record)) = decoder.next_record() {
        if let NavigationRecord::Solution(solution) = record {
            if let (Ok(position), Some((gps, utc))) = (solution.position, solution.gps_time) {
                let receipt = capture.frame_receipt(end).ok_or_else(|| {
                    invalid("NAV-SOL byte boundary is outside the recorded reads")
                })?;
                source_fixes.insert(end, (gps, utc, position, receipt.tick));
            }
        }
    }

    let mut observed_new = 0;
    let mut unbound = 0;
    let mut wrong_payload = 0;
    let mut order_uncertain = 0;
    let mut duplicate_frames = 0;
    let mut matched_frames = BTreeSet::new();
    let mut latencies = Vec::new();
    let mut matches = Vec::new();
    let mut consumer_receipts = Vec::new();
    let mut on_time = 0;
    let mut late = 0;
    let mut end = None;
    let mut last = start;
    while let Some(row) = lines.next() {
        let row = row?;
        if row["event"] == "end" {
            end = tick(&row["host_monotonic_tick"]).filter(|&tick| tick >= last);
            if lines.next().is_some() {
                return Err(invalid("unexpected records following consumer footer"));
            }
            break;
        }
        if row["event"] != "fix"
            || row["fix_source"] != "casic_nav_sol"
            || row["outcome"] != "new_source_epoch"
        {
            continue;
        }
        observed_new += 1;
        let received = tick(&row["host_monotonic_tick"])
            .filter(|&tick| tick >= last)
            .ok_or_else(|| invalid("missing or decreasing consumer receipt tick"))?;
        last = received;
        let payload_text = row["received_event_payload_json"]
            .as_str()
            .ok_or_else(|| invalid("consumer trace did not retain the received fix payload"))?;
        let payload: Value = serde_json::from_str(payload_text)?;
        let fix = &payload["fix"];
        let Some(frame_end) = fix["timing"]["nav_sol"]["source_byte_end"].as_u64() else {
            unbound += 1;
            continue;
        };
        let Some((gps, utc, ecef, read)) = source_fixes.get(&frame_end) else {
            wrong_payload += 1;
            continue;
        };
        let identity = payload["session"]
            .as_str()
            .zip(payload["sequence"].as_u64());
        if identity
            .is_none_or(|(session, sequence)| row["event_id"] != format!("{session}:{sequence}"))
            || fix["status"] != "available"
            || fix["source"] != "casic_nav_sol"
            || fix["utc"] != *utc
            || row["source_epoch_utc"] != *utc
            || tick(&fix["receiver_gps_ns"]) != Some(*gps)
            || position(&fix["position_ecef_m"]) != Some(*ecef)
        {
            wrong_payload += 1;
            continue;
        }
        let Some(elapsed) = received.checked_sub(*read).filter(|&ticks| ticks > 1) else {
            order_uncertain += 1;
            continue;
        };
        if !matched_frames.insert(frame_end) {
            duplicate_frames += 1;
            continue;
        }
        latencies.push(elapsed);
        consumer_receipts.push((*gps, received));
        let read_to_consumer_ms = [
            capture.ticks_to_ms(elapsed - 1),
            capture.ticks_to_ms(elapsed + 1),
        ];
        let deadline_status = if read_to_consumer_ms[1] <= READ_TO_CONSUMER_BUDGET_MS {
            on_time += 1;
            "on_time"
        } else if read_to_consumer_ms[0] > READ_TO_CONSUMER_BUDGET_MS {
            late += 1;
            "late"
        } else {
            "boundary_uncertain"
        };
        matches.push(json!({"event_id":row["event_id"],"receiver_epoch_utc":utc,"source_byte_end":frame_end,
            "serial_read_host_tick":read.to_string(),"native_consumer_host_tick":received.to_string(),
            "received_payload_sha256":format_hex_bytes(&Sha256::digest(payload_text.as_bytes())),
            "serial_read_to_native_consumer_ms":read_to_consumer_ms,"serial_read_to_consumer_deadline_status":deadline_status}));
    }
    let end = end.ok_or_else(|| invalid("missing or inconsistent consumer footer tick"))?;
    latencies.sort_unstable();
    let sound_binding =
        unbound == 0 && wrong_payload == 0 && order_uncertain == 0 && duplicate_frames == 0;
    let rolling = sound_binding
        .then(|| {
            compare_rolling_windows(
                &capture,
                source_fixes.values().map(|&(gps, _, _, read)| (gps, read)),
                consumer_receipts,
            )
        })
        .flatten();
    let rolling_status = if !sound_binding {
        Some("consumer_fix_binding_failed")
    } else if rolling.is_none() {
        Some("no_complete_window_within_both_verified_receipt_spans")
    } else {
        None
    };
    Ok(
        json!({"schema":"leopnt.nav_sol_publication_audit/v1","provenance":"derived",
        "status":if matches.is_empty() { "unavailable" } else { "available" },
        "timing_scope":"recorded_serial_read_completion_to_native_sse_consumer_on_same_host",
        "serial_capture":capture.evidence(),"consumer_trace_sha256":format_hex_bytes(&Sha256::digest(text.as_bytes())),
        "consumer_clock":host,"consumer_end_tick":end.to_string(),"decoded_dated_nav_sol_frames":source_fixes.len(),
        "consumer_new_nav_sol_epochs":observed_new,"matched_fixes":matches.len(),"no_capture_byte_binding":unbound,
        "wrong_raw_frame_or_payload":wrong_payload,"consumer_order_unconfirmed":order_uncertain,
        "duplicate_matched_source_frames":duplicate_frames,
        "serial_read_to_consumer_deadline":{"budget_ms":READ_TO_CONSUMER_BUDGET_MS,
            "on_time":on_time,"late":late,"boundary_uncertain":matches.len()-on_time-late},
        "p50_serial_read_to_native_consumer_ms":percentile(&capture,&latencies,50),
        "p95_serial_read_to_native_consumer_ms":percentile(&capture,&latencies,95),"matches":matches,
        "rolling_delivery_comparison":rolling,"rolling_delivery_unavailable_reason":rolling_status,
        "receiver_solution_completion":null,"fused_hardware_publication":null,
        "unavailable_reason":if matches.is_empty() { "No raw-frame payload and ordered consumer receipt pair" }
            else { "Receiver solution completion and fused publication require their own recordings" }}),
    )
}
