//! Frozen CRC-8 for PDU headers.
//!
//! The recovered polynomial is `x^8 + x^6 + x^3 + x^2 + 1`, represented by the
//! eight-bit mask `0x4D`.  The register starts at `0xFF`, is processed
//! most-significant-bit first, is not reflected on input or output, and has a
//! final XOR of zero.
//!
//! For every block group, the CRC input is the concatenation of the 32
//! retained bits of each block in resource order, excluding the six zero tail
//! bits.  The final eight bits of that concatenation are the received CRC.

use crate::bits;
use crate::conv::RETAINED_BITS_PER_BLOCK;
use crate::{Error, Result};

/// Polynomial mask without the implicit `x^8` term.
pub const POLYNOMIAL_MASK: u8 = 0x4D;
/// Initial register value.
pub const INITIAL_REGISTER: u8 = 0xFF;
/// Final XOR value.
pub const FINAL_XOR: u8 = 0x00;

/// Compute the CRC over retained bits in transmission order.
pub fn compute(bits: &[u8]) -> Result<u8> {
    bits::validate(bits)?;
    let mut register = INITIAL_REGISTER;
    for &bit in bits {
        let feedback = ((register >> 7) & 1) ^ bit;
        register <<= 1;
        if feedback != 0 {
            register ^= POLYNOMIAL_MASK;
        }
    }
    Ok(register ^ FINAL_XOR)
}

/// Split a retained-bit group into CRC input and received check byte, then
/// verify them.
pub fn verify_group(retained: &[u8]) -> Result<u8> {
    if retained.len() < 8 || retained.len() % RETAINED_BITS_PER_BLOCK != 0 {
        return Err(Error::InvalidHeaderLength {
            blocks: retained.len() / RETAINED_BITS_PER_BLOCK,
            bits: retained.len(),
        });
    }
    let split = retained.len() - 8;
    let computed = compute(&retained[..split])?;
    let observed = bits::to_u32_msb(&retained[split..])? as u8;
    if computed != observed {
        return Err(Error::CrcMismatch { computed, observed });
    }
    Ok(observed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retained(words: &[u32]) -> Vec<u8> {
        let mut bits = bits::bits_from_words(words);
        bits.truncate(words.len() * 32);
        bits
    }

    #[test]
    fn empty_message_returns_initial_register() {
        assert_eq!(compute(&[]).unwrap(), INITIAL_REGISTER);
    }

    #[test]
    fn f250_first_header_crc_is_ad() {
        let bits = retained(&[0x3048_A020, 0x0000_00AD]);
        assert_eq!(bits.len(), 64);
        assert_eq!(compute(&bits[..56]).unwrap(), 0xAD);
        assert_eq!(verify_group(&bits).unwrap(), 0xAD);
    }

    #[test]
    fn f250_second_header_crc_is_0d() {
        let bits = retained(&[0x342A_9C80, 0x042E_4062, 0x900E_2800, 0xAAD8_000D]);
        assert_eq!(bits.len(), 128);
        assert_eq!(compute(&bits[..120]).unwrap(), 0x0D);
        assert_eq!(verify_group(&bits).unwrap(), 0x0D);
    }

    #[test]
    fn flip_in_last_input_bit_changes_the_check_byte() {
        let bits = retained(&[0x3048_A020, 0x0000_00AD]);
        let mut corrupted = bits[..56].to_vec();
        corrupted[55] ^= 1;
        assert_ne!(compute(&corrupted).unwrap(), 0xAD);
    }

    #[test]
    fn rejects_a_corrupted_group() {
        let mut bits = retained(&[0x3048_A020, 0x0000_00AD]);
        bits[3] ^= 1;
        assert!(matches!(
            verify_group(&bits),
            Err(Error::CrcMismatch { .. })
        ));
    }
}
