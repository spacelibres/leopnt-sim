//! Code 5: rate-1/2 QC-LDPC code from Figure 12(a).
//!
//! The frozen base support is 8 check rows by 16 block columns at lifting
//! factor 128.  Block columns 0–7 are systematic and 8–15 are parity.  A zero
//! entry is an identity circulant, a dash is a zero block, and any other value
//! is the cyclic shift of the identity.
//!
//! Expanding the eight base rows gives a 1024 × 2048 binary matrix `H` with
//! row weight six and column weights two, three, or four.  `Hp` (the last 1024
//! columns) is nonsingular, so parity is reconstructed from the first 1024
//! systematic bits:
//!
//! ```text
//! H = [Hu | Hp],   Hp p^T = Hu u^T,   p^T = M u^T,   P = M^T,
//! M = Hp^-1 Hu.
//! ```
//!
//! Decoding uses normalized min-sum with `eta = 0.8`, matching the paper.
//!
//! Figure 12(a) prints the shift magnitudes but not the circulant orientation.
//! This implementation uses `column = c*Z + (j + shift) mod Z`.  The reverse
//! orientation produces the same rank and weight structure, so a real Code 5
//! codeword is required to confirm the choice.

use crate::bits;
use crate::code5::gf2::{self, BitRow};
use crate::{Error, Result};

pub const Z: usize = 128;
pub const N: usize = 2048;
pub const K: usize = 1024;
pub const PARITY: usize = N - K;
pub const BASE_ROWS: usize = 8;
pub const BASE_COLS: usize = 16;
pub const CHECK_NODES: usize = BASE_ROWS * Z;
pub const DEFAULT_ITERATIONS: usize = 45;
pub const DEFAULT_ETA: f32 = 0.8;

/// Figure 12(a): eight seed rows over sixteen Z-bit blocks.
///
/// `None` is a missing connection; `Some(s)` is the cyclic shift of the
/// identity, with `Some(0)` representing an unshifted identity.
pub const BASE_MATRIX: [[Option<u8>; BASE_COLS]; BASE_ROWS] = [
    [
        Some(13),
        None,
        None,
        None,
        None,
        None,
        Some(63),
        Some(42),
        Some(0),
        Some(43),
        None,
        None,
        Some(13),
        None,
        None,
        None,
    ],
    [
        None,
        None,
        None,
        Some(34),
        None,
        Some(98),
        Some(127),
        None,
        Some(0),
        None,
        None,
        Some(5),
        None,
        None,
        None,
        Some(34),
    ],
    [
        None,
        Some(69),
        None,
        None,
        Some(69),
        None,
        None,
        Some(116),
        None,
        Some(0),
        Some(43),
        None,
        None,
        Some(69),
        None,
        None,
    ],
    [
        None,
        None,
        Some(127),
        None,
        Some(30),
        Some(121),
        None,
        None,
        None,
        None,
        Some(0),
        Some(68),
        None,
        None,
        Some(127),
        None,
    ],
    [
        Some(0),
        None,
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(103),
        Some(105),
        Some(0),
        None,
    ],
    [
        None,
        Some(0),
        None,
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(53),
        Some(74),
        Some(45),
    ],
    [
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(0),
        None,
        Some(89),
        None,
        Some(8),
        Some(119),
    ],
    [
        None,
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(0),
        None,
        None,
        None,
        Some(0),
        Some(97),
        Some(112),
        None,
        Some(35),
    ],
];

/// Decoder controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecodeConfig {
    pub max_iterations: usize,
    pub eta: f32,
}

impl Default for DecodeConfig {
    fn default() -> Self {
        Self {
            max_iterations: DEFAULT_ITERATIONS,
            eta: DEFAULT_ETA,
        }
    }
}

/// Result of a Code 5 decode.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodeResult {
    pub bits: Vec<u8>,
    pub iterations: usize,
    pub syndrome_weight: usize,
    pub converged: bool,
}

impl DecodeResult {
    pub fn systematic_bytes(&self) -> Vec<u8> {
        bits_to_bytes_msb(&self.bits[..K])
    }
}

/// The frozen Code 5 code.
pub struct Code5Code {
    h_rows: Vec<BitRow>,
    p_rows: Vec<BitRow>,
    check_vars: Vec<[usize; 6]>,
    check_edges: Vec<[usize; 6]>,
    var_edges: Vec<Vec<usize>>,
    column_weights: [usize; 5],
    h_rank: usize,
    hp_rank: usize,
}

static DEFAULT_CODE: std::sync::OnceLock<Code5Code> = std::sync::OnceLock::new();

/// The process-wide frozen code.
///
/// Construction is deterministic.  A panic here indicates an internal
/// structural error, not bad user input.
pub fn default_code() -> &'static Code5Code {
    DEFAULT_CODE.get_or_init(|| Code5Code::new().expect("the frozen Code 5 base matrix must build"))
}

impl Code5Code {
    /// Build H, verify its structure, and derive the parity generator P.
    pub fn new() -> Result<Self> {
        let mut h_rows = Vec::with_capacity(CHECK_NODES);
        for (base_row_index, base_row) in BASE_MATRIX.iter().enumerate() {
            for shift_row in 0..Z {
                let mut row = BitRow::zero();
                for (block, shift) in base_row.iter().enumerate() {
                    if let Some(shift) = shift {
                        let column = block * Z + (shift_row + usize::from(*shift)) % Z;
                        row.set(column);
                    }
                }
                if row.weight() != 6 {
                    return Err(Error::Code5Structure {
                        reason: format!(
                            "base row {base_row_index} shift row {shift_row} has weight {}",
                            row.weight()
                        ),
                    });
                }
                h_rows.push(row);
            }
        }

        let h_rank = gf2::rank(&h_rows);
        let hp_rows: Vec<BitRow> = h_rows.iter().map(|row| row.extract(K, PARITY)).collect();
        let hp_rank = gf2::rank(&hp_rows);
        if h_rank != K {
            return Err(Error::Code5Structure {
                reason: format!("H rank is {h_rank}, expected {K}"),
            });
        }
        if hp_rank != K {
            return Err(Error::Code5Structure {
                reason: format!("Hp rank is {hp_rank}, expected {K}"),
            });
        }

        let p_rows = derive_parity_generator(&h_rows)?;
        let (check_vars, check_edges, var_edges) = build_edges(&h_rows);

        let mut column_weights = [0usize; 5];
        for edges in &var_edges {
            let degree = edges.len();
            if degree >= column_weights.len() {
                return Err(Error::Code5Structure {
                    reason: format!("variable degree {degree} exceeds the model"),
                });
            }
            column_weights[degree] += 1;
        }

        let code = Self {
            h_rows,
            p_rows,
            check_vars,
            check_edges,
            var_edges,
            column_weights,
            h_rank,
            hp_rank,
        };
        code.verify_parity_generator()?;
        Ok(code)
    }

    pub fn h_rank(&self) -> usize {
        self.h_rank
    }

    pub fn hp_rank(&self) -> usize {
        self.hp_rank
    }

    /// Counts of variable nodes with degree 0, 1, 2, 3, 4.
    pub fn column_weight_histogram(&self) -> [usize; 5] {
        self.column_weights
    }

    pub fn h_rows(&self) -> &[BitRow] {
        &self.h_rows
    }

    /// Encode 1024 systematic bits into a 2048-bit codeword.
    pub fn encode_systematic(&self, systematic: &[u8]) -> Result<Vec<u8>> {
        if systematic.len() != K {
            return Err(Error::InvalidBitLength {
                expected: K,
                actual: systematic.len(),
            });
        }
        bits::validate(systematic)?;

        let mut parity = BitRow::zero();
        for (index, &bit) in systematic.iter().enumerate() {
            if bit != 0 {
                parity.xor_assign(&self.p_rows[index]);
            }
        }

        let mut codeword = Vec::with_capacity(N);
        codeword.extend_from_slice(systematic);
        codeword.extend(parity.to_bits(PARITY));
        Ok(codeword)
    }

    /// Number of unsatisfied check rows.
    pub fn syndrome_weight(&self, codeword: &[u8]) -> Result<usize> {
        if codeword.len() != N {
            return Err(Error::InvalidBitLength {
                expected: N,
                actual: codeword.len(),
            });
        }
        bits::validate(codeword)?;
        Ok(self
            .check_vars
            .iter()
            .filter(|vars| {
                vars.iter()
                    .fold(0u8, |parity, &variable| parity ^ codeword[variable])
                    != 0
            })
            .count())
    }

    pub fn is_codeword(&self, codeword: &[u8]) -> Result<bool> {
        Ok(self.syndrome_weight(codeword)? == 0)
    }

    /// Normalized min-sum decoding.
    ///
    /// LLR sign convention: a positive value favors bit zero.
    pub fn decode_llr(&self, llr: &[f32], config: DecodeConfig) -> Result<DecodeResult> {
        if llr.len() != N {
            return Err(Error::InvalidBitLength {
                expected: N,
                actual: llr.len(),
            });
        }
        if llr.iter().any(|value| !value.is_finite()) {
            return Err(Error::Code5Input {
                reason: "LLR vector contains a non-finite value".to_string(),
            });
        }
        if !(0.0..=1.0).contains(&config.eta) {
            return Err(Error::Code5Input {
                reason: format!("eta {} lies outside [0, 1]", config.eta),
            });
        }

        let edge_count = self.check_edges.len() * 6;
        let mut check_to_var = vec![0.0f32; edge_count];
        let mut var_to_check = vec![0.0f32; edge_count];
        for (variable, edges) in self.var_edges.iter().enumerate() {
            for &edge in edges {
                var_to_check[edge] = llr[variable];
            }
        }

        let mut posterior = llr.to_vec();
        let mut hard: Vec<u8> = posterior
            .iter()
            .map(|value| u8::from(*value < 0.0))
            .collect();
        let mut syndrome = self.syndrome_weight(&hard)?;
        if syndrome == 0 {
            return Ok(DecodeResult {
                bits: hard,
                iterations: 0,
                syndrome_weight: 0,
                converged: true,
            });
        }

        for iteration in 1..=config.max_iterations {
            for &edges in &self.check_edges {
                for self_index in 0..6 {
                    let mut sign = 1.0f32;
                    let mut minimum = f32::INFINITY;
                    let mut erased = false;
                    for other in 0..6 {
                        if other == self_index {
                            continue;
                        }
                        let message = var_to_check[edges[other]];
                        if message == 0.0 {
                            erased = true;
                        } else {
                            if message < 0.0 {
                                sign = -sign;
                            }
                            minimum = minimum.min(message.abs());
                        }
                    }
                    check_to_var[edges[self_index]] = if erased {
                        0.0
                    } else {
                        config.eta * sign * minimum
                    };
                }
            }

            for variable in 0..N {
                let mut total = llr[variable];
                for &edge in &self.var_edges[variable] {
                    total += check_to_var[edge];
                }
                posterior[variable] = total;
                for &edge in &self.var_edges[variable] {
                    var_to_check[edge] = total - check_to_var[edge];
                }
            }

            for (bit, value) in hard.iter_mut().zip(&posterior) {
                *bit = u8::from(*value < 0.0);
            }
            syndrome = self.syndrome_weight(&hard)?;
            if syndrome == 0 {
                return Ok(DecodeResult {
                    bits: hard,
                    iterations: iteration,
                    syndrome_weight: 0,
                    converged: true,
                });
            }
        }

        Ok(DecodeResult {
            bits: hard,
            iterations: config.max_iterations,
            syndrome_weight: syndrome,
            converged: false,
        })
    }

    fn verify_parity_generator(&self) -> Result<()> {
        for systematic_index in 0..K {
            let mut codeword = vec![0u8; N];
            codeword[systematic_index] = 1;
            self.p_rows[systematic_index]
                .for_each_one(|parity_index| codeword[K + parity_index] = 1);
            let syndrome = self.syndrome_weight(&codeword)?;
            if syndrome != 0 {
                return Err(Error::Code5Structure {
                    reason: format!(
                        "parity generator row {systematic_index} violates {syndrome} checks"
                    ),
                });
            }
        }
        Ok(())
    }
}

fn derive_parity_generator(h_rows: &[BitRow]) -> Result<Vec<BitRow>> {
    let mut rows = h_rows.to_vec();
    for column in 0..K {
        let pivot_bit = K + column;
        let pivot = (column..K)
            .find(|&row| rows[row].bit(pivot_bit))
            .ok_or_else(|| Error::Code5Structure {
                reason: format!("Hp has no pivot in column {column}"),
            })?;
        rows.swap(column, pivot);
        let pivot_row = rows[column];
        for (index, row) in rows.iter_mut().take(K).enumerate() {
            if index != column && row.bit(pivot_bit) {
                row.xor_assign(&pivot_row);
            }
        }
    }

    for (row_index, row) in rows.iter().take(K).enumerate() {
        for column in 0..K {
            let expected = column == row_index;
            if row.bit(K + column) != expected {
                return Err(Error::Code5Structure {
                    reason: "Hp did not reduce to the identity".to_string(),
                });
            }
        }
    }

    let m_rows: Vec<BitRow> = rows.iter().map(|row| row.extract(0, K)).collect();
    // The equation gives p^T = M u^T, while the encoder uses p = uP with
    // G = [I | P].  P is therefore the transpose of M.
    let mut p_rows = vec![BitRow::zero(); K];
    for (row_index, row) in m_rows.iter().enumerate() {
        row.for_each_one(|column| p_rows[column].set(row_index));
    }
    Ok(p_rows)
}

#[allow(clippy::type_complexity)]
fn build_edges(h_rows: &[BitRow]) -> (Vec<[usize; 6]>, Vec<[usize; 6]>, Vec<Vec<usize>>) {
    let mut check_vars = Vec::with_capacity(h_rows.len());
    let mut var_edges: Vec<Vec<usize>> = vec![Vec::new(); N];
    let mut check_edges = Vec::with_capacity(h_rows.len());

    for (check, row) in h_rows.iter().enumerate() {
        let mut variables = [0usize; 6];
        let mut count = 0;
        row.for_each_one(|variable| {
            variables[count] = variable;
            count += 1;
        });
        debug_assert_eq!(count, 6);

        let mut edges = [0usize; 6];
        for (index, &variable) in variables.iter().enumerate() {
            edges[index] = check * 6 + index;
            var_edges[variable].push(edges[index]);
        }
        check_vars.push(variables);
        check_edges.push(edges);
    }

    (check_vars, check_edges, var_edges)
}

/// Convert hard bits to ±`magnitude` LLRs.
pub fn llr_from_hard_bits(bits: &[u8], magnitude: f32) -> Result<Vec<f32>> {
    bits::validate(bits)?;
    Ok(bits
        .iter()
        .map(|&bit| if bit == 0 { magnitude } else { -magnitude })
        .collect())
}

/// Pack bits MSB-first into bytes.
pub fn bits_to_bytes_msb(bits: &[u8]) -> Vec<u8> {
    bits.chunks(8)
        .map(|chunk| chunk.iter().fold(0u8, |byte, &bit| (byte << 1) | bit))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_bits(count: usize, mut state: u64) -> Vec<u8> {
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state & 1) as u8
            })
            .collect()
    }

    #[test]
    fn frozen_matrix_has_the_documented_structure() {
        let code = default_code();
        assert_eq!(code.h_rank(), 1024);
        assert_eq!(code.hp_rank(), 1024);
        assert_eq!(code.column_weight_histogram(), [0, 0, 512, 1024, 512]);
        assert!(code.h_rows().iter().all(|row| row.weight() == 6));
        let ones: usize = code.h_rows().iter().map(BitRow::weight).sum();
        assert_eq!(ones, CHECK_NODES * 6);
    }

    #[test]
    fn encoder_produces_a_codeword() {
        let code = default_code();
        let systematic = test_bits(K, 0x1234_5678_9ABC_DEF0);
        let codeword = code.encode_systematic(&systematic).unwrap();
        assert_eq!(codeword.len(), N);
        assert_eq!(&codeword[..K], &systematic);
        assert_eq!(code.syndrome_weight(&codeword).unwrap(), 0);
    }

    #[test]
    fn noiseless_min_sum_recovers_the_codeword() {
        let code = default_code();
        let systematic = test_bits(K, 0xDEAD_BEEF_CAFE_1234);
        let codeword = code.encode_systematic(&systematic).unwrap();
        let llr = llr_from_hard_bits(&codeword, 4.0).unwrap();
        let decoded = code.decode_llr(&llr, DecodeConfig::default()).unwrap();
        assert!(decoded.converged);
        assert_eq!(decoded.bits, codeword);
    }

    #[test]
    fn corrects_single_bit_flips() {
        let code = default_code();
        let systematic = test_bits(K, 0x0BAD_F00D_1234_5678);
        let codeword = code.encode_systematic(&systematic).unwrap();
        for position in [0, 63, 511, 1023, 1024, 1536, 2047] {
            let mut received = codeword.clone();
            received[position] ^= 1;
            let llr = llr_from_hard_bits(&received, 1.0).unwrap();
            let decoded = code.decode_llr(&llr, DecodeConfig::default()).unwrap();
            assert!(decoded.converged, "position {position}");
            assert_eq!(decoded.bits, codeword, "position {position}");
        }
    }

    #[test]
    fn corrects_single_erasures() {
        let code = default_code();
        let systematic = test_bits(K, 0xFEED_FACE_0BAD_C0DE);
        let codeword = code.encode_systematic(&systematic).unwrap();
        for position in [7, 700, 1023, 1024, 1800] {
            let mut llr = llr_from_hard_bits(&codeword, 4.0).unwrap();
            llr[position] = 0.0;
            let decoded = code.decode_llr(&llr, DecodeConfig::default()).unwrap();
            assert!(decoded.converged, "position {position}");
            assert_eq!(decoded.bits, codeword, "position {position}");
        }
    }

    #[test]
    fn rejects_wrong_lengths() {
        let code = default_code();
        assert!(matches!(
            code.encode_systematic(&[0; K - 1]),
            Err(Error::InvalidBitLength { .. })
        ));
        assert!(matches!(
            code.syndrome_weight(&[0; N - 1]),
            Err(Error::InvalidBitLength { .. })
        ));
        assert!(matches!(
            code.decode_llr(&[0.0; N - 1], DecodeConfig::default()),
            Err(Error::InvalidBitLength { .. })
        ));
    }
}
