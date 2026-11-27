//! BPSK hard decisions after PN reference removal.
//!
//! Equation (9) of the paper writes a leading-region symbol as
//!
//! ```text
//! b_m,s,k ~= R_s,k (1 - 2 b_m,s,k),   b_m,s,k in {0, 1}.
//! ```
//!
//! After multiplication by `conj(R_s,k)` the observation lies near `+1` for a
//! zero bit and near `-1` for a one bit.  The decision therefore uses the sign
//! of the real component only.

use crate::complex::Complex32;

/// Hard-decision one BPSK observation.
///
/// The real axis carries the bit; the imaginary component is ignored.  A
/// value exactly on the decision boundary is mapped to zero.
pub fn hard_decision(observation: Complex32) -> u8 {
    u8::from(observation.re < 0.0)
}

/// Hard-decision a slice of reference-removed observations.
pub fn hard_decisions(observations: &[Complex32]) -> Vec<u8> {
    observations.iter().copied().map(hard_decision).collect()
}

/// Mean real component, useful for receiver diagnostics.
pub fn mean_real(observations: &[Complex32]) -> f32 {
    if observations.is_empty() {
        return 0.0;
    }
    observations.iter().map(|z| z.re).sum::<f32>() / observations.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_real_is_zero_and_negative_real_is_one() {
        assert_eq!(hard_decision(Complex32::new(1.0, 0.0)), 0);
        assert_eq!(hard_decision(Complex32::new(-1.0, 0.0)), 1);
        assert_eq!(hard_decision(Complex32::new(0.0, 1.0)), 0);
        assert_eq!(hard_decision(Complex32::new(-0.1, 0.9)), 1);
    }

    #[test]
    fn slice_decision_preserves_order() {
        let observations = [
            Complex32::new(0.9, 0.1),
            Complex32::new(-0.8, -0.2),
            Complex32::new(0.7, -0.7),
        ];
        assert_eq!(hard_decisions(&observations), vec![0, 1, 0]);
    }
}
