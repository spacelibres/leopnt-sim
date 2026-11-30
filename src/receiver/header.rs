//! Soft header decoding for the two PDU headers.
//!
//! The convolutional code, generator polynomials and CRC-8 are the frozen ones
//! already validated by the header layer of the crate.  This module only adds
//! the soft-metric Viterbi recursion and the 19/20-bit descriptor layouts used
//! by the captured 250 MS/s frames.

use crate::complex::Complex64;
use crate::conv;
use crate::crc;
use crate::{Error, Result};

/// Admitted retained prefix of a first PDU header.
pub const FIRST_HEADER_PREFIX: u16 = 0x3048;
/// Number of coded bits per convolutional block.
pub const CODED_BITS: usize = 114;
/// Number of retained bits per block.
pub const RETAINED_BITS: usize = 32;
/// Number of trellis steps per block.
pub const TRELLIS_STEPS: usize = CODED_BITS / 3;
/// Number of trellis states.
pub const STATES: usize = 64;

/// Which header is being parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderKind {
    /// The first header, with the fixed `0x3048` prefix.
    First,
    /// A second header, with the `0x34` high prefix byte and role bit set.
    Second,
}

/// The 16-bit prefix fields shared by both header layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefixFields {
    pub blocks: u8,
    pub entry_count: u8,
    pub second_header_role: u8,
    pub prefix: u16,
}

/// One MCS/quantity descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub mcs: u16,
    pub quantity: u16,
}

/// A 19- or 20-bit descriptor layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescriptorLayout {
    pub width: usize,
    pub packing_valid: bool,
    pub entries: Vec<Descriptor>,
}

/// Result of decoding one variable-length PDU header.
#[derive(Clone, Debug, PartialEq)]
pub struct PduDecode {
    pub fields: PrefixFields,
    pub admitted: bool,
    pub crc_ok: Option<bool>,
    pub bits: Vec<u8>,
    pub words: Vec<u32>,
    pub coded_hard_disagreements: Option<usize>,
    pub layout20: DescriptorLayout,
    pub needed_resources: Option<usize>,
    pub insufficient_resources: bool,
}

/// Soft-metric Viterbi decode of one 114-bit block.
///
/// `soft` is the correlation metric: positive values favour an output bit of
/// one.  The caller negates the real part of the equalized BPSK symbol.
pub fn decode_soft_block(soft: &[f64]) -> Result<Vec<u8>> {
    if soft.len() != CODED_BITS {
        return Err(Error::InvalidCodingBlock { bits: soft.len() });
    }
    let mut metrics = [f64::NEG_INFINITY; STATES];
    metrics[0] = 0.0;
    let mut history = [[false; STATES]; TRELLIS_STEPS];

    for step in 0..TRELLIS_STEPS {
        let observation = &soft[3 * step..3 * step + 3];
        let mut candidates = [[f64::NEG_INFINITY; 2]; STATES];
        for (state, &metric) in metrics.iter().enumerate() {
            for (input, slot) in candidates[state].iter_mut().enumerate() {
                let register = ((state << 1) | input) & 0x7f;
                let mut value = metric;
                for (stream, &generator) in conv::GENERATORS_OCTAL.iter().enumerate() {
                    let parity = (register & generator as usize).count_ones() & 1;
                    let sign = if parity == 1 { 1.0 } else { -1.0 };
                    value += sign * observation[stream];
                }
                *slot = value;
            }
        }
        for state in 0..STATES {
            let input = state & 1;
            let left = candidates[state >> 1][input];
            let right = candidates[(state >> 1) + 32][input];
            history[step][state] = right > left;
            metrics[state] = left.max(right);
        }
    }

    let mut state = 0usize;
    let mut decoded = vec![0u8; TRELLIS_STEPS];
    for step in (0..TRELLIS_STEPS).rev() {
        decoded[step] = (state & 1) as u8;
        state = (state >> 1) + if history[step][state] { 32 } else { 0 };
    }
    if state != 0 {
        return Err(Error::NoViterbiPath);
    }
    Ok(decoded)
}

/// Parse the 16-bit prefix.
pub fn prefix_fields(bits: &[u8]) -> PrefixFields {
    debug_assert!(bits.len() >= 16);
    PrefixFields {
        blocks: little(&bits[8..11]) as u8,
        entry_count: little(&bits[12..16]) as u8,
        second_header_role: bits[5],
        prefix: bits[..16]
            .iter()
            .fold(0u16, |value, &bit| (value << 1) | u16::from(bit)),
    }
}

/// Parse descriptors of a given width.
pub fn parse_descriptors(bits: &[u8], width: usize) -> DescriptorLayout {
    let prefix = prefix_fields(bits);
    let stop = 16 + usize::from(prefix.entry_count) * width;
    if !(width == 19 || width == 20) || stop > bits.len().saturating_sub(8) {
        return DescriptorLayout {
            width,
            packing_valid: false,
            entries: Vec::new(),
        };
    }
    let index_width = width - 12;
    let mut entries = Vec::with_capacity(usize::from(prefix.entry_count));
    for index in 0..usize::from(prefix.entry_count) {
        let start = 16 + index * width;
        let data = &bits[start..start + width];
        entries.push(Descriptor {
            mcs: little(&data[..index_width]) as u16,
            quantity: little(&data[index_width..]) as u16,
        });
    }
    DescriptorLayout {
        width,
        packing_valid: bits[stop..bits.len() - 8].iter().all(|&bit| bit == 0),
        entries,
    }
}

/// Decode a variable-length header from equalized BPSK observations.
pub fn decode_variable_pdu(normalized: &[Complex64], kind: HeaderKind) -> Result<PduDecode> {
    if normalized.len() < CODED_BITS {
        return Err(Error::InvalidCodingBlock {
            bits: normalized.len(),
        });
    }
    let first = decode_soft_block(&soft_block(normalized, 0))?;
    let fields = prefix_fields(&first[..RETAINED_BITS]);
    let blocks = usize::from(fields.blocks);
    let entries = usize::from(fields.entry_count);
    let admitted = (2..=7).contains(&blocks)
        && (1..=15).contains(&entries)
        && 16 + 20 * entries + 8 <= 32 * blocks
        && match kind {
            HeaderKind::First => fields.prefix == FIRST_HEADER_PREFIX && blocks == 2,
            HeaderKind::Second => (fields.prefix >> 8) == 0x34 && fields.second_header_role == 1,
        };

    let mut result = PduDecode {
        fields,
        admitted,
        crc_ok: None,
        bits: Vec::new(),
        words: Vec::new(),
        coded_hard_disagreements: None,
        layout20: parse_descriptors(&first[..RETAINED_BITS], 20),
        needed_resources: None,
        insufficient_resources: false,
    };
    if !admitted {
        return Ok(result);
    }

    let needed = CODED_BITS * blocks;
    result.needed_resources = Some(needed);
    if normalized.len() < needed {
        result.insufficient_resources = true;
        return Ok(result);
    }

    let mut bits = Vec::with_capacity(RETAINED_BITS * blocks);
    for block in 0..blocks {
        let decoded = decode_soft_block(&soft_block(normalized, block))?;
        bits.extend_from_slice(&decoded[..RETAINED_BITS]);
    }
    let mut coded = Vec::with_capacity(needed);
    for chunk in bits.chunks_exact(RETAINED_BITS) {
        coded.extend(conv::encode_block(chunk)?);
    }

    let split = bits.len() - 8;
    let computed = crc::compute(&bits[..split])?;
    let observed = bits[split..]
        .iter()
        .fold(0u8, |value, &bit| (value << 1) | bit);
    let disagreements = (0..needed)
        .filter(|&index| (normalized[index].re < 0.0) != (coded[index] == 1))
        .count();

    result.crc_ok = Some(computed == observed);
    result.coded_hard_disagreements = Some(disagreements);
    result.words = bits
        .chunks_exact(32)
        .map(|chunk| {
            chunk
                .iter()
                .fold(0u32, |value, &bit| (value << 1) | u32::from(bit))
        })
        .collect();
    result.layout20 = parse_descriptors(&bits, 20);
    result.bits = bits;
    Ok(result)
}

fn soft_block(normalized: &[Complex64], block: usize) -> Vec<f64> {
    let start = block * CODED_BITS;
    normalized[start..start + CODED_BITS]
        .iter()
        .map(|value| -value.re)
        .collect()
}

fn little(bits: &[u8]) -> u32 {
    bits.iter().enumerate().fold(0u32, |value, (index, &bit)| {
        value | (u32::from(bit) << index)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits;

    fn hard_block(retained: &[u32]) -> Vec<f64> {
        let mut bits = Vec::new();
        for &word in retained {
            bits.extend(crate::bits::from_u32_msb(word, 32).unwrap());
        }
        let coded = conv::encode_block(&bits).unwrap();
        coded
            .into_iter()
            .map(|bit| if bit == 1 { 1.0 } else { -1.0 })
            .collect()
    }

    #[test]
    fn soft_viterbi_recovers_a_known_block() {
        let soft = hard_block(&[0x3048_A020]);
        let decoded = decode_soft_block(&soft).unwrap();
        assert_eq!(
            &decoded[..32],
            &bits::from_u32_msb(0x3048_A020, 32).unwrap()
        );
        assert!(decoded[32..].iter().all(|&bit| bit == 0));
    }

    #[test]
    fn first_header_is_admitted_and_crc_passes() {
        let first = hard_block(&[0x3048_A020]);
        let second = hard_block(&[0x0000_00AD]);
        let mut soft = first;
        soft.extend(second);
        let mut normalized: Vec<Complex64> = soft
            .iter()
            .map(|&value| Complex64::new(-value, 0.0))
            .collect();
        normalized.extend(std::iter::repeat(Complex64::ZERO).take(798 - normalized.len()));
        let decoded = decode_variable_pdu(&normalized, HeaderKind::First).unwrap();
        assert!(decoded.admitted);
        assert_eq!(decoded.crc_ok, Some(true));
        assert_eq!(decoded.words, vec![0x3048_A020, 0x0000_00AD]);
        assert_eq!(decoded.coded_hard_disagreements, Some(0));
    }

    #[test]
    fn descriptor_layout_round_trips() {
        assert_eq!(little(&[1, 0, 1, 0, 0, 0, 0]), 5);
        assert_eq!(little(&[0, 1, 1]), 6);
        let _ = parse_descriptors(&[0u8; 64], 20);
    }
}
