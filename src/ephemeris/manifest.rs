//! Parsing of the public Starlink ephemeris manifest.
//!
//! `MANIFEST.txt` is a flat list of long archive names such as
//! `MEME_100005_STARLINK-38122_3311003_Operational_1480068240_UNCLASSIFIED.txt`.
//! The only part needed to reach the current CCSDS OCM message is the
//! `STARLINK-NNNNN` token.  This module extracts that token verbatim and does
//! not infer a catalogue number, orbit, or epoch from the other filename
//! fields.

use crate::{Error, Result};

/// Public manifest URL for all Starlink ephemerides.
pub const MANIFEST_URL: &str = "https://starlink.com/public-files/ephemerides/MANIFEST.txt";

/// Base URL of the individual ephemeris files.
pub const EPHEMERIS_BASE_URL: &str = "https://starlink.com/public-files/ephemerides/";

/// Prefix used by the per-satellite OCM file.
pub const SATELLITE_PREFIX: &str = "STARLINK-";

/// One manifest entry, reduced to the satellite identifier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestEntry {
    /// Identifier exactly as it appears in the manifest, for example
    /// `STARLINK-38122`.  No zero-padding or numeric conversion is applied.
    pub satellite_id: String,
    /// The complete manifest line, retained for provenance.
    pub source_line: String,
    /// One-based line number in the manifest.
    pub line: usize,
}

impl ManifestEntry {
    /// URL of the CCSDS OCM message for this satellite.
    pub fn ocm_url(&self) -> String {
        format!("{EPHEMERIS_BASE_URL}{}.txt", self.satellite_id)
    }

    /// Local file name used by the fetcher.
    pub fn ocm_filename(&self) -> String {
        format!("{}.txt", self.satellite_id)
    }
}

/// Extract the first `STARLINK-NNNNN` token from a manifest line.
///
/// Returns `None` when the token is absent or has no digits.  The returned
/// slice borrows from `line`, so the identifier is not normalised.
pub fn extract_satellite_id(line: &str) -> Option<&str> {
    let (start, end) = find_satellite_span(line, 0)?;
    Some(&line[start..end])
}

fn find_satellite_span(line: &str, from: usize) -> Option<(usize, usize)> {
    let relative = line.get(from..)?.find(SATELLITE_PREFIX)?;
    let start = from + relative;
    let digits_start = start + SATELLITE_PREFIX.len();
    let digit_count = line[digits_start..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digit_count == 0 {
        return None;
    }
    let end = digits_start + digit_count;
    if let Some(next) = line[end..].chars().next() {
        if next.is_ascii_alphanumeric() {
            return None;
        }
    }
    Some((start, end))
}

/// Return the satellite identifiers that appear more than once, in first-seen
/// order.  The current manifest has no duplicates; the helper exists so a
/// future repeat is reported instead of silently downloaded twice.
pub fn duplicate_satellites(entries: &[ManifestEntry]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut duplicates = Vec::new();
    for entry in entries {
        if !seen.insert(entry.satellite_id.as_str()) && !duplicates.contains(&entry.satellite_id) {
            duplicates.push(entry.satellite_id.clone());
        }
    }
    duplicates
}

/// Parse the whole manifest.
///
/// Every non-empty line must contain exactly one `STARLINK-NNNNN` token.  A
/// line without the token, or a line with two different tokens, is an error:
/// the parser does not guess which satellite the line refers to.
pub fn parse_manifest(text: &str) -> Result<Vec<ManifestEntry>> {
    let mut entries = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some((start, end)) = find_satellite_span(line, 0) else {
            return Err(Error::Manifest {
                line: line_number,
                reason: format!("no {SATELLITE_PREFIX}NNNNN token in {line:?}"),
            });
        };
        let satellite_id = &line[start..end];

        if let Some((second_start, second_end)) = find_satellite_span(line, end) {
            let second = &line[second_start..second_end];
            if second != satellite_id {
                return Err(Error::Manifest {
                    line: line_number,
                    reason: format!(
                        "line names more than one satellite ({satellite_id} and {second})"
                    ),
                });
            }
        }

        entries.push(ManifestEntry {
            satellite_id: satellite_id.to_string(),
            source_line: line.to_string(),
            line: line_number,
        });
    }

    if entries.is_empty() {
        return Err(Error::Manifest {
            line: 1,
            reason: "manifest contains no entries".to_string(),
        });
    }
    Ok(entries)
}

/// Remove duplicate satellite identifiers while preserving manifest order.
pub fn unique_entries(entries: Vec<ManifestEntry>) -> Vec<ManifestEntry> {
    let mut seen = std::collections::HashSet::new();
    entries
        .into_iter()
        .filter(|entry| seen.insert(entry.satellite_id.clone()))
        .collect()
}
