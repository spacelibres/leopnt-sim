//! Polyphase 250 MS/s to 480 MS/s resampling.
//!
//! The reference receiver upsamples by 48 and downsamples by 25 with a
//! 6145-tap Kaiser-windowed low-pass whose edge sits at the original Nyquist
//! frequency.  The implementation below evaluates the same rational filter
//! directly in its polyphase form, so no explicit zero insertion is needed.

use std::sync::OnceLock;

use crate::complex::Complex32;

#[cfg(target_arch = "x86_64")]
mod avx;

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
    let mut output = vec![Complex32::ZERO; output_length(input.len())];
    receive_range(input, 0, &mut output);
    output
}

/// Fill a slice of the exact rational receive grid, with the same phase and
/// filter context as a full capture. The caller supplies ownership of the
/// range and retains the ADC samples on both sides of it.
pub(super) fn receive_range(input: &[Complex32], start: usize, output: &mut [Complex32]) {
    static PHASES: OnceLock<[Vec<f64>; UP]> = OnceLock::new();
    let phases = PHASES.get_or_init(|| {
        let taps = filter();
        std::array::from_fn(|phase| {
            taps[phase..]
                .iter()
                .step_by(UP)
                .map(|&w| f64::from(w))
                .collect()
        })
    });
    #[cfg(not(target_arch = "wasm32"))]
    if receive_parallel(input, start, output, phases) {
        return;
    }
    receive_serial(input, start, output, phases);
}

#[cfg(not(target_arch = "wasm32"))]
fn receive_parallel(
    input: &[Complex32],
    start: usize,
    output: &mut [Complex32],
    phases: &[Vec<f64>; UP],
) -> bool {
    static CORES: OnceLock<usize> = OnceLock::new();
    let cores = *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    let workers = (output.len() / 8192).min(cores).min(4);
    if workers < 2 {
        return false;
    }
    // Keep paired AVX outputs together and retain the entire input stencil
    // for each worker. Only the destination range is split.
    let width = output.len().div_ceil(workers).next_multiple_of(2);
    std::thread::scope(|scope| -> std::io::Result<()> {
        let mut chunks = output.chunks_mut(width);
        let first = chunks.next().unwrap();
        for (i, chunk) in chunks.enumerate() {
            let offset = start + (i + 1) * width;
            std::thread::Builder::new()
                .spawn_scoped(scope, move || receive_serial(input, offset, chunk, phases))?;
        }
        receive_serial(input, start, first, phases);
        Ok(())
    })
    .is_ok()
}

fn receive_serial(
    input: &[Complex32],
    start: usize,
    output: &mut [Complex32],
    phases: &[Vec<f64>; UP],
) {
    #[cfg(target_arch = "x86_64")]
    if output.len() >= 2 && std::arch::is_x86_feature_detected!("avx") {
        // Runtime detection includes operating-system support for AVX state.
        unsafe { avx::receive_pairs(input, start, output, phases) };
        return;
    }
    for (index, value) in (start..).zip(output) {
        let base = index * DOWN + TAPS / 2;
        *value = receive_sample(input, base, phases);
    }
}

fn receive_sample(input: &[Complex32], base: usize, phases: &[Vec<f64>; UP]) -> Complex32 {
    let newest = base / UP;
    let branch = &phases[base % UP];
    let skip = (newest + 1).saturating_sub(input.len()).min(branch.len());
    let stop = (newest + 1).min(input.len());
    let count = (branch.len() - skip).min(stop);
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    // Keep the original newest-to-oldest accumulation, including at
    // the edges where the samples outside the capture are absent.
    for (sample, &weight) in input[stop - count..stop]
        .iter()
        .rev()
        .zip(&branch[skip..skip + count])
    {
        re += f64::from(sample.re) * weight;
        im += f64::from(sample.im) * weight;
    }
    Complex32::new(re as f32, im as f32)
}

pub(crate) fn transmit_250(input: &[Complex32]) -> Vec<Complex32> {
    resample_with(input, transmit_filter(), DOWN, UP)
}

fn transmit_filter() -> &'static [f32] {
    static REVERSE: OnceLock<Vec<f32>> = OnceLock::new();
    REVERSE.get_or_init(|| {
        filter()
            .iter()
            .map(|v| v * (DOWN as f32 / UP as f32))
            .collect()
    })
}

/// Evaluate the defined 480 MS/s laboratory emission at moving-path source
/// times on the 250 MS/s ADC clock. Only generated waveforms enter this path.
pub(crate) fn moving_transmit_250(
    input: &[Complex32],
    source_time_scale: f64,
    max_output: usize,
    arrival_fraction: f64,
) -> Vec<Complex32> {
    if input.is_empty() {
        return Vec::new();
    }
    // Select the nearest of 1600 phases per source sample. Each branch uses
    // the same band-limiting filter as the nominal 25/48 transmit resampler.
    const SUBPHASES: usize = 64;
    const PHASES: usize = DOWN * SUBPHASES;
    const WIDTH: usize = TAPS.div_ceil(DOWN);
    static BANK: OnceLock<Vec<f32>> = OnceLock::new();
    let bank = BANK.get_or_init(|| {
        let taps = transmit_filter();
        let mut bank = Vec::with_capacity(PHASES * WIDTH);
        for phase in 0..PHASES {
            let fraction = (phase % SUBPHASES) as f32 / SUBPHASES as f32;
            for k in 0..WIDTH {
                let index = phase / SUBPHASES + k * DOWN;
                let a = taps.get(index).copied().unwrap_or(0.);
                let b = taps.get(index + 1).copied().unwrap_or(0.);
                bank.push(a + fraction * (b - a));
            }
        }
        bank
    });
    let step = (UP * SUBPHASES) as f64 * source_time_scale;
    let count = ((input.len() as f64 * PHASES as f64 / step + arrival_fraction).ceil() as usize)
        .min(max_output);
    let mut out = Vec::with_capacity(count);
    for j in 0..count {
        let step_index = ((j as f64 - arrival_fraction) * step).round() as i64;
        // Include the FIR group-delay padding before converting to an index.
        let base = (step_index + (TAPS / 2 * SUBPHASES) as i64) as usize;
        let newest = base / PHASES;
        let offset = base % PHASES * WIDTH;
        let end = (newest + 1).min(input.len());
        let start = (newest + 1).saturating_sub(WIDTH).min(end);
        let mut re = 0.;
        let mut im = 0.;
        for (n, value) in input[start..end].iter().enumerate() {
            let w = f64::from(bank[offset + newest - start - n]);
            re += f64::from(value.re) * w;
            im += f64::from(value.im) * w;
        }
        out.push(Complex32::new(re as f32, im as f32));
    }
    out
}

fn resample_with(input: &[Complex32], taps: &[f32], up: usize, down: usize) -> Vec<Complex32> {
    let output_length = (input.len() * up).div_ceil(down);
    let mut output = Vec::with_capacity(output_length);
    if input.is_empty() {
        return output;
    }
    let up = up as isize;
    for index in 0..output_length {
        output.push(rational_sample(input, taps, up, down, index));
    }
    output
}

#[inline]
fn rational_sample(
    input: &[Complex32],
    taps: &[f32],
    up: isize,
    down: usize,
    index: usize,
) -> Complex32 {
    let base = (index * down + taps.len() / 2) as isize;
    let n_max = (base / up).min(input.len() as isize - 1);
    let n_min = ((base + 1 - taps.len() as isize + up - 1) / up).max(0);
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for sample in (n_min..=n_max).rev() {
        let weight = f64::from(taps[(base - sample * up) as usize]);
        let value = input[sample as usize];
        re += f64::from(value.re) * weight;
        im += f64::from(value.im) * weight;
    }
    Complex32::new(re as f32, im as f32)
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
        let output = resample(&input);
        assert_eq!(output.len(), output_length(input.len()));
        for value in &output[100..output.len() - 100] {
            assert!((value.re - 1.0).abs() < 1e-3, "real {}", value.re);
            assert!((value.im + 0.5).abs() < 1e-3, "imag {}", value.im);
        }
    }

    #[test]
    fn long_receive_range_matches_scalar_filter_across_worker_boundaries() {
        let input: Vec<_> = (0..24_017usize)
            .map(|n| {
                let i = (n.wrapping_mul(4051) as i16) as f32 * 0.003;
                let q = (n.wrapping_mul(1399) as i16) as f32 * 0.017;
                Complex32::new(i, q)
            })
            .collect();
        let expected = resample_with(&input, filter(), UP, DOWN);
        for start in [0, 123] {
            let mut actual = vec![Complex32::ZERO; expected.len() - start];
            receive_range(&input, start, &mut actual);
            for (a, b) in actual.iter().zip(&expected[start..]) {
                assert_eq!(a.re.to_bits(), b.re.to_bits());
                assert_eq!(a.im.to_bits(), b.im.to_bits());
            }
        }
    }

    #[test]
    fn receive_phase_bank_preserves_full_filter_and_subrange_at_both_edges() {
        for len in [0, 1, 19, 135, 509] {
            let input: Vec<_> = (0..len)
                .map(|n| Complex32::new((n % 17) as f32 - 8.0, 5.0 - (n % 11) as f32))
                .collect();
            let expected = resample_with(&input, filter(), UP, DOWN);
            let mut actual = vec![Complex32::ZERO; expected.len()];
            for (index, chunk) in actual.chunks_mut(37).enumerate() {
                receive_range(&input, index * 37, chunk);
            }
            for (a, b) in actual.iter().zip(expected) {
                assert_eq!(a.re.to_bits(), b.re.to_bits());
                assert_eq!(a.im.to_bits(), b.im.to_bits());
            }
        }
    }

    #[test]
    fn synthetic_moving_envelope_tracks_both_band_edges_in_both_directions() {
        for frequency in [-117e6, 117e6] {
            let tone = |n: f64, rate: f64| {
                let (im, re) = (std::f64::consts::TAU * frequency * n / rate).sin_cos();
                Complex32::new(re as f32, im as f32)
            };
            let input: Vec<_> = (0..20000).map(|n| tone(n as f64, 480e6)).collect();
            let nominal = transmit_250(&input);
            let unity = moving_transmit_250(&input, 1., usize::MAX, 0.0);
            assert_eq!(unity.len(), nominal.len());
            assert!(unity
                .iter()
                .zip(nominal)
                .all(|(a, b)| (a.re - b.re).abs().max((a.im - b.im).abs()) < 1e-6));
            for scale in [1. - 2.3e-5, 1. + 2.3e-5] {
                let output = moving_transmit_250(&input, scale, usize::MAX, 0.0);
                assert_eq!(
                    output.len(),
                    (input.len() as f64 * 250. / (480. * scale)).ceil() as usize
                );
                let clipped = moving_transmit_250(&input, scale, 113, 0.0);
                assert_eq!(clipped, output[..113]);
                for (j, s) in output.iter().enumerate().take(output.len() - 140).skip(140) {
                    let expected = tone(j as f64 * scale, 250e6);
                    let error = (s.re - expected.re).hypot(s.im - expected.im);
                    assert!(
                        error < 0.013,
                        "f={frequency} scale={scale} sample={j} error={error}"
                    );
                }
                let fraction = 0.37;
                let fractional = moving_transmit_250(&input, scale, 500, fraction);
                for (j, s) in fractional.into_iter().enumerate().skip(140) {
                    let expected = tone((j as f64 - fraction) * scale, 250e6);
                    assert!((s.re - expected.re).hypot(s.im - expected.im) < 0.013);
                }
            }
        }
        assert!(moving_transmit_250(&[], 1., 100, 0.37).is_empty());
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
        let output = resample(&input);
        for (index, value) in output.iter().enumerate().take(output.len() - 200).skip(200) {
            let phase = 2.0 * std::f64::consts::PI * frequency * index as f64 / 480_000_000.0;
            let expected = Complex32::new(phase.cos() as f32, phase.sin() as f32);
            let error =
                ((value.re - expected.re).powi(2) + (value.im - expected.im).powi(2)).sqrt();
            assert!(error < 5e-3, "index {index} error {error}");
        }
    }
}
