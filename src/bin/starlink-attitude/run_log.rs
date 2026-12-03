//! Append-only diagnostics for local 5 Hz GNSS browser runs.
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Mutex;

pub const PREFIX: &str = "/gnss-run-log/";
pub const MAX_BODY: usize = 48 * 1024;
const MAX_ENTRIES: usize = 24;

pub struct Store {
    directory: PathBuf,
    write_lock: Mutex<()>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    seq: u32,
    utc: String,
    event: String,
    details: serde_json::Value,
}

impl Store {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            write_lock: Mutex::new(()),
        }
    }

    pub fn append(&self, id: &str, body: &[u8]) -> io::Result<()> {
        if id.len() != 36
            || !id.bytes().enumerate().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == b'-',
                _ => c.is_ascii_hexdigit(),
            })
            || body.len() > MAX_BODY
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let entries: Vec<Entry> = serde_json::from_slice(body)?;
        if entries.is_empty()
            || entries.len() > MAX_ENTRIES
            || entries.iter().any(|entry| {
                entry.seq >= 10_000
                    || entry.utc.len() != 24
                    || !matches!(
                        entry.event.as_str(),
                        "start" | "ephemeris" | "ready" | "epoch" | "gap" | "end"
                    )
                    || !entry.details.is_object()
            })
            || entries
                .windows(2)
                .any(|pair| pair[1].seq != pair[0].seq + 1)
            || (entries[0].seq == 0 && entries[0].event != "start")
        {
            return Err(io::ErrorKind::InvalidData.into());
        }

        let _guard = self.write_lock.lock().unwrap();
        fs::create_dir_all(&self.directory)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(format!("gnss-5hz-{id}.jsonl")))?;
        let (end, next_seq) = saved_end(&mut file)?;
        if entries[0].seq > next_seq {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "log sequence gap",
            ));
        }
        let mut lines = Vec::new();
        for entry in entries.iter().filter(|entry| entry.seq >= next_seq) {
            serde_json::to_writer(&mut lines, entry)?;
            lines.push(b'\n');
        }
        if end < file.metadata()?.len() {
            file.set_len(end)?;
        }
        file.seek(SeekFrom::Start(end))?;
        file.write_all(&lines)?;
        file.sync_data()
    }
}

fn saved_end(file: &mut File) -> io::Result<(u64, u32)> {
    let len = file.metadata()?.len();
    let offset = len.saturating_sub((2 * MAX_BODY) as u64);
    file.seek(SeekFrom::Start(offset))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let Some(last) = tail.iter().rposition(|&byte| byte == b'\n') else {
        return if offset == 0 {
            Ok((0, 0))
        } else {
            Err(io::ErrorKind::InvalidData.into())
        };
    };
    let start = tail[..last]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |index| index + 1);
    let entry: Entry = serde_json::from_slice(&tail[start..last])?;
    Ok((offset + last as u64 + 1, entry.seq + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_resume_without_duplicate_or_partial_lines() {
        let directory =
            std::env::temp_dir().join(format!("leopnt-log-test-{}", std::process::id()));
        let id = "00000000-0000-4000-8000-000000000000";
        let path = directory.join(format!("gnss-5hz-{id}.jsonl"));
        let start = br#"[{"seq":0,"utc":"2026-12-03T00:00:00.000Z","event":"start","details":{}}]"#;
        let epoch = br#"[{"seq":1,"utc":"2026-12-03T00:00:00.200Z","event":"epoch","details":{}}]"#;
        let store = Store::new(directory.clone());
        assert!(store.append("../unsafe", start).is_err());
        assert!(store.append(id, epoch).is_err());
        store.append(id, start).unwrap();
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{partial")
            .unwrap();
        let reopened = Store::new(directory.clone());
        reopened.append(id, epoch).unwrap();
        reopened.append(id, epoch).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let entries: Vec<Entry> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            entries.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
            [0, 1]
        );
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
