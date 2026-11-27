//! PSS reference template used for timing refinement.
//!
//! The template is built from the frozen LFSR segment, the eight-segment
//! repetition, a two-times frequency-domain upsample and the negated 64-sample
//! cyclic prefix, exactly as in the reference receiver.  It is purely a
//! timing/synchronization reference; no header or payload information is used.

use std::sync::OnceLock;

use crate::complex::Complex64;
use crate::fft::Fft;

/// Length of the PSS template on the 480 MS/s grid.
pub const TEMPLATE_SAMPLES: usize = 2112;
/// Cyclic-prefix length copied to the front of the template.
const CP: usize = 64;
/// Segment length after the LFSR expansion.
const SEGMENT: usize = 128;
/// Repetition count of the segment in the useful symbol.
const REPEATS: usize = 7;

/// The frozen PSS template.
pub fn reference() -> &'static [Complex64] {
    static TEMPLATE: OnceLock<Vec<Complex64>> = OnceLock::new();
    TEMPLATE.get_or_init(build)
}

fn build() -> Vec<Complex64> {
    let bits = lfsr_bits();
    let segment = segment(&bits);

    let mut useful = vec![Complex64::ZERO; SEGMENT * (REPEATS + 1)];
    for (index, &value) in segment.iter().enumerate() {
        useful[index] = value * -1.0;
    }
    for repeat in 0..REPEATS {
        let start = SEGMENT * (repeat + 1);
        useful[start..start + SEGMENT].copy_from_slice(&segment);
    }

    let fft1024 = Fft::new(1024);
    let mut spectrum = useful;
    fft1024.forward(&mut spectrum);
    shift_halves(&mut spectrum);

    let mut padded = vec![Complex64::ZERO; 2048];
    padded[512..1536].copy_from_slice(&spectrum);
    shift_halves(&mut padded);

    let fft2048 = Fft::new(2048);
    fft2048.inverse(&mut padded);
    for value in padded.iter_mut() {
        *value = *value * 2.0;
    }

    let mut template = Vec::with_capacity(TEMPLATE_SAMPLES);
    for value in &padded[2048 - CP..] {
        template.push(*value * -1.0);
    }
    template.extend_from_slice(&padded);
    debug_assert_eq!(template.len(), TEMPLATE_SAMPLES);
    template
}

fn lfsr_bits() -> Vec<u8> {
    let mut register = [0u8, 0, 1, 1, 0, 1, 0];
    let mut bits = Vec::with_capacity(127);
    for _ in 0..127 {
        let bit = register[2] ^ register[6];
        for index in (1..register.len()).rev() {
            register[index] = register[index - 1];
        }
        register[0] = bit;
        bits.push(bit);
    }
    bits
}

fn segment(bits: &[u8]) -> Vec<Complex64> {
    let mut phase = 0.0f64;
    let mut values = Vec::with_capacity(SEGMENT);
    for index in 0..SEGMENT {
        let bit = if index == 0 {
            0
        } else {
            bits[SEGMENT - 1 - index]
        };
        phase += 2.0 * f64::from(bit) - 1.0;
        let angle = -0.25 * std::f64::consts::PI - 0.5 * std::f64::consts::PI * phase;
        values.push(Complex64::from_polar(1.0, angle));
    }
    values
}

fn shift_halves(values: &mut [Complex64]) {
    let half = values.len() / 2;
    for index in 0..half {
        values.swap(index, index + half);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_has_the_symbol_length() {
        assert_eq!(reference().len(), TEMPLATE_SAMPLES);
    }

    #[test]
    fn template_is_finite_and_not_degenerate() {
        let template = reference();
        assert!(template
            .iter()
            .all(|value| value.re.is_finite() && value.im.is_finite()));
        let power: f64 = template.iter().map(|value| value.norm_sqr()).sum();
        assert!(power > 0.0);
    }

    #[test]
    fn lfsr_segment_is_the_documented_sequence() {
        let bits = lfsr_bits();
        assert_eq!(bits.len(), 127);
        assert_eq!(&bits[..6], &[1, 1, 0, 0, 0, 0]);
        let mut register = [0u8, 0, 1, 1, 0, 1, 0];
        for &expected in &bits {
            let bit = register[2] ^ register[6];
            assert_eq!(bit, expected);
            for index in (1..register.len()).rev() {
                register[index] = register[index - 1];
            }
            register[0] = bit;
        }
    }
}
