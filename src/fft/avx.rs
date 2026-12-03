//! Two independent radix-2 butterflies per AVX vector.

use super::{butterfly_stage, Complex64};
use std::arch::x86_64::*;

#[target_feature(enable = "avx")]
pub(super) unsafe fn butterflies(buffer: &mut [Complex64], stage_twiddles: &[Complex64]) {
    butterfly_stage(buffer, &stage_twiddles[..1]);
    let mut span = 4;
    while span <= buffer.len() {
        let half = span / 2;
        let twiddles = &stage_twiddles[half - 1..span - 1];
        for block in buffer.chunks_exact_mut(span) {
            let (lower, upper) = block.split_at_mut(half);
            for ((low, high), twiddle) in lower
                .chunks_exact_mut(2)
                .zip(upper.chunks_exact_mut(2))
                .zip(twiddles.chunks_exact(2))
            {
                // Each pair contains four contiguous f64 I/Q components.
                let even = unsafe { _mm256_loadu_pd(low.as_ptr().cast()) };
                let upper = unsafe { _mm256_loadu_pd(high.as_ptr().cast()) };
                let twiddle = unsafe { _mm256_loadu_pd(twiddle.as_ptr().cast()) };
                let real = _mm256_movedup_pd(upper);
                let imag = _mm256_permute_pd::<0b1111>(upper);
                let swapped = _mm256_permute_pd::<0b0101>(twiddle);
                let odd =
                    _mm256_addsub_pd(_mm256_mul_pd(real, twiddle), _mm256_mul_pd(imag, swapped));
                // Keep the scalar multiply order and avoid fused arithmetic.
                unsafe {
                    _mm256_storeu_pd(low.as_mut_ptr().cast(), _mm256_add_pd(even, odd));
                    _mm256_storeu_pd(high.as_mut_ptr().cast(), _mm256_sub_pd(even, odd));
                }
            }
        }
        span *= 2;
    }
}
