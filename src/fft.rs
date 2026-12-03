//! Small radix-2 complex FFT.
//!
//! OFDM demodulation and PSS correlation reuse plans with precomputed
//! bit-reversal permutations and stage-ordered twiddle factors.

use crate::complex::Complex64;

#[cfg(target_arch = "x86_64")]
mod avx;

/// A reusable power-of-two FFT plan.
#[derive(Clone, Debug)]
pub struct Fft {
    size: usize,
    stage_twiddles: Vec<Complex64>,
    bit_reversal: Vec<usize>,
}

impl Fft {
    /// Build a plan for `size`, which must be a power of two.
    pub fn new(size: usize) -> Self {
        assert!(size.is_power_of_two(), "FFT size must be a power of two");
        let half = size / 2;
        let twiddles: Vec<_> = (0..half)
            .map(|index| {
                let phase = -2.0 * std::f64::consts::PI * index as f64 / size as f64;
                Complex64::from_polar(1.0, phase)
            })
            .collect();
        let bits = size.trailing_zeros() as usize;
        let mut stage_twiddles = Vec::with_capacity(size - 1);
        for bit in (0..bits).rev() {
            stage_twiddles.extend(twiddles.iter().step_by(1 << bit).copied());
        }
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
            stage_twiddles,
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
        self.butterflies(buffer);
    }

    /// In-place inverse transform with a `1/N` scale.
    pub fn inverse(&self, buffer: &mut [Complex64]) {
        assert_eq!(buffer.len(), self.size);
        for value in buffer.iter_mut() {
            *value = value.conj();
        }
        self.permute(buffer);
        self.butterflies(buffer);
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

    fn butterflies(&self, buffer: &mut [Complex64]) {
        #[cfg(target_arch = "x86_64")]
        if self.size >= 4 && std::arch::is_x86_feature_detected!("avx") {
            // Runtime detection also checks operating-system AVX support.
            unsafe { avx::butterflies(buffer, &self.stage_twiddles) };
            return;
        }
        let mut span = 2;
        while span <= self.size {
            let half = span / 2;
            let twiddles = &self.stage_twiddles[half - 1..span - 1];
            butterfly_stage(buffer, twiddles);
            span *= 2;
        }
    }
}

/// A DIT transform pruned to the butterflies needed by selected output bins.
pub(crate) struct FftSubset<const N: usize> {
    size: usize,
    bins: [usize; N],
    offsets: Vec<Vec<usize>>,
}

impl<const N: usize> FftSubset<N> {
    pub(crate) fn new(size: usize, bins: [usize; N]) -> Self {
        assert!(size.is_power_of_two() && bins.iter().all(|&bin| bin < size));
        // At span 2h, any requested bin k needs the two half transforms
        // at offset k mod h. Both are available from the preceding stage.
        let offsets = (0..size.trailing_zeros())
            .map(|stage| {
                let half = 1 << stage;
                let mut need = bins.map(|bin| bin % half).to_vec();
                need.sort_unstable();
                need.dedup();
                need
            })
            .collect();
        Self {
            size,
            bins,
            offsets,
        }
    }

    pub(crate) fn forward(&self, fft: &Fft, buffer: &mut [Complex64]) -> [Complex64; N] {
        assert_eq!(fft.size, self.size);
        assert_eq!(buffer.len(), self.size);
        fft.permute(buffer);
        for (stage, offsets) in self.offsets.iter().enumerate() {
            let half = 1 << stage;
            let span = half * 2;
            let twiddles = &fft.stage_twiddles[half - 1..span - 1];
            if offsets.len() == half {
                butterfly_stage(buffer, twiddles);
                continue;
            }
            for block in buffer.chunks_exact_mut(span) {
                let (lower, upper) = block.split_at_mut(half);
                for &offset in offsets {
                    let even = lower[offset];
                    let odd = upper[offset] * twiddles[offset];
                    lower[offset] = even + odd;
                    upper[offset] = even - odd;
                }
            }
        }
        self.bins.map(|bin| buffer[bin])
    }
}

fn butterfly_stage(buffer: &mut [Complex64], twiddles: &[Complex64]) {
    let half = twiddles.len();
    for block in buffer.chunks_exact_mut(half * 2) {
        let (lower, upper) = block.split_at_mut(half);
        for ((low, high), &twiddle) in lower.iter_mut().zip(upper).zip(twiddles) {
            let even = *low;
            let odd = *high * twiddle;
            *low = even + odd;
            *high = even - odd;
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
    fn native_butterflies_preserve_the_scalar_output_bits() {
        for size in [1, 2, 8, 2048, 4096] {
            let fft = Fft::new(size);
            let input: Vec<_> = (0..size)
                .map(|i| Complex64::new((i as f64 * 0.37).sin(), (i as f64 * 0.11).cos()))
                .collect();
            let mut scalar = input.clone();
            fft.permute(&mut scalar);
            let mut span = 2;
            while span <= size {
                butterfly_stage(&mut scalar, &fft.stage_twiddles[span / 2 - 1..span - 1]);
                span *= 2;
            }
            let mut native = input;
            fft.forward(&mut native);
            for (a, b) in scalar.iter().zip(native) {
                assert_eq!(a.re.to_bits(), b.re.to_bits());
                assert_eq!(a.im.to_bits(), b.im.to_bits());
            }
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
