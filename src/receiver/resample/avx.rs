//! Two adjacent output samples, with independent I/Q accumulators in
//! the four AVX lanes. The order of taps within each output is preserved.

use super::{receive_sample, Complex32, DOWN, TAPS, UP};
use std::arch::x86_64::*;
use std::sync::OnceLock;

// All phases have at least this many taps. Phase zero has one more.
const COMMON_TAPS: usize = TAPS / UP;
type Weights = [f64; 4];

#[target_feature(enable = "avx")]
pub(super) unsafe fn receive_pairs(
    input: &[Complex32],
    start: usize,
    output: &mut [Complex32],
    phases: &[Vec<f64>; UP],
) {
    static WEIGHTS: OnceLock<[Vec<Weights>; UP]> = OnceLock::new();
    let paired = WEIGHTS.get_or_init(|| {
        std::array::from_fn(|phase| {
            let next = (phase + DOWN) % UP;
            phases[phase]
                .iter()
                .zip(&phases[next])
                .take(COMMON_TAPS)
                .map(|(&a, &b)| [a, a, b, b])
                .collect()
        })
    });
    let mut pairs = output.chunks_exact_mut(2);
    let mut base = start * DOWN + TAPS / 2;
    for pair in &mut pairs {
        let newest = base / UP;
        let phase = base % UP;
        let next_base = base + DOWN;
        let next_newest = next_base / UP;
        let next_phase = next_base % UP;
        if newest < COMMON_TAPS || next_newest >= input.len() {
            pair[0] = receive_sample(input, base, phases);
            pair[1] = receive_sample(input, next_base, phases);
        } else {
            // Each pair uses at most two consecutive complex inputs per
            // tap. The bounds above include the oldest tap and last I/Q pair.
            let first = unsafe { input.as_ptr().add(newest) };
            let mut sum = if next_newest == newest {
                unsafe { accumulate::<false>(first, &paired[phase]) }
            } else {
                unsafe { accumulate::<true>(first, &paired[phase]) }
            };
            if phase == 0 || next_phase == 0 {
                let lane = if phase == 0 { 0 } else { 1 };
                let sample = input[newest + lane - COMMON_TAPS];
                let weight = phases[0][COMMON_TAPS];
                let extra = if lane == 0 {
                    _mm256_set_pd(
                        0.,
                        0.,
                        f64::from(sample.im) * weight,
                        f64::from(sample.re) * weight,
                    )
                } else {
                    _mm256_set_pd(
                        f64::from(sample.im) * weight,
                        f64::from(sample.re) * weight,
                        0.,
                        0.,
                    )
                };
                let finished = _mm256_add_pd(sum, extra);
                sum = if lane == 0 {
                    _mm256_blend_pd::<0b0011>(sum, finished)
                } else {
                    _mm256_blend_pd::<0b1100>(sum, finished)
                };
            }
            let mut values = [0.0f32; 4];
            unsafe { _mm_storeu_ps(values.as_mut_ptr(), _mm256_cvtpd_ps(sum)) };
            pair[0] = Complex32::new(values[0], values[1]);
            pair[1] = Complex32::new(values[2], values[3]);
        }
        base += 2 * DOWN;
    }
    if let [sample] = pairs.into_remainder() {
        *sample = receive_sample(input, base, phases);
    }
}

#[target_feature(enable = "avx")]
unsafe fn accumulate<const DISTINCT: bool>(
    first: *const Complex32,
    weights: &[Weights],
) -> __m256d {
    let mut sum = _mm256_setzero_pd();
    for (tap, tap_weights) in weights.iter().enumerate() {
        // Complex32 has two contiguous f32 fields in I/Q order.
        let sample = unsafe { first.sub(tap) };
        let input = if DISTINCT {
            unsafe { _mm_loadu_ps(sample.cast()) }
        } else {
            let iq = unsafe { _mm_castsi128_ps(_mm_loadl_epi64(sample.cast())) };
            _mm_movelh_ps(iq, iq)
        };
        let weight = unsafe { _mm256_loadu_pd(tap_weights.as_ptr()) };
        sum = _mm256_add_pd(sum, _mm256_mul_pd(_mm256_cvtps_pd(input), weight));
    }
    sum
}
