//! Fixed-width GF(2) row operations.
//!
//! Code 5 uses at most 2048 bits per row, so a row is a `[u64; 32]` bitset.
//! Bit zero is the first systematic coordinate.

use crate::bits;
use crate::{Error, Result};

/// Maximum row width used by Code 5.
pub const MAX_BITS: usize = 2048;
/// Number of `u64` words in one row.
pub const WORDS: usize = MAX_BITS / 64;

/// A fixed-width binary row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitRow {
    words: [u64; WORDS],
}

impl BitRow {
    pub const fn zero() -> Self {
        Self { words: [0; WORDS] }
    }

    /// Build a row from bits in transmission order.
    pub fn from_bits(bits: &[u8]) -> Result<Self> {
        if bits.len() > MAX_BITS {
            return Err(Error::InvalidBitLength {
                expected: MAX_BITS,
                actual: bits.len(),
            });
        }
        bits::validate(bits)?;
        let mut row = Self::zero();
        for (index, &bit) in bits.iter().enumerate() {
            if bit != 0 {
                row.set(index);
            }
        }
        Ok(row)
    }

    pub fn bit(&self, index: usize) -> bool {
        debug_assert!(index < MAX_BITS);
        (self.words[index / 64] >> (index % 64)) & 1 != 0
    }

    pub fn set(&mut self, index: usize) {
        debug_assert!(index < MAX_BITS);
        self.words[index / 64] |= 1 << (index % 64);
    }

    pub fn xor_assign(&mut self, other: &Self) {
        for (left, right) in self.words.iter_mut().zip(other.words) {
            *left ^= right;
        }
    }

    pub fn weight(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    pub fn is_zero(&self) -> bool {
        self.words.iter().all(|&word| word == 0)
    }

    /// Highest set bit, if any.
    pub fn highest_bit(&self) -> Option<usize> {
        for (word_index, &word) in self.words.iter().enumerate().rev() {
            if word != 0 {
                return Some(word_index * 64 + (63 - word.leading_zeros() as usize));
            }
        }
        None
    }

    /// Visit every set bit in increasing order.
    pub fn for_each_one(&self, mut visit: impl FnMut(usize)) {
        for (word_index, &word) in self.words.iter().enumerate() {
            let mut bits = word;
            while bits != 0 {
                let offset = bits.trailing_zeros() as usize;
                visit(word_index * 64 + offset);
                bits &= bits - 1;
            }
        }
    }

    /// Expand the first `count` bits into a bit vector.
    pub fn to_bits(&self, count: usize) -> Vec<u8> {
        (0..count).map(|index| u8::from(self.bit(index))).collect()
    }

    /// Move `[start, start + len)` down to `[0, len)`.
    pub fn extract(&self, start: usize, len: usize) -> Self {
        debug_assert!(start + len <= MAX_BITS);
        let mut out = Self::zero();
        self.for_each_one(|bit| {
            if bit >= start && bit < start + len {
                out.set(bit - start);
            }
        });
        out
    }
}

/// Rank of a set of rows over GF(2).
pub fn rank(rows: &[BitRow]) -> usize {
    let mut basis: Vec<Option<BitRow>> = vec![None; MAX_BITS];
    let mut rank = 0;
    for &row in rows {
        let mut value = row;
        while let Some(pivot) = value.highest_bit() {
            if let Some(reference) = basis[pivot] {
                value.xor_assign(&reference);
            } else {
                basis[pivot] = Some(value);
                rank += 1;
                break;
            }
        }
    }
    rank
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_bit_weight_and_extract() {
        let mut row = BitRow::zero();
        row.set(0);
        row.set(5);
        row.set(1024);
        assert_eq!(row.weight(), 3);
        assert!(row.bit(5));
        assert!(!row.bit(6));
        assert_eq!(row.highest_bit(), Some(1024));

        let low = row.extract(0, 1024);
        assert_eq!(low.weight(), 2);
        assert!(low.bit(0) && low.bit(5));
        let high = row.extract(1024, 1024);
        assert_eq!(high.weight(), 1);
        assert!(high.bit(0));
    }

    #[test]
    fn rank_of_dependent_rows() {
        let mut a = BitRow::zero();
        a.set(1);
        a.set(3);
        let mut b = BitRow::zero();
        b.set(2);
        let mut c = BitRow::zero();
        c.set(1);
        c.set(2);
        c.set(3);
        assert_eq!(rank(&[a, b, c]), 2);
    }
}
