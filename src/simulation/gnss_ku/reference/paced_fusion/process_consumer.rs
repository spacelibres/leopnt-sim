//! A same-host consumer process stamps complete records before parsing them.
use super::{Consumer, Event, Moment};
use crate::host_receipts::Clock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const PROTOCOL: &str = "leopnt.fusion-consumer-pipe/v1";
const MAX_LINE_BYTES: u64 = 16 * 1024;
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn counter(clock: &Clock) -> io::Result<u64> {
    clock
        .counter()
        .ok_or_else(|| invalid("host counter unavailable"))
}

pub(super) fn new_clock() -> io::Result<Clock> {
    if let Some(clock) = Clock::from_environment()? {
        return Ok(clock);
    }
    let launch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    Clock::for_session(format!(
        "fusion-{}-{}",
        std::process::id(),
        launch.as_nanos()
    ))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    period: u32,
    payload_json: String,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
enum Receipt {
    Start {
        protocol: String,
        process_id: u32,
        host_monotonic: Value,
    },
    Frame {
        period: u32,
        tick: u64,
        payload_json: String,
    },
    End {
        tick: u64,
        frames: usize,
    },
}

fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = String::new();
    if reader.take(MAX_LINE_BYTES + 1).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    if line.len() as u64 > MAX_LINE_BYTES || !line.ends_with('\n') {
        return Err(invalid("fusion pipe record is incomplete or too large"));
    }
    Ok(Some(line))
}

fn write_line(writer: &mut impl Write, record: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(record)?;
    if bytes.len() as u64 >= MAX_LINE_BYTES {
        return Err(invalid("fusion pipe record is too large"));
    }
    writer.write_all(&bytes)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

pub(in crate::simulation::gnss_ku) fn receive() -> io::Result<()> {
    let clock = Clock::from_environment()?
        .ok_or_else(|| invalid("fusion consumer needs the producer clock session"))?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    write_line(
        &mut output,
        &json!({ "event":"start", "protocol":PROTOCOL,
        "process_id":std::process::id(), "host_monotonic":clock.header() }),
    )?;
    let mut frames = 0usize;
    while let Some(line) = read_line(&mut input)? {
        let tick = counter(&clock)?;
        let packet: Packet = serde_json::from_str(&line)?;
        write_line(
            &mut output,
            &json!({ "event":"frame", "period":packet.period,
            "tick":tick, "payload_json":packet.payload_json }),
        )?;
        frames += 1;
    }
    write_line(
        &mut output,
        &json!({ "event":"end", "tick":counter(&clock)?, "frames":frames }),
    )
}

struct Hello {
    process_id: u32,
    clock: Value,
    start_tick: u64,
}

fn read_receipts(
    output: impl Read,
    started: mpsc::SyncSender<Hello>,
    process_id: u32,
    clock: &Value,
) -> io::Result<Consumer> {
    let mut reader = BufReader::new(output);
    let Some(Receipt::Start {
        protocol,
        process_id: sender_id,
        host_monotonic,
    }) = read_line(&mut reader)?
        .map(|line| serde_json::from_str(&line))
        .transpose()?
    else {
        return Err(invalid("fusion consumer receipt header missing"));
    };
    if protocol != PROTOCOL
        || sender_id != process_id
        || ["source", "capture_session", "ticks_per_second"]
            .into_iter()
            .any(|field| host_monotonic[field] != clock[field])
    {
        return Err(invalid(
            "fusion consumer clock or process does not match its producer",
        ));
    }
    let start_tick = host_monotonic["start_tick"]
        .as_str()
        .and_then(|tick| tick.parse().ok())
        .ok_or_else(|| invalid("fusion consumer start counter was not recorded"))?;
    started
        .send(Hello {
            process_id,
            clock: host_monotonic,
            start_tick,
        })
        .map_err(|_| invalid("fusion producer stopped before consumer startup"))?;

    let mut events = BTreeMap::new();
    let mut last_tick = start_tick;
    while let Some(line) = read_line(&mut reader)? {
        match serde_json::from_str(&line)? {
            Receipt::Frame {
                period,
                tick,
                payload_json,
            } if tick >= last_tick => {
                if events
                    .insert(
                        period,
                        Event {
                            at: Moment::Host(tick),
                            payload: payload_json,
                        },
                    )
                    .is_some()
                {
                    return Err(invalid("fusion consumer recorded a duplicate period"));
                }
                last_tick = tick;
            }
            Receipt::End { tick, frames } if tick >= last_tick && frames == events.len() => {
                if read_line(&mut reader)?.is_some() {
                    return Err(invalid("fusion consumer receipt after footer"));
                }
                return Ok(Consumer {
                    events,
                    stopped_at: Moment::Host(tick),
                });
            }
            _ => return Err(invalid("invalid fusion consumer receipt sequence")),
        }
    }
    Err(invalid("fusion consumer receipt footer missing"))
}

pub(super) struct Process {
    child: Child,
    input: Option<ChildStdin>,
    consumer: Option<JoinHandle<io::Result<Consumer>>>,
    hello: Hello,
}

impl Process {
    pub(super) fn start(clock: &Clock) -> io::Result<Self> {
        let header = clock.header();
        let session = header["capture_session"]
            .as_str()
            .ok_or_else(|| invalid("missing fusion producer session"))?;
        let mut child = Command::new(std::env::current_exe()?)
            .args(["gnss-ku", "fusion-consumer"])
            .env("LEOPNT_HOST_CAPTURE_SESSION", session)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let process_id = child.id();
        let input = child
            .stdin
            .take()
            .ok_or_else(|| invalid("missing fusion consumer input pipe"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| invalid("missing fusion consumer output pipe"))?;
        let (send, receive) = mpsc::sync_channel(1);
        let consumer = thread::Builder::new()
            .name("fusion-pipe-receipts".into())
            .spawn(move || read_receipts(output, send, process_id, &header));
        let (consumer, hello) = match consumer {
            Ok(consumer) => match receive.recv_timeout(EXIT_TIMEOUT) {
                Ok(hello) => (consumer, hello),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return match consumer.join() {
                        Ok(Err(error)) => Err(error),
                        _ => Err(invalid(
                            "fusion consumer startup did not produce a receipt header",
                        )),
                    };
                }
            },
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        Ok(Self {
            child,
            input: Some(input),
            consumer: Some(consumer),
            hello,
        })
    }

    pub(super) fn send(&mut self, period: u32, payload: String) -> io::Result<()> {
        write_line(
            self.input
                .as_mut()
                .ok_or_else(|| invalid("fusion consumer pipe closed"))?,
            &Packet {
                period,
                payload_json: payload,
            },
        )
    }

    pub(super) fn finish(mut self) -> io::Result<(Consumer, Value, u64)> {
        drop(self.input.take());
        let start = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait()? {
                break status;
            }
            if start.elapsed() >= EXIT_TIMEOUT {
                return Err(invalid("fusion consumer did not finish after pipe EOF"));
            }
            thread::sleep(Duration::from_millis(1));
        };
        let consumer = self
            .consumer
            .take()
            .ok_or_else(|| invalid("fusion pipe receipt reader missing"))?
            .join()
            .map_err(|_| invalid("fusion pipe receipt reader stopped"))??;
        if !status.success() {
            return Err(invalid("fusion consumer exited unsuccessfully"));
        }
        let evidence = json!({"schema":PROTOCOL,"solver_process_id":std::process::id(),
            "consumer_process_id":self.hello.process_id,"consumer_host_monotonic":self.hello.clock});
        Ok((consumer, evidence, self.hello.start_tick))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        drop(self.input.take());
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(consumer) = self.consumer.take() {
            let _ = consumer.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_complete_receipts_from_the_declared_process_and_clock() {
        let clock = json!({"source":"test clock", "capture_session":"test-fusion-session", "ticks_per_second":"1000", "start_tick":"12"});
        let header =
            json!({"event":"start", "protocol":PROTOCOL, "process_id":5, "host_monotonic":clock});
        let packet = json!({"event":"frame", "period":0, "tick":20, "payload_json":"{ \"position\": null }"});
        let footer = json!({"event":"end", "tick":21, "frames":1});
        let read = |header: &Value, body: String| {
            let (send, _receive) = mpsc::sync_channel(1);
            read_receipts(format!("{header}\n{body}").as_bytes(), send, 5, &clock)
        };
        let accepted = read(&header, format!("{packet}\n{footer}\n")).unwrap();
        assert_eq!(accepted.events[&0].payload, "{ \"position\": null }");
        assert!(matches!(accepted.events[&0].at, Moment::Host(20)));
        assert!(read(&header, format!("{packet}\n{footer}")).is_err());
        assert!(read(&header, format!("{packet}\n{packet}\n{footer}\n")).is_err());
        let mut wrong_clock = header;
        wrong_clock["host_monotonic"]["capture_session"] = json!("other-fusion-session");
        assert!(read(&wrong_clock, format!("{packet}\n{footer}\n")).is_err());
    }
}
