//! Fetches only BKG's public daily navigation files. No receiver data is sent.
use std::collections::BTreeMap;
use std::io;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PREFIX: &str = "/gnss-broadcast?day=";
const REFRESH_INTERVAL: Duration = Duration::from_secs(300);
type Archive = Arc<Vec<u8>>;

#[derive(Default)]
pub struct Store {
    days: Mutex<BTreeMap<String, (Instant, Archive)>>,
    download: Mutex<()>,
}

impl Store {
    pub fn get(&self, day: &str) -> io::Result<Archive> {
        self.get_with(day, download)
    }

    fn get_with(
        &self,
        day: &str,
        fetch: impl Fn(&str) -> io::Result<Vec<u8>>,
    ) -> io::Result<Archive> {
        if day.len() != 7 || !day.bytes().all(|c| c.is_ascii_digit()) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (y, ordinal) = day.split_at(4);
        let year: u16 = y.parse().unwrap();
        let ordinal_number: u16 = ordinal.parse().unwrap();
        if !(1980..=2099).contains(&year) || !(1..=366).contains(&ordinal_number) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let _single_download = self.download.lock().unwrap();
        let previous = self.days.lock().unwrap().get(day).cloned();
        if let Some((when, data)) = &previous {
            if when.elapsed() < REFRESH_INTERVAL {
                return Ok(Arc::clone(data));
            }
        }
        let url = |source| {
            format!("https://igs.bkg.bund.de/root_ftp/IGS/BRDC/{y}/{ordinal}/BRDC00WRD_{source}_{day}0000_01D_MN.rnx.gz")
        };
        // Prefer the stream product: it accumulates from the start of the day, while the
        // archive product only keeps a recent window and would leave the day's earlier epochs
        // without an in-window ephemeris.
        let data = match fetch(&url('S')).or_else(|_| fetch(&url('R'))) {
            Ok(data) => Arc::new(data),
            // The navigation engine still checks the epoch and health of each record.
            Err(error) => return previous.map(|(_, data)| data).ok_or(error),
        };
        let mut days = self.days.lock().unwrap();
        if !days.contains_key(day) && days.len() >= 3 {
            if let Some(oldest) = days
                .iter()
                .min_by_key(|(_, (when, _))| *when)
                .map(|(k, _)| k.clone())
            {
                days.remove(&oldest);
            }
        }
        days.insert(day.to_owned(), (Instant::now(), Arc::clone(&data)));
        Ok(data)
    }
}

fn download(url: &str) -> io::Result<Vec<u8>> {
    #[cfg(windows)]
    let output = {
        use std::os::windows::process::CommandExt;
        let script = format!(
            "$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; $r=Invoke-WebRequest -UseBasicParsing -Uri '{url}' -TimeoutSec 30; $r.RawContentStream.Position=0; $r.RawContentStream.CopyTo([Console]::OpenStandardOutput())"
        );
        Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()?
    };
    #[cfg(not(windows))]
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "30",
            url,
        ])
        .output()?;
    let bytes = output.stdout;
    if !output.status.success()
        || !bytes.starts_with(&[0x1f, 0x8b])
        || !(100..=4 * 1024 * 1024).contains(&bytes.len())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "BKG daily RINEX unavailable",
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn tries_the_bkg_archive_product_after_stream_failure() {
        let store = Store::default();
        let calls = RefCell::new(Vec::new());
        let archive = store
            .get_with("2026337", |url| {
                calls.borrow_mut().push(url.to_owned());
                if url.contains("BRDC00WRD_S_") {
                    return Err(io::ErrorKind::NotFound.into());
                }
                Ok(vec![42])
            })
            .unwrap();
        let calls = calls.into_inner();
        assert!(calls[0].ends_with("BRDC00WRD_S_20263370000_01D_MN.rnx.gz"));
        assert!(calls[1].ends_with("BRDC00WRD_R_20263370000_01D_MN.rnx.gz"));
        assert_eq!(
            store
                .get_with("2026337", |_| panic!("fresh archive should be cached"))
                .unwrap(),
            archive
        );
    }

    #[test]
    fn outage_uses_only_the_requested_days_cache() {
        let store = Store::default();
        let cached = Arc::new(vec![42]);
        store.days.lock().unwrap().insert(
            "2026337".to_owned(),
            (Instant::now() - REFRESH_INTERVAL, Arc::clone(&cached)),
        );
        let outage = |_: &str| Err::<Vec<u8>, _>(io::ErrorKind::TimedOut.into());
        assert!(Arc::ptr_eq(
            &store.get_with("2026337", outage).unwrap(),
            &cached
        ));
        assert!(store.get_with("2026338", outage).is_err());
    }
}
