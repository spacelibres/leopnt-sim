//! Local read-only bridge and recorder for attached serial navigation devices.
#[path = "starlink-attitude/attitude_capture.rs"]
mod attitude_capture;
#[path = "starlink-attitude/attitude_transports.rs"]
mod attitude_transports;
#[path = "starlink-attitude/broadcast.rs"]
mod broadcast;
#[path = "starlink-attitude/codec.rs"]
mod codec;
#[path = "starlink-attitude/gnss.rs"]
mod gnss;
#[path = "starlink-attitude/gnss_consumer.rs"]
mod gnss_consumer;
#[path = "starlink-attitude/gnss_stream.rs"]
mod gnss_stream;
#[path = "starlink-attitude/host_frame_audit.rs"]
mod host_frame_audit;
#[path = "starlink-attitude/nav_sol_publication.rs"]
mod nav_sol_publication;
#[path = "starlink-attitude/imu_calibration.rs"]
mod imu_calibration;
#[path = "starlink-attitude/imu_fifo.rs"]
mod imu_fifo;
#[path = "starlink-attitude/imu_replay.rs"]
mod imu_replay;
#[path = "starlink-attitude/imu_serial.rs"]
mod imu_serial;
#[path = "starlink-attitude/run_log.rs"]
mod run_log;
#[path = "starlink-attitude/serial_record.rs"]
mod serial_record;
// The Win32 serial port bindings live in the library so the USB console bridge
// (`starlink-rc`) shares them; re-export here so `super::serial::open` still
// resolves inside the modules above.
pub(crate) use starlink_downlink::serial;

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_AGE_US: u64 = 150_000;
const HISTORY_US: u64 = 660_000_000;

#[derive(Clone, Copy)]
struct Sample {
    tick: u64,
    quaternion: [f32; 4],
}

#[derive(Default)]
struct History {
    samples: VecDeque<Sample>,
    ready: bool,
}

fn tick(clock: Instant) -> u64 {
    clock.elapsed().as_micros() as u64
}

fn acquire(port: &str, baud: u32, history: &Mutex<History>, clock: Instant) -> ! {
    loop {
        match serial::open(port, baud) {
            Ok(mut file) => {
                let mut decoder = codec::Decoder::default();
                let mut buffer = [0; 1024];
                loop {
                    match file.read(&mut buffer) {
                        Ok(0) => continue,
                        Ok(length) => {
                            let received = tick(clock);
                            // A read can coalesce packets. Only its last quaternion has
                            // a distinct host receive timestamp within this batch.
                            if let Some(quaternion) = decoder.push(&buffer[..length]).pop() {
                                let mut state = history.lock().unwrap();
                                state.ready = true;
                                while state
                                    .samples
                                    .front()
                                    .is_some_and(|s| received.saturating_sub(s.tick) > HISTORY_US)
                                {
                                    state.samples.pop_front();
                                }
                                if state.samples.back().map_or(true, |s| s.tick < received) {
                                    state.samples.push_back(Sample {
                                        tick: received,
                                        quaternion,
                                    });
                                }
                            }
                        }
                        Err(error) => {
                            eprintln!("{port}: {error}");
                            break;
                        }
                    }
                }
            }
            Err(error) => eprintln!("{port}: {error}"),
        }
        *history.lock().unwrap() = History::default();
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn encode_sample(out: &mut String, sample: Sample) {
    let [w, x, y, z] = sample.quaternion;
    write!(out, "[{},{w},{x},{y},{z}]", sample.tick).unwrap();
}

fn capture(path: &str, state: &History) -> Option<String> {
    let (from, through) = path
        .strip_prefix("/capture?from_us=")?
        .split_once("&through_us=")?;
    let from: u64 = from.parse().ok()?;
    let through: u64 = through.parse().ok()?;
    if through <= from || through - from > 602_000_000 || !state.ready {
        return None;
    }
    let begin = state
        .samples
        .iter()
        .rposition(|sample| sample.tick <= from)?;
    let end = state
        .samples
        .iter()
        .position(|sample| sample.tick >= through)?;
    let mut result = String::from("{\"status\":\"available\",\"timing_scope\":\"host_serial_read_completion\",\"sensor_acquisition_time\":null,\"samples\":[");
    for (i, &sample) in state.samples.range(begin..=end).enumerate() {
        if i != 0 {
            result.push(',');
        }
        encode_sample(&mut result, sample);
    }
    result.push_str("]}");
    Some(result)
}

fn response(
    mut stream: TcpStream,
    history: &Mutex<History>,
    gnss: &gnss::Feed,
    archives: &broadcast::Store,
    logs: &run_log::Store,
    clock: Instant,
    session: u128,
) -> io::Result<()> {
    const ALLOWED_ORIGINS: [&str; 2] = ["http://127.0.0.1:8769", "http://localhost:8769"];
    stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(&stream);
    let mut request = reader.by_ref().take(4096);
    let mut line = String::new();
    request.read_line(&mut line)?;
    let first = line.trim_end().to_owned();
    let mut cors = String::new();
    let mut length = None;
    let mut text_body = false;
    let mut last_event_id = None;
    loop {
        line.clear();
        if request.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.trim_end().split_once(':') {
            if key.eq_ignore_ascii_case("origin") {
                let origin = value.trim();
                if !ALLOWED_ORIGINS.contains(&origin) {
                    return Ok(());
                }
                cors = format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n");
            }
            if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
            if key.eq_ignore_ascii_case("content-type") {
                text_body = value.trim().split(';').next() == Some("text/plain");
            }
            if key.eq_ignore_ascii_case("last-event-id") {
                last_event_id = Some(value.trim().to_owned());
            }
        }
    }
    let mut parts = first.split_ascii_whitespace();
    let method = parts.next();
    let path = parts.next().unwrap_or_default();
    if let (Some("POST"), Some(id)) = (method, path.strip_prefix(run_log::PREFIX)) {
        let status = if cors.is_empty() {
            "403 Forbidden"
        } else if let Some(length) =
            length.filter(|&n| text_body && n > 0 && n <= run_log::MAX_BODY)
        {
            let mut body = vec![0; length];
            reader.read_exact(&mut body)?;
            match logs.append(id, &body) {
                Ok(()) => "204 No Content",
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData
                    ) =>
                {
                    "400 Bad Request"
                }
                Err(error) => {
                    eprintln!("GNSS run log: {error}");
                    "503 Service Unavailable"
                }
            }
        } else {
            "400 Bad Request"
        };
        return write!(
            stream,
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"
        );
    }
    if method != Some("GET") {
        return Ok(());
    }
    let fix_cursor = path.strip_prefix("/gnss-fixes?after=");
    if path == "/gnss-fixes" || fix_cursor.is_some() {
        let cursor = last_event_id.as_deref().or(fix_cursor);
        return gnss_stream::serve(stream, gnss, clock, session, &cors, cursor);
    }
    if let Some(day) = path.strip_prefix(broadcast::PREFIX) {
        return match archives.get(day) {
            Ok(data) => {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n", data.len())?;
                stream.write_all(&data)
            }
            Err(_) => write!(stream, "HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"),
        };
    }
    let body = if path == "/gnss" {
        let state = gnss.state.lock().unwrap();
        state.snapshot(tick(clock), session)
    } else if path == "/gnss-timing" {
        gnss.state
            .lock()
            .unwrap()
            .timing_snapshot(&session.to_string())
    } else {
        let state = history.lock().unwrap();
        let now = tick(clock);
        match path {
            "/attitude" => {
                let mut out = format!("{{\"session\":\"{session}\",\"now_us\":{now},\"timing_scope\":\"host_serial_read_completion\",\"sensor_acquisition_time\":null,\"sample\":");
                match state.samples.back().filter(|s| now.saturating_sub(s.tick) <= MAX_AGE_US) {
                    Some(&sample) => {
                        encode_sample(&mut out, sample);
                        out.push_str(",\"status\":\"available\"}");
                    }
                    None => out.push_str("null,\"status\":\"unavailable\",\"reason\":\"no_fresh_valid_quaternion\"}"),
                }
                out
            }
            _ => capture(path, &state).map(|mut out| {
                out.pop();
                write!(out, ",\"session\":\"{session}\"}}").unwrap();
                out
            }).unwrap_or_else(|| {
                format!("{{\"session\":\"{session}\",\"timing_scope\":\"host_serial_read_completion\",\"sensor_acquisition_time\":null,\"status\":\"unavailable\",\"samples\":null,\"reason\":\"capture_outside_history\"}}")
            }),
        }
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n{body}",
        body.len(),
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [flag, plan, fit, holdout] = args.as_slice() {
        use std::path::Path;
        let run: Option<fn(&Path, &Path, &Path) -> io::Result<serde_json::Value>> =
            match flag.as_str() {
                "--calibrate-imu" => Some(imu_calibration::inspect),
                "--prepare-imu-replay" => Some(imu_replay::prepare),
                _ => None,
            };
        if let Some(run) = run {
            let report = run(Path::new(plan), Path::new(fit), Path::new(holdout))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
    }
    if let [flag, port, periods, trace] = args.as_slice() {
        let measure: Option<fn(u16, u32, &std::path::Path) -> io::Result<serde_json::Value>> =
            match flag.as_str() {
                "--measure-gnss-consumer" => Some(gnss_consumer::measure),
                "--measure-gnss-stream" => Some(gnss_consumer::measure_stream),
                _ => None,
            };
        if let Some(measure) = measure {
            let report = measure(port.parse()?, periods.parse()?, std::path::Path::new(trace))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
    }
    if let [flag, path] = args.as_slice() {
        if matches!(flag.as_str(), "--inspect-attitude" | "--inspect-imu-serial") {
            let report = attitude_capture::inspect(
                std::path::Path::new(path),
                flag == "--inspect-imu-serial",
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        if flag == "--probe-gnss" {
            let report = starlink_downlink::gnss_serial::inspect(&std::fs::read(path)?);
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
    }
    if let [flag, format, gnss_path, attitude_path, rest @ ..] = args.as_slice() {
        if flag == "--audit-host-frames" {
            let format = match format.as_str() {
                "nmea" => gnss::Format::Nmea,
                "casic-nav-sol" => gnss::Format::CasicNavSol,
                _ => return Err("expected GNSS format nmea or casic-nav-sol".into()),
            };
            let (recordings, policy) = match rest {
                [recordings @ .., option, separation, wait] if option == "--attitude-receipt-policy" && recordings.len() <= 1 => (
                    recordings,
                    Some(host_frame_audit::AttitudeReceiptPolicy {
                        max_separation_ms: separation.parse()?,
                        max_wait_ms: wait.parse()?,
                    }),
                ),
                recordings if recordings.len() <= 1 => (recordings, None),
                _ => return Err("expected optional AIRCRAFT.bin and --attitude-receipt-policy MAX_SEPARATION_MS MAX_WAIT_MS".into()),
            };
            let report = host_frame_audit::audit(format, std::path::Path::new(gnss_path),
                std::path::Path::new(attitude_path), recordings.first().map(std::path::Path::new), policy)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
    }
    if let [flag, source, destination] = args.as_slice() {
        if flag == "--audit-attitude-transports" {
            let report = attitude_transports::audit(std::path::Path::new(source), std::path::Path::new(destination))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        if flag == "--audit-nav-sol-publication" {
            let report = nav_sol_publication::audit(std::path::Path::new(source), std::path::Path::new(destination))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        if flag == "--audit-host-receipts" {
            let report = starlink_downlink::host_receipts::compare(
                std::path::Path::new(source), std::path::Path::new(destination),
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        if flag == "--audit-gnss-browser-cadence" {
            let report =
                gnss_consumer::audit_browser(std::path::Path::new(source), destination.parse()?)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        if flag == "--export-gnss-obs" {
            let capture = std::fs::read(source)?;
            let result = starlink_downlink::gnss_serial::export_rinex(&capture);
            if let Some(observation) = result.observation {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(destination)?;
                if let Err(error) = file
                    .write_all(observation.as_bytes())
                    .and_then(|()| file.sync_all())
                {
                    drop(file);
                    std::fs::remove_file(destination).map_err(|cleanup| {
                        format!("OBS write failed ({error}); could not remove {destination} ({cleanup})")
                    })?;
                    return Err(error.into());
                }
            }
            println!("{}", serde_json::to_string_pretty(&result.audit)?);
            return Ok(());
        }
    }
    if let [flag, port, baud, duration, path] = args.as_slice() {
        if flag == "--record-serial" || flag == "--record-gnss" {
            let report = serial_record::record(
                port,
                baud.parse()?,
                Duration::from_secs(duration.parse()?),
                std::path::Path::new(path),
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
    }
    if let [flag, path] = args.as_slice() {
        if flag == "--probe" {
            let samples = codec::Decoder::default().push(&std::fs::read(path)?);
            println!(
                "valid_quaternions={} first_wxyz={:?}",
                samples.len(),
                samples.first()
            );
            if samples.is_empty() {
                return Err("capture has no valid quaternion".into());
            }
            return Ok(());
        }
    }
    let mut attitude_port: Option<String> = None;
    let mut gnss_port: Option<String> = None;
    let mut http: u16 = 8772;
    let mut baud: u32 = 115_200;
    let mut gnss_baud = 9_600;
    let mut gnss_format = gnss::Format::default();
    let mut gnss_capture = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--port" if index + 1 < args.len() => {
                attitude_port = Some(args[index + 1].clone());
                index += 2;
            }
            "--gnss" if index + 1 < args.len() => {
                gnss_port = Some(args[index + 1].clone());
                index += 2;
            }
            // Windows hosts run one bridge per serial device, so a second
            // instance needs its own HTTP port.
            "--http" if index + 1 < args.len() => {
                http = args[index + 1].parse()?;
                index += 2;
            }
            // Line speed of the attitude port only; the aircraft's own serial
            // link may not run at the module's 115200.
            "--baud" if index + 1 < args.len() => {
                baud = args[index + 1].parse()?;
                index += 2;
            }
            "--gnss-baud" if index + 1 < args.len() => {
                gnss_baud = args[index + 1].parse::<std::num::NonZeroU32>()?.get();
                index += 2;
            }
            "--gnss-format" if index + 1 < args.len() => {
                gnss_format = match args[index + 1].as_str() {
                    "nmea" => gnss::Format::Nmea,
                    "casic-nav-sol" => gnss::Format::CasicNavSol,
                    other => return Err(format!("unknown GNSS format: {other}").into()),
                };
                index += 2;
            }
            "--record-gnss-live" if index + 2 < args.len() => {
                let seconds = args[index + 1].parse::<std::num::NonZeroU64>()?.get();
                gnss_capture = Some((Duration::from_secs(seconds), std::path::PathBuf::from(&args[index + 2])));
                index += 3;
            }
            other => return Err(format!("unknown argument: {other}").into()),
        }
    }
    if attitude_port.is_none() && gnss_port.is_none() {
        return Err(concat!(
            "usage: starlink-attitude --port COM3 [--gnss COM4] [--gnss-baud 9600] [--http 8772] [--baud 115200]\n",
            "       starlink-attitude --gnss COM3 [--gnss-format nmea|casic-nav-sol] [--gnss-baud 9600] [--http 8772]\n",
            "       starlink-attitude --probe CAPTURE.bin\n",
            "       starlink-attitude --inspect-attitude CAPTURE.bin\n",
            "       starlink-attitude --inspect-imu-serial CAPTURE.bin\n",
            "       starlink-attitude --audit-gnss-browser-cadence TRACE.json CALLBACK_BOUND_MS\n",
            "       starlink-attitude --calibrate-imu PLAN.json FIT.bin HOLDOUT.bin\n",
            "       starlink-attitude --prepare-imu-replay TIMING.json CALIBRATION.json CAPTURE.bin\n",
            "       starlink-attitude --probe-gnss CAPTURE.bin\n",
            "       starlink-attitude --audit-host-receipts FIRST.bin SECOND.bin\n",
            "       starlink-attitude --audit-nav-sol-publication CAPTURE.bin CONSUMER.jsonl\n",
            "       starlink-attitude --audit-host-frames nmea|casic-nav-sol GNSS.bin ATTITUDE.bin [AIRCRAFT.bin] [--attitude-receipt-policy MAX_SEPARATION_MS MAX_WAIT_MS]\n",
            "       starlink-attitude --audit-attitude-transports ATTITUDE.bin AIRCRAFT.bin\n",
            "       starlink-attitude --export-gnss-obs CAPTURE.bin OUTPUT.obs\n",
            "       starlink-attitude --record-serial COM_PORT BAUD SECONDS CAPTURE.bin\n",
            "       starlink-attitude --gnss COM_PORT --record-gnss-live SECONDS CAPTURE.bin\n",
            "       starlink-attitude --measure-gnss-consumer HTTP_PORT PERIOD_COUNT TRACE.jsonl\n",
            "       starlink-attitude --measure-gnss-stream HTTP_PORT PERIOD_COUNT TRACE.jsonl"
        )
        .into());
    }
    if gnss_port
        .as_deref()
        .zip(attitude_port.as_deref())
        .is_some_and(|(gnss, attitude)| gnss.eq_ignore_ascii_case(attitude))
    {
        return Err("expected a separate --gnss COM port".into());
    }
    if let Some((_, path)) = &gnss_capture {
        if gnss_port.is_none() {
            return Err("--record-gnss-live requires --gnss".into());
        }
        if path.try_exists()? || serial_record::receipts_path(path).try_exists()? {
            return Err("GNSS capture or receipt log already exists".into());
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", http))?;
    let clock = Instant::now();
    let session = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let history = Arc::new(Mutex::new(History::default()));
    if let Some(device) = attitude_port {
        let shared = Arc::clone(&history);
        std::thread::spawn(move || acquire(&device, baud, &shared, clock));
    }
    let gnss = Arc::new(gnss::Feed::default());
    if let Some(device) = gnss_port {
        let shared = Arc::clone(&gnss);
        std::thread::spawn(move || gnss::acquire(&device, gnss_baud, gnss_format, &shared, clock, gnss_capture));
    }
    println!(
        "USB navigation listening on http://{}",
        listener.local_addr()?
    );
    let archives = Arc::new(broadcast::Store::default());
    let logs = Arc::new(run_log::Store::new(
        std::env::current_dir()?.join("logs").join("gnss-5hz"),
    ));
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        use std::sync::atomic::Ordering::Relaxed;
        if active.load(Relaxed) >= 16 {
            continue;
        }
        active.fetch_add(1, Relaxed);
        let (history, gnss, archives, logs, active) = (
            Arc::clone(&history),
            Arc::clone(&gnss),
            Arc::clone(&archives),
            Arc::clone(&logs),
            Arc::clone(&active),
        );
        std::thread::spawn(move || {
            let _ = response(stream, &history, &gnss, &archives, &logs, clock, session);
            active.fetch_sub(1, Relaxed);
        });
    }
    Ok(())
}
