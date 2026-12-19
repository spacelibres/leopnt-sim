//! Read the full serial stream and save host receipt times against byte offsets.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use starlink_downlink::host_receipts;
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) const MAX_READ_BYTES: usize = 4096;

pub(super) fn receipts_path(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(".receipts.jsonl");
    PathBuf::from(name)
}

fn write_record(writer: &mut impl Write, row: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, row)?;
    writer.write_all(b"\n")
}

pub(super) struct Recorder {
    clock: Instant,
    duration: Duration,
    host_counter: Option<host_receipts::Clock>,
    bytes: BufWriter<File>,
    receipts: BufWriter<File>,
    offset: u64,
    batches: u64,
    digest: Sha256,
    path: PathBuf,
}

fn validate_configuration(baud: u32, duration: Duration, destination: &Path) -> io::Result<()> {
    if baud == 0 || duration.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "baud and duration must be positive",
        ));
    }
    if destination.try_exists()? || receipts_path(destination).try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "capture or receipt log already exists",
        ));
    }
    Ok(())
}

impl Recorder {
    pub(super) fn open(
        port: &str,
        baud: u32,
        requested_duration: Duration,
        destination: &Path,
    ) -> io::Result<Self> {
        validate_configuration(baud, requested_duration, destination)?;
        let receipts_path = receipts_path(destination);
        let host_counter = host_receipts::Clock::from_environment()?;
        let bytes = BufWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destination)?,
        );
        let mut receipts = BufWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&receipts_path)?,
        );
        let clock = Instant::now();
        let start = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        write_record(
            &mut receipts,
            &json!({
                "event":"start","schema":"leopnt.serial-receipts/v1","port":port,"baud":baud,
                "host_start_unix_ns":start.map(|time| time.as_nanos().to_string()),
                "host_monotonic":host_counter.as_ref().map(host_receipts::Clock::header),
                "requested_duration_s":requested_duration.as_secs(),
                "timing_scope":"host_read_completion",
            }),
        )?;

        Ok(Self {
            clock,
            duration: requested_duration,
            host_counter,
            bytes,
            receipts,
            offset: 0,
            batches: 0,
            digest: Sha256::new(),
            path: destination.to_owned(),
        })
    }

    pub(super) fn expired(&self) -> bool {
        self.clock.elapsed() >= self.duration
    }

    pub(super) fn append(&mut self, bytes: &[u8]) -> io::Result<u64> {
        let received = self.clock.elapsed().as_nanos();
        let tick = self
            .host_counter
            .as_ref()
            .and_then(host_receipts::Clock::tick);
        self.bytes.write_all(bytes)?;
        self.digest.update(bytes);
        write_record(
            &mut self.receipts,
            &json!({"event":"read","byte_offset":self.offset.to_string(),
        "length":bytes.len(),"host_elapsed_ns":received.to_string(),"host_monotonic_tick":tick}),
        )?;
        self.offset += bytes.len() as u64;
        self.batches += 1;
        Ok(self.offset)
    }

    pub(super) fn finish(mut self, reason: Option<String>) -> io::Result<Value> {
        let elapsed = self.clock.elapsed().as_nanos();
        let end_tick = self
            .host_counter
            .as_ref()
            .and_then(host_receipts::Clock::tick);
        self.bytes.flush()?;
        let summary = json!({
            "event":"end","status":if reason.is_some() {"interrupted"} else {"completed"},
            "reason":reason,
            "bytes":self.offset,"read_batches":self.batches,"host_elapsed_ns":elapsed.to_string(),
            "host_monotonic_tick":end_tick,
            "source_sha256":starlink_downlink::bits::format_hex_bytes(&self.digest.finalize()),
        });
        write_record(&mut self.receipts, &summary)?;
        self.receipts.flush()?;
        Ok(json!({"capture":self.path,"receipt_log":receipts_path(&self.path),"recording":summary}))
    }
}

pub(super) fn record(
    port: &str,
    baud: u32,
    requested_duration: Duration,
    destination: &Path,
) -> io::Result<Value> {
    validate_configuration(baud, requested_duration, destination)?;
    let mut source = super::serial::open(port, baud)?;
    let mut recorder = Recorder::open(port, baud, requested_duration, destination)?;
    let mut buffer = [0_u8; MAX_READ_BYTES];
    let mut read_error = None;
    while !recorder.expired() {
        match source.read(&mut buffer) {
            Ok(0) => (),
            Ok(n) => {
                recorder.append(&buffer[..n])?;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
            Err(error) => {
                read_error = Some(error);
                break;
            }
        }
    }
    let summary = recorder.finish(read_error.as_ref().map(ToString::to_string))?;
    if let Some(error) = read_error {
        return Err(error);
    }
    Ok(summary)
}
