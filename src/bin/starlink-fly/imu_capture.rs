//! Preserve firmware telemetry bytes with a native clock receipt for each read.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use starlink_downlink::bits::format_hex_bytes;
use starlink_downlink::host_receipts;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Transport {
    Stream(u64),
    Snapshot,
}

impl Transport {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Stream(_) => "firmware_http_stream",
            Self::Snapshot => "firmware_http_snapshot",
        }
    }
}

pub(super) struct Capture {
    raw: BufWriter<File>,
    receipts: BufWriter<File>,
    started_us: u64,
    stop_us: u64,
    offset: u64,
    stream_reads: u64,
    snapshot_reads: u64,
    incomplete_reads: u64,
    digest: Sha256,
    receipts_path: PathBuf,
    host_counter: Option<host_receipts::Clock>,
}

fn write_json(writer: &mut impl Write, row: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, row)?;
    writer.write_all(b"\n")
}

pub(super) fn elapsed_us(clock: Instant) -> u64 {
    clock.elapsed().as_micros() as u64
}

pub(super) fn receipts_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".receipts.jsonl");
    PathBuf::from(name)
}

impl Capture {
    pub(super) fn new(
        path: &Path,
        duration_s: u64,
        clock: Instant,
        session: u128,
        target: &str,
    ) -> io::Result<Self> {
        let receipts_path = receipts_path(path);
        let started_us = elapsed_us(clock);
        let stop_us = duration_s
            .checked_mul(1_000_000)
            .and_then(|span| started_us.checked_add(span))
            .filter(|stop| *stop > started_us)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "recording duration must be positive",
                )
            })?;
        if path.try_exists()? || receipts_path.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "aircraft capture or receipt log already exists",
            ));
        }
        let host_counter = host_receipts::Clock::from_environment()?;
        let mut receipts = BufWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&receipts_path)?,
        );
        let raw = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
        let wall_before_us = elapsed_us(clock);
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        let wall_after_us = elapsed_us(clock);
        write_json(
            &mut receipts,
            &json!({
                "event":"start","schema":"leopnt.aircraft-imu-receipts/v1","bridge_session":session.to_string(),
                "source":target,"requested_duration_s":duration_s,"start_bridge_us":started_us,
                "scope":"host_firmware_http_body_read_completion",
                "host_monotonic":host_counter.as_ref().map(host_receipts::Clock::header),
                "host_wall_clock_anchor":wall.map(|value|json!({"unix_ns":value.as_nanos().to_string(),
                    "bracket_bridge_us":[wall_before_us,wall_after_us]})),
                "imu_acquisition_time":null,"gnss_imu_clock_transform":null,
            }),
        )?;
        Ok(Self {
            raw,
            receipts,
            started_us,
            stop_us,
            offset: 0,
            stream_reads: 0,
            snapshot_reads: 0,
            incomplete_reads: 0,
            digest: Sha256::new(),
            receipts_path,
            host_counter,
        })
    }

    fn append(
        &mut self,
        tick: u64,
        transport: Transport,
        bytes: &[u8],
        complete: bool,
    ) -> io::Result<()> {
        let receipt_tick = self.host_counter.as_ref().and_then(host_receipts::Clock::tick);
        self.raw.write_all(bytes)?;
        self.digest.update(bytes);
        let offset = self.offset;
        self.offset += bytes.len() as u64;
        let connection = match transport {
            Transport::Stream(connection) => {
                self.stream_reads += 1;
                Some(connection)
            }
            Transport::Snapshot => {
                self.snapshot_reads += 1;
                None
            }
        };
        self.incomplete_reads += u64::from(!complete);
        write_json(
            &mut self.receipts,
            &json!({
                "event":"read","byte_offset":offset,"byte_count":bytes.len(),"body_read_finished_bridge_us":tick,
                "transport":transport.label(),"stream_connection":connection,"complete_record":complete,
                "host_monotonic_tick":receipt_tick,
            }),
        )
    }

    fn finish(mut self, tick: u64, error: Option<String>) -> io::Result<()> {
        let end_tick = self.host_counter.as_ref().and_then(host_receipts::Clock::tick);
        self.raw.flush()?;
        let status = match (error.is_some(), self.offset) {
            (true, _) => "interrupted",
            (false, 0) => "unavailable",
            (false, _) => "completed",
        };
        let reason = error
            .or_else(|| (self.offset == 0).then(|| "no_aircraft_telemetry_bytes_received".into()));
        write_json(
            &mut self.receipts,
            &json!({
                "event":"end","status":status,"reason":reason,"elapsed_bridge_us":tick.saturating_sub(self.started_us),
                "source_bytes":self.offset,"source_sha256":format_hex_bytes(&self.digest.finalize()),
                "host_monotonic_tick":end_tick,
                "stream_reads":self.stream_reads,"snapshot_reads":self.snapshot_reads,"incomplete_reads":self.incomplete_reads,
            }),
        )?;
        self.receipts.flush()?;
        eprintln!(
            "aircraft IMU capture {status} at {}",
            self.receipts_path.display()
        );
        Ok(())
    }
}

pub(super) fn observe(
    capture: &mut Option<Capture>,
    tick: u64,
    packet: Option<(Transport, &[u8], bool)>,
) {
    let Some(active) = capture.as_mut() else {
        return;
    };
    let expired = tick >= active.stop_us;
    let error = if !expired && tick >= active.started_us {
        packet
            .filter(|(_, bytes, _)| !bytes.is_empty())
            .and_then(|(transport, bytes, complete)| {
                active.append(tick, transport, bytes, complete).err()
            })
            .map(|error| error.to_string())
    } else {
        None
    };
    if expired || error.is_some() {
        if let Err(failure) = capture.take().unwrap().finish(tick, error) {
            eprintln!("could not finalize the aircraft IMU capture: {failure}");
        }
    }
}
