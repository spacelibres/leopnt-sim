//! Replay existing receipt bytes to recover frame boundaries and receiver fix eligibility.
use super::{codec, gnss};
use serde_json::{json, Value};
use starlink_downlink::host_receipts::{compare_captures, Capture};
use std::{io, path::Path};

#[path = "host_frame_audit/readiness.rs"]
mod readiness;
pub(super) use readiness::Policy as AttitudeReceiptPolicy;

#[derive(Clone, Copy, Debug)]
struct Frame {
    end_byte: u64,
    tick: u64,
}

impl Frame {
    fn at(capture: &Capture, end_byte: u64) -> io::Result<Self> {
        let read = capture
            .frame_receipt(end_byte)
            .ok_or_else(|| invalid("frame boundary has no verified receipt"))?;
        Ok(Self {
            end_byte,
            tick: read.tick,
        })
    }

    fn report(self) -> Value {
        json!({"source_byte_end":self.end_byte,"host_receipt_tick":self.tick.to_string()})
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn attitude_frames(capture: &Capture) -> Vec<Frame> {
    let mut decoder = codec::Decoder::default();
    let mut frames = Vec::new();
    for read in capture.reads() {
        let raw = &capture.bytes()[read.start_byte as usize..read.end_byte as usize];
        decoder.feed(raw, |end_byte, _| {
            frames.push(Frame {
                end_byte,
                tick: read.tick,
            })
        });
    }
    frames
}

fn aircraft_frames(capture: &Capture) -> Vec<Frame> {
    let axes = ["rax", "ray", "raz", "rgx", "rgy", "rgz"];
    capture
        .reads()
        .iter()
        .filter_map(|read| {
            if !read.complete_http_stream_record {
                return None;
            }
            let raw = &capture.bytes()[read.start_byte as usize..read.end_byte as usize];
            let body: Value = serde_json::from_slice(raw).ok()?;
            axes.iter()
                .all(|axis| body[*axis].as_f64().is_some_and(f64::is_finite))
                .then_some(Frame {
                    end_byte: read.end_byte,
                    tick: read.tick,
                })
        })
        .collect()
}

fn prior_frame(frames: &[Frame], interval: Option<(u64, u64)>, ready_tick: u64) -> Option<Frame> {
    let (start, end) = interval?;
    if !(start < ready_tick && ready_tick < end) {
        return None;
    }
    // Across threads, a one-tick difference has ambiguous ordering.
    let cut = frames.partition_point(|frame| frame.tick < ready_tick.saturating_sub(1));
    let frame = *frames.get(cut.checked_sub(1)?)?;
    if frame.tick <= start {
        return None;
    }
    Some(frame)
}

fn prior_report(capture: &Capture, frame: Frame, ready_tick: u64) -> Value {
    let elapsed = ready_tick - frame.tick;
    json!({"frame":frame.report(),
        "receipt_age_ms_bounds":[capture.ticks_to_ms(elapsed - 1),capture.ticks_to_ms(elapsed + 1)]})
}

fn source_frame(capture: &Capture, receipt: &Value) -> io::Result<Option<Value>> {
    receipt["source_byte_end"]
        .as_u64()
        .map(|end| Frame::at(capture, end).map(Frame::report))
        .transpose()
}

pub(super) fn audit(
    format: gnss::Format,
    gnss_path: &Path,
    attitude_path: &Path,
    aircraft_path: Option<&Path>,
    policy: Option<AttitudeReceiptPolicy>,
) -> io::Result<Value> {
    let receiver = Capture::open(gnss_path)?;
    let attitude = Capture::open(attitude_path)?;
    let aircraft = aircraft_path.map(Capture::open).transpose()?;
    if !receiver.is_serial()
        || !attitude.is_serial()
        || aircraft.as_ref().is_some_and(Capture::is_serial)
    {
        return Err(invalid(
            "expected GNSS serial, attitude serial, and optional aircraft HTTP receipts",
        ));
    }
    let attitude_interval = receiver.shared_interval(&attitude)?;
    let aircraft_interval = aircraft
        .as_ref()
        .map(|capture| receiver.shared_interval(capture))
        .transpose()?
        .flatten();
    let attitude_frames = attitude_frames(&attitude);
    let aircraft_frames = aircraft.as_ref().map(aircraft_frames).unwrap_or_default();
    let mut readiness = policy.map(|policy| {
        readiness::Audit::new(policy, &receiver, &attitude_frames, attitude_interval)
    });
    let (decoded_position_frames, fixes) = gnss::replay_receipts(&receiver, format)?;
    let mut rows = Vec::new();
    let mut waits = Vec::new();
    for event in fixes {
        let timing: Value = serde_json::from_str(&event.fix.fix_json)?;
        let tick = event.evidence_ready_tick;
        let receipts = &timing["timing"];
        let position = match format {
            gnss::Format::Nmea => &receipts["gga"],
            gnss::Format::CasicNavSol => &receipts["nav_sol"],
        };
        let date = match receipts["utc_status"].as_str() {
            Some("same_epoch_rmc_zda_anchored") => {
                source_frame(&receiver, &receipts["matched_rmc"])?
            }
            Some("same_second_zda") => source_frame(&receiver, &receipts["matched_zda"])?,
            _ => None,
        };
        let position_end = position["source_byte_end"]
            .as_u64()
            .ok_or_else(|| invalid("qualified receiver fix has no position frame receipt"))?;
        let position_frame = Frame::at(&receiver, position_end)?;
        let evidence_wait = tick
            .checked_sub(position_frame.tick)
            .ok_or_else(|| invalid("position frame follows fix evidence readiness"))?;
        waits.push(evidence_wait);
        let preceding_attitude = prior_frame(&attitude_frames, attitude_interval, tick);
        let preceding_aircraft = prior_frame(&aircraft_frames, aircraft_interval, tick);
        let mut row = json!({"sequence":event.fix.sequence,"receiver_epoch_utc":timing["utc"],
            "position_frame":position_frame.report(),"date_frame":date,
            "date_evidence_source":receipts["utc_status"],
            "rmc_date_anchor":source_frame(&receiver, &receipts["rmc_date_anchor_zda"])?,
            "eligibility_trigger":Frame::at(&receiver,event.evidence_frame_end)?.report(),
            "eligibility_trigger_message":event.evidence_message,
            "evidence_ready_host_tick":tick.to_string(),"position_to_evidence_wait_ms":receiver.ticks_to_ms(evidence_wait),
            "preceding_attitude_receipt":preceding_attitude.map(|frame| prior_report(&receiver,frame,tick)),
            "preceding_aircraft_six_axis_receipt":preceding_aircraft.map(|frame| prior_report(&receiver,frame,tick))});
        if let Some(audit) = &mut readiness {
            row["host_attitude_readiness"] = audit.assess(tick, preceding_attitude)?;
        }
        rows.push(row);
    }
    let eligible_fixes_with_attitude = rows
        .iter()
        .filter(|row| !row["preceding_attitude_receipt"].is_null())
        .count();
    let eligible_fixes_with_aircraft = rows
        .iter()
        .filter(|row| !row["preceding_aircraft_six_axis_receipt"].is_null())
        .count();
    waits.sort_unstable();
    let percentile = |percent: usize| {
        (waits.len() * percent)
            .div_ceil(100)
            .checked_sub(1)
            .map(|rank| receiver.ticks_to_ms(waits[rank]))
    };
    let mut report = json!({"schema":"leopnt.host_frame_receipt_audit/v1","provenance":"derived",
        "receiver_format":match format { gnss::Format::Nmea => "nmea", gnss::Format::CasicNavSol => "casic-nav-sol" },
        "timing_scope":"offline_receiver_eligibility_from_actual_host_receipts",
        "gnss_attitude_receipt_clock":compare_captures(&receiver,&attitude)?,
        "gnss_aircraft_receipt_clock":aircraft.as_ref().map(|capture| compare_captures(&receiver,capture)).transpose()?,
        "decoded_receiver_position_frames":decoded_position_frames,"complete_attitude_frames":attitude_frames.len(),
        "complete_aircraft_six_axis_records":aircraft.as_ref().map(|_| aircraft_frames.len()),
        "qualified_receiver_fixes":rows.len(),"eligible_fixes_with_preceding_attitude_receipt":eligible_fixes_with_attitude,
        "eligible_fixes_with_preceding_aircraft_receipt":aircraft.as_ref().map(|_| eligible_fixes_with_aircraft),
        "position_to_evidence_wait_p50_ms":percentile(50),"position_to_evidence_wait_p95_ms":percentile(95),
        "fixes":rows,"sensor_clock_alignment":null,"solver_completion":null,"hardware_publication":null,
        "unavailable_reason":"Receipt ticks and offline fix eligibility supply neither device sample times nor recorded solution delivery."});
    if let Some(audit) = readiness {
        report["host_attitude_readiness"] = audit.summary();
    }
    Ok(report)
}
