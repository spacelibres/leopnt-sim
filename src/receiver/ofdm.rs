//! OFDM capture: fractional-delay interpolation, FFT and resource extraction.

use crate::complex::{Complex32, Complex64};
use crate::fft::Fft;
use crate::receiver::CP_SAMPLES;
use crate::receiver::{loaded_carriers, FFT_SIZE, SYMBOL_SAMPLES};
use crate::{Error, Result};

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
    for &point in points {
        if !point.is_finite() {
            return Err(Error::Receiver {
                reason: "interpolation position is not finite".to_string(),
            });
        }
        let center = point.floor() as isize;
        let mut accumulator = (0.0f64, 0.0f64);
        let mut weight_sum = 0.0f64;
        for offset in -7..=8 {
            let index = center + offset;
            if index < 0 || index as usize >= values.len() {
                return Err(Error::Receiver {
                    reason: format!("interpolation stencil leaves the capture at sample {index}"),
                });
            }
            let delta = point - index as f64;
            if delta.abs() >= 8.0 {
                continue;
            }
            let weight = sinc(delta) * sinc(delta / 8.0);
            let value = values[index as usize];
            accumulator.0 += f64::from(value.re) * weight;
            accumulator.1 += f64::from(value.im) * weight;
            weight_sum += weight;
        }
        if weight_sum == 0.0 {
            return Err(Error::Receiver {
                reason: "interpolation weights sum to zero".to_string(),
            });
        }
        output.push(Complex64::new(
            accumulator.0 / weight_sum,
            accumulator.1 / weight_sum,
        ));
    }
    Ok(output)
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
    debug_assert_eq!(fft.size(), FFT_SIZE);
    let mut spectra = Vec::with_capacity(302);
    let mut slots = Vec::with_capacity(302);
    let mut data = vec![Complex64::ZERO; FFT_SIZE];
    let mut positions = vec![0.0f64; FFT_SIZE];

    for slot in wanted {
        let start = epoch + f64::from(slot) * SYMBOL_SAMPLES as f64 * scale;
        let first = start + CP_SAMPLES as f64 * scale;
        let last = first + (FFT_SIZE - 1) as f64 * scale;
        if first < 8.0 || last + 9.0 >= values.len() as f64 {
            break;
        }
        for (index, position) in positions.iter_mut().enumerate() {
            *position = epoch
                + (f64::from(slot) * SYMBOL_SAMPLES as f64 + CP_SAMPLES as f64 + index as f64)
                    * scale;
        }
        let samples = sinc_sample(values, &positions)?;
        let rotation = -2.0 * std::f64::consts::PI * frequency / crate::receiver::GRID_RATE_HZ;
        for (index, sample) in samples.into_iter().enumerate() {
            let phase = rotation * positions[index];
            let phase = Complex64::from_polar(1.0, phase);
            data[index] = sample * phase;
        }
        fft.forward(&mut data);
        let mut row = Vec::with_capacity(row_width());
        for &carrier in loaded_carriers() {
            let bin = (i64::from(carrier)).rem_euclid(FFT_SIZE as i64) as usize;
            row.push(data[bin]);
        }
        spectra.push(row);
        slots.push(slot);
    }

    if spectra.len() < 2 {
        return Err(Error::Receiver {
            reason: "no complete SSS and first data slot".to_string(),
        });
    }
    Ok(Grid { spectra, slots })
}

fn sinc(value: f64) -> f64 {
    if value.abs() < 1e-15 {
        1.0
    } else {
        let argument = std::f64::consts::PI * value;
        argument.sin() / argument
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
