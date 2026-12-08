//! Local USB console bridge for the XW Z1 aircraft.
//!
//! The aircraft exposes a small text console over its ESP32 USB serial port
//! (`xw-drone` `spawn_console_stdin` -> `do_command`): discrete commands such
//! as `arm`, `disarm`, `stab`, `acro`, `auto`, `raw`, `ps` and `imu`.  Unlike
//! the WiFi bridge (`starlink-fly`, port 8773), the serial link carries no
//! continuous stick or throttle stream, so this bridge only sends whole lines
//! and reads the console output back.
//!
//! The Win32 port bindings are shared with the USB attitude bridge through
//! [`starlink_downlink::serial`].  Ports are enumerated once at start-up by
//! trying `COM1..=COM32`, which keeps the project free of an extra serial
//! crate.  When no port is open every endpoint answers `200` with
//! `"status":"unavailable"` and a reason, never fabricated data.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use starlink_downlink::serial;

/// Fixed host port for this bridge.  8772 is the USB attitude bridge and
/// 8773 the aircraft WiFi bridge.
const DEFAULT_PORT: u16 = 8774;
/// Default line speed; the aircraft console runs at 115200 baud.
const DEFAULT_BAUD: u32 = 115_200;
/// Highest COM index probed when enumerating ports.
const MAX_COM: u16 = 32;
/// Retained console lines (a ring buffer, like the firmware's own 200-line one).
const MAX_LINES: usize = 400;
/// Largest request body accepted (a console command line).
const MAX_BODY: usize = 4096;
/// The only pages allowed to use this bridge.
const ALLOWED_ORIGINS: [&str; 2] = ["http://127.0.0.1:8769", "http://localhost:8769"];

/// Console output buffer for one open port.
#[derive(Default)]
struct Log {
    lines: VecDeque<String>,
    /// Absolute count of lines ever received, so a `since` cursor keeps
    /// advancing even after the ring buffer drops old lines.
    total: u64,
    /// The frame still being assembled (no newline seen yet).
    partial: String,
}

impl Log {
    fn push(&mut self, line: String) {
        self.total += 1;
        self.lines.push_back(line);
        while self.lines.len() > MAX_LINES {
            self.lines.pop_front();
        }
    }
}

/// One open serial port plus its reader thread.
struct Open {
    port: String,
    baud: u32,
    file: Arc<Mutex<File>>,
    written: Arc<AtomicU64>,
    log: Arc<Mutex<Log>>,
    stop: Arc<AtomicBool>,
}

struct State {
    /// Ports found at start-up by probing `COM1..=COM32`.
    ports: Vec<String>,
    default_baud: u32,
    open: Mutex<Option<Open>>,
}

/// Probe `COM1..=COM32`, keeping the names that open cleanly.
fn enumerate_ports(baud: u32) -> Vec<String> {
    (1..=MAX_COM)
        .filter_map(|n| {
            let name = format!("COM{n}");
            serial::open(&name, baud).ok().map(|_| name)
        })
        .collect()
}

/// Continuously read the serial link and split it into lines on `\n`.
fn read_loop(file: Arc<Mutex<File>>, log: Arc<Mutex<Log>>, stop: Arc<AtomicBool>) {
    let mut buffer = [0u8; 512];
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let chunk = {
            let mut guard = match file.lock() {
                Ok(guard) => guard,
                Err(_) => return,
            };
            match guard.read(&mut buffer) {
                // A read timeout (50 ms) reports zero bytes; keep polling.
                Ok(0) => continue,
                Ok(length) => buffer[..length].to_vec(),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        };
        let mut log = match log.lock() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        log.partial.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(index) = log.partial.find('\n') {
            let frame: String = log.partial.drain(..=index).collect();
            log.push(frame.trim_end_matches(['\r', '\n']).to_string());
        }
    }
}

/// Close the currently open port, waiting briefly for its reader to stop.
fn close_open(state: &State) {
    let previous = state.open.lock().unwrap().take();
    if let Some(open) = previous {
        open.stop.store(true, Ordering::Relaxed);
        // The reader returns within one read timeout (50 ms).
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Open `name` at `baud`, replacing any previous port.
fn open_port(state: &State, name: &str, baud: u32) -> Result<(), String> {
    close_open(state);
    let file = serial::open(name, baud).map_err(|error| error.to_string())?;
    let file = Arc::new(Mutex::new(file));
    let log = Arc::new(Mutex::new(Log::default()));
    let written = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (file, log, stop) = (Arc::clone(&file), Arc::clone(&log), Arc::clone(&stop));
        std::thread::spawn(move || read_loop(file, log, stop));
    }
    state.open.lock().unwrap().replace(Open {
        port: name.to_ascii_uppercase(),
        baud,
        file,
        written,
        log,
        stop,
    });
    Ok(())
}

/// Send one console line (`text + "\n"`); returns the number of bytes written.
fn write_line(open: &Open, text: &str) -> Result<usize, String> {
    let mut guard = open.file.lock().map_err(|_| "port locked".to_string())?;
    let frame = format!("{text}\n");
    guard
        .write_all(frame.as_bytes())
        .map_err(|error| error.to_string())?;
    let _ = guard.flush();
    open.written
        .fetch_add(frame.len() as u64, Ordering::Relaxed);
    Ok(frame.len())
}

/// Slice of the ring buffer for a `since` cursor: returns the absolute `next`
/// cursor and the retained lines that follow it (oldest first).
fn log_slice(log: &Log, since: u64, limit: usize) -> (u64, Vec<String>) {
    let start = log.total.saturating_sub(log.lines.len() as u64);
    let from = since.clamp(start, log.total);
    let skip = (from - start) as usize;
    let taken: Vec<String> = log.lines.iter().skip(skip).take(limit).cloned().collect();
    (from + taken.len() as u64, taken)
}

/// Escape a string for embedding in a JSON reply.
fn json_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "\\r")
        .replace('\n', "\\n")
}

/// Parse a `{"port","baud"}` body; a missing baud falls back to `default`.
fn parse_open_body(body: &str, default: u32) -> Option<(String, u32)> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let port = value.get("port")?.as_str()?.trim().to_ascii_uppercase();
    if port.is_empty() {
        return None;
    }
    let baud = value
        .get("baud")
        .and_then(|v| v.as_u64())
        .map_or(default, |v| v as u32);
    Some((port, baud))
}

/// CORS header for a whitelisted page, or `None` when the origin is not allowed.
fn cors_header(origin: &str) -> Option<String> {
    ALLOWED_ORIGINS
        .contains(&origin)
        .then(|| format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n"))
}

fn ports_body(state: &State) -> String {
    let open = state.open.lock().unwrap();
    let mut ports = state.ports.clone();
    if let Some(open) = open.as_ref() {
        if !ports.iter().any(|p| p.eq_ignore_ascii_case(&open.port)) {
            ports.push(open.port.clone());
        }
    }
    let ports: Vec<String> = ports
        .iter()
        .map(|p| format!("\"{}\"", json_escape(p)))
        .collect();
    let connection = match open.as_ref() {
        Some(open) => format!("{{\"port\":\"{}\",\"baud\":{}}}", open.port, open.baud),
        None => "null".into(),
    };
    format!(
        "{{\"status\":\"available\",\"ports\":[{}],\"open\":{connection}}}",
        ports.join(",")
    )
}

fn status_body(state: &State) -> String {
    let open = state.open.lock().unwrap();
    match open.as_ref() {
        Some(open) => {
            let lines = open.log.lock().unwrap().total;
            format!(
                "{{\"status\":\"available\",\"open\":true,\"port\":\"{}\",\"baud\":{},\"bytes_written\":{},\"lines\":{}}}",
                open.port,
                open.baud,
                open.written.load(Ordering::Relaxed),
                lines
            )
        }
        None => "{\"status\":\"available\",\"open\":false,\"port\":null,\"baud\":null,\"bytes_written\":null,\"lines\":null}".into(),
    }
}

fn log_body(state: &State, since: u64, limit: usize) -> String {
    let open = state.open.lock().unwrap();
    let Some(open) = open.as_ref() else {
        return "{\"status\":\"unavailable\",\"open\":false,\"total\":null,\"next\":null,\"lines\":[],\"reason\":\"no serial port open\"}".into();
    };
    let log = open.log.lock().unwrap();
    let (next, lines) = log_slice(&log, since, limit);
    let mut body = format!(
        "{{\"status\":\"available\",\"open\":true,\"total\":{},\"next\":{},\"lines\":[",
        log.total, next
    );
    for (i, line) in lines.iter().enumerate() {
        if i != 0 {
            body.push(',');
        }
        body.push('"');
        body.push_str(&json_escape(line));
        body.push('"');
    }
    body.push_str("]}");
    body
}

/// Parse a `since`/`limit` pair from a `/rc/log?…` request line.
fn log_query(path: &str) -> (u64, usize) {
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut since = 0u64;
    let mut limit = MAX_LINES;
    for pair in query.split('&') {
        if let Some((key, value)) = pair.split_once('=') {
            match key {
                "since" => since = value.parse().unwrap_or(0),
                "limit" => limit = value.parse().unwrap_or(MAX_LINES).min(MAX_LINES),
                _ => {}
            }
        }
    }
    (since, limit.max(1))
}

fn json_reply(stream: &mut TcpStream, cors: &str, body: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n{body}",
        body.len(),
    )
}

fn serve(mut stream: TcpStream, state: &State) -> io::Result<()> {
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
    let body = match length.filter(|&n| n > 0 && n <= MAX_BODY) {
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
        let reply = match path {
            "/rc/open" => match parse_open_body(&body, state.default_baud) {
                Some((port, baud)) => match open_port(state, &port, baud) {
                    Ok(()) => format!(
                        "{{\"status\":\"available\",\"port\":\"{}\",\"baud\":{baud},\"reason\":null}}",
                        json_escape(&port)
                    ),
                    Err(reason) => format!(
                        "{{\"status\":\"unavailable\",\"port\":\"{}\",\"baud\":{baud},\"reason\":\"{}\"}}",
                        json_escape(&port),
                        json_escape(&reason)
                    ),
                },
                None => "{\"status\":\"bad_request\",\"port\":null,\"baud\":null,\"reason\":\"expected {port,baud}\"}".into(),
            },
            "/rc/line" => {
                let open = state.open.lock().unwrap();
                match open.as_ref() {
                    Some(open) => match write_line(open, body.trim_end_matches('\n')) {
                        Ok(written) => format!("{{\"status\":\"available\",\"written\":{written},\"reason\":null}}"),
                        Err(reason) => format!(
                            "{{\"status\":\"unavailable\",\"written\":null,\"reason\":\"{}\"}}",
                            json_escape(&reason)
                        ),
                    },
                    None => "{\"status\":\"unavailable\",\"written\":null,\"reason\":\"no serial port open\"}".into(),
                }
            }
            _ => {
                return write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"
                );
            }
        };
        return json_reply(&mut stream, &cors, &reply);
    }
    if method != "GET" {
        return Ok(());
    }
    let reply = match path {
        "/rc/ports" => ports_body(state),
        "/rc/status" => status_body(state),
        _ if path == "/rc/log" || path.starts_with("/rc/log?") => {
            let (since, limit) = log_query(path);
            log_body(state, since, limit)
        }
        _ => {
            return write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n"
            );
        }
    };
    json_reply(&mut stream, &cors, &reply)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut port = DEFAULT_PORT;
    let mut baud = DEFAULT_BAUD;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => port = args.next().ok_or("--port needs a number")?.parse()?,
            "--baud" => baud = args.next().ok_or("--baud needs a number")?.parse()?,
            _ => {
                return Err(format!("usage: starlink-rc [--port {DEFAULT_PORT}] [--baud {DEFAULT_BAUD}]")
                    .into())
            }
        }
    }
    let state = Arc::new(State {
        ports: enumerate_ports(baud),
        default_baud: baud,
        open: Mutex::new(None),
    });
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!(
        "aircraft USB console bridge listening on http://127.0.0.1:{port}  (baud {baud}, ports {:?})",
        state.ports
    );
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        use std::sync::atomic::Ordering::Relaxed;
        if active.load(Relaxed) >= 16 {
            continue;
        }
        active.fetch_add(1, Relaxed);
        let state = Arc::clone(&state);
        let active = Arc::clone(&active);
        std::thread::spawn(move || {
            let _ = serve(stream, &state);
            active.fetch_sub(1, Relaxed);
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_body_parses_port_and_default_baud() {
        assert_eq!(
            parse_open_body(r#"{"port":"com4","baud":9600}"#, 115_200),
            Some(("COM4".into(), 9600))
        );
        assert_eq!(
            parse_open_body(r#"{"port":"COM7"}"#, 115_200),
            Some(("COM7".into(), 115_200))
        );
        assert_eq!(parse_open_body(r#"{"baud":9600}"#, 115_200), None);
        assert_eq!(parse_open_body("not json", 115_200), None);
    }

    #[test]
    fn ring_buffer_drops_old_lines_but_cursor_advances() {
        let mut log = Log::default();
        for i in 0..(MAX_LINES + 25) {
            log.push(format!("line {i}"));
        }
        assert_eq!(log.lines.len(), MAX_LINES);
        assert_eq!(log.total, (MAX_LINES + 25) as u64);
        // Cursor 0 is clamped to the oldest retained line.
        let (next, lines) = log_slice(&log, 0, 4);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "line 25");
        assert_eq!(next, 29);
        // Asking past the end yields nothing new.
        let (next, lines) = log_slice(&log, log.total, 4);
        assert!(lines.is_empty());
        assert_eq!(next, log.total);
    }

    #[test]
    fn log_query_reads_since_and_limit() {
        assert_eq!(log_query("/rc/log"), (0, MAX_LINES));
        assert_eq!(log_query("/rc/log?since=12&limit=5"), (12, 5));
        assert_eq!(log_query("/rc/log?limit=100000"), (0, MAX_LINES));
        assert_eq!(log_query("/rc/log?limit=0"), (0, 1));
    }

    #[test]
    fn cors_allows_only_the_whitelisted_pages() {
        assert!(cors_header("http://127.0.0.1:8769").is_some());
        assert!(cors_header("http://localhost:8769").is_some());
        assert!(cors_header("http://evil.example").is_none());
    }

    #[test]
    fn log_body_is_honest_when_no_port_is_open() {
        let state = State {
            ports: vec!["COM4".into()],
            default_baud: DEFAULT_BAUD,
            open: Mutex::new(None),
        };
        let body = log_body(&state, 0, 10);
        assert!(body.contains("\"status\":\"unavailable\""));
        assert!(body.contains("\"lines\":[]"));
        assert!(body.contains("\"total\":null"));
        let ports = ports_body(&state);
        assert!(ports.contains("\"ports\":[\"COM4\"]"));
        assert!(ports.contains("\"open\":null"));
        let status = status_body(&state);
        assert!(status.contains("\"open\":false"));
        assert!(status.contains("\"port\":null"));
    }
}
