//! Small radix-2 complex FFT.
//!
//! The receiver needs exactly one transform size, 2048 points on the 480 MS/s
//! grid, plus the 1024-point pair used to build the PSS reference.  A compact
//! iterative implementation with precomputed bit-reversal and twiddle tables is
//! enough and keeps the crate dependency-free.

use crate::complex::Complex64;

/// A reusable power-of-two FFT plan.
#[derive(Clone, Debug)]
pub struct Fft {
    size: usize,
    twiddles: Vec<Complex64>,
    bit_reversal: Vec<usize>,
}

impl Fft {
    /// Build a plan for `size`, which must be a power of two.
    pub fn new(size: usize) -> Self {
        assert!(size.is_power_of_two(), "FFT size must be a power of two");
        let half = size / 2;
        let twiddles = (0..half)
            .map(|index| {
                let phase = -2.0 * std::f64::consts::PI * index as f64 / size as f64;
                Complex64::from_polar(1.0, phase)
            })
            .collect();
        let bits = size.trailing_zeros() as usize;
        let bit_reversal = (0..size)
            .map(|value| {
                let mut reversed = 0usize;
                for bit in 0..bits {
                    reversed = (reversed << 1) | ((value >> bit) & 1);
                }
                reversed
            })
            .collect();
        Self {
            size,
            twiddles,
            bit_reversal,
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// In-place forward transform, `X[k] = sum_n x[n] exp(-2 pi i n k / N)`.
    pub fn forward(&self, buffer: &mut [Complex64]) {
        assert_eq!(buffer.len(), self.size);
        self.permute(buffer);
        self.butterflies(buffer, false);
    }

    /// In-place inverse transform with a `1/N` scale.
    pub fn inverse(&self, buffer: &mut [Complex64]) {
        assert_eq!(buffer.len(), self.size);
        for value in buffer.iter_mut() {
            *value = value.conj();
        }
        self.permute(buffer);
        self.butterflies(buffer, false);
        let scale = 1.0 / self.size as f64;
        for value in buffer.iter_mut() {
            *value = value.conj() * scale;
        }
    }

    fn permute(&self, buffer: &mut [Complex64]) {
        for (index, &reversed) in self.bit_reversal.iter().enumerate() {
            if index < reversed {
                buffer.swap(index, reversed);
            }
        }
    }

    fn butterflies(&self, buffer: &mut [Complex64], _inverse: bool) {
        let mut span = 2usize;
        while span <= self.size {
            let half = span / 2;
            let step = self.size / span;
            for start in (0..self.size).step_by(span) {
                for offset in 0..half {
                    let twiddle = self.twiddles[offset * step];
                    let even = buffer[start + offset];
                    let odd = buffer[start + offset + half] * twiddle;
                    buffer[start + offset] = even + odd;
                    buffer[start + offset + half] = even - odd;
                }
            }
            span *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::complex::Complex64;

    fn delta(size: usize) -> Vec<Complex64> {
        let mut values = vec![Complex64::ZERO; size];
        values[0] = Complex64::ONE;
        values
    }

    #[test]
    fn impulse_transforms_to_a_flat_spectrum() {
        let fft = Fft::new(8);
        let mut values = delta(8);
        fft.forward(&mut values);
        assert!(values
            .iter()
            .all(|value| (value.re - 1.0).abs() < 1e-12 && value.im.abs() < 1e-12));
    }

    #[test]
    fn forward_matches_a_direct_dft() {
        let size = 16;
        let fft = Fft::new(size);
        let source: Vec<Complex64> = (0..size)
            .map(|index| Complex64::new((index as f64 * 0.37).sin(), (index as f64 * 0.11).cos()))
            .collect();
        let mut transformed = source.clone();
        fft.forward(&mut transformed);
        for (k, value) in transformed.iter().enumerate() {
            let mut expected = Complex64::ZERO;
            for (n, &source_value) in source.iter().enumerate() {
                let phase = -2.0 * std::f64::consts::PI * (k * n) as f64 / size as f64;
                expected += source_value * Complex64::from_polar(1.0, phase);
            }
            assert!((value.re - expected.re).abs() < 1e-9);
            assert!((value.im - expected.im).abs() < 1e-9);
        }
    }

    #[test]
    fn inverse_round_trips() {
        let fft = Fft::new(32);
        let original: Vec<Complex64> = (0..32)
            .map(|index| Complex64::new(index as f64 * 0.5, index as f64 - 7.0))
            .collect();
        let mut values = original.clone();
        fft.forward(&mut values);
        fft.inverse(&mut values);
        for (left, right) in values.iter().zip(original.iter()) {
            assert!((left.re - right.re).abs() < 1e-9);
            assert!((left.im - right.im).abs() < 1e-9);
        }
    }
}
