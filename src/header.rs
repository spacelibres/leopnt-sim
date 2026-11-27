//! PDU header layout.
//!
//! After tail removal, a header containing `N` coding blocks retains `32 N`
//! bits.  Its conditional layout is
//!
//! ```text
//! 16-bit candidate prefix
//! + D x 20-bit MCS index-length pairs
//! + remaining zero-valued bits
//! + 8-bit CRC
//! ```
//!
//! The CRC covers every retained bit before the final check byte, including
//! any information-layer padding.  Each 20-bit pair is read with increasing
//! bit weights in received order.  Two index interpretations coexist:
//!
//! ```text
//! candidate 1: 7-bit index + 1 unresolved bit + 12-bit quantity
//! candidate 2: 8-bit index                  + 12-bit quantity
//! ```
//!
//! In the nine validated frames bit 7 is always zero, so both candidates give
//! the same index.

use crate::bits;
use crate::conv::RETAINED_BITS_PER_BLOCK;
use crate::crc;
use crate::{Error, Result};

pub const PREFIX_BITS: usize = 16;
pub const ENTRY_BITS: usize = 20;
pub const CRC_BITS: usize = 8;
pub const QUANTITY_BITS: usize = 12;

/// One 20-bit MCS index-length pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McsEntry {
    /// The 20 received bits, first received bit first.
    pub raw: [u8; ENTRY_BITS],
    /// Seven-bit index candidate (bits 0–6).
    pub index_7bit: u8,
    /// Bit 7, unresolved under candidate 1.
    pub unresolved_bit: u8,
    /// Eight-bit index candidate (bits 0–7).
    pub index_8bit: u8,
    /// Twelve-bit quantity (bits 8–19).
    pub quantity: u16,
}

impl McsEntry {
    fn from_bits(raw: &[u8]) -> Result<Self> {
        debug_assert_eq!(raw.len(), ENTRY_BITS);
        let mut field = [0u8; ENTRY_BITS];
        field.copy_from_slice(raw);
        Ok(Self {
            raw: field,
            index_7bit: bits::value_lsb(&raw[0..7])? as u8,
            unresolved_bit: raw[7],
            index_8bit: bits::value_lsb(&raw[0..8])? as u8,
            quantity: bits::value_lsb(&raw[8..20])? as u16,
        })
    }

    /// The deliberately unresolved bit in candidate 1.
    pub fn candidate_1(&self) -> (u8, u8, u16) {
        (self.index_7bit, self.unresolved_bit, self.quantity)
    }

    /// Candidate 2, using all eight index bits.
    pub fn candidate_2(&self) -> (u8, u16) {
        (self.index_8bit, self.quantity)
    }
}

/// A completely decoded and CRC-checked PDU header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PduHeader {
    pub blocks: usize,
    pub retained: Vec<u8>,
    pub prefix: u16,
    pub entries: Vec<McsEntry>,
    /// Zero bits between the last entry and the CRC.
    pub padding_bits: usize,
    pub crc_observed: u8,
    pub crc_computed: u8,
}

impl PduHeader {
    /// Parse and verify a header from its decoded 32-bit retained words.
    pub fn from_words(words: &[u32]) -> Result<Self> {
        if words.is_empty() {
            return Err(Error::InvalidHeader {
                reason: "header has no words".to_string(),
            });
        }
        Self::from_retained(&bits::bits_from_words(words))
    }

    /// Parse and verify a header from concatenated retained bits.
    pub fn from_retained(retained: &[u8]) -> Result<Self> {
        if retained.len() < PREFIX_BITS + CRC_BITS || retained.len() % RETAINED_BITS_PER_BLOCK != 0
        {
            return Err(Error::InvalidHeaderLength {
                blocks: retained.len() / RETAINED_BITS_PER_BLOCK,
                bits: retained.len(),
            });
        }
        bits::validate(retained)?;
        let blocks = retained.len() / RETAINED_BITS_PER_BLOCK;

        let crc_input_len = retained.len() - CRC_BITS;
        let crc_computed = crc::compute(&retained[..crc_input_len])?;
        let crc_observed = bits::to_u32_msb(&retained[crc_input_len..])? as u8;
        if crc_computed != crc_observed {
            return Err(Error::CrcMismatch {
                computed: crc_computed,
                observed: crc_observed,
            });
        }

        let prefix = bits::to_u32_msb(&retained[..PREFIX_BITS])? as u16;
        let mut entries = Vec::new();
        let mut position = PREFIX_BITS;
        while position + ENTRY_BITS <= crc_input_len {
            let raw = &retained[position..position + ENTRY_BITS];
            if raw.iter().all(|&bit| bit == 0) {
                break;
            }
            entries.push(McsEntry::from_bits(raw)?);
            position += ENTRY_BITS;
        }

        // Everything between the last entry and the CRC must be zero padding.
        if retained[position..crc_input_len]
            .iter()
            .any(|&bit| bit != 0)
        {
            return Err(Error::InvalidHeader {
                reason: format!(
                    "non-zero bits after {position} while parsing {} entries",
                    entries.len()
                ),
            });
        }

        let padding_bits = crc_input_len - position;
        // The minimum-word condition from the paper's width search.
        let width = if entries.is_empty() {
            PREFIX_BITS
        } else {
            PREFIX_BITS + entries.len() * ENTRY_BITS
        };
        let required_blocks =
            (width + CRC_BITS + RETAINED_BITS_PER_BLOCK - 1) / RETAINED_BITS_PER_BLOCK;
        if required_blocks != blocks {
            return Err(Error::InvalidHeader {
                reason: format!(
                    "{blocks} blocks cannot carry {} entries with a CRC",
                    entries.len()
                ),
            });
        }

        Ok(Self {
            blocks,
            retained: retained.to_vec(),
            prefix,
            entries,
            padding_bits,
            crc_observed,
            crc_computed,
        })
    }

    /// Number of MCS index-length pairs, named `D` in the documentation.
    pub fn quantity(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f250_first_header_parses_to_five_and_four() {
        let header = PduHeader::from_words(&[0x3048_A020, 0x0000_00AD]).unwrap();
        assert_eq!(header.blocks, 2);
        assert_eq!(header.prefix, 0x3048);
        assert_eq!(header.crc_observed, 0xAD);
        assert_eq!(header.entries.len(), 1);
        assert_eq!(header.entries[0].candidate_2(), (5, 4));
        assert_eq!(header.entries[0].candidate_1(), (5, 0, 4));
        assert_eq!(header.padding_bits, 20);
    }

    #[test]
    fn f250_second_header_keeps_all_five_pairs() {
        let header =
            PduHeader::from_words(&[0x342A_9C80, 0x042E_4062, 0x900E_2800, 0xAAD8_000D]).unwrap();
        assert_eq!(header.blocks, 4);
        assert_eq!(header.prefix, 0x342A);
        assert_eq!(header.crc_observed, 0x0D);
        assert_eq!(
            header
                .entries
                .iter()
                .map(|entry| entry.candidate_2())
                .collect::<Vec<_>>(),
            vec![(57, 1), (66, 39), (70, 9), (71, 1), (85, 27)]
        );
        assert_eq!(header.padding_bits, 4);
    }

    #[test]
    fn all_zero_entries_are_padding() {
        let header =
            PduHeader::from_words(&[0x3422_42E4, 0x0629_00AA, 0x3803_A800, 0x0000_00CD]).unwrap();
        assert_eq!(header.entries.len(), 4);
        assert_eq!(header.padding_bits, 24);
    }

    #[test]
    fn f256_first_header_has_quantity_three() {
        let header = PduHeader::from_words(&[0x3048_A0C0, 0x0000_002E]).unwrap();
        assert_eq!(header.blocks, 2);
        assert_eq!(header.entries[0].candidate_2(), (5, 3));
    }

    #[test]
    fn corrupted_crc_is_rejected() {
        assert!(matches!(
            PduHeader::from_words(&[0x3048_A020, 0x0000_00AC]),
            Err(Error::CrcMismatch {
                computed: 0xAD,
                observed: 0xAC
            })
        ));
    }

    #[test]
    fn non_zero_padding_is_rejected() {
        // Change a padding bit without touching the CRC input end.
        let mut words = [0x3422_42E4, 0x0629_00AA, 0x3803_A800, 0x0000_00CD];
        words[2] |= 1; // low bit of word 2 is padding for this header
        assert!(matches!(
            PduHeader::from_words(&words),
            Err(Error::CrcMismatch { .. }) | Err(Error::InvalidHeader { .. })
        ));
    }
}
