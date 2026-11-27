//! Polyphase 250 MS/s to 480 MS/s resampling.
//!
//! The reference receiver upsamples by 48 and downsamples by 25 with a
//! 6145-tap Kaiser-windowed low-pass whose edge sits at the original Nyquist
//! frequency.  The implementation below evaluates the same rational filter
//! directly in its polyphase form, so no explicit zero insertion is needed.

use std::sync::OnceLock;

use crate::complex::Complex32;

/// Upsampling factor.
pub const UP: usize = 48;
/// Downsampling factor.
pub const DOWN: usize = 25;
/// Number of filter taps.
pub const TAPS: usize = 6145;
/// Kaiser window parameter.
pub const KAISER_BETA: f64 = 8.6;
/// Low-pass edge in cycles per upsampled sample: `1/48` of Nyquist.
const CUTOFF_CYCLES: f64 = 1.0 / 96.0;

/// The frozen interpolation filter, normalised to unit DC gain.
pub fn filter() -> &'static [f32] {
    static FILTER: OnceLock<Vec<f32>> = OnceLock::new();
    FILTER.get_or_init(design_filter)
}

/// Number of output samples for a given input length.
pub fn output_length(input_length: usize) -> usize {
    input_length * UP / DOWN + usize::from(input_length * UP % DOWN != 0)
}

/// Resample `input` onto the 48/25 grid.
pub fn resample(input: &[Complex32]) -> Vec<Complex32> {
    resample_with(input, filter())
}

fn resample_with(input: &[Complex32], taps: &[f32]) -> Vec<Complex32> {
    let output_length = output_length(input.len());
    let mut output = Vec::with_capacity(output_length);
    if input.is_empty() {
        return output;
    }
    let center = (taps.len() / 2) as isize;
    let up = UP as isize;
    let taps_len = taps.len() as isize;

    for index in 0..output_length {
        let base = index as isize * DOWN as isize + center;
        let n_max = (base / up).min(input.len() as isize - 1);
        let n_min = ((base + 1 - taps_len + up - 1) / up).max(0);
        let mut accumulator = (0.0f64, 0.0f64);
        let mut sample = n_max;
        while sample >= n_min {
            let tap_index = base - sample * up;
            debug_assert!((0..taps_len).contains(&tap_index));
            let weight = f64::from(taps[tap_index as usize]);
            let value = input[sample as usize];
            accumulator.0 += f64::from(value.re) * weight;
            accumulator.1 += f64::from(value.im) * weight;
            sample -= 1;
        }
        output.push(Complex32::new(accumulator.0 as f32, accumulator.1 as f32));
    }
    output
}

fn design_filter() -> Vec<f32> {
    let middle = (TAPS - 1) as f64 / 2.0;
    let denominator = bessel_i0(KAISER_BETA);
    let mut taps = Vec::with_capacity(TAPS);
    for index in 0..TAPS {
        let offset = index as f64 - middle;
        let sinc_argument = 2.0 * CUTOFF_CYCLES * offset;
        let sinc = if sinc_argument.abs() < 1e-15 {
            1.0
        } else {
            (std::f64::consts::PI * sinc_argument).sin() / (std::f64::consts::PI * sinc_argument)
        };
        let ideal = 2.0 * CUTOFF_CYCLES * sinc;
        let ratio = offset / middle;
        let window = bessel_i0(KAISER_BETA * (1.0 - ratio * ratio).max(0.0).sqrt()) / denominator;
        taps.push(ideal * window);
    }
    let sum: f64 = taps.iter().sum();
    // Zero insertion lowers the average level by `up`; `resample_poly`
    // compensates with the same factor, so the direct polyphase evaluation
    // must do it too.
    let scale = UP as f64 / sum;
    taps.into_iter()
        .map(|value| (value * scale) as f32)
        .collect()
}

fn bessel_i0(value: f64) -> f64 {
    let quarter = value * value / 4.0;
    let mut term = 1.0f64;
    let mut sum = 1.0f64;
    let mut order = 1u32;
    loop {
        term *= quarter / f64::from(order * order);
        sum += term;
        if term < 1e-18 * sum || order > 200 {
            break;
        }
        order += 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_has_unit_dc_gain_and_expected_length() {
        let taps = filter();
        assert_eq!(taps.len(), TAPS);
        let sum: f64 = taps.iter().map(|&value| f64::from(value)).sum();
        assert!((sum - UP as f64).abs() < 1e-3);
        let centre = taps[TAPS / 2];
        assert!(taps
            .iter()
            .all(|&value| f64::from(value) <= f64::from(centre) + 1e-12));
    }

    #[test]
    fn output_length_matches_the_rational_ratio() {
        assert_eq!(output_length(12_500_000), 24_000_000);
    }

    #[test]
    fn constant_input_stays_constant() {
        let input = vec![Complex32::new(1.0, -0.5); 4096];
        let output = resample_with(&input, filter());
        assert_eq!(output.len(), output_length(input.len()));
        for value in &output[100..output.len() - 100] {
            assert!((value.re - 1.0).abs() < 1e-3, "real {}", value.re);
            assert!((value.im + 0.5).abs() < 1e-3, "imag {}", value.im);
        }
    }

    #[test]
    fn a_tone_is_preserved() {
        let frequency = 50.0e6;
        let input: Vec<Complex32> = (0..4096)
            .map(|index| {
                let phase = 2.0 * std::f64::consts::PI * frequency * index as f64 / 250_000_000.0;
                Complex32::new(phase.cos() as f32, phase.sin() as f32)
            })
            .collect();
        let output = resample_with(&input, filter());
        for (index, value) in output.iter().enumerate().take(output.len() - 200).skip(200) {
            let phase = 2.0 * std::f64::consts::PI * frequency * index as f64 / 480_000_000.0;
            let expected = Complex32::new(phase.cos() as f32, phase.sin() as f32);
            let error =
                ((value.re - expected.re).powi(2) + (value.im - expected.im).powi(2)).sqrt();
            assert!(error < 5e-3, "index {index} error {error}");
        }
    }
}
