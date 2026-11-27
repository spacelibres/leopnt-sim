//! Bit vectors and the two bit orders used by the format.
//!
//! The documentation uses three distinct conventions:
//!
//! * decoded words are printed as 32-bit hexadecimal numbers, i.e. the first
//!   retained bit is the most significant bit of the word;
//! * the CRC consumes retained bits in the same MSB-first transmission order;
//! * the 20-bit MCS index-length fields use increasing weights in received
//!   order, so the first field bit is the least significant bit.
//!
//! Keeping both accessors in one module avoids mixing the conventions at call
//! sites.

use crate::{Error, Result};

/// Validate that every element is a bit.
pub fn validate(bits: &[u8]) -> Result<()> {
    for &bit in bits {
        if bit > 1 {
            return Err(Error::InvalidBit { value: bit });
        }
    }
    Ok(())
}

/// Expand `bit_count` most-significant bits of `word` into a vector.
pub fn from_u32_msb(word: u32, bit_count: usize) -> Result<Vec<u8>> {
    if bit_count > 32 {
        return Err(Error::InvalidBitLength {
            expected: 32,
            actual: bit_count,
        });
    }
    Ok((0..bit_count)
        .rev()
        .map(|shift| ((word >> shift) & 1) as u8)
        .collect())
}

/// Pack bits most-significant-bit first into one `u32`.
pub fn to_u32_msb(bits: &[u8]) -> Result<u32> {
    if bits.len() > 32 {
        return Err(Error::InvalidBitLength {
            expected: 32,
            actual: bits.len(),
        });
    }
    validate(bits)?;
    Ok(bits
        .iter()
        .fold(0u32, |acc, &bit| (acc << 1) | u32::from(bit)))
}

/// Read a field whose first received bit has weight 2^0.
pub fn value_lsb(bits: &[u8]) -> Result<u32> {
    if bits.len() > 32 {
        return Err(Error::InvalidBitLength {
            expected: 32,
            actual: bits.len(),
        });
    }
    validate(bits)?;
    Ok(bits
        .iter()
        .enumerate()
        .fold(0u32, |acc, (index, &bit)| acc | (u32::from(bit) << index)))
}

/// Read a field whose first received bit has the highest weight.
pub fn value_msb(bits: &[u8]) -> Result<u32> {
    to_u32_msb(bits)
}

/// Group a bit vector into 32-bit words, MSB-first.
pub fn words_from_bits(bits: &[u8]) -> Result<Vec<u32>> {
    if bits.len() % 32 != 0 {
        return Err(Error::InvalidBitLength {
            expected: (bits.len() / 32 + 1) * 32,
            actual: bits.len(),
        });
    }
    bits.chunks_exact(32).map(to_u32_msb).collect()
}

/// Expand 32-bit words into a bit vector, MSB-first.
pub fn bits_from_words(words: &[u32]) -> Vec<u8> {
    let mut bits = Vec::with_capacity(words.len() * 32);
    for &word in words {
        for shift in (0..32).rev() {
            bits.push(((word >> shift) & 1) as u8);
        }
    }
    bits
}

/// Render words in the documentation's `0x........;...` form.
pub fn format_words(words: &[u32]) -> String {
    words
        .iter()
        .map(|word| format!("0x{word:08X}"))
        .collect::<Vec<_>>()
        .join(";")
}

/// Parse a semicolon-separated list of hexadecimal 32-bit words.
pub fn parse_hex_words(text: &str) -> Result<Vec<u32>> {
    let mut words = Vec::new();
    for field in text.split(';') {
        let field = field.trim();
        if field.is_empty() {
            continue;
        }
        let digits = field
            .strip_prefix("0x")
            .or_else(|| field.strip_prefix("0X"))
            .unwrap_or(field);
        let word = u32::from_str_radix(digits, 16).map_err(|_| Error::InvalidNumber {
            field: "hex word",
            value: field.to_string(),
        })?;
        words.push(word);
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_header_prefix_is_msb_first() {
        let bits = from_u32_msb(0x3048_A020, 32).unwrap();
        assert_eq!(
            &bits[..16],
            &[0, 0, 1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0]
        );
    }

    #[test]
    fn mcs_fields_use_increasing_weights() {
        // F250 header 1, first pair: bits 1010000 encode index 5.
        let field = [1, 0, 1, 0, 0, 0, 0];
        assert_eq!(value_lsb(&field).unwrap(), 5);
        assert_eq!(value_msb(&field).unwrap(), 80);
    }

    #[test]
    fn word_bit_roundtrip() {
        let words = [0x3048_A020, 0x0000_00AD];
        let bits = bits_from_words(&words);
        assert_eq!(words_from_bits(&bits).unwrap(), words);
        assert_eq!(format_words(&words), "0x3048A020;0x000000AD");
        assert_eq!(parse_hex_words("0x3048A020; 0xAD").unwrap(), words);
    }

    #[test]
    fn rejects_non_bits() {
        assert!(matches!(
            to_u32_msb(&[1, 2]),
            Err(Error::InvalidBit { value: 2 })
        ));
    }
}
