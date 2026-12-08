//! Local read-only bridge for the observed COM3 attitude protocol.
#[path = "starlink-attitude/broadcast.rs"]
mod broadcast;
#[path = "starlink-attitude/codec.rs"]
mod codec;
#[path = "starlink-attitude/gnss.rs"]
mod gnss;
#[path = "starlink-attitude/run_log.rs"]
mod run_log;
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
    let mut result = String::from("{\"status\":\"available\",\"samples\":[");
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
    gnss: &Mutex<gnss::State>,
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
    if let Some(day) = path.strip_prefix(broadcast::PREFIX) {
        return match archives.get(day) {
            Ok(data) => {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n", data.len())?;
                stream.write_all(&data)
            }
            Err(_) => write!(stream, "HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"),
        };
    }
    let now = tick(clock);
    let body = if path == "/gnss" {
        gnss.lock().unwrap().snapshot(now)
    } else if path == "/gnss-timing" {
        gnss.lock().unwrap().timing_snapshot(&session.to_string())
    } else {
        let state = history.lock().unwrap();
        match path {
            "/attitude" => {
                let mut out = format!("{{\"session\":\"{session}\",\"now_us\":{now},\"sample\":");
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
                format!("{{\"session\":\"{session}\",\"status\":\"unavailable\",\"samples\":null,\"reason\":\"capture_outside_history\"}}")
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
            other => return Err(format!("unknown argument: {other}").into()),
        }
    }
    let Some(device) = attitude_port else {
        return Err(
            "usage: starlink-attitude --port COM3 [--gnss COM4] [--http 8772] [--baud 115200] | --probe CAPTURE.bin"
                .into(),
        );
    };
    if gnss_port
        .as_deref()
        .is_some_and(|port| port.eq_ignore_ascii_case(&device))
    {
        return Err("expected a separate --gnss COM port".into());
    }
    let listener = TcpListener::bind(("127.0.0.1", http))?;
    let clock = Instant::now();
    let session = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let history = Arc::new(Mutex::new(History::default()));
    let shared = Arc::clone(&history);
    std::thread::spawn(move || acquire(&device, baud, &shared, clock));
    let gnss = Arc::new(Mutex::new(gnss::State::default()));
    if let Some(device) = gnss_port {
        let shared = Arc::clone(&gnss);
        std::thread::spawn(move || gnss::acquire(&device, &shared, clock));
    }
    println!("USB navigation listening on http://127.0.0.1:{http}");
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
