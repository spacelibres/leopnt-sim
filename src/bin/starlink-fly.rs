//! Local bridge for the XW Z1 aircraft's own WiFi telemetry and web control.
//!
//! The `fly` project's `web-control` program sits between the browser and the
//! aircraft: it binds `127.0.0.1:12354` on the host and relays the aircraft's
//! HTTP telemetry.  This bridge replaces that relay for the flight interface.
//! The process is itself the WiFi client: it connects to the aircraft's HTTP
//! server (default <http://192.168.4.1:12354>, firmware `xw-drone`) and
//! republishes the measured attitude on <http://127.0.0.1:8773> using the same
//! ABI as the USB attitude bridge, so the aircraft pose can be driven without
//! a 12354 relay on the host.
//!
//! Telemetry is taken from `GET /telemetry/stream` (chunked NDJSON, the
//! aircraft pushes about 65 Hz).  When that long connection is refused or
//! breaks, the bridge falls back to polling `GET /telemetry`.
//!
//! The aircraft has no GNSS, barometer or optical flow, so it can only supply
//! attitude, IMU, control output, motor duty, voltage and RSSI.  Position,
//! velocity and altitude stay unavailable.
//!
//! The bridge is read-write.  Besides republishing telemetry it forwards the
//! flight page's control requests to the aircraft's Web RC endpoints: `POST
//! /fly/rc` and `/fly/button` reach `POST /web_rc`, `POST /fly/heartbeat`
//! reaches `POST /web_rc/heartbeat`, `GET /fly/rc-status` reaches `GET
//! /web_rc/status`, and `/fly/console` reaches `POST /console/cmd` and `GET
//! /console`.  When the aircraft is offline every forwarding endpoint answers
//! `200` with `"status":"unavailable"` and a reason instead of inventing data.

#[path = "starlink-fly/imu_archive.rs"]
mod imu_archive;
#[path = "starlink-fly/imu_capture.rs"]
mod imu_capture;

use imu_capture::Transport;
use serde::Deserialize;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Default aircraft HTTP address (self-developed `xw-drone` firmware).
const DEFAULT_TARGET: &str = "http://192.168.4.1:12354";
/// Fixed host port for this bridge.  8772 is the USB attitude bridge.
const DEFAULT_PORT: u16 = 8773;
/// A quaternion older than this is not fresh enough to drive the pose.
const MAX_AGE_US: u64 = 150_000;
/// Retained sample window (µs), for rate estimation.
const HISTORY_US: u64 = 660_000_000;
/// Delay before retrying a broken telemetry stream.
const RECONNECT_MS: u64 = 1_000;
/// Delay between fallback `GET /telemetry` polls.
const POLL_MS: u64 = 200;
/// The only pages allowed to read this bridge.
const ALLOWED_ORIGINS: [&str; 2] = ["http://127.0.0.1:8769", "http://localhost:8769"];
/// Largest request body accepted from the flight page (stick, button, console).
const MAX_BODY: usize = 8192;
/// A firmware telemetry JSON frame is under 2 KiB in the XW Z1 implementation.
const MAX_TELEMETRY_BYTES: u64 = 128 * 1024;

/// One `xw-drone` telemetry object (`GET /telemetry`, `GET /telemetry/stream`).
///
/// Only the fields the flight interface consumes are named; `serde` ignores
/// the rest.  Units follow the firmware: angles are degrees, `loop` is Hz,
/// `t` is the aircraft clock in seconds, `voltage` is volts, `rssi` is dBm.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
struct Telemetry {
    roll: f32,
    pitch: f32,
    yaw: f32,
    qw: f32,
    qx: f32,
    qy: f32,
    qz: f32,
    gx: f32,
    gy: f32,
    gz: f32,
    voltage: f32,
    armed: i32,
    mode: i32,
    landed: i32,
    #[serde(rename = "loop")]
    loop_rate: f32,
    t: f32,
    rssi: i32,
    txf: u32,
    rcv: u32,
}

impl Telemetry {
    /// Body quaternion `[w, x, y, z]`, or `None` when it is not a unit rotation.
    fn quaternion(&self) -> Option<[f32; 4]> {
        let q = [self.qw, self.qx, self.qy, self.qz];
        let norm_squared: f32 = q.iter().map(|v| v * v).sum();
        (q.iter().all(|v| v.is_finite()) && (0.9..=1.1).contains(&norm_squared)).then_some(q)
    }
}

#[derive(Clone, Copy)]
struct Sample {
    tick: u64,
    quaternion: [f32; 4],
}

#[derive(Default)]
struct History {
    samples: VecDeque<Sample>,
    telemetry: Option<Telemetry>,
    /// Latest frame exactly as the firmware sent it, so `/fly/telemetry` can
    /// republish every field (attitude, IMU, battery, control, RSSI …).
    raw: Option<serde_json::Value>,
    telemetry_tick: u64,
    telemetry_transport: Option<Transport>,
    frames: u64,
    streaming: bool,
    last_error: Option<String>,
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(3))
        .build()
}

/// Store one decoded telemetry frame at the host receive time.
fn record(
    history: &Mutex<History>,
    tick: u64,
    transport: Transport,
    raw: serde_json::Value,
    telemetry: Telemetry,
) {
    let mut state = history.lock().unwrap();
    state.frames += 1;
    state.raw = Some(raw);
    state.telemetry = Some(telemetry);
    state.telemetry_tick = tick;
    state.telemetry_transport = Some(transport);
    state.last_error = None;
    let Some(quaternion) = telemetry.quaternion() else {
        return;
    };
    while state
        .samples
        .front()
        .is_some_and(|sample| tick.saturating_sub(sample.tick) > HISTORY_US)
    {
        state.samples.pop_front();
    }
    if state.samples.back().map_or(true, |sample| sample.tick < tick) {
        state.samples.push_back(Sample { tick, quaternion });
    }
}

fn note_error(history: &Mutex<History>, streaming: bool, error: String) {
    let mut state = history.lock().unwrap();
    state.streaming = streaming;
    state.last_error = Some(error);
}

fn open_stream(agent: &ureq::Agent, target: &str) -> Result<ureq::Response, String> {
    agent
        .get(&format!("{target}/telemetry/stream"))
        .call()
        .map_err(|error| error.to_string())
}

fn poll_once(agent: &ureq::Agent, target: &str) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    agent
        .get(&format!("{target}/telemetry"))
        .call()
        .map_err(|error| error.to_string())?
        .into_reader()
        .take(MAX_TELEMETRY_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|error| error.to_string())?;
    if data.len() as u64 > MAX_TELEMETRY_BYTES {
        return Err("oversize aircraft telemetry snapshot".into());
    }
    Ok(data)
}

/// Preferred source: the aircraft's chunked NDJSON stream.  Every line is one
/// `Telemetry` object; a read timeout means the aircraft stopped pushing.
fn consume_stream(
    history: &Mutex<History>,
    clock: Instant,
    response: ureq::Response,
    connection: u64,
    capture: &mut Option<imu_capture::Capture>,
) -> String {
    let mut reader = BufReader::new(response.into_reader());
    let mut line = Vec::new();
    let transport = Transport::Stream(connection);
    loop {
        line.clear();
        match reader.by_ref().take(MAX_TELEMETRY_BYTES + 1).read_until(b'\n', &mut line) {
            Ok(0) => return "telemetry stream ended".into(),
            Ok(size) => {
                let tick = imu_capture::elapsed_us(clock);
                let complete = line.ends_with(b"\n") && size as u64 <= MAX_TELEMETRY_BYTES;
                imu_capture::observe(capture, tick, Some((transport, &line, complete)));
                if size as u64 > MAX_TELEMETRY_BYTES {
                    return "oversize aircraft telemetry frame".into();
                }
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&line) {
                    if let Ok(telemetry) = serde_json::from_value::<Telemetry>(value.clone()) {
                        record(history, tick, transport, value, telemetry);
                    }
                }
            }
            Err(error) => {
                if !line.is_empty() {
                    imu_capture::observe(capture, imu_capture::elapsed_us(clock), Some((transport, &line, false)));
                }
                return error.to_string();
            }
        }
    }
}

fn acquire(
    target: String,
    history: &Mutex<History>,
    clock: Instant,
    mut capture: Option<imu_capture::Capture>,
) -> ! {
    let agent = http_agent();
    let mut connection = 0;
    loop {
        imu_capture::observe(&mut capture, imu_capture::elapsed_us(clock), None);
        match open_stream(&agent, &target) {
            Ok(response) => {
                connection += 1;
                history.lock().unwrap().streaming = true;
                let error = consume_stream(history, clock, response, connection, &mut capture);
                if capture.is_some() {
                    let now_us = imu_capture::elapsed_us(clock);
                    eprintln!("aircraft telemetry stream {connection} ended at host {now_us} us: {error}");
                }
                note_error(history, false, error);
                std::thread::sleep(Duration::from_millis(RECONNECT_MS));
            }
            Err(error) => {
                match poll_once(&agent, &target) {
                    Ok(body) => {
                        let tick = imu_capture::elapsed_us(clock);
                        imu_capture::observe(&mut capture, tick, Some((Transport::Snapshot, &body, true)));
                        let parsed = serde_json::from_slice::<serde_json::Value>(&body).and_then(|raw| {
                            serde_json::from_value::<Telemetry>(raw.clone()).map(|data| (raw, data))
                        });
                        match parsed {
                            Ok((raw, data)) => record(history, tick, Transport::Snapshot, raw, data),
                            Err(parse) => note_error(
                                history,
                                false,
                                format!("{error}; unparseable /telemetry: {parse}"),
                            ),
                        }
                    }
                    Err(poll) => note_error(history, false, format!("{error}; {poll}")),
                }
                std::thread::sleep(Duration::from_millis(POLL_MS));
            }
        }
    }
}

fn encode_sample(out: &mut String, sample: Sample) {
    let [w, x, y, z] = sample.quaternion;
    write!(out, "[{},{w},{x},{y},{z}]", sample.tick).unwrap();
}

/// `GET /fly/attitude`: same shape as the USB bridge's `/attitude`, so the
/// flight interface can swap the source without changing its pose pipeline.
fn attitude_body(state: &History, now: u64, session: u128, target: &str) -> String {
    match state
        .samples
        .back()
        .filter(|sample| now.saturating_sub(sample.tick) <= MAX_AGE_US)
    {
        Some(&sample) => {
            let mut out = format!(
                "{{\"session\":\"{session}\",\"now_us\":{now},\"provenance\":\"measured\",\"source\":\"wifi\",\"target\":\"{target}\",\"timing_scope\":\"host_http_body_read_completion\",\"sensor_acquisition_time\":null,\"sample\":"
            );
            encode_sample(&mut out, sample);
            out.push_str(",\"status\":\"available\",\"missing_inputs\":[\"gnss\",\"barometer\",\"optical_flow\"]}");
            out
        }
        None => format!(
            "{{\"session\":\"{session}\",\"now_us\":{now},\"provenance\":\"unavailable\",\"source\":\"wifi\",\"target\":\"{target}\",\"timing_scope\":\"host_http_body_read_completion\",\"sensor_acquisition_time\":null,\"sample\":null,\"status\":\"unavailable\",\"reason\":\"no_fresh_aircraft_attitude\",\"missing_inputs\":[\"gnss\",\"barometer\",\"optical_flow\"]}}"
        ),
    }
}

/// Samples counted inside the trailing second: an approximate push rate, not a
/// firmware-reported frequency.
fn rate_hz(state: &History, now: u64) -> usize {
    state
        .samples
        .iter()
        .filter(|sample| now.saturating_sub(sample.tick) <= 1_000_000)
        .count()
}

/// `GET /fly/status`: connection state plus the latest decoded measurements.
fn status_body(state: &History, now: u64, session: u128, target: &str) -> String {
    let age_ms = if state.frames == 0 {
        None
    } else {
        Some(now.saturating_sub(state.telemetry_tick) / 1000)
    };
    let error = match &state.last_error {
        Some(text) => format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")),
        None => "null".into(),
    };
    let telemetry = match state.telemetry {
        Some(t) => format!(
            "{{\"roll\":{:.4},\"pitch\":{:.4},\"yaw\":{:.4},\"voltage\":{:.2},\"armed\":{},\"mode\":{},\"landed\":{},\"loop_hz\":{:.1},\"t_s\":{:.2},\"rssi_dbm\":{},\"frames_tx\":{},\"frames_rx\":{},\"provenance\":\"measured\"}}",
            t.roll, t.pitch, t.yaw, t.voltage, t.armed, t.mode, t.landed, t.loop_rate, t.t, t.rssi, t.txf, t.rcv
        ),
        None => "null".into(),
    };
    let last_frame = match age_ms {
        Some(ms) => format!("{ms}"),
        None => "null".into(),
    };
    format!(
        "{{\"session\":\"{session}\",\"now_us\":{now},\"source\":\"wifi\",\"target\":\"{target}\",\"status\":\"{}\",\"stream\":{},\"frames\":{},\"rate_hz\":{},\"last_frame_ms\":{last_frame},\"telemetry\":{telemetry},\"position\":{{\"status\":\"unavailable\",\"reason\":\"aircraft has no GNSS, barometer or optical flow\",\"missing_inputs\":[\"gnss\",\"barometer\",\"optical_flow\"]}},\"reason\":{error}}}",
        if age_ms.is_some() { "connected" } else { "unavailable" },
        state.streaming,
        state.frames,
        rate_hz(state, now),
    )
}

/// `GET /fly/telemetry`: the latest aircraft frame exactly as the firmware
/// sent it, so a recorder can keep every exposed field (attitude, body
/// quaternion, IMU gyro, battery voltage, control state, RSSI and counters)
/// without the bridge having to enumerate them.
fn telemetry_body(state: &History, now: u64, session: u128, target: &str) -> String {
    let age_ms = if state.frames == 0 {
        None
    } else {
        Some(now.saturating_sub(state.telemetry_tick) / 1000)
    };
    match (&state.raw, age_ms) {
        (Some(raw), Some(age_ms)) => format!(
            "{{\"session\":\"{session}\",\"now_us\":{now},\"source\":\"wifi\",\"target\":\"{target}\",\"status\":\"available\",\"age_ms\":{age_ms},\"bridge_telemetry_received_us\":{},\"telemetry_transport\":{},\"telemetry\":{raw}}}",
            state.telemetry_tick, serde_json::json!(state.telemetry_transport.map(Transport::label)),
        ),
        _ => format!(
            "{{\"session\":\"{session}\",\"now_us\":{now},\"source\":\"wifi\",\"target\":\"{target}\",\"status\":\"unavailable\",\"age_ms\":null,\"bridge_telemetry_received_us\":null,\"telemetry_transport\":null,\"telemetry\":null}}"
        ),
    }
}

/// Replay the recorded body-attitude window.  Mirrors the USB bridge's
/// `/capture` contract (`src/bin/starlink-attitude.rs`) so the flight page's
/// recorder works unchanged against the WiFi source: `{"status":"available",
/// "samples":[[tick,w,x,y,z],…],"session"}` on success, else
/// `capture_outside_history`.  The window is rejected when it is reversed,
/// wider than 602 s, malformed, or not fully covered by retained samples.
fn capture_body(path: &str, state: &History, session: u128) -> String {
    let unavailable = || {
        format!(
            "{{\"session\":\"{session}\",\"timing_scope\":\"host_http_body_read_completion\",\"sensor_acquisition_time\":null,\"status\":\"unavailable\",\"samples\":null,\"reason\":\"capture_outside_history\"}}"
        )
    };
    let Some((from, through)) = path
        .strip_prefix("/fly/capture?from_us=")
        .and_then(|query| query.split_once("&through_us="))
    else {
        return unavailable();
    };
    let (Ok(from), Ok(through)) = (from.parse::<u64>(), through.parse::<u64>()) else {
        return unavailable();
    };
    if through <= from || through - from > 602_000_000 {
        return unavailable();
    }
    let Some(begin) = state.samples.iter().rposition(|sample| sample.tick <= from) else {
        return unavailable();
    };
    let Some(end) = state.samples.iter().position(|sample| sample.tick >= through) else {
        return unavailable();
    };
    let mut out = String::from("{\"status\":\"available\",\"timing_scope\":\"host_http_body_read_completion\",\"sensor_acquisition_time\":null,\"samples\":[");
    for (i, sample) in state
        .samples
        .iter()
        .skip(begin)
        .take(end - begin + 1)
        .enumerate()
    {
        if i != 0 {
            out.push(',');
        }
        encode_sample(&mut out, *sample);
    }
    write!(out, "],\"session\":\"{session}\"}}").unwrap();
    out
}

/// CORS header for a whitelisted page, or `None` when the origin is not allowed.
fn cors_header(origin: &str) -> Option<String> {
    ALLOWED_ORIGINS
        .contains(&origin)
        .then(|| format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n"))
}

/// Escape a string for embedding in a JSON reply.
fn json_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "\\r")
        .replace('\n', "\\n")
}

/// Map the flight page's stick body `{th,r,p,y}` to the firmware's
/// `{"t":1,...}`.  Axes are rounded and clamped to the firmware's −100‥100.
fn stick_body(page: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(page).ok()?;
    let number = |key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite())
    };
    let (th, r, p, y) = (number("th")?, number("r")?, number("p")?, number("y")?);
    let clamp = |v: f64| v.round().clamp(-100.0, 100.0) as i64;
    Some(format!(
        "{{\"t\":1,\"th\":{},\"r\":{},\"p\":{},\"y\":{}}}",
        clamp(th),
        clamp(r),
        clamp(p),
        clamp(y)
    ))
}

/// Map the flight page's button body `{b,s}` to the firmware's `{"t":2,...}`.
/// Out-of-range button indices are rejected so a typo cannot toggle a reserved
/// bit in the firmware's button register.
fn button_body(page: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(page).ok()?;
    let b = value.get("b").and_then(|v| v.as_i64())?;
    if !(0..16).contains(&b) {
        return None;
    }
    let s = if value.get("s").and_then(|v| v.as_i64()).unwrap_or(0) != 0 {
        1
    } else {
        0
    };
    Some(format!("{{\"t\":2,\"b\":{b},\"s\":{s}}}"))
}

/// Normalize the aircraft's `/web_rc` reply `{"s","m","arm"[,"warn"]}` into the
/// flight page's ABI.  Unknown fields stay `null`, never `0`.
fn rc_reply(firmware: &str) -> String {
    let value: serde_json::Value =
        serde_json::from_str(firmware).unwrap_or(serde_json::Value::Null);
    let mode = match value.get("m").and_then(|v| v.as_i64()) {
        Some(m) => m.to_string(),
        None => "null".into(),
    };
    let armed = match value.get("arm").and_then(|v| v.as_i64()) {
        Some(a) => a.to_string(),
        None => "null".into(),
    };
    let warn = match value.get("warn").and_then(|v| v.as_str()) {
        Some(text) => format!("\"{}\"", json_escape(text)),
        None => "null".into(),
    };
    format!("{{\"status\":\"available\",\"mode\":{mode},\"armed\":{armed},\"warn\":{warn}}}")
}

/// Reply for a control endpoint when the aircraft is offline.
fn unavailable_rc(reason: &str) -> String {
    format!(
        "{{\"status\":\"unavailable\",\"mode\":null,\"armed\":null,\"warn\":null,\"reason\":\"{}\"}}",
        json_escape(reason)
    )
}

/// Reply for a malformed stick or button body.
fn bad_request(reason: &str) -> String {
    format!(
        "{{\"status\":\"bad_request\",\"mode\":null,\"armed\":null,\"warn\":null,\"reason\":\"{}\"}}",
        json_escape(reason)
    )
}

/// Reply for a console command that could not be delivered.
fn unavailable_console(reason: &str) -> String {
    format!(
        "{{\"status\":\"unavailable\",\"ok\":null,\"reason\":\"{}\"}}",
        json_escape(reason)
    )
}

/// Stamp the aircraft's JSON reply with a `status` field, so the flight page
/// can tell a forwarded reply from an offline one.
fn with_status(firmware: &str, status: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(firmware) {
        Ok(mut value) => {
            if let Some(object) = value.as_object_mut() {
                object.insert("status".into(), serde_json::Value::String(status.into()));
            }
            value.to_string()
        }
        Err(_) => format!("{{\"status\":\"{status}\"}}"),
    }
}

/// Forward one request to the aircraft.  A `Some(body)` sends a `POST` with that
/// JSON body, a `None` sends a `GET`.  Returns the aircraft's response body,
/// including for non-2xx replies, so the caller can still surface the payload.
fn forward(
    agent: &ureq::Agent,
    path: &str,
    target: &str,
    body: Option<&str>,
) -> Result<String, String> {
    let url = format!("{target}{path}");
    let request = match body {
        Some(_) => agent.post(&url),
        None => agent.get(&url),
    };
    let result = match body {
        Some(text) => request
            .set("Content-Type", "application/json")
            .send_string(text),
        None => request.call(),
    };
    match result {
        Ok(response) => response.into_string().map_err(|error| error.to_string()),
        Err(ureq::Error::Status(_, response)) => {
            response.into_string().map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Forward a control request and normalize the aircraft reply.
fn forward_rc(agent: &ureq::Agent, path: &str, target: &str, body: Option<&str>) -> String {
    match forward(agent, path, target, body) {
        Ok(text) => rc_reply(&text),
        Err(reason) => unavailable_rc(&reason),
    }
}

fn serve(
    mut stream: TcpStream,
    history: &Mutex<History>,
    session: u128,
    target: &str,
    clock: Instant,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(&stream);
    let mut request = reader.by_ref().take((MAX_BODY + 4096) as u64);
    let mut line = String::new();
    request.read_line(&mut line)?;
    let first = line.trim_end().to_owned();
    let mut cors = String::new();
    let mut length = None;
    loop {
        line.clear();
        if request.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.trim_end().split_once(':') {
            if key.eq_ignore_ascii_case("origin") {
                let origin = value.trim();
                match cors_header(origin) {
                    Some(header) => cors = header,
                    None => return Ok(()),
                }
            }
            if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let mut parts = first.split_ascii_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let request_body = match length.filter(|&n| n > 0 && n <= MAX_BODY) {
        Some(n) => {
            let mut buffer = vec![0; n];
            reader.read_exact(&mut buffer)?;
            String::from_utf8_lossy(&buffer).into_owned()
        }
        None => String::new(),
    };
    if method == "OPTIONS" {
        return write!(
            stream,
            "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"
        );
    }
    if method == "POST" {
        let agent = http_agent();
        let reply = match path {
            "/fly/rc" => match stick_body(&request_body) {
                Some(firmware) => forward_rc(&agent, "/web_rc", target, Some(&firmware)),
                None => bad_request("invalid stick body"),
            },
            "/fly/heartbeat" => forward_rc(&agent, "/web_rc/heartbeat", target, Some("{\"t\":4}")),
            "/fly/button" => match button_body(&request_body) {
                Some(firmware) => forward_rc(&agent, "/web_rc", target, Some(&firmware)),
                None => bad_request("invalid button body"),
            },
            "/fly/console" => match forward(&agent, "/console/cmd", target, Some(&request_body)) {
                Ok(text) => with_status(&text, "available"),
                Err(reason) => unavailable_console(&reason),
            },
            _ => {
                return write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"
                );
            }
        };
        return write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n{reply}",
            reply.len(),
        );
    }
    if method != "GET" {
        return Ok(());
    }
    if path == "/fly/rc-status" {
        let agent = http_agent();
        let reply = match forward(&agent, "/web_rc/status", target, None) {
            Ok(text) => with_status(&text, "available"),
            Err(reason) => format!(
                "{{\"status\":\"unavailable\",\"voltage\":null,\"enabled\":null,\"active\":null,\"reason\":\"{}\"}}",
                json_escape(&reason)
            ),
        };
        return write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n{reply}",
            reply.len(),
        );
    }
    if path == "/fly/console" || path.starts_with("/fly/console?") {
        let agent = http_agent();
        let suffix = path
            .split_once('?')
            .map(|(_, query)| format!("?{query}"))
            .unwrap_or_default();
        let reply = match forward(&agent, &format!("/console{suffix}"), target, None) {
            Ok(text) => with_status(&text, "available"),
            Err(reason) => format!(
                "{{\"status\":\"unavailable\",\"total\":null,\"next\":null,\"has_more\":null,\"lines\":[],\"reason\":\"{}\"}}",
                json_escape(&reason)
            ),
        };
        return write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n{reply}",
            reply.len(),
        );
    }
    let now = clock.elapsed().as_micros() as u64;
    let body = {
        let state = history.lock().unwrap();
        match path {
            "/fly/attitude" => attitude_body(&state, now, session, target),
            "/fly/status" => status_body(&state, now, session, target),
            "/fly/telemetry" => telemetry_body(&state, now, session, target),
            _ if path.starts_with("/fly/capture?from_us=") => capture_body(path, &state, session),
            _ => {
                return write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"
                );
            }
        }
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n{body}",
        body.len(),
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut target = DEFAULT_TARGET.to_string();
    let mut port = DEFAULT_PORT;
    let mut args = std::env::args().skip(1);
    let mut recording = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--inspect-imu" | "--inspect-imu-capture" => {
                let path = args.next().ok_or("IMU inspection needs an input file path")?;
                if args.next().is_some() {
                    return Err(format!("usage: starlink-fly {arg} INPUT").into());
                }
                let path = std::path::Path::new(&path);
                let report = if arg == "--inspect-imu-capture" {
                    imu_archive::inspect_capture(path)?
                } else {
                    imu_archive::inspect(path)?
                };
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            "--host" | "--target" => target = args.next().ok_or("--host needs a URL")?,
            "--port" => port = args.next().ok_or("--port needs a number")?.parse()?,
            "--record-imu" => {
                let seconds = args.next().ok_or("--record-imu needs a duration in seconds")?.parse()?;
                let path = args.next().ok_or("--record-imu needs an output path")?;
                recording = Some((seconds, path));
            }
            _ => {
                return Err(format!(
                    "usage: starlink-fly [--host {DEFAULT_TARGET}] [--port {DEFAULT_PORT}] [--record-imu SECONDS CAPTURE.bin]\n       starlink-fly --inspect-imu LOG.jsonl\n       starlink-fly --inspect-imu-capture CAPTURE.bin"
                )
                .into())
            }
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let listen = listener.local_addr()?;
    let clock = Instant::now();
    let session = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let capture = recording.map(|(seconds, path)| {
        imu_capture::Capture::new(std::path::Path::new(&path), seconds, clock, session, &target)
    }).transpose()?;
    let history = Arc::new(Mutex::new(History::default()));
    let shared = Arc::clone(&history);
    let target_thread = target.clone();
    std::thread::spawn(move || acquire(target_thread, &shared, clock, capture));
    println!("aircraft WiFi bridge listening on http://{listen}  (aircraft {target})");
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        use std::sync::atomic::Ordering::Relaxed;
        if active.load(Relaxed) >= 16 {
            continue;
        }
        active.fetch_add(1, Relaxed);
        let (history, active) = (Arc::clone(&history), Arc::clone(&active));
        let target = target.clone();
        std::thread::spawn(move || {
            let _ = serve(stream, &history, session, &target, clock);
            active.fetch_sub(1, Relaxed);
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // One representative `xw-drone` /telemetry line (level attitude, unit
    // quaternion), matching web_rc.rs `telemetry_json`.
    const LINE: &str = r#"{"roll":0.0,"pitch":0.0,"yaw":12.5,"qw":1.0,"qx":0.0,"qy":0.0,"qz":0.0,"gx":0.0,"gy":0.0,"gz":0.0,"voltage":3.87,"armed":0,"mode":3,"landed":1,"loop":987.6,"t":42.5,"rssi":-58,"txf":900,"rcv":12}"#;

    fn telemetry(line: &str) -> Telemetry {
        serde_json::from_str(line).unwrap()
    }

    fn with_sample(quaternion: [f32; 4]) -> History {
        let mut state = History::default();
        state.frames = 1;
        state.telemetry = Some(telemetry(LINE));
        state.raw = Some(serde_json::from_str(LINE).unwrap());
        state.telemetry_tick = 1_000;
        state.samples.push_back(Sample { tick: 1_000, quaternion });
        state
    }

    #[test]
    fn parses_aircraft_telemetry() {
        let t = telemetry(LINE);
        assert!((t.yaw - 12.5).abs() < 1e-6);
        assert!((t.voltage - 3.87).abs() < 1e-6);
        assert_eq!(t.mode, 3);
        assert_eq!(t.rssi, -58);
        assert_eq!(t.quaternion(), Some([1.0, 0.0, 0.0, 0.0]));
    }

    #[test]
    fn missing_fields_default_and_absent_quaternion() {
        let t = telemetry(r#"{"yaw":5.0}"#);
        assert_eq!(t.roll, 0.0);
        assert_eq!(t.quaternion(), None);
    }

    #[test]
    fn rejects_non_unit_quaternion() {
        let t = telemetry(r#"{"qw":2.0,"qx":0.0,"qy":0.0,"qz":0.0}"#);
        assert_eq!(t.quaternion(), None);
    }

    #[test]
    fn attitude_unavailable_without_a_fresh_sample() {
        let body = attitude_body(&History::default(), 5_000, 7, DEFAULT_TARGET);
        assert!(body.contains("\"sample\":null"));
        assert!(body.contains("\"status\":\"unavailable\""));
        assert!(!body.contains("\"sample\":["));
    }

    #[test]
    fn attitude_respects_freshness() {
        let state = with_sample([1.0, 0.0, 0.0, 0.0]);
        let fresh = attitude_body(&state, 1_050, 7, DEFAULT_TARGET);
        assert!(fresh.contains("\"sample\":[1000,1,0,0,0]"));
        assert!(fresh.contains("\"status\":\"available\""));
        assert!(fresh.contains("\"timing_scope\":\"host_http_body_read_completion\""));
        assert!(fresh.contains("\"sensor_acquisition_time\":null"));
        let stale = attitude_body(&state, 1_000 + MAX_AGE_US + 1, 7, DEFAULT_TARGET);
        assert!(stale.contains("\"sample\":null"));
        assert!(stale.contains("\"status\":\"unavailable\""));
    }

    #[test]
    fn status_reports_telemetry_and_missing_position() {
        let state = with_sample([1.0, 0.0, 0.0, 0.0]);
        let body = status_body(&state, 1_050, 7, DEFAULT_TARGET);
        assert!(body.contains("\"status\":\"connected\""));
        assert!(body.contains("\"roll\":0.0000"));
        assert!(body.contains("\"provenance\":\"measured\""));
        assert!(body.contains("\"status\":\"unavailable\""));
        assert!(body.contains("\"gnss\""));
    }

    #[test]
    fn telemetry_passthrough_keeps_unparsed_fields() {
        let mut state = with_sample([1.0, 0.0, 0.0, 0.0]);
        state.telemetry_transport = Some(Transport::Stream(1));
        let body = telemetry_body(&state, 1_050, 7, DEFAULT_TARGET);
        assert!(body.contains("\"session\":\"7\""));
        assert!(body.contains("\"bridge_telemetry_received_us\":1000"));
        assert!(body.contains("\"telemetry_transport\":\"firmware_http_stream\""));
        assert!(body.contains("\"status\":\"available\""));
        assert!(body.contains("\"age_ms\":0"));
        // Fields the typed struct keeps, plus the IMU gyro the raw frame carries.
        assert!(body.contains("\"voltage\":3.87"));
        assert!(body.contains("\"gx\":0.0"));
        assert!(body.contains("\"gy\":0.0"));
        assert!(body.contains("\"gz\":0.0"));
        assert!(body.contains("\"rssi\":-58"));
        let empty = telemetry_body(&History::default(), 1_050, 7, DEFAULT_TARGET);
        assert!(empty.contains("\"telemetry\":null"));
        assert!(empty.contains("\"bridge_telemetry_received_us\":null"));
    }

    #[test]
    fn stick_body_maps_and_clamps_axes() {
        assert_eq!(
            stick_body(r#"{"th":-100,"r":0,"p":12,"y":-45}"#).unwrap(),
            r#"{"t":1,"th":-100,"r":0,"p":12,"y":-45}"#
        );
        // Values outside the firmware range are clamped, not forwarded raw.
        assert_eq!(
            stick_body(r#"{"th":250,"r":-250,"p":30.6,"y":0}"#).unwrap(),
            r#"{"t":1,"th":100,"r":-100,"p":31,"y":0}"#
        );
        // A missing axis is a malformed body, not a silent zero.
        assert_eq!(stick_body(r#"{"th":0,"r":0,"p":0}"#), None);
        assert_eq!(stick_body("not json"), None);
    }

    #[test]
    fn button_body_rejects_reserved_indices() {
        assert_eq!(
            button_body(r#"{"b":2,"s":1}"#).unwrap(),
            r#"{"t":2,"b":2,"s":1}"#
        );
        assert_eq!(button_body(r#"{"b":0}"#).unwrap(), r#"{"t":2,"b":0,"s":0}"#);
        assert_eq!(button_body(r#"{"b":16,"s":0}"#), None);
        assert_eq!(button_body(r#"{"s":0}"#), None);
    }

    #[test]
    fn rc_reply_normalizes_and_keeps_unknown_null() {
        let ok = rc_reply(r#"{"s":"ok","m":2,"arm":1}"#);
        assert!(ok.contains("\"status\":\"available\""));
        assert!(ok.contains("\"mode\":2"));
        assert!(ok.contains("\"armed\":1"));
        assert!(ok.contains("\"warn\":null"));
        let warned = rc_reply(r#"{"s":"ok","m":3,"arm":0,"warn":"油门过高"}"#);
        assert!(warned.contains("\"warn\":\"油门过高\""));
        // An unparseable reply must not fabricate a mode or armed flag.
        let broken = rc_reply("garbage");
        assert!(broken.contains("\"mode\":null"));
        assert!(broken.contains("\"armed\":null"));
    }

    #[test]
    fn offline_and_bad_request_replies_are_honest() {
        let offline = unavailable_rc("connection refused");
        assert!(offline.contains("\"status\":\"unavailable\""));
        assert!(offline.contains("\"mode\":null"));
        assert!(offline.contains("connection refused"));
        let bad = bad_request("invalid stick body");
        assert!(bad.contains("\"status\":\"bad_request\""));
        assert!(bad.contains("\"armed\":null"));
    }

    #[test]
    fn cors_allows_only_the_whitelisted_pages() {
        assert!(cors_header("http://127.0.0.1:8769").is_some());
        assert!(cors_header("http://localhost:8769").is_some());
        assert!(cors_header("http://evil.example").is_none());
    }

    #[test]
    fn status_stamp_marks_forwarded_payloads() {
        let stamped = with_status(r#"{"voltage":3.87,"enabled":true}"#, "available");
        assert!(stamped.contains("\"status\":\"available\""));
        assert!(stamped.contains("\"voltage\":3.87"));
        assert!(with_status("garbage", "available").contains("\"status\":\"available\""));
    }

    #[test]
    fn capture_replays_recorded_window() {
        let mut state = History::default();
        for tick in [1_000u64, 1_050, 1_100, 1_150, 1_200] {
            state.samples.push_back(Sample {
                tick,
                quaternion: [1.0, 0.0, 0.0, 0.0],
            });
        }
        let body = capture_body("/fly/capture?from_us=1050&through_us=1150", &state, 9);
        assert!(body.contains("\"status\":\"available\""));
        assert!(body.contains(
            "\"samples\":[[1050,1,0,0,0],[1100,1,0,0,0],[1150,1,0,0,0]]"
        ));
        assert!(body.contains("\"session\":\"9\""));
        assert!(body.contains("\"timing_scope\":\"host_http_body_read_completion\""));
    }

    #[test]
    fn capture_outside_history_is_unavailable() {
        let empty = capture_body("/fly/capture?from_us=1000&through_us=2000", &History::default(), 9);
        assert!(empty.contains("\"status\":\"unavailable\""));
        assert!(empty.contains("\"samples\":null"));
        assert!(empty.contains("capture_outside_history"));
        let state = with_sample([1.0, 0.0, 0.0, 0.0]);
        for path in [
            // Reversed window.
            "/fly/capture?from_us=2000&through_us=1000",
            // Wider than the retained 602 s window.
            "/fly/capture?from_us=0&through_us=602000001",
            // A window the retained samples do not span.
            "/fly/capture?from_us=500000&through_us=501000",
            // Malformed.
            "/fly/capture?from_us=&through_us=1000",
            "/fly/capture?from_us=1000",
            "/fly/capture",
        ] {
            assert!(
                capture_body(path, &state, 9).contains("capture_outside_history"),
                "expected unavailable for {path}"
            );
        }
    }
}
