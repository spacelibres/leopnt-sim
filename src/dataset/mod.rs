//! Readers for the repository's validated CSV datasets.
//!
//! The files stay small and human-readable; a tiny quote-aware parser keeps
//! the crate free of external dependencies.

mod csv;

use std::fs;
use std::path::Path;

use crate::bits;
use crate::grid::{Resource, ResourceRange};
use crate::{Error, Result};

pub const PDU_HEADERS_FILE: &str = "pdu_headers_9.csv";
pub const FRAMES_FILE: &str = "frames_9.csv";

/// One `index/flag/quantity` label from the `code6_flag2_count` column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McsLabel {
    /// Low six bits of the index.
    pub low_six: u8,
    /// The CSV `flag2` bit, i.e. index bit 6 with weight 2^6.
    pub flag_bit: u8,
    pub quantity: u16,
}

impl McsLabel {
    /// Seven-bit candidate index (low six bits plus bit 6).
    pub fn index_7bit(&self) -> u8 {
        self.low_six + 64 * self.flag_bit
    }

    /// Eight-bit candidate index.  Bit 7 is zero throughout this capture, so
    /// it equals the seven-bit candidate.
    pub fn index_8bit(&self) -> u8 {
        self.index_7bit()
    }
}

/// One row of `pdu_headers_9.csv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PduHeaderRecord {
    pub frame_id: u32,
    pub group: u8,
    pub range: ResourceRange,
    pub blocks: usize,
    pub crc_predicted: u8,
    pub crc_observed: u8,
    pub words: Vec<u32>,
    pub d: usize,
    pub labels: Vec<McsLabel>,
}

/// One row of `frames_9.csv`.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameRecord {
    pub label: String,
    pub source_record_id: u32,
    pub toa_ms: f64,
    pub code5_words: u16,
    pub raw_failed_checks: usize,
    pub raw_parity_disagreements: usize,
    pub changed_bits: usize,
    pub final_failed_checks: usize,
    pub reencoding_errors: usize,
    pub second_header_blocks: usize,
    pub second_header_d: usize,
    pub pdu1: ResourceRange,
    pub code5: ResourceRange,
    pub pdu2: ResourceRange,
}

/// Both dataset tables loaded together.
#[derive(Clone, Debug, PartialEq)]
pub struct Dataset {
    pub headers: Vec<PduHeaderRecord>,
    pub frames: Vec<FrameRecord>,
}

impl Dataset {
    /// Load the two CSV files from a data directory.
    pub fn load_dir(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        Ok(Self {
            headers: load_pdu_headers(dir.join(PDU_HEADERS_FILE))?,
            frames: load_frames(dir.join(FRAMES_FILE))?,
        })
    }

    /// Find a header by source record id and group number.
    pub fn header(&self, frame_id: u32, group: u8) -> Option<&PduHeaderRecord> {
        self.headers
            .iter()
            .find(|record| record.frame_id == frame_id && record.group == group)
    }

    /// Find a frame by its supplied label, e.g. `F250` or `G13`.
    pub fn frame(&self, label: &str) -> Option<&FrameRecord> {
        self.frames.iter().find(|record| record.label == label)
    }
}

/// Load `pdu_headers_9.csv`.
pub fn load_pdu_headers(path: impl AsRef<Path>) -> Result<Vec<PduHeaderRecord>> {
    let text = fs::read_to_string(path)?;
    let rows = csv::parse(&text)?;
    let (header, rows) = split_header(&rows)?;

    let c_frame = csv::column(header, "frame")?;
    let c_group = csv::column(header, "group")?;
    let c_start = csv::column(header, "start_s_q_k")?;
    let c_last = csv::column(header, "last_s_q_k")?;
    let c_blocks = csv::column(header, "blocks")?;
    let c_crc_predicted = csv::column(header, "CRC_predicted")?;
    let c_crc_observed = csv::column(header, "CRC_observed")?;
    let c_words = csv::column(header, "decoded_words")?;
    let c_d = csv::column(header, "D")?;
    let c_labels = csv::column(header, "code6_flag2_count")?;

    let mut records = Vec::new();
    for row in rows {
        if is_blank(row) {
            continue;
        }
        let start = parse_resource(csv::field(row, c_start, "start_s_q_k")?)?;
        let end = parse_resource(csv::field(row, c_last, "last_s_q_k")?)?;
        records.push(PduHeaderRecord {
            frame_id: parse_u32(csv::field(row, c_frame, "frame")?, "frame")?,
            group: parse_u8(csv::field(row, c_group, "group")?, "group")?,
            range: ResourceRange::new(start, end)?,
            blocks: parse_usize(csv::field(row, c_blocks, "blocks")?, "blocks")?,
            crc_predicted: parse_hex_byte(
                csv::field(row, c_crc_predicted, "CRC_predicted")?,
                "CRC_predicted",
            )?,
            crc_observed: parse_hex_byte(
                csv::field(row, c_crc_observed, "CRC_observed")?,
                "CRC_observed",
            )?,
            words: bits::parse_hex_words(csv::field(row, c_words, "decoded_words")?)?,
            d: parse_usize(csv::field(row, c_d, "D")?, "D")?,
            labels: parse_labels(csv::field(row, c_labels, "code6_flag2_count")?)?,
        });
    }
    Ok(records)
}

/// Load `frames_9.csv`.
pub fn load_frames(path: impl AsRef<Path>) -> Result<Vec<FrameRecord>> {
    let text = fs::read_to_string(path)?;
    let rows = csv::parse(&text)?;
    let (header, rows) = split_header(&rows)?;

    let c_frame = csv::column(header, "frame")?;
    let c_source = csv::column(header, "source_record_id")?;
    let c_toa = csv::column(header, "TOA_ms")?;
    let c_words = csv::column(header, "code5_words")?;
    let c_raw_failed = csv::column(header, "raw_failed_checks")?;
    let c_raw_parity = csv::column(header, "raw_parity_disagreements")?;
    let c_changed = csv::column(header, "changed_bits")?;
    let c_final_failed = csv::column(header, "final_failed_checks")?;
    let c_reencoding = csv::column(header, "reencoding_errors")?;
    let c_blocks = csv::column(header, "second_header_blocks")?;
    let c_d = csv::column(header, "second_header_D")?;
    let c_pdu1 = csv::column(header, "PDU1_range")?;
    let c_code5 = csv::column(header, "Code5_range")?;
    let c_pdu2 = csv::column(header, "PDU2_range")?;

    let mut records = Vec::new();
    for row in rows {
        if is_blank(row) {
            continue;
        }
        records.push(FrameRecord {
            label: csv::field(row, c_frame, "frame")?.to_string(),
            source_record_id: parse_u32(
                csv::field(row, c_source, "source_record_id")?,
                "source_record_id",
            )?,
            toa_ms: parse_f64(csv::field(row, c_toa, "TOA_ms")?, "TOA_ms")?,
            code5_words: parse_u16(csv::field(row, c_words, "code5_words")?, "code5_words")?,
            raw_failed_checks: parse_usize(
                csv::field(row, c_raw_failed, "raw_failed_checks")?,
                "raw_failed_checks",
            )?,
            raw_parity_disagreements: parse_usize(
                csv::field(row, c_raw_parity, "raw_parity_disagreements")?,
                "raw_parity_disagreements",
            )?,
            changed_bits: parse_usize(csv::field(row, c_changed, "changed_bits")?, "changed_bits")?,
            final_failed_checks: parse_usize(
                csv::field(row, c_final_failed, "final_failed_checks")?,
                "final_failed_checks",
            )?,
            reencoding_errors: parse_usize(
                csv::field(row, c_reencoding, "reencoding_errors")?,
                "reencoding_errors",
            )?,
            second_header_blocks: parse_usize(
                csv::field(row, c_blocks, "second_header_blocks")?,
                "second_header_blocks",
            )?,
            second_header_d: parse_usize(
                csv::field(row, c_d, "second_header_D")?,
                "second_header_D",
            )?,
            pdu1: parse_range(csv::field(row, c_pdu1, "PDU1_range")?)?,
            code5: parse_range(csv::field(row, c_code5, "Code5_range")?)?,
            pdu2: parse_range(csv::field(row, c_pdu2, "PDU2_range")?)?,
        });
    }
    Ok(records)
}

fn split_header<'a>(rows: &'a [csv::CsvRow]) -> Result<(&'a csv::CsvRow, &'a [csv::CsvRow])> {
    rows.split_first().ok_or_else(|| Error::InvalidCsv {
        line: 1,
        reason: "empty CSV".to_string(),
    })
}

fn is_blank(row: &csv::CsvRow) -> bool {
    row.fields.iter().all(|field| field.trim().is_empty())
}

fn parse_resource(text: &str) -> Result<Resource> {
    let inner = text.trim().trim_start_matches('[').trim_end_matches(']');
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(Error::InvalidCsv {
            line: 0,
            reason: format!("malformed coordinates {text:?}"),
        });
    }
    let slot = parse_u16(parts[0], "slot")?;
    let q = parse_u16(parts[1], "q")?;
    let carrier = parse_i16(parts[2], "carrier")?;
    let resource = Resource::new(slot, q)?;
    if resource.carrier != carrier {
        return Err(Error::InconsistentResource {
            slot,
            q,
            k: carrier,
        });
    }
    Ok(resource)
}

fn parse_range(text: &str) -> Result<ResourceRange> {
    let mut coordinates = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let starts_coordinate = after
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_digit() || ch == '-');
        if !starts_coordinate {
            rest = after;
            continue;
        }
        let close = after.find(']').ok_or_else(|| Error::InvalidCsv {
            line: 0,
            reason: format!("unterminated range {text:?}"),
        })?;
        coordinates.push(&after[..close]);
        rest = &after[close + 1..];
    }
    if coordinates.len() != 2 {
        return Err(Error::InvalidCsv {
            line: 0,
            reason: format!("expected two endpoints in {text:?}"),
        });
    }
    ResourceRange::new(
        parse_resource(coordinates[0])?,
        parse_resource(coordinates[1])?,
    )
}

fn parse_labels(text: &str) -> Result<Vec<McsLabel>> {
    let mut labels = Vec::new();
    for group in text.split(';') {
        let group = group.trim();
        if group.is_empty() {
            continue;
        }
        let parts: Vec<&str> = group.split('/').map(str::trim).collect();
        if parts.len() != 3 {
            return Err(Error::InvalidCsv {
                line: 0,
                reason: format!("malformed label {group:?}"),
            });
        }
        labels.push(McsLabel {
            low_six: parse_u8(parts[0], "low_six")?,
            flag_bit: parse_u8(parts[1], "flag_bit")?,
            quantity: parse_u16(parts[2], "quantity")?,
        });
    }
    Ok(labels)
}

fn parse_u8(text: &str, field_name: &'static str) -> Result<u8> {
    text.trim().parse().map_err(|_| Error::InvalidNumber {
        field: field_name,
        value: text.to_string(),
    })
}

fn parse_u16(text: &str, field_name: &'static str) -> Result<u16> {
    text.trim().parse().map_err(|_| Error::InvalidNumber {
        field: field_name,
        value: text.to_string(),
    })
}

fn parse_i16(text: &str, field_name: &'static str) -> Result<i16> {
    text.trim().parse().map_err(|_| Error::InvalidNumber {
        field: field_name,
        value: text.to_string(),
    })
}

fn parse_usize(text: &str, field_name: &'static str) -> Result<usize> {
    text.trim().parse().map_err(|_| Error::InvalidNumber {
        field: field_name,
        value: text.to_string(),
    })
}

fn parse_u32(text: &str, field_name: &'static str) -> Result<u32> {
    text.trim().parse().map_err(|_| Error::InvalidNumber {
        field: field_name,
        value: text.to_string(),
    })
}

fn parse_f64(text: &str, field_name: &'static str) -> Result<f64> {
    text.trim().parse().map_err(|_| Error::InvalidNumber {
        field: field_name,
        value: text.to_string(),
    })
}

fn parse_hex_byte(text: &str, field_name: &'static str) -> Result<u8> {
    let digits = text
        .trim()
        .strip_prefix("0x")
        .or_else(|| text.trim().strip_prefix("0X"))
        .unwrap_or(text.trim());
    u8::from_str_radix(digits, 16).map_err(|_| Error::InvalidNumber {
        field: field_name,
        value: text.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_coordinate_and_range() {
        let resource = parse_resource("[10, 843, 343]").unwrap();
        assert_eq!(resource, Resource::new(10, 843).unwrap());

        let range = parse_range("[[2, 0, -512], [2, 227, -277]]").unwrap();
        assert_eq!(range.symbols, 228);
        assert_eq!(range.end, Resource::new(2, 227).unwrap());
    }

    #[test]
    fn parses_label_groups() {
        let labels = parse_labels("57/0/1;2/1/39").unwrap();
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].index_8bit(), 57);
        assert_eq!(labels[0].quantity, 1);
        assert_eq!(labels[1].index_7bit(), 66);
        assert_eq!(labels[1].index_8bit(), 66);
        assert_eq!(labels[1].quantity, 39);
    }

    #[test]
    fn rejects_inconsistent_coordinates() {
        assert!(matches!(
            parse_resource("[10, 843, 342]"),
            Err(Error::InconsistentResource { .. })
        ));
    }
}
