//! Loopback transport verification over an existing hardware capture.
use super::{replay_receipts, CasicInput, Feed, Format, Receipt, ReceivedFix};
use crate::{broadcast, response, run_log, tick, History};
use serde_json::{json, Value};
use starlink_downlink::host_receipts::Capture;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const FIX_COUNT: usize = 50;
const PAUSE: Duration = Duration::from_millis(2400);

struct Observation {
    envelope: Value,
    received_us: u64,
}

fn receive(
    address: SocketAddr,
    clock: Instant,
    connected: mpsc::Sender<()>,
    paused: bool,
) -> Vec<Observation> {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(6)))
        .unwrap();
    stream
        .write_all(
            b"GET /gnss-fixes HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n",
        )
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200 "), "{line}");
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line.trim().is_empty() {
            break;
        }
    }
    let mut kind = String::new();
    let mut id = String::new();
    let mut data = String::new();
    let mut observations = Vec::new();
    let mut ready = false;
    while observations.len() < FIX_COUNT {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0, "SSE stream ended");
        let text = line.trim_end_matches(['\r', '\n']);
        if let Some(value) = text.strip_prefix("event: ") {
            kind = value.to_owned();
        } else if let Some(value) = text.strip_prefix("id: ") {
            id = value.to_owned();
        } else if let Some(value) = text.strip_prefix("data: ") {
            data = value.to_owned();
        } else if text.is_empty() {
            let received_us = tick(clock);
            match kind.as_str() {
                "ready" => {
                    assert!(!ready);
                    ready = true;
                    connected.send(()).unwrap();
                }
                "fix" => {
                    assert!(ready);
                    let envelope: Value = serde_json::from_str(&data).unwrap();
                    assert_eq!(
                        id,
                        format!(
                            "{}:{}",
                            envelope["session"].as_str().unwrap(),
                            envelope["sequence"]
                        )
                    );
                    observations.push(Observation {
                        envelope,
                        received_us,
                    });
                    if paused && observations.len() == FIX_COUNT / 3 {
                        std::thread::sleep(PAUSE);
                    }
                }
                "gap" => panic!("unexpected SSE gap: {data}"),
                _ => {}
            }
            kind.clear();
            id.clear();
            data.clear();
        }
    }
    observations
}

fn p95(mut values: Vec<u64>) -> u64 {
    let index = (values.len() * 95).div_ceil(100) - 1;
    *values.select_nth_unstable(index).1
}

fn summarize(observations: &[Observation], archive: &[(u64, Value)], paused: bool) -> Value {
    let mut delays = Vec::new();
    let mut send_delays = Vec::new();
    let mut gaps = Vec::new();
    let mut late = 0;
    for (i, observation) in observations.iter().enumerate() {
        let packet = &observation.envelope;
        let fix = &packet["fix"];
        let (end, original) = &archive[i];
        assert_eq!(packet["sequence"], (i + 1) as u64);
        assert_eq!(fix["timing"]["nav_sol"]["source_byte_end"], *end);
        assert_eq!(fix["utc"], original["utc"]);
        assert_eq!(fix["position_ecef_m"], original["position_ecef_m"]);
        assert_eq!(
            fix["receiver_position_quality"],
            original["receiver_position_quality"]
        );
        let read = fix["timing"]["nav_sol"]["bridge_received_us"]
            .as_u64()
            .unwrap();
        let ready = packet["bridge_ready_us"].as_u64().unwrap();
        let sent = packet["bridge_sent_us"].as_u64().unwrap();
        assert!(read <= ready && ready <= sent && sent <= observation.received_us);
        let delay = observation.received_us - read;
        delays.push(delay);
        send_delays.push(sent - ready);
        late += usize::from(delay > 200_000);
        if let Some(previous) = i.checked_sub(1) {
            gaps.push(observation.received_us - observations[previous].received_us);
        }
    }
    json!({
        "paused_client":paused, "ordered_matching_fixes":observations.len(),
        "max_gap_between_receipts_us":gaps.iter().max(), "p95_gap_between_receipts_us":p95(gaps),
        "p95_replay_read_to_receiver_us":p95(delays), "p95_ready_to_bridge_send_us":p95(send_delays),
        "receipts_over_200_ms_from_replay_read":late,
    })
}

#[test]
#[ignore = "loopback replay of an existing NAV-SOL archive; uses recorded arrival cadence"]
fn archived_nav_sol_multiple_sse_clients() {
    let path = std::env::var("LEOPNT_NAV_SOL_BENCHMARK_CAPTURE").expect("archive path");
    let clients = std::env::var("LEOPNT_NAV_SOL_BENCHMARK_CLIENTS")
        .expect("client count")
        .parse::<usize>()
        .unwrap();
    assert!((1..=8).contains(&clients));
    let capture = Capture::open(Path::new(&path)).unwrap();
    assert!(capture.is_serial());
    let (frames, fixes) = replay_receipts(&capture, Format::CasicNavSol).unwrap();
    assert!(fixes.len() >= FIX_COUNT);
    let last_tick = fixes[FIX_COUNT - 1].evidence_ready_tick;
    let archive: Vec<_> = fixes
        .iter()
        .take(FIX_COUNT)
        .map(
            |ReceivedFix {
                 fix,
                 evidence_frame_end,
                 ..
             }| {
                (
                    *evidence_frame_end,
                    serde_json::from_str::<Value>(&fix.fix_json).unwrap(),
                )
            },
        )
        .collect();

    let clock = Instant::now();
    let feed = Arc::new(Feed::default());
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let served_feed = Arc::clone(&feed);
    let server = std::thread::spawn(move || {
        let history = Arc::new(Mutex::new(History::default()));
        let archives = Arc::new(broadcast::Store::default());
        let logs = Arc::new(run_log::Store::new(std::env::temp_dir()));
        let mut connections = Vec::new();
        for stream in listener.incoming().take(clients) {
            let (history, feed, archives, logs) = (
                Arc::clone(&history),
                Arc::clone(&served_feed),
                Arc::clone(&archives),
                Arc::clone(&logs),
            );
            connections.push(std::thread::spawn(move || {
                let _ = response(
                    stream.unwrap(),
                    &history,
                    &feed,
                    &archives,
                    &logs,
                    clock,
                    42,
                );
            }));
        }
        for connection in connections {
            connection.join().unwrap();
        }
    });
    let (connected, ready) = mpsc::channel();
    let receivers: Vec<_> = (0..clients)
        .map(|i| {
            let connected = connected.clone();
            let paused = i > 0 && i + 1 == clients;
            (
                paused,
                std::thread::spawn(move || receive(address, clock, connected, paused)),
            )
        })
        .collect();
    drop(connected);
    for _ in 0..clients {
        ready.recv_timeout(Duration::from_secs(6)).unwrap();
    }
    let mut input = CasicInput::default();
    let start = Instant::now();
    let original_start = capture.relative_us(capture.reads()[0].tick).unwrap();
    for read in capture
        .reads()
        .iter()
        .take_while(|read| read.tick <= last_tick)
    {
        let elapsed = capture.relative_us(read.tick).unwrap() - original_start;
        let due = start + Duration::from_micros(elapsed);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let receipt = Receipt {
            bridge_received_us: tick(clock),
            host_received_unix_ms: None,
            source_byte_end: Some(read.end_byte),
        };
        input.ingest(
            &capture.bytes()[read.start_byte as usize..read.end_byte as usize],
            receipt,
            clock,
            &feed,
        );
    }
    assert_eq!(
        feed.state.lock().unwrap().event_sequence(),
        FIX_COUNT as u64
    );
    let outcomes: Vec<_> = receivers
        .into_iter()
        .map(|(paused, receiver)| summarize(&receiver.join().unwrap(), &archive, paused))
        .collect();
    server.join().unwrap();
    println!(
        "SSE_BENCHMARK {}",
        json!({
            "scope":"real_serial_bytes_at_archived_host_pacing_through_local_replay_bridge",
            "archive":capture.evidence(), "decoded_navigation_frames_in_archive":frames,
            "validated_fixes_in_archive":fixes.len(), "replayed_fixes_per_client":FIX_COUNT,
            "target_period_ms":200, "paused_read_ms":(clients > 1).then_some(PAUSE.as_millis()),
            "consumers":outcomes,
        })
    );
}
