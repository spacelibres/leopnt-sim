//! Fetches only BKG's public daily navigation files. No receiver data is sent.
use std::collections::BTreeMap;
use std::io;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PREFIX: &str = "/gnss-broadcast?day=";
type Archive = Arc<Vec<u8>>;

#[derive(Default)]
pub struct Store {
    days: Mutex<BTreeMap<String, (Instant, Archive)>>,
    download: Mutex<()>,
}

impl Store {
    pub fn get(&self, day: &str) -> io::Result<Archive> {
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
        if let Some((when, data)) = self.days.lock().unwrap().get(day) {
            if when.elapsed() < Duration::from_secs(300) {
                return Ok(Arc::clone(data));
            }
        }
        let url = format!("https://igs.bkg.bund.de/root_ftp/IGS/BRDC/{y}/{ordinal}/BRDC00WRD_R_{day}0000_01D_MN.rnx.gz");
        let data = Arc::new(download(&url)?);
        let mut days = self.days.lock().unwrap();
        if days.len() >= 3 {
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
            "$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; $r=Invoke-WebRequest -UseBasicParsing -Uri '{url}' -TimeoutSec 15; $r.RawContentStream.Position=0; $r.RawContentStream.CopyTo([Console]::OpenStandardOutput())"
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
            "15",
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
