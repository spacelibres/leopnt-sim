//! OFDM capture: fractional-delay interpolation, FFT and resource extraction.

use crate::complex::{Complex32, Complex64};
use crate::fft::{Fft, FftSubset};
use crate::receiver::CP_SAMPLES;
use crate::receiver::{loaded_carriers, pilots, FFT_SIZE, SYMBOL_SAMPLES, TRAIN_PILOT_INDEXES};
use crate::{Error, Result};
use std::f64::consts::PI;
use std::sync::OnceLock;

/// One captured frame on the 480 MS/s grid.
#[derive(Clone, Debug)]
pub struct Grid {
    /// Frequency-domain rows, starting with the SSS symbol in slot 1.
    pub spectra: Vec<Vec<Complex64>>,
    /// Slot numbers corresponding to `spectra`.
    pub slots: Vec<u16>,
}

impl Grid {
    /// Data rows only, i.e. slots 2 onwards.
    pub fn data_rows(&self) -> &[Vec<Complex64>] {
        &self.spectra[1..]
    }

    /// Data slot numbers, i.e. slots 2 onwards.
    pub fn data_slots(&self) -> &[u16] {
        &self.slots[1..]
    }
}

/// Number of stored loaded carriers per row.
pub fn row_width() -> usize {
    loaded_carriers().len()
}

/// Interpolate `values` at fractional sample positions.
///
/// A 16-tap windowed sinc (`sinc(delta) * sinc(delta / 8)`) is used, matching
/// the reference receiver's `sinc_sample`.
pub fn sinc_sample(values: &[Complex32], points: &[f64]) -> Result<Vec<Complex64>> {
    let mut output = Vec::with_capacity(points.len());
    let mut previous_fraction = f64::NAN;
    let mut weights = [0.0f64; 16];
    let (mut taps, mut weight_sum) = (0, 0.0);
    for &point in points {
        if !point.is_finite() {
            return Err(Error::Receiver {
                reason: "interpolation position is not finite".to_string(),
            });
        }
        let center = point.floor() as isize;
        let first = center.saturating_sub(7);
        let last = center.saturating_add(8);
        if first < 0 || last as usize >= values.len() {
            let index = if first < 0 {
                first
            } else {
                first.max(values.len() as isize)
            };
            return Err(Error::Receiver {
                reason: format!("interpolation stencil leaves the capture at sample {index}"),
            });
        }
        let fraction = point - center as f64;
        // Untracked symbols use a unit step and typically share one exact
        // fractional delay. Recompute whenever the actual fraction changes,
        // including when the representable spacing of the indices changes.
        if fraction != previous_fraction {
            (taps, weight_sum) = windowed_sinc_weights(fraction, &mut weights);
            previous_fraction = fraction;
        }
        if weight_sum == 0.0 {
            return Err(Error::Receiver {
                reason: "interpolation weights sum to zero".to_string(),
            });
        }
        let first = first as usize;
        let (mut re, mut im) = (0.0, 0.0);
        for (value, &weight) in values[first..first + taps].iter().zip(&weights[..taps]) {
            re += f64::from(value.re) * weight;
            im += f64::from(value.im) * weight;
        }
        output.push(Complex64::new(re / weight_sum, im / weight_sum));
    }
    Ok(output)
}

fn windowed_sinc_weights(fraction: f64, weights: &mut [f64; 16]) -> (usize, f64) {
    const PHASES: usize = 4096;
    static TABLE: OnceLock<Vec<[f64; 16]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        // The two padding rows evaluate the same continuous kernel just
        // outside [0, 1]. They provide the cubic stencil near the edges.
        (-1..=PHASES as i32 + 1)
            .map(|phase| {
                let fraction = f64::from(phase) / PHASES as f64;
                std::array::from_fn(|tap| {
                    let delta = fraction - (tap as f64 - 7.0);
                    sinc(delta) * sinc(delta / 8.0)
                })
            })
            .collect()
    });
    let phase = fraction * PHASES as f64;
    let index = phase.floor() as usize;
    let t = phase - index as f64;
    let left = (t - 1.0) * (t - 2.0);
    let right = (t + 1.0) * t;
    let c0 = -t * left / 6.0;
    let c1 = (t + 1.0) * left / 2.0;
    let c2 = -right * (t - 2.0) / 2.0;
    let c3 = right * (t - 1.0) / 6.0;
    let rows = &table[index..index + 4];
    let count = if fraction == 0.0 { 15 } else { 16 };
    for (tap, output) in weights.iter_mut().enumerate() {
        *output = c0 * rows[0][tap] + c1 * rows[1][tap] + c2 * rows[2][tap] + c3 * rows[3][tap];
    }
    (count, weights[..count].iter().copied().sum())
}

/// Capture slots 1..=301 for one candidate.
///
/// `epoch` is the absolute position of the first useful sample of slot 0 on
/// the 480 MS/s grid; `scale` and `frequency` carry the clock and carrier
/// corrections.  The loop stops at the first symbol that is not fully observed.
pub fn capture_grid(
    values: &[Complex32],
    epoch: f64,
    scale: f64,
    frequency: f64,
    fft: &Fft,
) -> Result<Grid> {
    capture_slots(values, epoch, scale, frequency, fft, 1..=301)
}

pub(super) fn capture_slots(
    values: &[Complex32],
    epoch: f64,
    scale: f64,
    frequency: f64,
    fft: &Fft,
    wanted: impl IntoIterator<Item = u16>,
) -> Result<Grid> {
    let grid = capture_available_slots(values, epoch, scale, frequency, fft, wanted)?;
    if grid.slots.len() < 2 {
        return Err(Error::Receiver {
            reason: "no complete SSS and first data slot".to_string(),
        });
    }
    Ok(grid)
}

/// Continue a grid's capture with the consecutive data slots after its end.
pub(super) fn extend_slots(
    grid: &mut Grid,
    values: &[Complex32],
    epoch: f64,
    scale: f64,
    frequency: f64,
    fft: &Fft,
    last: u16,
) -> Result<()> {
    let &current = grid.slots.last().ok_or_else(|| Error::Receiver {
        reason: "no captured slots to extend".to_string(),
    })?;
    if current < last {
        let mut tail =
            capture_available_slots(values, epoch, scale, frequency, fft, (current + 1)..=last)?;
        grid.spectra.append(&mut tail.spectra);
        grid.slots.append(&mut tail.slots);
    }
    Ok(())
}

fn capture_available_slots(
    values: &[Complex32],
    epoch: f64,
    scale: f64,
    frequency: f64,
    fft: &Fft,
    wanted: impl IntoIterator<Item = u16>,
) -> Result<Grid> {
    debug_assert_eq!(fft.size(), FFT_SIZE);
    let extract = |data: &mut [Complex64]| {
        fft.forward(data);
        loaded_carriers()
            .iter()
            .map(|&carrier| data[fft_bin(carrier)])
            .collect()
    };
    let (spectra, slots) = capture_spectra(values, epoch, scale, frequency, wanted, extract)?;
    Ok(Grid { spectra, slots })
}

fn fft_bin(carrier: i16) -> usize {
    i64::from(carrier).rem_euclid(FFT_SIZE as i64) as usize
}

pub(super) type TrainingRow = [Complex64; TRAIN_PILOT_INDEXES.len()];

pub(super) struct TrainingGrid {
    pub(super) spectra: Vec<TrainingRow>,
    pub(super) slots: Vec<u16>,
}

pub(super) fn capture_training_slots(
    values: &[Complex32],
    epoch: f64,
    scale: f64,
    frequency: f64,
    fft: &Fft,
    wanted: impl IntoIterator<Item = u16>,
) -> Result<TrainingGrid> {
    static PLAN: OnceLock<FftSubset<{ TRAIN_PILOT_INDEXES.len() }>> = OnceLock::new();
    let subset = PLAN.get_or_init(|| {
        FftSubset::new(FFT_SIZE, TRAIN_PILOT_INDEXES.map(|i| fft_bin(pilots()[i])))
    });
    let extract = |data: &mut [Complex64]| subset.forward(fft, data);
    let (spectra, slots) = capture_spectra(values, epoch, scale, frequency, wanted, extract)?;
    if slots.len() < 2 {
        return Err(Error::Receiver {
            reason: "no complete SSS and first data slot".to_string(),
        });
    }
    Ok(TrainingGrid { spectra, slots })
}

fn capture_spectra<T: Send>(
    values: &[Complex32],
    epoch: f64,
    scale: f64,
    frequency: f64,
    wanted: impl IntoIterator<Item = u16>,
    extract: impl Fn(&mut [Complex64]) -> T + Sync,
) -> Result<(Vec<T>, Vec<u16>)> {
    let slots: Vec<_> = wanted
        .into_iter()
        .take_while(|&slot| {
            let start = epoch + f64::from(slot) * SYMBOL_SAMPLES as f64 * scale;
            let first = start + CP_SAMPLES as f64 * scale;
            let last = first + (FFT_SIZE - 1) as f64 * scale;
            !(first < 8.0 || last + 9.0 >= values.len() as f64)
        })
        .collect();
    let capture = |slots: &[u16]| capture_rows(values, epoch, scale, frequency, slots, &extract);
    #[cfg(not(target_arch = "wasm32"))]
    let spectra = capture_parallel(&slots, capture)?;
    #[cfg(target_arch = "wasm32")]
    let spectra = capture(&slots)?;

    Ok((spectra, slots))
}

#[cfg(not(target_arch = "wasm32"))]
fn capture_parallel<T: Send>(
    slots: &[u16],
    capture: impl Fn(&[u16]) -> Result<Vec<T>> + Sync,
) -> Result<Vec<T>> {
    static CPU_COUNT: OnceLock<usize> = OnceLock::new();
    let cores =
        *CPU_COUNT.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    // Keep enough symbols per worker to amortize starting a short-lived
    // thread. Serial and parallel paths use exactly the same sample grid.
    let workers = (slots.len() / 10).min(cores).min(4);
    if workers < 2 {
        return capture(slots);
    }
    std::thread::scope(|scope| {
        let mut chunks = slots.chunks(slots.len().div_ceil(workers));
        let first = chunks.next().unwrap();
        let capture = &capture;
        let jobs: Vec<_> = chunks
            .map(|chunk| {
                let worker = std::thread::Builder::new()
                    .spawn_scoped(scope, move || capture(chunk))
                    .ok();
                (chunk, worker)
            })
            .collect();
        let mut rows = capture(first)?;
        for (chunk, worker) in jobs {
            let mut part = match worker {
                Some(handle) => handle.join().unwrap()?,
                None => capture(chunk)?,
            };
            rows.append(&mut part);
        }
        Ok(rows)
    })
}

fn capture_rows<T>(
    values: &[Complex32],
    epoch: f64,
    scale: f64,
    frequency: f64,
    slots: &[u16],
    extract: &impl Fn(&mut [Complex64]) -> T,
) -> Result<Vec<T>> {
    let mut spectra = Vec::with_capacity(slots.len());
    let mut data = vec![Complex64::ZERO; FFT_SIZE];
    let mut positions = vec![0.0f64; FFT_SIZE];
    let rotation = -2.0 * PI * frequency / crate::receiver::GRID_RATE_HZ;
    let step = Complex64::from_polar(1.0, rotation * scale);

    for &slot in slots {
        for (index, position) in positions.iter_mut().enumerate() {
            *position = epoch
                + (f64::from(slot) * SYMBOL_SAMPLES as f64 + CP_SAMPLES as f64 + index as f64)
                    * scale;
        }
        let samples = sinc_sample(values, &positions)?;
        rotate_samples(&samples, &positions, rotation, step, &mut data);
        spectra.push(extract(&mut data));
    }
    Ok(spectra)
}

fn rotate_samples(
    samples: &[Complex64],
    positions: &[f64],
    rotation: f64,
    step: Complex64,
    output: &mut [Complex64],
) {
    // The interpolation grid has constant spacing within a symbol. Reset
    // the phasor from the actual grid position every 256 samples to limit
    // roundoff in the recurrence.
    const BLOCK: usize = 256;
    for ((samples, positions), output) in samples
        .chunks(BLOCK)
        .zip(positions.chunks(BLOCK))
        .zip(output.chunks_mut(BLOCK))
    {
        let mut phase = Complex64::from_polar(1.0, rotation * positions[0]);
        for (&sample, bin) in samples.iter().zip(output) {
            *bin = sample * phase;
            phase = phase * step;
        }
    }
}

fn sinc(value: f64) -> f64 {
    if value.abs() < 1e-15 {
        1.0
    } else {
        let argument = PI * value;
        argument.sin() / argument
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_bins_and_fit_match_the_full_transform_bit_for_bit() {
        use crate::receiver::equalize::{pilot_ratios, pilot_residual, training_residual};
        use crate::receiver::pilot_positions;

        // End the recording before the last requested pilots.
        let values: Vec<_> = (0..(90 * SYMBOL_SAMPLES + 64))
            .map(|i| {
                let a = (i * 17 % 509) as f32 * 0.11;
                let b = (i * 23 % 229) as f32 * 0.09;
                Complex32::new(a.sin(), b.cos())
            })
            .collect();
        let fft = Fft::new(FFT_SIZE);
        let (epoch, scale, frequency) = (16.5, 0.999_993, 82_000.0);
        let wanted = std::iter::once(1).chain(52..92);
        let full = capture_slots(&values, epoch, scale, frequency, &fft, wanted.clone()).unwrap();
        let training =
            capture_training_slots(&values, epoch, scale, frequency, &fft, wanted).unwrap();
        assert_eq!(training.slots, full.slots);
        assert_eq!(training.slots.last(), Some(&89));
        let positions = TRAIN_PILOT_INDEXES.map(|i| pilot_positions()[i]);
        for (a, b) in training.spectra.iter().zip(&full.spectra) {
            for (value, position) in a.iter().zip(positions) {
                assert_eq!(value.re.to_bits(), b[position].re.to_bits());
                assert_eq!(value.im.to_bits(), b[position].im.to_bits());
            }
        }
        let original = pilot_residual(&pilot_ratios(&full).unwrap(), full.data_slots()).unwrap();
        let selected = training_residual(&training).unwrap();
        assert_eq!(
            selected.frequency_hz.to_bits(),
            original.frequency_hz.to_bits()
        );
        assert_eq!(
            selected.clock_fraction.to_bits(),
            original.clock_fraction.to_bits()
        );
        assert_eq!(selected.training_slots, original.training_slots);
    }

    #[test]
    fn header_grid_extends_by_one_slot_and_stops_at_unobserved_samples() {
        use crate::receiver::equalize::{equalize_grid, GridEqualizer};

        let samples: Vec<_> = (0..(5 * SYMBOL_SAMPLES + 64))
            .map(|i| {
                let phase = (i * 17 % 509) as f32 * 0.11;
                Complex32::new(phase.sin(), (phase * 1.7).cos())
            })
            .collect();
        let fft = Fft::new(FFT_SIZE);
        let (epoch, scale, frequency) = (8.25, 1.000_002, 6_200.0);
        let full = capture_slots(&samples, epoch, scale, frequency, &fft, 1..=4).unwrap();
        let mut incremental =
            capture_slots(&samples, epoch, scale, frequency, &fft, 1..=2).unwrap();
        let mut equalizer = GridEqualizer::new(&incremental).unwrap();
        equalizer
            .append(incremental.data_rows(), incremental.data_slots())
            .unwrap();

        extend_slots(&mut incremental, &samples, epoch, scale, frequency, &fft, 3).unwrap();
        assert_eq!(incremental.slots, [1, 2, 3]);
        assert_eq!(incremental.spectra, full.spectra[..3]);
        equalizer
            .append(
                &incremental.data_rows()[1..],
                &incremental.data_slots()[1..],
            )
            .unwrap();
        let truncated = &samples[..4 * SYMBOL_SAMPLES + 64];
        extend_slots(
            &mut incremental,
            truncated,
            epoch,
            scale,
            frequency,
            &fft,
            4,
        )
        .unwrap();
        assert_eq!(incremental.slots, [1, 2, 3]);

        extend_slots(&mut incremental, &samples, epoch, scale, frequency, &fft, 4).unwrap();
        equalizer
            .append(
                &incremental.data_rows()[2..],
                &incremental.data_slots()[2..],
            )
            .unwrap();
        assert_eq!(incremental.slots, full.slots);
        assert_eq!(incremental.spectra, full.spectra);
        let continued = equalizer.finish();
        let expected = equalize_grid(&full).unwrap();
        assert_eq!(continued.non_pilot, expected.non_pilot);
        assert_eq!(continued.reserved_pilot_evm, expected.reserved_pilot_evm);
        assert_eq!(
            continued.reserved_pilot_errors,
            expected.reserved_pilot_errors
        );
        assert_eq!(
            continued.reserved_pilot_count,
            expected.reserved_pilot_count
        );
    }

    #[test]
    fn sinc_interpolation_reproduces_a_bandlimited_tone() {
        let frequency = 20.0e6;
        let values: Vec<Complex32> = (0..4096)
            .map(|index| {
                let phase = 2.0 * std::f64::consts::PI * frequency * index as f64 / 480_000_000.0;
                Complex32::new(phase.cos() as f32, phase.sin() as f32)
            })
            .collect();
        let points: Vec<f64> = (0..256).map(|index| 1024.0 + index as f64 + 0.37).collect();
        let sampled = sinc_sample(&values, &points).unwrap();
        for (index, value) in sampled.iter().enumerate() {
            let phase = 2.0 * std::f64::consts::PI * frequency * points[index] / 480_000_000.0;
            assert!((value.re - phase.cos()).abs() < 1e-3);
            assert!((value.im - phase.sin()).abs() < 1e-3);
        }
    }

    #[test]
    fn interpolation_rejects_out_of_range_positions() {
        let values = vec![Complex32::ZERO; 32];
        assert!(sinc_sample(&values, &[0.0]).is_err());
    }

    #[test]
    fn block_rotator_agrees_with_direct_phase_at_large_sample_indices() {
        let samples = vec![Complex64::ONE; FFT_SIZE];
        let mut rotated = vec![Complex64::ZERO; FFT_SIZE];
        for scale in [0.9991, 1.0, 1.0009] {
            let positions: Vec<_> = (0..FFT_SIZE)
                .map(|i| 24_000_000.37 + (20_000.0 + i as f64) * scale)
                .collect();
            for frequency in [-5e6, 0., 4e6] {
                let rotation = -2.0 * PI * frequency / crate::receiver::GRID_RATE_HZ;
                let step = Complex64::from_polar(1.0, rotation * scale);
                rotate_samples(&samples, &positions, rotation, step, &mut rotated);
                for (sample, &position) in rotated.iter().zip(&positions) {
                    let expected = Complex64::from_polar(1.0, rotation * position);
                    // Two rounded grid positions and two large phase
                    // products can differ by up to roughly 4.8e-10 rad.
                    let error = (*sample - expected).abs();
                    assert!(error < 5.5e-10, "phase error {error} at {position}");
                }
            }
        }
    }

    #[test]
    fn sinc_weights_agree_with_direct_evaluation_across_fractional_delays() {
        let values: Vec<_> = (0..2048)
            .map(|n| Complex32::new((n % 7) as f32 - 4.0, (n % 13) as f32 - 9.0))
            .collect();
        let mut points = vec![
            7.0,
            8.0,
            15.375,
            16.375,
            31.375,
            32.375,
            1023.41,
            1024.42,
            2039.42,
            f64::from_bits(8.0f64.to_bits() - 1),
            f64::from_bits(8.0f64.to_bits() + 1),
        ];
        points.extend((0..4096).map(|i| 42.0 + (i as f64 + 0.5) / 4096.0));
        let actual = sinc_sample(&values, &points).unwrap();
        for (&point, actual) in points.iter().zip(actual) {
            let center = point.floor() as usize;
            let (mut sum, mut expected) = (0.0, Complex64::ZERO);
            for index in center - 7..=center + 8 {
                let delta = point - index as f64;
                if delta.abs() < 8.0 {
                    let weight = sinc(delta) * sinc(delta / 8.0);
                    sum += weight;
                    expected.re += f64::from(values[index].re) * weight;
                    expected.im += f64::from(values[index].im) * weight;
                }
            }
            assert!(
                (actual.re - expected.re / sum).abs() < 1e-13,
                "real at {point}"
            );
            assert!(
                (actual.im - expected.im / sum).abs() < 1e-13,
                "imag at {point}"
            );
        }
    }
}
