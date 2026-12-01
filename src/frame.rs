//! Frame-level unpacking orchestration.
//!
//! The layer connects the documented stages without assuming an unreported RF
//! front end.  Callers provide either
//!
//! * hard-decision coded bits for each PDU header, or
//! * a closure that returns the equalized observation for a resource.
//!
//! The closure form performs the frozen PN derotation and BPSK decision here.
//! PSS/SSS timing, channel estimation, and residual tracking remain the
//! responsibility of the caller, because the repository does not publish those
//! receiver parameters.

use crate::allocation::{build_working_map, AllocationMap, MapInputs, CODE5};
use crate::bpsk;
use crate::complex::Complex32;
use crate::conv::{self, OutputPolarity, CODED_BITS_PER_BLOCK};
use crate::grid::{Resource, ResourceRange};
use crate::header::PduHeader;
use crate::pn::Pn15;
use crate::{Error, Result};

/// The three verified resource ranges of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRanges {
    pub pdu1: ResourceRange,
    pub code5: ResourceRange,
    pub pdu2: ResourceRange,
}

/// Headers and allocation map recovered from one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnpackedFrame {
    pub header1: PduHeader,
    pub header2: PduHeader,
    pub map: AllocationMap,
}

/// Decode one header from `blocks` consecutive 114-bit coding blocks.
///
/// The paper's acceptance rule is enforced: every block must end in the six
/// zero tail bits, and re-encoding must reproduce every received coded bit.
pub fn decode_header(coded: &[u8], blocks: usize) -> Result<(PduHeader, Vec<conv::DecodedBlock>)> {
    let expected = blocks * CODED_BITS_PER_BLOCK;
    if coded.len() != expected {
        return Err(Error::InvalidHeaderLength {
            blocks,
            bits: coded.len(),
        });
    }

    let mut retained = Vec::with_capacity(blocks * conv::RETAINED_BITS_PER_BLOCK);
    let mut decoded_blocks = Vec::with_capacity(blocks);
    for (index, chunk) in coded.chunks_exact(CODED_BITS_PER_BLOCK).enumerate() {
        let decoded = conv::decode_block(chunk)?;
        decoded.validate_strict_at(index)?;
        retained.extend_from_slice(&decoded.retained);
        decoded_blocks.push(decoded);
    }

    let header = PduHeader::from_retained(&retained)?;
    Ok((header, decoded_blocks))
}

/// Decode one header while testing all eight output-polarity masks.
///
/// The paper fixes bit polarity as part of the receiver convention, but the
/// polarity mask is not exposed as a separate field in the published tables.
/// This routine accepts a mask only when every block has a zero tail, every
/// re-encoded bit matches, and the reconstructed header passes its CRC.  A
/// unique candidate is required; zero or multiple candidates are reported as
/// errors rather than guessed.
pub fn decode_header_auto(
    coded: &[u8],
    blocks: usize,
) -> Result<(PduHeader, OutputPolarity, Vec<conv::DecodedBlock>)> {
    let expected = blocks * CODED_BITS_PER_BLOCK;
    if coded.len() != expected {
        return Err(Error::InvalidHeaderLength {
            blocks,
            bits: coded.len(),
        });
    }

    let mut accepted = Vec::new();
    for mask in 0..8u8 {
        let polarity = OutputPolarity::from_mask(mask);
        let mut retained = Vec::with_capacity(blocks * conv::RETAINED_BITS_PER_BLOCK);
        let mut decoded_blocks = Vec::with_capacity(blocks);
        let mut consistent = true;
        for (index, chunk) in coded.chunks_exact(CODED_BITS_PER_BLOCK).enumerate() {
            let decoded = conv::decode_block_with_polarity(chunk, polarity)?;
            if decoded.validate_strict_at(index).is_err() {
                consistent = false;
                break;
            }
            retained.extend_from_slice(&decoded.retained);
            decoded_blocks.push(decoded);
        }
        if !consistent {
            continue;
        }
        if let Ok(header) = PduHeader::from_retained(&retained) {
            accepted.push((header, polarity, decoded_blocks));
        }
    }

    match accepted.len() {
        0 => Err(Error::NoViterbiPath),
        1 => Ok(accepted.pop().expect("one accepted candidate")),
        _ => Err(Error::InvalidHeader {
            reason: "multiple output-polarity candidates passed the CRC".to_string(),
        }),
    }
}

/// Decode both headers and rebuild the conditional allocation map.
pub fn unpack_headers(
    pdu1_coded: &[u8],
    pdu2_coded: &[u8],
    pdu2_blocks: usize,
    ranges: FrameRanges,
) -> Result<UnpackedFrame> {
    let (header1, _) = decode_header(pdu1_coded, 2)?;
    let (header2, _) = decode_header(pdu2_coded, pdu2_blocks)?;
    let map = build_working_map(&MapInputs {
        header1: &header1,
        header2: &header2,
        pdu1: ranges.pdu1,
        code5: ranges.code5,
        pdu2: ranges.pdu2,
    })?;
    Ok(UnpackedFrame {
        header1,
        header2,
        map,
    })
}

/// Derotate and hard-decide observations that follow `range` in scan order.
pub fn bits_from_observations(
    range: ResourceRange,
    pn: &Pn15,
    observations: &[Complex32],
) -> Result<Vec<u8>> {
    if observations.len() != range.symbols {
        return Err(Error::InvalidBitLength {
            expected: range.symbols,
            actual: observations.len(),
        });
    }
    Ok(range
        .iter()
        .zip(observations)
        .map(|(resource, &observation)| bpsk::hard_decision(pn.derotate(observation, resource)))
        .collect())
}

/// Derotate and hard-decide observations supplied by a symbol source.
pub fn bits_from_source<F>(range: ResourceRange, pn: &Pn15, mut symbol: F) -> Result<Vec<u8>>
where
    F: FnMut(Resource) -> Result<Complex32>,
{
    let mut bits = Vec::with_capacity(range.symbols);
    for resource in range.iter() {
        let observation = symbol(resource)?;
        bits.push(bpsk::hard_decision(pn.derotate(observation, resource)));
    }
    Ok(bits)
}

/// Split a code-5 allocation into codewords of 2048 hard bits.
///
/// The code-5 sparse parity-check matrix is not published in this repository,
/// so this function only performs the documented codeword split; it does not
/// claim an LDPC syndrome check.
pub fn split_code5_words(coded_bits: &[u8], words: u16) -> Result<Vec<Vec<u8>>> {
    let expected = usize::from(words) * CODE5.code_bits;
    if coded_bits.len() != expected {
        return Err(Error::InvalidBitLength {
            expected,
            actual: coded_bits.len(),
        });
    }
    crate::bits::validate(coded_bits)?;
    Ok(coded_bits
        .chunks_exact(CODE5.code_bits)
        .map(|chunk| chunk.to_vec())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits;
    use crate::grid::Resource;

    fn range(start: (u16, u16), end: (u16, u16)) -> ResourceRange {
        ResourceRange::new(
            Resource::new(start.0, start.1).unwrap(),
            Resource::new(end.0, end.1).unwrap(),
        )
        .unwrap()
    }

    fn f250_ranges() -> FrameRanges {
        FrameRanges {
            pdu1: range((2, 0), (2, 227)),
            code5: range((2, 228), (10, 387)),
            pdu2: range((10, 388), (10, 843)),
        }
    }

    fn encode_header(words: &[u32]) -> Vec<u8> {
        let mut coded = Vec::new();
        for word in bits::bits_from_words(words).chunks_exact(32) {
            coded.extend(conv::encode_block(word).unwrap());
        }
        coded
    }

    #[test]
    fn synthetic_f250_headers_rebuild_the_map() {
        let pdu1 = encode_header(&[0x3048_A020, 0x0000_00AD]);
        let pdu2 = encode_header(&[0x342A_9C80, 0x042E_4062, 0x900E_2800, 0xAAD8_000D]);
        let unpacked = unpack_headers(&pdu1, &pdu2, 4, f250_ranges()).unwrap();
        assert_eq!(unpacked.header1.prefix, 0x3048);
        assert_eq!(unpacked.header1.entries[0].candidate_2(), (5, 4));
        assert_eq!(unpacked.header2.entries.len(), 5);
        assert_eq!(unpacked.map.regions.len(), 9);
        assert_eq!(unpacked.map.total_symbols(), crate::grid::NON_PILOT_TOTAL);
    }

    #[test]
    fn pn_and_bpsk_recovers_the_coded_bits() {
        let coded = encode_header(&[0x3048_A020, 0x0000_00AD]);
        let ranges = f250_ranges();
        let pn = Pn15::new();
        let observations: Vec<Complex32> = ranges
            .pdu1
            .iter()
            .zip(&coded)
            .map(|(resource, &bit)| pn.reference(resource) * (1.0 - 2.0 * f32::from(bit)))
            .collect();

        let recovered = bits_from_observations(ranges.pdu1, &pn, &observations).unwrap();
        assert_eq!(recovered, coded);
        let (header, _) = decode_header(&recovered, 2).unwrap();
        assert_eq!(header.crc_observed, 0xAD);
    }

    #[test]
    fn symbol_source_form_matches_slice_form() {
        let coded = encode_header(&[0x3048_A020, 0x0000_00AD]);
        let ranges = f250_ranges();
        let pn = Pn15::new();
        let observations: Vec<Complex32> = ranges
            .pdu1
            .iter()
            .zip(&coded)
            .map(|(resource, &bit)| pn.reference(resource) * (1.0 - 2.0 * f32::from(bit)))
            .collect();

        let mut index = 0;
        let recovered = bits_from_source(ranges.pdu1, &pn, |_| {
            let sample = observations[index];
            index += 1;
            Ok(sample)
        })
        .unwrap();
        assert_eq!(recovered, coded);
    }

    #[test]
    fn code5_split_uses_2048_bit_words() {
        let coded = vec![1u8; 4 * 2048];
        let words = split_code5_words(&coded, 4).unwrap();
        assert_eq!(words.len(), 4);
        assert!(words.iter().all(|word| word.len() == 2048));
        assert!(matches!(
            split_code5_words(&coded, 3),
            Err(Error::InvalidBitLength { .. })
        ));
    }

    #[test]
    fn auto_polarity_recovers_a_masked_header() {
        let coded = encode_header(&[0x3048_A020, 0x0000_00AD]);
        let polarity = OutputPolarity([true, false, true]);
        let received = polarity.apply(&coded);
        let (header, found, blocks) = decode_header_auto(&received, 2).unwrap();
        assert_eq!(found, polarity);
        assert_eq!(header.crc_observed, 0xAD);
        assert_eq!(blocks.len(), 2);
    }

    #[test]
    fn strict_decoding_rejects_a_corrupted_block() {
        let mut coded = encode_header(&[0x3048_A020, 0x0000_00AD]);
        // Flip enough bits that re-encoding cannot reproduce the received block.
        for bit in coded.iter_mut().take(30).step_by(2) {
            *bit ^= 1;
        }
        assert!(decode_header(&coded, 2).is_err());
    }
}
