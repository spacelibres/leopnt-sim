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

/// Parse a hexadecimal byte string (optional `0x`, whitespace ignored).
pub fn parse_hex_bytes(text: &str) -> Result<Vec<u8>> {
    let cleaned: String = text
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    if cleaned.len() % 2 != 0 {
        return Err(Error::InvalidBitLength {
            expected: cleaned.len() + 1,
            actual: cleaned.len(),
        });
    }
    let mut bytes = Vec::with_capacity(cleaned.len() / 2);
    for pair in cleaned.as_bytes().chunks_exact(2) {
        let pair = std::str::from_utf8(pair).map_err(|_| Error::InvalidNumber {
            field: "hex byte",
            value: text.to_string(),
        })?;
        let byte = u8::from_str_radix(pair, 16).map_err(|_| Error::InvalidNumber {
            field: "hex byte",
            value: pair.to_string(),
        })?;
        bytes.push(byte);
    }
    Ok(bytes)
}

/// Render bytes as lowercase hexadecimal without separators.
pub fn format_hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// SHA-256 of the actual input on both native and web receivers.
pub fn sha256_hex(bytes: &[u8]) -> Option<String> {
    use sha2::{Digest, Sha256};
    Some(format_hex_bytes(&Sha256::digest(bytes)))
}

/// Expand bytes into bits, most-significant bit first.
pub fn bytes_to_bits_msb(bytes: &[u8]) -> Vec<u8> {
    let mut bits = Vec::with_capacity(bytes.len() * 8);
    for &byte in bytes {
        for shift in (0..8).rev() {
            bits.push((byte >> shift) & 1);
        }
    }
    bits
}

/// Pack bits into bytes, most-significant bit first.
pub fn bits_to_bytes_msb(bits: &[u8]) -> Result<Vec<u8>> {
    validate(bits)?;
    if bits.len() % 8 != 0 {
        return Err(Error::InvalidBitLength {
            expected: (bits.len() / 8 + 1) * 8,
            actual: bits.len(),
        });
    }
    Ok(bits
        .chunks_exact(8)
        .map(|chunk| chunk.iter().fold(0u8, |byte, &bit| (byte << 1) | bit))
        .collect())
}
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
    fn hex_bytes_and_bits_roundtrip() {
        let bytes = parse_hex_bytes("0x30 48a0 20").unwrap();
        assert_eq!(bytes, vec![0x30, 0x48, 0xA0, 0x20]);
        assert_eq!(format_hex_bytes(&bytes), "3048a020");
        let bits = bytes_to_bits_msb(&bytes);
        assert_eq!(&bits[..8], &[0, 0, 1, 1, 0, 0, 0, 0]);
        assert_eq!(bits_to_bytes_msb(&bits).unwrap(), bytes);
    }

    #[test]
    fn rejects_odd_hex_byte_strings() {
        assert!(matches!(
            parse_hex_bytes("abc"),
            Err(Error::InvalidBitLength { .. })
        ));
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
