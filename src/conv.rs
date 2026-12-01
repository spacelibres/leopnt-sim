//! Rate-1/3, constraint-length-7 convolutional code for the PDU headers.
//!
//! The recovered generator polynomials are `(155, 123, 137)` in octal.  With
//! delay zero at the right-hand end of the paper's tap strings:
//!
//! ```text
//! g0 = 1 + x^2 + x^3 + x^5 + x^6
//! g1 = 1 + x + x^4 + x^6
//! g2 = 1 + x + x^2 + x^3 + x^4 + x^6
//! ```
//!
//! Each 114-bit coding block carries 32 retained input bits followed by six
//! zero tail bits.  The three output streams are serialized interleaved:
//! `c_a[n] = d[3n + a]`.

use crate::bits;
use crate::{Error, Result};

pub const CONSTRAINT_LENGTH: usize = 7;
pub const MEMORY: usize = CONSTRAINT_LENGTH - 1;
pub const STATES: usize = 1 << MEMORY;
pub const RETAINED_BITS_PER_BLOCK: usize = 32;
pub const TAIL_BITS: usize = 6;
pub const INPUT_BITS_PER_BLOCK: usize = RETAINED_BITS_PER_BLOCK + TAIL_BITS;
pub const CODED_BITS_PER_BLOCK: usize = INPUT_BITS_PER_BLOCK * 3;
pub const GENERATORS_OCTAL: [u32; 3] = [0o155, 0o123, 0o137];

/// Generator taps from delay zero to delay six.
pub const GENERATORS: [[u8; CONSTRAINT_LENGTH]; 3] = [
    [1, 0, 1, 1, 0, 1, 1],
    [1, 1, 0, 0, 1, 0, 1],
    [1, 1, 1, 1, 1, 0, 1],
];

const INFINITE_METRIC: u32 = u32::MAX / 4;

/// Encode a bit sequence, optionally appending the six zero tail bits.
pub fn encode(input: &[u8], terminate: bool) -> Result<Vec<u8>> {
    bits::validate(input)?;
    let mut encoded = Vec::with_capacity((input.len() + usize::from(terminate) * TAIL_BITS) * 3);
    let mut state = 0u8;
    for &bit in input {
        emit(&mut state, bit, &mut encoded);
    }
    if terminate {
        for _ in 0..TAIL_BITS {
            emit(&mut state, 0, &mut encoded);
        }
    }
    Ok(encoded)
}

/// Encode one header block: 32 retained bits plus the six zero tail bits.
pub fn encode_block(retained: &[u8]) -> Result<Vec<u8>> {
    if retained.len() != RETAINED_BITS_PER_BLOCK {
        return Err(Error::InvalidBitLength {
            expected: RETAINED_BITS_PER_BLOCK,
            actual: retained.len(),
        });
    }
    encode(retained, true)
}

/// Encoder transition for one input bit.
///
/// State bit `i` stores `u[n - 1 - i]`, so the next state shifts left and the
/// new input enters at bit zero.
pub fn transition(state: u8, input: u8) -> ([u8; 3], u8) {
    debug_assert!(state < STATES as u8);
    debug_assert!(input <= 1);
    let mut outputs = [0u8; 3];
    for (output, taps) in outputs.iter_mut().zip(GENERATORS) {
        let mut value = taps[0] & input;
        for (delay, &tap) in taps.iter().enumerate().skip(1) {
            value ^= tap & ((state >> (delay - 1)) & 1);
        }
        *output = value;
    }
    let next_state = ((state << 1) & (STATES as u8 - 1)) | input;
    (outputs, next_state)
}

fn emit(state: &mut u8, input: u8, encoded: &mut Vec<u8>) {
    let (outputs, next_state) = transition(*state, input);
    encoded.extend_from_slice(&outputs);
    *state = next_state;
}

/// Result of Viterbi decoding one block.
#[derive(Clone, Debug)]
pub struct DecodedBlock {
    /// All trellis inputs, including the six tail bits.
    pub input: Vec<u8>,
    /// The first 32 inputs, i.e. the retained word bits.
    pub retained: Vec<u8>,
    /// Whether the final six inputs are all zero.
    pub tail_ok: bool,
    /// Re-encoding of the retained bits with a zero tail.
    pub reencoded: Vec<u8>,
    /// Number of re-encoded bits that differ from the received bits.
    pub mismatches: usize,
    /// Hamming path metric of the selected path.
    pub metric: u32,
}

impl DecodedBlock {
    /// Require the zero tail and an exact re-encoding match, as in the paper.
    pub fn validate_strict(&self) -> Result<()> {
        self.validate_strict_at(0)
    }

    /// Same check, reporting the offending block index.
    pub fn validate_strict_at(&self, block: usize) -> Result<()> {
        if !self.tail_ok {
            return Err(Error::NonZeroTail { block });
        }
        if self.mismatches != 0 {
            return Err(Error::ReencodingMismatch {
                block,
                mismatches: self.mismatches,
            });
        }
        Ok(())
    }
}

/// Decode one 114-bit coding block.
pub fn decode_block(coded: &[u8]) -> Result<DecodedBlock> {
    if coded.len() != CODED_BITS_PER_BLOCK {
        return Err(Error::InvalidCodingBlock { bits: coded.len() });
    }
    decode(coded)
}

/// Viterbi decode any number of trellis steps (three coded bits per step).
///
/// The path starts in state zero and is required to end in state zero.
pub fn decode(coded: &[u8]) -> Result<DecodedBlock> {
    bits::validate(coded)?;
    if coded.len() % 3 != 0 {
        return Err(Error::InvalidCodingBlock { bits: coded.len() });
    }
    let steps = coded.len() / 3;
    if steps == 0 {
        return Ok(DecodedBlock {
            input: Vec::new(),
            retained: Vec::new(),
            tail_ok: true,
            reencoded: Vec::new(),
            mismatches: 0,
            metric: 0,
        });
    }

    let mut metrics = vec![INFINITE_METRIC; STATES];
    metrics[0] = 0;
    let mut predecessors = vec![vec![0u8; STATES]; steps];
    let mut previous_inputs = vec![vec![0u8; STATES]; steps];

    for step in 0..steps {
        let received = &coded[3 * step..3 * step + 3];
        let mut next_metrics = vec![INFINITE_METRIC; STATES];
        for (state, &state_metric) in metrics.iter().enumerate() {
            if state_metric == INFINITE_METRIC {
                continue;
            }
            for input in 0..=1u8 {
                let (outputs, next_state) = transition(state as u8, input);
                let metric = state_metric + hamming3(&outputs, received);
                if metric < next_metrics[next_state as usize] {
                    next_metrics[next_state as usize] = metric;
                    predecessors[step][next_state as usize] = state as u8;
                    previous_inputs[step][next_state as usize] = input;
                }
            }
        }
        metrics = next_metrics;
    }

    if metrics[0] == INFINITE_METRIC {
        return Err(Error::NoViterbiPath);
    }

    let mut input = vec![0u8; steps];
    let mut state = 0u8;
    for step in (0..steps).rev() {
        input[step] = previous_inputs[step][state as usize];
        state = predecessors[step][state as usize];
    }
    debug_assert_eq!(state, 0, "backtracking must reach the initial state");

    let retained_len = steps.saturating_sub(TAIL_BITS).min(RETAINED_BITS_PER_BLOCK);
    let retained = input[..retained_len].to_vec();
    let tail_ok = input[retained_len..].iter().all(|&bit| bit == 0);

    let reencoded = if retained.len() == RETAINED_BITS_PER_BLOCK {
        encode_block(&retained)?
    } else {
        encode(&retained, true)?
    };
    let mismatches = reencoded
        .iter()
        .zip(coded)
        .filter(|(left, right)| left != right)
        .count()
        + reencoded.len().abs_diff(coded.len());

    Ok(DecodedBlock {
        input,
        retained,
        tail_ok,
        reencoded,
        mismatches,
        metric: metrics[0],
    })
}

/// One mask bit per output stream, used to test the frozen bit polarity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputPolarity(pub [bool; 3]);

impl OutputPolarity {
    pub fn from_mask(mask: u8) -> Self {
        Self([mask & 1 != 0, mask & 2 != 0, mask & 4 != 0])
    }

    /// Apply the polarity mask to interleaved coded bits.
    pub fn apply(self, bits: &[u8]) -> Vec<u8> {
        bits.iter()
            .enumerate()
            .map(|(index, &bit)| bit ^ u8::from(self.0[index % 3]))
            .collect()
    }
}

/// Decode a block under an assumed output polarity.
pub fn decode_block_with_polarity(coded: &[u8], polarity: OutputPolarity) -> Result<DecodedBlock> {
    let masked = polarity.apply(coded);
    let mut decoded = decode_block(&masked)?;
    // Report the re-encoded stream in the received convention as well.
    decoded.reencoded = polarity.apply(&decoded.reencoded);
    Ok(decoded)
}

/// Try all eight output-polarity masks and return those that pass both checks.
pub fn decode_block_auto_polarity(coded: &[u8]) -> Result<Vec<(OutputPolarity, DecodedBlock)>> {
    let mut accepted = Vec::new();
    for mask in 0..8u8 {
        let polarity = OutputPolarity::from_mask(mask);
        let decoded = decode_block_with_polarity(coded, polarity)?;
        if decoded.tail_ok && decoded.mismatches == 0 {
            accepted.push((polarity, decoded));
        }
    }
    if accepted.is_empty() {
        return Err(Error::NoViterbiPath);
    }
    Ok(accepted)
}

fn hamming3(left: &[u8; 3], right: &[u8]) -> u32 {
    debug_assert_eq!(right.len(), 3);
    u32::from(left[0] != right[0]) + u32::from(left[1] != right[1]) + u32::from(left[2] != right[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> Vec<u8> {
        let mut bits = Vec::new();
        for value in [0x30u8, 0x48, 0xA0, 0x20] {
            bits.extend(bits::from_u32_msb(u32::from(value), 8).unwrap());
        }
        bits
    }

    #[test]
    fn transition_matches_tap_strings() {
        assert_eq!(transition(0, 0), ([0, 0, 0], 0));
        assert_eq!(transition(0, 1), ([1, 1, 1], 1));
        assert_eq!(transition(1, 0), ([0, 1, 1], 2));
        assert_eq!(transition(1, 1), ([1, 0, 0], 3));
    }

    #[test]
    fn block_is_114_bits_with_six_zero_tail_inputs() {
        let encoded = encode_block(&payload()).unwrap();
        assert_eq!(encoded.len(), CODED_BITS_PER_BLOCK);
        let decoded = decode_block(&encoded).unwrap();
        assert_eq!(decoded.input.len(), INPUT_BITS_PER_BLOCK);
        assert_eq!(decoded.retained, payload());
        assert!(decoded.tail_ok);
        assert_eq!(decoded.mismatches, 0);
        assert_eq!(decoded.metric, 0);
        decoded.validate_strict().unwrap();
    }

    #[test]
    fn corrects_a_single_bit_error() {
        let encoded = encode_block(&payload()).unwrap();
        let mut received = encoded.clone();
        received[17] ^= 1;
        let decoded = decode_block(&received).unwrap();
        assert_eq!(decoded.retained, payload());
        assert!(decoded.tail_ok);
        assert_eq!(decoded.mismatches, 1);
    }

    #[test]
    fn all_zero_block_decodes_to_zero() {
        let decoded = decode_block(&[0; CODED_BITS_PER_BLOCK]).unwrap();
        assert!(decoded.retained.iter().all(|&bit| bit == 0));
        assert!(decoded.tail_ok);
        assert_eq!(decoded.mismatches, 0);
    }

    #[test]
    fn auto_polarity_recovers_an_inverted_output_stream() {
        let encoded = encode_block(&payload()).unwrap();
        let polarity = OutputPolarity([true, false, false]);
        let received = polarity.apply(&encoded);
        let accepted = decode_block_auto_polarity(&received).unwrap();
        assert!(accepted.iter().any(|(candidate, decoded)| {
            *candidate == polarity && decoded.retained == payload()
        }));
    }

    #[test]
    fn rejects_wrong_block_length() {
        assert!(matches!(
            decode_block(&[0; 113]),
            Err(Error::InvalidCodingBlock { bits: 113 })
        ));
    }
}
