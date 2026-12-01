//! Common analysis for a received Code 5 synchronization peak and the reference waterfall.
use crate::{
    complex::{Complex32, Complex64},
    fft::Fft,
};
use std::f64::consts::TAU;

pub const FFT: usize = 1024;
pub const WINDOW: usize = 1000;
pub const HOP: usize = WINDOW / 2;

pub struct HannSpectrum {
    plan: Fft,
    window: Vec<f64>,
    buffer: Vec<Complex64>,
    window_energy_times_rate: f64,
}

impl Default for HannSpectrum {
    fn default() -> Self {
        let window: Vec<_> = (0..WINDOW)
            .map(|n| 0.5 - 0.5 * (TAU * n as f64 / WINDOW as f64).cos())
            .collect();
        let window_energy_times_rate =
            f64::from(super::SAMPLE_RATE_HZ) * window.iter().map(|w| w * w).sum::<f64>();
        Self {
            plan: Fft::new(FFT),
            window,
            buffer: vec![Complex64::ZERO; FFT],
            window_energy_times_rate,
        }
    }
}

impl HannSpectrum {
    /// Average only complete Hann windows in one row of one interleaved ADC lane.
    pub fn interleaved_row(
        &mut self,
        bytes: &[u8],
        channels: usize,
        lane: usize,
    ) -> Option<Vec<f32>> {
        let stride = channels.checked_mul(4)?;
        if lane >= channels || bytes.len() % stride != 0 {
            return None;
        }
        let extra = (bytes.len() / stride).checked_sub(WINDOW)?;
        let samples: Vec<_> = bytes
            .chunks_exact(stride)
            .take(WINDOW + extra / HOP * HOP)
            .map(|tick| super::ci16_le(&tick[lane * 4..]))
            .collect();
        self.density(&samples)
    }

    /// Two-sided PSD, shifted to ascending baseband frequency. Require whole
    /// windows within one contiguous channel and capture segment.
    pub fn density(&mut self, samples: &[Complex32]) -> Option<Vec<f32>> {
        let extra = samples.len().checked_sub(WINDOW)?;
        if extra % HOP != 0 {
            return None;
        }
        let scale = 1. / (self.window_energy_times_rate * (1 + extra / HOP) as f64);
        let mut power = vec![0.; FFT];
        for frame in samples.windows(WINDOW).step_by(HOP) {
            for ((out, &sample), &w) in self.buffer.iter_mut().zip(frame).zip(&self.window) {
                *out = Complex64::from(sample) * w;
            }
            self.buffer[WINDOW..].fill(Complex64::ZERO);
            self.plan.forward(&mut self.buffer);
            for (p, bin) in power.iter_mut().zip(&self.buffer) {
                *p += bin.norm_sqr();
            }
        }
        power.rotate_left(FFT / 2);
        Some(power.into_iter().map(|p| (p * scale) as f32).collect())
    }
}
