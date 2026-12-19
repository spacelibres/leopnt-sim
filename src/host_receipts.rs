//! Same-host receipt timing for coordinated native captures. The counter has
//! no relationship to UTC or to a device's sampling clock.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::Path;

const SOURCE: &str = "windows_query_performance_counter";

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}

pub struct Clock {
    session: String,
    frequency: u64,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn valid_session(session: &str) -> bool {
    (16..=64).contains(&session.len())
        && session
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

impl Clock {
    /// A launcher supplies one fresh session ID to the captures it starts on one host.
    pub fn from_environment() -> io::Result<Option<Self>> {
        let session = match std::env::var("LEOPNT_HOST_CAPTURE_SESSION") {
            Ok(session) if valid_session(&session) => session,
            Err(std::env::VarError::NotPresent) => return Ok(None),
            _ => return Err(invalid("invalid LEOPNT_HOST_CAPTURE_SESSION")),
        };
        Self::for_session(session).map(Some)
    }

    pub(crate) fn for_session(session: String) -> io::Result<Self> {
        if !valid_session(&session) {
            return Err(invalid("invalid host capture session"));
        }
        #[cfg(windows)]
        {
            let mut frequency = 0_i64;
            // The API writes one LARGE_INTEGER into the supplied initialized slot.
            if unsafe { QueryPerformanceFrequency(&mut frequency) } == 0 || frequency <= 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                session,
                frequency: frequency as u64,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = session;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "host capture counter requires Windows",
            ))
        }
    }

    pub fn tick(&self) -> Option<String> {
        self.counter().map(|tick| tick.to_string())
    }

    pub(crate) fn counter(&self) -> Option<u64> {
        #[cfg(windows)]
        {
            let mut tick = 0_i64;
            // The API writes one LARGE_INTEGER into the supplied initialized slot.
            (unsafe { QueryPerformanceCounter(&mut tick) } != 0 && tick >= 0).then_some(tick as u64)
        }
        #[cfg(not(windows))]
        None
    }

    pub(crate) fn frequency(&self) -> u64 {
        self.frequency
    }

    pub fn header(&self) -> Value {
        json!({"source":SOURCE,"capture_session":self.session,
            "ticks_per_second":self.frequency.to_string(),"start_tick":self.tick()})
    }
}

pub struct Capture {
    session: Option<String>,
    frequency: u64,
    start: u64,
    end: u64,
    serial: bool,
    raw: Vec<u8>,
    reads: Vec<ReadReceipt>,
    evidence: Value,
}

pub struct ReadReceipt {
    pub start_byte: u64,
    pub end_byte: u64,
    pub tick: u64,
    pub complete_http_stream_record: bool,
    pub stream_connection: Option<u64>,
}

fn numeric(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

impl Capture {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_with_clock(path, true)
    }

    /// Use timestamps relative to a single recorder. These cannot be used to
    /// compare event order between separate capture processes.
    pub fn open_local_elapsed(path: &Path) -> io::Result<Self> {
        Self::open_with_clock(path, false)
    }

    fn open_with_clock(path: &Path, coordinated: bool) -> io::Result<Self> {
        let mut receipt_path = path.as_os_str().to_owned();
        receipt_path.push(".receipts.jsonl");
        let raw = fs::read(path)?;
        let receipts = fs::read_to_string(&receipt_path)?;
        let mut rows = receipts.lines().map(serde_json::from_str::<Value>);
        let header = rows
            .next()
            .transpose()?
            .ok_or_else(|| invalid("missing receipt header"))?;
        let serial = match header["schema"].as_str() {
            Some("leopnt.serial-receipts/v1")
                if header["timing_scope"] == "host_read_completion" =>
            {
                true
            }
            Some("leopnt.aircraft-imu-receipts/v1")
                if header["scope"] == "host_firmware_http_body_read_completion" =>
            {
                false
            }
            _ => return Err(invalid("unsupported receipt scope")),
        };
        if header["event"] != "start" {
            return Err(invalid("expected receipt start"));
        }
        let (session, frequency, start, read_tick_field, end_tick_field, clock_scope) =
            if coordinated {
                let clock = &header["host_monotonic"];
                let (Some(session), Some(frequency), Some(start)) = (
                    clock["capture_session"]
                        .as_str()
                        .filter(|id| valid_session(id)),
                    numeric(&clock["ticks_per_second"]).filter(|&value| value > 0),
                    numeric(&clock["start_tick"]),
                ) else {
                    return Err(invalid("capture has no coordinated host counter"));
                };
                if clock["source"] != SOURCE {
                    return Err(invalid("unsupported host counter"));
                }
                (
                    Some(session.to_owned()),
                    frequency,
                    start,
                    "host_monotonic_tick",
                    "host_monotonic_tick",
                    SOURCE,
                )
            } else if serial {
                (
                    None,
                    1_000_000_000,
                    0,
                    "host_elapsed_ns",
                    "host_elapsed_ns",
                    "serial_recorder_elapsed_ns",
                )
            } else {
                let start = numeric(&header["start_bridge_us"])
                    .ok_or_else(|| invalid("missing bridge recorder start"))?;
                (
                    None,
                    1_000_000,
                    start,
                    "body_read_finished_bridge_us",
                    "elapsed_bridge_us",
                    "http_recorder_elapsed_us",
                )
            };
        let count_field = if serial { "length" } else { "byte_count" };
        let footer_size_field = if serial { "bytes" } else { "source_bytes" };
        let raw_sha = crate::bits::format_hex_bytes(&Sha256::digest(&raw));
        let mut reads = Vec::new();
        let mut covered = 0_u64;
        let mut last = start;
        while let Some(row) = rows.next() {
            let row = row?;
            match row["event"].as_str() {
                Some("read") => {
                    let tick = numeric(&row[read_tick_field])
                        .filter(|&value| value >= last)
                        .ok_or_else(|| invalid("missing or decreasing host receipt tick"))?;
                    if numeric(&row["byte_offset"]) != Some(covered) {
                        return Err(invalid("non-contiguous receipt byte offsets"));
                    }
                    let start_byte = covered;
                    covered = numeric(&row[count_field])
                        .filter(|&count| count > 0)
                        .and_then(|count| covered.checked_add(count))
                        .filter(|&end| end <= raw.len() as u64)
                        .ok_or_else(|| invalid("receipt byte range exceeds capture"))?;
                    reads.push(ReadReceipt {
                        start_byte,
                        end_byte: covered,
                        tick,
                        complete_http_stream_record: !serial
                            && row["transport"] == "firmware_http_stream"
                            && row["complete_record"] == true,
                        stream_connection: (!serial)
                            .then(|| row["stream_connection"].as_u64())
                            .flatten(),
                    });
                    last = tick;
                }
                Some("end") => {
                    let tick = numeric(&row[end_tick_field])
                        .and_then(|value| {
                            if !coordinated && !serial {
                                start.checked_add(value)
                            } else {
                                Some(value)
                            }
                        })
                        .filter(|&value| value >= last)
                        .ok_or_else(|| invalid("missing or decreasing host receipt end tick"))?;
                    let reported_reads = if serial {
                        numeric(&row["read_batches"])
                    } else {
                        numeric(&row["stream_reads"])
                            .zip(numeric(&row["snapshot_reads"]))
                            .and_then(|(streams, snapshots)| streams.checked_add(snapshots))
                    };
                    if row["status"] != "completed"
                        || row["source_sha256"] != raw_sha
                        || numeric(&row[footer_size_field]) != Some(covered)
                        || covered != raw.len() as u64
                        || reported_reads != Some(reads.len() as u64)
                        || reads.is_empty()
                        || rows.next().is_some()
                    {
                        return Err(invalid("capture does not match a completed receipt log"));
                    }
                    return Ok(Self {
                        session,
                        frequency,
                        start,
                        end: tick,
                        serial,
                        raw,
                        reads,
                        evidence: json!({"capture":path,"capture_sha256":raw_sha,"capture_bytes":covered,
                            "receipts_sha256":crate::bits::format_hex_bytes(&Sha256::digest(receipts.as_bytes())),
                            "start_tick":start.to_string(),"end_tick":tick.to_string(),"port":header["port"],
                            "clock_scope":clock_scope,"ticks_per_second":frequency.to_string(),
                            "source":header["source"],"receipt_scope":if serial { header["timing_scope"].clone() } else {header["scope"].clone()}}),
                    });
                }
                _ => return Err(invalid("unexpected host receipt event")),
            }
        }
        Err(invalid("missing receipt end"))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.raw
    }

    pub fn reads(&self) -> &[ReadReceipt] {
        &self.reads
    }

    pub fn is_serial(&self) -> bool {
        self.serial
    }

    pub fn evidence(&self) -> &Value {
        &self.evidence
    }

    pub fn matches_clock(&self, clock: &Value) -> bool {
        self.session.as_deref().is_some_and(|session| {
            clock["source"] == SOURCE
                && clock["capture_session"] == session
                && numeric(&clock["ticks_per_second"]) == Some(self.frequency)
        })
    }

    /// The receive tick of the read containing the last byte of a frame.
    pub fn frame_receipt(&self, exclusive_end: u64) -> Option<&ReadReceipt> {
        if exclusive_end == 0 {
            return None;
        }
        self.reads.get(
            self.reads
                .partition_point(|read| read.end_byte < exclusive_end),
        )
    }

    pub fn relative_us(&self, tick: u64) -> Option<u64> {
        let elapsed = u128::from(tick.checked_sub(self.start)?);
        (elapsed * 1_000_000 / u128::from(self.frequency))
            .try_into()
            .ok()
    }

    pub fn ticks_to_ms(&self, ticks: u64) -> f64 {
        ticks as f64 * 1000.0 / self.frequency as f64
    }

    pub fn ticks_per_second(&self) -> u64 {
        self.frequency
    }

    /// Enclose a receipt in integer nanoseconds from capture start, allowing
    /// a counter tick of uncertainty in comparisons on the same host.
    pub fn relative_counter_bounds_ns(&self, tick: u64) -> Option<[u64; 2]> {
        let elapsed = u128::from(tick.checked_sub(self.start)?);
        let frequency = u128::from(self.frequency);
        let earliest = elapsed.saturating_sub(1) * 1_000_000_000 / frequency;
        let latest = ((elapsed + 1) * 1_000_000_000).div_ceil(frequency);
        Some([earliest.try_into().ok()?, latest.try_into().ok()?])
    }

    pub fn shared_interval(&self, other: &Self) -> io::Result<Option<(u64, u64)>> {
        if self.session.is_none()
            || self.session != other.session
            || self.frequency != other.frequency
            || self.evidence["receipts_sha256"] == other.evidence["receipts_sha256"]
        {
            return Err(invalid(
                "captures are not distinct receipts in the same host clock session",
            ));
        }
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        // Cross-thread event ordering is ambiguous within one counter tick.
        Ok(start
            .checked_add(1)
            .zip(end.checked_sub(1))
            .filter(|(start, end)| start < end))
    }
}

/// Compare receipt clocks only for a declared coordinated same-host run.
pub fn compare(first: &Path, second: &Path) -> io::Result<Value> {
    let first = Capture::open(first)?;
    let second = Capture::open(second)?;
    compare_captures(&first, &second)
}

pub fn compare_captures(first: &Capture, second: &Capture) -> io::Result<Value> {
    let shared = first.shared_interval(second)?;
    let overlap = shared.map(|(start, end)| {
        let duration_ms = first.ticks_to_ms(end - start);
        let counts = [first, second].map(|capture| {
            capture
                .reads
                .iter()
                .filter(|read| read.tick > start && read.tick < end)
                .count()
        });
        json!({"start_tick":start.to_string(),"end_tick":end.to_string(),"duration_ms":duration_ms,
            "read_batches_strictly_inside":counts})
    });
    Ok(
        json!({"schema":"leopnt.same_host_receipt_comparison/v1","provenance":"derived",
        "clock_source":SOURCE,"capture_session":first.session,"ticks_per_second":first.frequency.to_string(),
        "cross_thread_ordering_ambiguity_ticks":1,"shared_receipt_interval":overlap,
        "unavailable_reason":shared.is_none().then_some("no_certain_overlap_between_capture_intervals"),
        "inputs":[first.evidence,second.evidence], "sensor_clock_alignment":null,
        "sensor_clock_alignment_reason":"Same-host receipt ticks contain no independent device acquisition clock evidence."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(path: &Path, kind: &str, session: &str, ticks: [u64; 4]) {
        let serial = kind == "serial";
        let raw = b"abcde";
        fs::write(path, raw).unwrap();
        let clock = json!({"source":SOURCE,"capture_session":session,
            "ticks_per_second":"1000","start_tick":ticks[0].to_string()});
        let header = if serial {
            json!({"event":"start","schema":"leopnt.serial-receipts/v1",
                "timing_scope":"host_read_completion","host_monotonic":clock})
        } else {
            json!({"event":"start","schema":"leopnt.aircraft-imu-receipts/v1",
                "scope":"host_firmware_http_body_read_completion","host_monotonic":clock,"start_bridge_us":ticks[0]})
        };
        let read = |offset, length, tick: u64| {
            let mut row =
                json!({"event":"read","byte_offset":offset,"host_monotonic_tick":tick.to_string()});
            row[if serial { "length" } else { "byte_count" }] = json!(length);
            row[if serial {
                "host_elapsed_ns"
            } else {
                "body_read_finished_bridge_us"
            }] = json!(tick);
            row
        };
        let hash = crate::bits::format_hex_bytes(&Sha256::digest(raw));
        let mut footer = json!({"event":"end","status":"completed","source_sha256":hash,
            "host_monotonic_tick":ticks[3].to_string()});
        if serial {
            footer["read_batches"] = json!(2);
            footer["bytes"] = json!(raw.len());
            footer["host_elapsed_ns"] = json!(ticks[3]);
        } else {
            footer["stream_reads"] = json!(1);
            footer["snapshot_reads"] = json!(1);
            footer["source_bytes"] = json!(raw.len());
            footer["elapsed_bridge_us"] = json!(ticks[3] - ticks[0]);
        }
        let log = [header, read(0, 3, ticks[1]), read(3, 2, ticks[2]), footer];
        fs::write(
            path.with_extension("bin.receipts.jsonl"),
            log.iter()
                .map(|value| format!("{value}\n"))
                .collect::<String>(),
        )
        .unwrap();
    }

    #[test]
    fn matches_same_session_only_and_refuses_tampered_bytes() {
        let root =
            std::env::temp_dir().join(format!("leopnt-host-receipts-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let serial = root.join("serial.bin");
        let wifi = root.join("wifi.bin");
        fixture(&serial, "serial", "same-host-session-A", [0, 10, 30, 50]);
        fixture(&wifi, "wifi", "same-host-session-A", [20, 26, 45, 60]);
        let report = compare(&serial, &wifi).unwrap();
        assert_eq!(
            report["shared_receipt_interval"],
            json!({"start_tick":"21","end_tick":"49",
            "duration_ms":28.0,"read_batches_strictly_inside":[1,2]})
        );
        assert!(report["sensor_clock_alignment"].is_null());
        let relative_serial = Capture::open_local_elapsed(&serial).unwrap();
        let relative_wifi = Capture::open_local_elapsed(&wifi).unwrap();
        assert_eq!(relative_serial.relative_us(1_000), Some(1));
        assert_eq!(relative_wifi.relative_us(45), Some(25));
        assert!(relative_wifi.shared_interval(&relative_wifi).is_err());
        assert!(relative_serial.shared_interval(&relative_wifi).is_err());
        assert!(!relative_serial
            .matches_clock(&json!({"source":SOURCE,"ticks_per_second":1_000_000_000})));
        fixture(&wifi, "wifi", "same-host-session-A", [50, 55, 59, 60]);
        assert!(compare(&serial, &wifi).unwrap()["shared_receipt_interval"].is_null());
        fixture(&wifi, "wifi", "same-host-session-B", [20, 26, 45, 60]);
        assert!(compare(&serial, &wifi).is_err());
        fixture(&wifi, "wifi", "same-host-session-A", [20, 26, 45, 60]);
        fs::write(&wifi, b"abcdf").unwrap();
        assert!(compare(&serial, &wifi).is_err());
        for path in [serial, wifi] {
            fs::remove_file(&path).unwrap();
            fs::remove_file(path.with_extension("bin.receipts.jsonl")).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
}
