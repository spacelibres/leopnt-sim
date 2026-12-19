//! Replayable local stream of qualified GNSS serial fixes.
use super::gnss::{Feed, State};
use std::fmt::{self, Write as _};
use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

const HEARTBEAT: Duration = Duration::from_secs(2);
const MAX_STREAMS: usize = 8;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

fn start_cursor(
    state: &State,
    requested: Option<&str>,
    session: u128,
    now: u64,
) -> (u64, Option<&'static str>) {
    let latest = state.event_sequence();
    let initial = state
        .current_fix_sequence(now)
        .map_or(latest, |sequence| sequence - 1);
    let Some(id) = requested else {
        return (initial, None);
    };
    match id
        .split_once(':')
        .and_then(|(session, seq)| Some((session.parse::<u128>().ok()?, seq.parse::<u64>().ok()?)))
    {
        Some((previous, _)) if previous != session => (initial, Some("fix_event_session_changed")),
        Some((_, seq)) if seq <= latest => (seq, None),
        _ => (initial, Some("invalid_fix_event_cursor")),
    }
}

fn event(
    stream: &mut TcpStream,
    frame: &mut String,
    kind: &str,
    session: u128,
    cursor: u64,
    json: fmt::Arguments<'_>,
) -> io::Result<()> {
    frame.clear();
    write!(
        frame,
        "event: {kind}\nid: {session}:{cursor}\ndata: {json}\n\n"
    )
    .unwrap();
    stream.write_all(frame.as_bytes())
}

fn pending_history(state: &State, cursor: u64) -> (usize, u64) {
    let Some(first) = state.events.front() else {
        return (0, 0);
    };
    let prior_sequence = first.sequence - 1;
    // The feed appends consecutive IDs and evicts only from the front.
    let start = cursor
        .saturating_sub(prior_sequence)
        .min(state.events.len() as u64);
    (start as usize, prior_sequence.saturating_sub(cursor))
}

pub(super) fn serve(
    mut stream: TcpStream,
    feed: &Feed,
    clock: Instant,
    session: u128,
    cors: &str,
    requested: Option<&str>,
) -> io::Result<()> {
    if ACTIVE.fetch_add(1, Relaxed) >= MAX_STREAMS {
        ACTIVE.fetch_sub(1, Relaxed);
        return write!(stream, "HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n{cors}\r\n");
    }
    let result = send_events(&mut stream, feed, clock, session, cors, requested);
    ACTIVE.fetch_sub(1, Relaxed);
    result
}

fn send_events(
    stream: &mut TcpStream,
    feed: &Feed,
    clock: Instant,
    session: u128,
    cors: &str,
    requested: Option<&str>,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let (mut cursor, reset) = start_cursor(
        &feed.state.lock().unwrap(),
        requested,
        session,
        super::tick(clock),
    );
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n{cors}\r\nretry: 500\n\n")?;
    let mut frame = String::new();
    if let Some(reason) = reset {
        event(
            stream,
            &mut frame,
            "gap",
            session,
            cursor,
            format_args!("{{\"reason\":\"{reason}\",\"missed_fix_events\":null}}"),
        )?;
    }
    event(
        stream,
        &mut frame,
        "ready",
        session,
        cursor,
        format_args!("{{\"session\":\"{session}\"}}"),
    )?;
    let mut batch = Vec::new();
    loop {
        let (state, _) = feed
            .changed
            .wait_timeout_while(feed.state.lock().unwrap(), HEARTBEAT, |state| {
                state.event_sequence() <= cursor
            })
            .unwrap();
        let (start, missed) = pending_history(&state, cursor);
        batch.extend(state.events.range(start..).cloned());
        drop(state);
        if missed > 0 {
            cursor += missed;
            event(
                stream,
                &mut frame,
                "gap",
                session,
                cursor,
                format_args!(
                    "{{\"reason\":\"fix_event_history_overrun\",\"missed_fix_events\":{missed}}}"
                ),
            )?;
        }
        if batch.is_empty() {
            stream.write_all(b": keep-alive\n\n")?;
        }
        for fix in batch.drain(..) {
            cursor = fix.sequence;
            let sent = super::tick(clock);
            event(
                stream,
                &mut frame,
                "fix",
                session,
                cursor,
                format_args!(
                    concat!(
                        "{{\"session\":\"{}\",\"sequence\":{},\"bridge_ready_us\":{},",
                        "\"bridge_sent_us\":{},\"latest_gga_at_ready\":{},\"latest_fix_at_ready\":{},\"fix\":{}}}"
                    ),
                    session,
                    cursor,
                    fix.ready_us,
                    sent,
                    fix.gga.is_some() && fix.latest_at_ready,
                    fix.latest_at_ready,
                    fix.fix_json,
                ),
            )?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_in_session_cursors_are_resumed() {
        let state = State::default();
        assert_eq!(start_cursor(&state, None, 19, 0), (0, None));
        assert_eq!(start_cursor(&state, Some("19:0"), 19, 0), (0, None));
        assert_eq!(
            start_cursor(&state, Some("18:7"), 19, 0),
            (0, Some("fix_event_session_changed"))
        );
        assert_eq!(
            start_cursor(&state, Some("19:1"), 19, 0),
            (0, Some("invalid_fix_event_cursor"))
        );
    }

    #[test]
    fn unread_history_has_no_gap_at_the_oldest_cursor_and_counts_evicted_events() {
        use crate::gnss::FixEvent;
        use std::sync::Arc;

        let mut state = State::default();
        assert_eq!(pending_history(&state, 0), (0, 0));
        for sequence in 4..=7 {
            state.events.push_back(Arc::new(FixEvent {
                sequence,
                ready_us: 0,
                latest_at_ready: false,
                fix_json: "{}".into(),
                gga: None,
            }));
        }
        assert_eq!(pending_history(&state, 1), (0, 2));
        assert_eq!(pending_history(&state, 3), (0, 0));
        assert_eq!(pending_history(&state, 5), (2, 0));
        assert_eq!(pending_history(&state, 7), (4, 0));
    }
}
