//! Bounded delivery of recorded samples on the replay clock.
use super::{elapsed_ns, invalid, Recording, Result, Span, BYTES_PER_SAMPLE, SAMPLE_NS};
use serde::Serialize;
use sha2::{Digest, Sha512};
use std::cell::Cell;
use std::io::{self, Read};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::time::{Duration, Instant};

// One millisecond of ci16 at 250 MS/s per chunk.
pub(super) const CHUNK_BYTES: usize = 1_000_000;
pub(super) const QUEUE_CHUNKS: usize = 8;

pub(super) struct Chunk {
    bytes: Vec<u8>,
    ready_ns: u64,
}

#[derive(Default, Serialize)]
pub(super) struct SourceTiming {
    file_read_ns: u64,
    sha512_ns: u64,
    pace_sleep_ns: u64,
    full_queue_wait_ns: u64,
    full_queue_events: u64,
    max_chunk_ready_lateness_ns: u64,
    chunks: u64,
    elapsed_ns: u64,
}

pub(super) struct VerifiedSource {
    pub(super) sha512: String,
    pub(super) timing: SourceTiming,
}

pub(super) fn feed(
    recording: &Recording,
    mut file: impl Read,
    spans: &[Span],
    origin: Instant,
    tx: SyncSender<Chunk>,
) -> Result<VerifiedSource> {
    let mut digest = Sha512::new();
    let mut timing = SourceTiming::default();
    for span in spans {
        let count = span.sample_count * BYTES_PER_SAMPLE;
        let mut offset = 0;
        while offset < count {
            let size = (count - offset).min(CHUNK_BYTES as u64) as usize;
            let mut bytes = vec![0; size];
            let before_read = Instant::now();
            file.read_exact(&mut bytes)?;
            timing.file_read_ns += elapsed_ns(before_read);
            let before_hash = Instant::now();
            digest.update(&bytes);
            timing.sha512_ns += elapsed_ns(before_hash);
            offset += size as u64;
            // One byte per nanosecond for this recording's one ADC lane.
            let scheduled = span.clock_start * SAMPLE_NS + offset;
            if let Some(delay) = Duration::from_nanos(scheduled).checked_sub(origin.elapsed()) {
                let before_wait = Instant::now();
                std::thread::sleep(delay);
                timing.pace_sleep_ns += elapsed_ns(before_wait);
            }
            let ready_ns = elapsed_ns(origin);
            timing.max_chunk_ready_lateness_ns = timing
                .max_chunk_ready_lateness_ns
                .max(ready_ns.saturating_sub(scheduled));
            match tx.try_send(Chunk { bytes, ready_ns }) {
                Ok(()) => (),
                Err(TrySendError::Full(chunk)) => {
                    let before_wait = Instant::now();
                    tx.send(chunk)
                        .map_err(|_| invalid("paced sample consumer disconnected"))?;
                    timing.full_queue_wait_ns += elapsed_ns(before_wait);
                    timing.full_queue_events += 1;
                }
                Err(TrySendError::Disconnected(_)) => {
                    return Err(invalid("paced sample consumer disconnected"))
                }
            }
            timing.chunks += 1;
        }
    }
    let before_read = Instant::now();
    if file.read(&mut [0])? != 0 {
        return Err(invalid("paced input grew after recording validation"));
    }
    timing.file_read_ns += elapsed_ns(before_read);
    let before_hash = Instant::now();
    let sha512 = format!("{:x}", digest.finalize());
    timing.sha512_ns += elapsed_ns(before_hash);
    recording.verify_digest(&sha512)?;
    timing.elapsed_ns = elapsed_ns(origin);
    Ok(VerifiedSource { sha512, timing })
}

#[derive(Default)]
pub(super) struct ReceiveTiming {
    pub(super) wait_ns: Cell<u64>,
    pub(super) copy_ns: Cell<u64>,
    pub(super) last_read_ns: Cell<u64>,
    pub(super) last_source_ready_ns: Cell<u64>,
}

pub(super) struct QueuedIq<'a> {
    rx: Receiver<Chunk>,
    current: Option<Chunk>,
    used: usize,
    origin: Instant,
    timing: &'a ReceiveTiming,
}

impl<'a> QueuedIq<'a> {
    pub(super) fn new(rx: Receiver<Chunk>, origin: Instant, timing: &'a ReceiveTiming) -> Self {
        Self {
            rx,
            current: None,
            used: 0,
            origin,
            timing,
        }
    }
}

impl Read for QueuedIq<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.current.is_none() {
            let start = Instant::now();
            self.current = self.rx.recv().ok();
            self.timing
                .wait_ns
                .set(self.timing.wait_ns.get() + elapsed_ns(start));
            self.used = 0;
        }
        let Some(chunk) = &self.current else {
            return Ok(0);
        };
        let n = buf.len().min(chunk.bytes.len() - self.used);
        let before_copy = Instant::now();
        buf[..n].copy_from_slice(&chunk.bytes[self.used..self.used + n]);
        self.timing
            .copy_ns
            .set(self.timing.copy_ns.get() + elapsed_ns(before_copy));
        self.timing.last_source_ready_ns.set(chunk.ready_ns);
        self.timing.last_read_ns.set(elapsed_ns(self.origin));
        self.used += n;
        if self.used == chunk.bytes.len() {
            self.current = None;
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_reads_keep_partial_chunks_and_their_ready_times() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Chunk {
            bytes: vec![1, 2, 3],
            ready_ns: 4,
        })
        .unwrap();
        tx.send(Chunk {
            bytes: vec![5, 6],
            ready_ns: 7,
        })
        .unwrap();
        drop(tx);
        let timing = ReceiveTiming::default();
        let mut reader = QueuedIq::new(rx, Instant::now(), &timing);
        let mut buf = [0; 5];
        assert_eq!(reader.read(&mut buf[..2]).unwrap(), 2);
        assert_eq!(timing.last_source_ready_ns.get(), 4);
        reader.read_exact(&mut buf[2..]).unwrap();
        assert_eq!(buf, [1, 2, 3, 5, 6]);
        assert_eq!(timing.last_source_ready_ns.get(), 7);
        assert_eq!(reader.read(&mut buf).unwrap(), 0);
    }

    #[test]
    fn changed_input_never_produces_a_verified_source() {
        let expected = format!("{:x}", Sha512::digest([0u8; 4]));
        let metadata = serde_json::json!({
            "global": {"core:version":"1.2.6", "core:datatype":"ci16_le",
                "core:sample_rate":250_000_000, "core:sha512":expected},
            "captures":[], "annotations":[]
        })
        .to_string();
        let recording =
            Recording::from_metadata(std::path::Path::new("test.sigmf-meta"), metadata.as_bytes())
                .unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let span = Span {
            storage_start: 0,
            sample_count: 1,
            clock_start: 0,
        };
        let changed = [0, 1, 0, 0];
        assert!(feed(&recording, changed.as_slice(), &[span], Instant::now(), tx).is_err());
        assert_eq!(rx.recv().unwrap().bytes, changed);
    }
}
