//! Concurrent retrieval of the public Starlink OCM files.
//!
//! The fetcher is deliberately independent of the decoder.  It downloads each
//! `STARLINK-NNNNN.txt` file from the URL named by the manifest, verifies that
//! the first bytes are `CCSDS_OCM_VERS`, and renames the file into place only
//! after that check.  An existing file is skipped only when it already carries
//! that header, so a captured error page is never mistaken for an ephemeris.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::ephemeris::manifest::{ManifestEntry, MANIFEST_URL};
use crate::{Error, Result};

/// Default number of concurrent downloads.
pub const DEFAULT_JOBS: usize = 16;

/// Maximum accepted manifest size (the current manifest is well below 1 MB).
const MANIFEST_LIMIT_BYTES: u64 = 16 * 1024 * 1024;

/// Options for [`fetch_entries`].
#[derive(Clone, Debug)]
pub struct FetchOptions {
    /// Directory receiving `STARLINK-NNNNN.txt` files.
    pub out_dir: PathBuf,
    /// Concurrent download workers.
    pub jobs: usize,
    /// Retries after the first attempt for a transient failure.
    pub retries: u32,
    /// Per-request timeout.
    pub timeout: Duration,
    /// Stop after this many selected entries; `None` means all.
    pub limit: Option<usize>,
    /// Restrict to one exact satellite identifier, for example
    /// `STARLINK-38122`.
    pub satellite: Option<String>,
    /// Re-download even when a valid local file exists.
    pub overwrite: bool,
    /// Suppress per-file progress lines.
    pub quiet: bool,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            out_dir: PathBuf::from("data/ephemerides"),
            jobs: DEFAULT_JOBS,
            retries: 3,
            timeout: Duration::from_secs(120),
            limit: None,
            satellite: None,
            overwrite: false,
            quiet: false,
        }
    }
}

/// One failed entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FetchFailure {
    /// Satellite identifier.
    pub satellite_id: String,
    /// Requested URL.
    pub url: String,
    /// Human-readable reason.
    pub reason: String,
}

/// Aggregate result of one fetch run.
#[derive(Clone, Debug, Default)]
pub struct FetchReport {
    /// Entries selected after filtering and limiting.
    pub requested: usize,
    /// Files downloaded in this run.
    pub downloaded: usize,
    /// Existing valid files left untouched.
    pub skipped: usize,
    /// Entries that failed after all retries.
    pub failed: usize,
    /// Bytes written for downloaded files.
    pub bytes: u64,
    /// Wall-clock duration.
    pub elapsed: Duration,
    /// Failure details in completion order.
    pub failures: Vec<FetchFailure>,
}

/// Download `MANIFEST.txt` and return it as UTF-8 text.
pub fn download_manifest(url: &str, timeout: Duration) -> Result<String> {
    let agent = agent(timeout);
    let response = agent
        .get(url)
        .call()
        .map_err(|error| Error::EphemerisFetch {
            url: url.to_string(),
            reason: error.to_string(),
        })?;
    let mut text = String::new();
    response
        .into_reader()
        .take(MANIFEST_LIMIT_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| Error::EphemerisFetch {
            url: url.to_string(),
            reason: format!("reading response: {error}"),
        })?;
    if text.len() as u64 > MANIFEST_LIMIT_BYTES {
        return Err(Error::EphemerisFetch {
            url: url.to_string(),
            reason: format!("manifest exceeds {MANIFEST_LIMIT_BYTES} bytes"),
        });
    }
    Ok(text)
}

/// Download the default manifest.
pub fn download_default_manifest(timeout: Duration) -> Result<String> {
    download_manifest(MANIFEST_URL, timeout)
}

/// Fetch the selected entries concurrently.
pub fn fetch_entries(entries: &[ManifestEntry], options: &FetchOptions) -> Result<FetchReport> {
    fs::create_dir_all(&options.out_dir)?;

    let selected: Vec<&ManifestEntry> = entries
        .iter()
        .filter(|entry| {
            options
                .satellite
                .as_ref()
                .map_or(true, |wanted| entry.satellite_id == wanted.as_str())
        })
        .take(options.limit.unwrap_or(usize::MAX))
        .collect();

    let total = selected.len();
    let next = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    let bytes_total = AtomicU64::new(0);
    let start = Instant::now();
    let jobs = options.jobs.clamp(1, 64).min(total.max(1));

    let mut per_worker: Vec<Vec<ItemOutcome>> = Vec::with_capacity(jobs);
    let selected_ref: &[&ManifestEntry] = &selected;
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(jobs);
        for _ in 0..jobs {
            let next = &next;
            let completed = &completed;
            let bytes_total = &bytes_total;
            handles.push(scope.spawn(move || {
                let agent = agent(options.timeout);
                let mut outcomes = Vec::new();
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(entry) = selected_ref.get(index) else {
                        break;
                    };
                    let outcome = fetch_one(&agent, entry, options);
                    bytes_total.fetch_add(outcome.bytes, Ordering::Relaxed);
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    if !options.quiet && (done % 100 == 0 || done == total) {
                        eprintln!(
                            "  {done}/{total} files, {:.1} MiB, {:.1} s",
                            bytes_total.load(Ordering::Relaxed) as f64 / 1_048_576.0,
                            start.elapsed().as_secs_f64()
                        );
                    }
                    outcomes.push(outcome);
                }
                outcomes
            }));
        }
        for handle in handles {
            match handle.join() {
                Ok(outcomes) => per_worker.push(outcomes),
                Err(_) => {
                    per_worker.push(vec![ItemOutcome {
                        bytes: 0,
                        skipped: false,
                        failure: Some(FetchFailure {
                            satellite_id: "<worker>".to_string(),
                            url: String::new(),
                            reason: "download worker panicked".to_string(),
                        }),
                    }]);
                }
            }
        }
    });

    let mut report = FetchReport {
        requested: total,
        elapsed: start.elapsed(),
        ..FetchReport::default()
    };
    for outcomes in per_worker {
        for outcome in outcomes {
            if outcome.skipped {
                report.skipped += 1;
            } else if let Some(failure) = outcome.failure {
                report.failed += 1;
                report.failures.push(failure);
            } else {
                report.downloaded += 1;
                report.bytes += outcome.bytes;
            }
        }
    }
    Ok(report)
}

struct ItemOutcome {
    bytes: u64,
    skipped: bool,
    failure: Option<FetchFailure>,
}

fn fetch_one(agent: &ureq::Agent, entry: &ManifestEntry, options: &FetchOptions) -> ItemOutcome {
    let url = entry.ocm_url();
    let destination = options.out_dir.join(entry.ocm_filename());

    if !options.overwrite && has_ocm_header(&destination) {
        return ItemOutcome {
            bytes: 0,
            skipped: true,
            failure: None,
        };
    }

    let mut last_reason = String::new();
    for attempt in 0..=options.retries {
        match download_to(agent, &url, &destination) {
            Ok(bytes) => {
                return ItemOutcome {
                    bytes,
                    skipped: false,
                    failure: None,
                };
            }
            Err(reason) => {
                last_reason = reason;
                if attempt < options.retries {
                    let backoff = 500_u64.saturating_mul(1_u64 << attempt.min(6));
                    std::thread::sleep(Duration::from_millis(backoff));
                }
            }
        }
    }

    ItemOutcome {
        bytes: 0,
        skipped: false,
        failure: Some(FetchFailure {
            satellite_id: entry.satellite_id.clone(),
            url,
            reason: last_reason,
        }),
    }
}

fn download_to(
    agent: &ureq::Agent,
    url: &str,
    destination: &Path,
) -> std::result::Result<u64, String> {
    let response = agent
        .get(url)
        .set(
            "User-Agent",
            concat!("starlink-downlink-ephemeris/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|error| error.to_string())?;

    let temporary = destination.with_extension("txt.part");
    let result = (|| -> std::result::Result<u64, String> {
        let mut reader = response.into_reader();
        let mut file = fs::File::create(&temporary)
            .map_err(|error| format!("creating {}: {error}", temporary.display()))?;
        let bytes = io::copy(&mut reader, &mut file)
            .map_err(|error| format!("writing {}: {error}", temporary.display()))?;
        file.sync_all()
            .map_err(|error| format!("syncing {}: {error}", temporary.display()))?;
        drop(file);

        if !has_ocm_header(&temporary) {
            return Err("response does not begin with CCSDS_OCM_VERS".to_string());
        }

        fs::rename(&temporary, destination).map_err(|error| {
            format!(
                "renaming {} to {}: {error}",
                temporary.display(),
                destination.display()
            )
        })?;
        Ok(bytes)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn has_ocm_header(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut buffer = [0_u8; 32];
    let Ok(read) = file.read(&mut buffer) else {
        return false;
    };
    buffer[..read].starts_with(b"CCSDS_OCM_VERS")
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(timeout.min(Duration::from_secs(30)))
        .timeout_read(timeout)
        .timeout_write(timeout)
        .build()
}
