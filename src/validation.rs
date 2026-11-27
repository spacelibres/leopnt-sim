//! Whole-dataset validation shared by the CLI and the integration tests.

use std::path::Path;

use crate::allocation::{build_working_map, working_unit, MapInputs};
use crate::conv::CODED_BITS_PER_BLOCK;
use crate::dataset::Dataset;
use crate::frame::FrameRanges;
use crate::grid::NON_PILOT_TOTAL;
use crate::header::PduHeader;
use crate::{Error, Result};

/// Totals recovered from a complete dataset validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationReport {
    pub headers: usize,
    pub frames: usize,
    pub mcs_pairs: usize,
    pub coding_blocks: usize,
    pub code5_words: u16,
    pub modelled_maps: usize,
    pub conditional_only_frames: Vec<String>,
}

/// Load and validate a data directory.
pub fn validate_dataset_dir(dir: impl AsRef<Path>) -> Result<ValidationReport> {
    let dataset = Dataset::load_dir(dir)?;
    validate_dataset(&dataset)
}

/// Validate every header and frame in memory.
pub fn validate_dataset(dataset: &Dataset) -> Result<ValidationReport> {
    let mut report = ValidationReport {
        headers: dataset.headers.len(),
        frames: dataset.frames.len(),
        mcs_pairs: 0,
        coding_blocks: 0,
        code5_words: 0,
        modelled_maps: 0,
        conditional_only_frames: Vec::new(),
    };

    for record in &dataset.headers {
        let header = PduHeader::from_words(&record.words)?;
        if header.blocks != record.blocks {
            return Err(Error::InvalidHeader {
                reason: format!(
                    "frame {} group {}: decoded {} blocks, CSV declares {}",
                    record.frame_id, record.group, header.blocks, record.blocks
                ),
            });
        }
        if record.range.symbols != record.blocks * CODED_BITS_PER_BLOCK {
            return Err(Error::InvalidHeader {
                reason: format!(
                    "frame {} group {}: range length does not match its blocks",
                    record.frame_id, record.group
                ),
            });
        }
        if header.crc_computed != record.crc_predicted
            || header.crc_observed != record.crc_observed
            || record.crc_predicted != record.crc_observed
        {
            return Err(Error::InvalidHeader {
                reason: format!(
                    "frame {} group {}: CRC columns disagree",
                    record.frame_id, record.group
                ),
            });
        }
        if header.entries.len() != record.d || record.labels.len() != record.d {
            return Err(Error::InvalidHeader {
                reason: format!(
                    "frame {} group {}: entry count differs from D",
                    record.frame_id, record.group
                ),
            });
        }
        for (entry, label) in header.entries.iter().zip(&record.labels) {
            if entry.index_7bit != label.index_7bit()
                || entry.index_8bit != label.index_8bit()
                || entry.quantity != label.quantity
                || entry.unresolved_bit != 0
            {
                return Err(Error::InvalidHeader {
                    reason: format!(
                        "frame {} group {}: MCS pair does not match its label",
                        record.frame_id, record.group
                    ),
                });
            }
        }
        report.mcs_pairs += header.entries.len();
        report.coding_blocks += header.blocks;
    }

    for frame in &dataset.frames {
        let header1 = dataset
            .header(frame.source_record_id, 1)
            .ok_or_else(|| missing_header(frame.source_record_id, 1))?;
        let header2 = dataset
            .header(frame.source_record_id, 2)
            .ok_or_else(|| missing_header(frame.source_record_id, 2))?;
        let decoded1 = PduHeader::from_words(&header1.words)?;
        let decoded2 = PduHeader::from_words(&header2.words)?;

        if header1.range != frame.pdu1 || header2.range != frame.pdu2 {
            return Err(Error::InvalidHeader {
                reason: format!("frame {}: header ranges disagree", frame.label),
            });
        }
        if frame.pdu2.symbols != frame.second_header_blocks * CODED_BITS_PER_BLOCK {
            return Err(Error::InvalidHeader {
                reason: format!("frame {}: PDU2 length disagrees", frame.label),
            });
        }
        if frame.code5.symbols != usize::from(frame.code5_words) * 2048 {
            return Err(Error::InvalidHeader {
                reason: format!("frame {}: code-5 length disagrees", frame.label),
            });
        }
        if decoded1.entries[0].quantity != frame.code5_words {
            return Err(Error::InvalidHeader {
                reason: format!("frame {}: code-5 quantity disagrees", frame.label),
            });
        }
        if decoded2.blocks != frame.second_header_blocks
            || decoded2.entries.len() != frame.second_header_d
        {
            return Err(Error::InvalidHeader {
                reason: format!("frame {}: second header layout disagrees", frame.label),
            });
        }
        if frame.pdu1.end.next()? != frame.code5.start
            || frame.code5.end.next()? != frame.pdu2.start
        {
            return Err(Error::InvalidHeader {
                reason: format!("frame {}: verified ranges are not contiguous", frame.label),
            });
        }

        let ranges = FrameRanges {
            pdu1: frame.pdu1,
            code5: frame.code5,
            pdu2: frame.pdu2,
        };
        let known = decoded2
            .entries
            .iter()
            .all(|entry| working_unit(u16::from(entry.index_8bit)).is_some());
        let map = build_working_map(&MapInputs {
            header1: &decoded1,
            header2: &decoded2,
            pdu1: ranges.pdu1,
            code5: ranges.code5,
            pdu2: ranges.pdu2,
        });
        match map {
            Ok(map) => {
                if !known {
                    return Err(Error::InvalidHeader {
                        reason: format!("frame {}: unexpected complete map", frame.label),
                    });
                }
                if map.total_symbols() != NON_PILOT_TOTAL {
                    return Err(Error::InvalidHeader {
                        reason: format!("frame {}: map does not cover the frame", frame.label),
                    });
                }
                report.modelled_maps += 1;
            }
            Err(Error::UnsupportedAllocation { .. }) if !known => {
                report.conditional_only_frames.push(frame.label.clone());
            }
            Err(error) => return Err(error),
        }

        report.code5_words += frame.code5_words;
    }

    Ok(report)
}

fn missing_header(frame_id: u32, group: u8) -> Error {
    Error::InvalidHeader {
        reason: format!("missing header for frame {frame_id} group {group}"),
    }
}
