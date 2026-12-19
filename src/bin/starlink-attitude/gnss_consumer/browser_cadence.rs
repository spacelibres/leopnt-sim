//! Re-audit previously recorded browser GNSS callback traces.

use serde::Deserialize;
use serde_json::{json, Value};
use starlink_downlink::{bits::sha256_hex, ephemeris::ocm::Epoch, navigation::cadence};
use std::{fs, io, path::Path};

#[derive(Deserialize)]
struct Trace {
    summary: Summary,
    push: Vec<Callback>,
    poll: Vec<Callback>,
}

#[derive(Deserialize)]
struct Summary {
    schema: String,
    window_ms: u32,
    planned_windows: u32,
    bridge_session: String,
}

#[derive(Deserialize)]
struct Callback {
    consumer_ms: Option<f64>,
    source_epoch_utc: Option<String>,
    usable: Option<bool>,
    bridge_session: Option<String>,
}

pub(crate) fn audit_browser(path: &Path, timestamp_bound_ms: f64) -> io::Result<Value> {
    let invalid = |reason| io::Error::new(io::ErrorKind::InvalidData, reason);
    if cadence::receipt_bounds_ns(0.0, timestamp_bound_ms).is_none() {
        return Err(invalid("invalid declared callback timestamp bound"));
    }
    let bytes = fs::read(path)?;
    let trace: Trace =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
    if trace.summary.schema != "leopnt.gnss-browser-push-vs-snapshot/v1"
        || trace.summary.window_ms != 200
        || trace.summary.planned_windows == 0
        || trace.summary.bridge_session.is_empty()
    {
        return Err(invalid("unsupported GNSS browser callback trace"));
    }
    let planned_end =
        u64::from(trace.summary.window_ms) * u64::from(trace.summary.planned_windows) * 1_000_000;
    let read = |callbacks| {
        audit_callbacks(
            callbacks,
            &trace.summary.bridge_session,
            planned_end,
            timestamp_bound_ms,
        )
    };
    Ok(json!({
        "schema":"leopnt.gnss-browser-rolling-cadence/v1", "source_sha256":sha256_hex(&bytes),
        "timing_scope":"recorded_gnss_fix_callbacks_on_one_browser_clock",
        "callback_timestamp_bound_ms":timestamp_bound_ms,
        "planned_span_ns":planned_end,"push":read(&trace.push)?,"snapshot":read(&trace.poll)?,
        "receiver_solution_completed_us":null,"hardware_publication":null,
    }))
}

fn audit_callbacks(
    callbacks: &[Callback],
    session: &str,
    planned_end: u64,
    bound_ms: f64,
) -> io::Result<Value> {
    let mut bounds = Vec::new();
    let mut previous_time = 0.0;
    let mut observed_through = 0;
    let mut newest_utc = None;
    for callback in callbacks {
        let Some(time) = callback.consumer_ms else {
            continue;
        };
        let Some(range) =
            cadence::receipt_bounds_ns(time, bound_ms).filter(|_| time >= previous_time)
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "browser callbacks must have monotonic finite timestamps",
            ));
        };
        previous_time = time;
        observed_through = observed_through.max(range[0]).min(planned_end);
        if callback.usable != Some(true)
            || callback.bridge_session.as_deref() != Some(session)
            || range[0] >= planned_end
        {
            continue;
        }
        let Some(epoch) = callback
            .source_epoch_utc
            .as_deref()
            .and_then(|utc| Epoch::parse_utc(utc).ok())
        else {
            continue;
        };
        if newest_utc
            .as_ref()
            .is_some_and(|last| epoch.canonical_utc <= *last)
        {
            continue;
        }
        newest_utc = Some(epoch.canonical_utc);
        bounds.push(range);
    }
    let coverage = cadence::coverage([0, observed_through], 200_000_000, bounds.iter().copied());
    Ok(
        json!({"fresh_callbacks":bounds.len(),"observed_through_ns":observed_through,
        "observed_through_planned_end":observed_through == planned_end,"rolling_consumer_cadence":coverage}),
    )
}
