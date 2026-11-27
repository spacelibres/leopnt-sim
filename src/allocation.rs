//! Resource allocations derived from MCS index-length pairs.
//!
//! For a candidate codeword with `Nc` coded bits and `bc` coded bits per
//! modulation symbol:
//!
//! ```text
//! symbols per codeword = ceil(Nc / bc)
//! symbols in allocation = quantity * symbols per codeword
//! ```
//!
//! Only the code-5 relation (`Nc = 2048`, BPSK, `bc = 1`) is verified on the
//! nine complete frames.  The later MCS units below are the conditional
//! working model used by the project's F250 map; successful numeric packing is
//! not proof of the corresponding encoder.

use crate::grid::{Resource, ResourceRange};
use crate::header::PduHeader;
use crate::{Error, Result};

/// A candidate codeword length and modulation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocationUnit {
    pub code_bits: usize,
    pub bits_per_symbol: usize,
}

impl AllocationUnit {
    pub const fn new(code_bits: usize, bits_per_symbol: usize) -> Self {
        Self {
            code_bits,
            bits_per_symbol,
        }
    }

    /// Symbols occupied by one codeword.
    pub fn symbols_per_codeword(&self) -> usize {
        codeword_symbols(self.code_bits, self.bits_per_symbol)
    }

    /// Symbols occupied by `quantity` codewords.
    pub fn allocation_symbols(&self, quantity: u16) -> usize {
        usize::from(quantity) * self.symbols_per_codeword()
    }
}

/// Verified code-5 unit: 2048 coded bits, BPSK.
pub const CODE5: AllocationUnit = AllocationUnit::new(2048, 1);

/// Ceiling division for the symbol-per-codeword rule.
pub fn codeword_symbols(code_bits: usize, bits_per_symbol: usize) -> usize {
    assert!(bits_per_symbol > 0, "bits per symbol must be positive");
    (code_bits + bits_per_symbol - 1) / bits_per_symbol
}

/// Conditional working units for the later MCS indices seen in F250.
///
/// * 57 — 2048 symbols per codeword (16QAM candidate);
/// * 66, 70 — 4096 symbols per codeword (16QAM);
/// * 71, 85 — 3277 symbols per codeword (cross 32QAM).
///
/// Indices absent from this table are intentionally unsupported.
pub fn working_unit(mcs: u16) -> Option<AllocationUnit> {
    match mcs {
        // Verified on the nine-frame capture.
        5 => Some(CODE5),
        // Conditional units used by the F250 working allocation map.
        57 => Some(AllocationUnit::new(8192, 4)),
        66 | 70 => Some(AllocationUnit::new(16384, 4)),
        71 | 85 => Some(AllocationUnit::new(16384, 5)),
        _ => None,
    }
}

/// What a map region represents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// First PDU header, `blocks` coding blocks.
    Pdu1 { blocks: usize },
    /// Code-5 BPSK allocation, `words` codewords.
    Code5 { words: u16 },
    /// Second PDU header, `blocks` coding blocks.
    Pdu2 { blocks: usize },
    /// A conditional later MCS allocation.
    Mcs { index: u16, quantity: u16 },
    /// Remaining binary suffix.
    BinarySuffix,
}

/// One contiguous region of the frame map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapRegion {
    pub range: ResourceRange,
    pub kind: RegionKind,
}

/// The complete allocation map of one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationMap {
    pub regions: Vec<MapRegion>,
}

impl AllocationMap {
    pub fn total_symbols(&self) -> usize {
        self.regions.iter().map(|region| region.range.symbols).sum()
    }
}

/// Inputs required to rebuild the working map of one frame.
#[derive(Clone, Copy, Debug)]
pub struct MapInputs<'a> {
    pub header1: &'a PduHeader,
    pub header2: &'a PduHeader,
    pub pdu1: ResourceRange,
    pub code5: ResourceRange,
    pub pdu2: ResourceRange,
}

/// Build the working map from the two headers and their three verified ranges.
///
/// The first three regions come from the dataset's verified ranges.  Later
/// regions advance resource by resource using the conditional units.  Any
/// remaining resources form the binary suffix and are not treated as a
/// verified constant-reference fill.
pub fn build_working_map(inputs: &MapInputs<'_>) -> Result<AllocationMap> {
    validate_verified_regions(inputs)?;

    let mut regions = vec![
        MapRegion {
            range: inputs.pdu1,
            kind: RegionKind::Pdu1 {
                blocks: inputs.header1.blocks,
            },
        },
        MapRegion {
            range: inputs.code5,
            kind: RegionKind::Code5 {
                words: inputs.header1.entries[0].quantity,
            },
        },
        MapRegion {
            range: inputs.pdu2,
            kind: RegionKind::Pdu2 {
                blocks: inputs.header2.blocks,
            },
        },
    ];

    let mut cursor = Some(inputs.pdu2.end.next()?);
    let last = Resource::new(crate::grid::ANALYSED_SLOT_END, 1003)?;
    for entry in &inputs.header2.entries {
        let index = u16::from(entry.index_8bit);
        let unit = working_unit(index).ok_or(Error::UnsupportedAllocation { mcs: index })?;
        let symbols = unit.allocation_symbols(entry.quantity);
        if symbols == 0 {
            continue;
        }
        let start = cursor.ok_or(Error::InvalidRange)?;
        let range = ResourceRange::from_start_len(start, symbols)?;
        regions.push(MapRegion {
            range,
            kind: RegionKind::Mcs {
                index,
                quantity: entry.quantity,
            },
        });
        cursor = if range.end == last {
            None
        } else {
            Some(range.end.next()?)
        };
    }

    if let Some(cursor) = cursor {
        if cursor.linear_index() <= last.linear_index() {
            regions.push(MapRegion {
                range: ResourceRange::new(cursor, last)?,
                kind: RegionKind::BinarySuffix,
            });
        }
    }

    Ok(AllocationMap { regions })
}

fn validate_verified_regions(inputs: &MapInputs<'_>) -> Result<()> {
    if inputs.header1.entries.is_empty() {
        return Err(Error::InvalidHeader {
            reason: "first header has no MCS entry".to_string(),
        });
    }
    if inputs.pdu1.symbols != inputs.header1.blocks * 114 {
        return Err(Error::InvalidHeader {
            reason: "first header range does not match its block count".to_string(),
        });
    }
    if inputs.pdu2.symbols != inputs.header2.blocks * 114 {
        return Err(Error::InvalidHeader {
            reason: "second header range does not match its block count".to_string(),
        });
    }
    let words = inputs.header1.entries[0].quantity;
    if inputs.code5.symbols != CODE5.allocation_symbols(words) {
        return Err(Error::InvalidHeader {
            reason: "code-5 range does not match its quantity".to_string(),
        });
    }
    if inputs.pdu1.end.next()? != inputs.code5.start
        || inputs.code5.end.next()? != inputs.pdu2.start
    {
        return Err(Error::InvalidHeader {
            reason: "verified PDU/code-5 ranges are not contiguous".to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::header::PduHeader;

    fn range(start: (u16, u16), end: (u16, u16)) -> ResourceRange {
        ResourceRange::new(
            Resource::new(start.0, start.1).unwrap(),
            Resource::new(end.0, end.1).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn ceil_rule_matches_documented_units() {
        assert_eq!(codeword_symbols(2048, 1), 2048);
        assert_eq!(codeword_symbols(16384, 4), 4096);
        assert_eq!(codeword_symbols(16384, 5), 3277);
        assert_eq!(CODE5.allocation_symbols(4), 8192);
        assert_eq!(CODE5.allocation_symbols(3), 6144);
    }

    #[test]
    fn f250_working_map_matches_the_published_table() {
        let header1 = PduHeader::from_words(&[0x3048_A020, 0x0000_00AD]).unwrap();
        let header2 =
            PduHeader::from_words(&[0x342A_9C80, 0x042E_4062, 0x900E_2800, 0xAAD8_000D]).unwrap();
        let map = build_working_map(&MapInputs {
            header1: &header1,
            header2: &header2,
            pdu1: range((2, 0), (2, 227)),
            code5: range((2, 228), (10, 387)),
            pdu2: range((10, 388), (10, 843)),
        })
        .unwrap();

        assert_eq!(map.regions.len(), 9);
        assert_eq!(map.total_symbols(), crate::grid::NON_PILOT_TOTAL);

        let expected = [
            (RegionKind::Pdu1 { blocks: 2 }, ((2, 0), (2, 227)), 228),
            (RegionKind::Code5 { words: 4 }, ((2, 228), (10, 387)), 8192),
            (RegionKind::Pdu2 { blocks: 4 }, ((10, 388), (10, 843)), 456),
            (
                RegionKind::Mcs {
                    index: 57,
                    quantity: 1,
                },
                ((10, 844), (12, 883)),
                2048,
            ),
            (
                RegionKind::Mcs {
                    index: 66,
                    quantity: 39,
                },
                ((12, 884), (171, 991)),
                159_744,
            ),
            (
                RegionKind::Mcs {
                    index: 70,
                    quantity: 9,
                },
                ((171, 992), (208, 707)),
                36_864,
            ),
            (
                RegionKind::Mcs {
                    index: 71,
                    quantity: 1,
                },
                ((208, 708), (211, 972)),
                3277,
            ),
            (
                RegionKind::Mcs {
                    index: 85,
                    quantity: 27,
                },
                ((211, 973), (300, 95)),
                88_479,
            ),
            (RegionKind::BinarySuffix, ((300, 96), (301, 1003)), 1912),
        ];

        for (region, (kind, (start, end), symbols)) in map.regions.iter().zip(expected) {
            assert_eq!(region.kind, kind);
            assert_eq!(region.range.start, Resource::new(start.0, start.1).unwrap());
            assert_eq!(region.range.end, Resource::new(end.0, end.1).unwrap());
            assert_eq!(region.range.symbols, symbols);
        }
    }

    #[test]
    fn unknown_mcs_unit_is_reported() {
        let header1 = PduHeader::from_words(&[0x3048_A020, 0x0000_00AD]).unwrap();
        // F256 header 2 uses index 57/66/70/85 only, so build a synthetic
        // unknown-index header is unnecessary: index 92 is not modelled.
        let header2 =
            PduHeader::from_words(&[0x342A_9C80, 0x042E_4062, 0x900E_2800, 0xAAD8_000D]).unwrap();
        let mut header2 = header2;
        header2.entries[0].index_8bit = 92;
        let error = build_working_map(&MapInputs {
            header1: &header1,
            header2: &header2,
            pdu1: range((2, 0), (2, 227)),
            code5: range((2, 228), (10, 387)),
            pdu2: range((10, 388), (10, 843)),
        })
        .unwrap_err();
        assert!(matches!(error, Error::UnsupportedAllocation { mcs: 92 }));
    }
}
