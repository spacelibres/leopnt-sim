//! Diagnostic ADC for a single coherently summed antenna port.

use crate::{doppler::SPEED_OF_LIGHT_M_S, iq::SAMPLE_RATE_HZ};
use std::f64::consts::TAU;

#[derive(Default)]
pub struct PortMixer {
    voltage: Vec<[f64; 2]>,
}

/// Match the documented ADC rounding and saturation, including signed ties.
pub fn adc(value: f64) -> i16 {
    let base = value.floor();
    let rounded = if value - base >= 0.5 {
        base + 1.0
    } else {
        base
    };
    rounded.clamp(i16::MIN as f64, i16::MAX as f64) as i16
}

impl PortMixer {
    pub fn reset(&mut self, count: usize) -> Result<(), &'static str> {
        self.voltage.clear();
        self.voltage
            .try_reserve_exact(count)
            .map_err(|_| "虚拟 ADC 窗超过可用内存")?;
        self.voltage.resize(count, [0.0; 2]);
        Ok(())
    }

    /// Add the modulator's float32 little-endian IQ before the common ADC.
    /// Return half-open runs where this emission contributed nonzero voltage.
    pub fn add(
        &mut self,
        waveform: &[u8],
        delay: usize,
        range_m: f64,
        rate_m_s: f64,
        frequency_hz: f64,
        gain: f64,
    ) -> Result<Vec<[usize; 2]>, &'static str> {
        self.add_at_fraction(waveform, delay, range_m, rate_m_s, frequency_hz, gain, 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_at_fraction(
        &mut self,
        waveform: &[u8],
        delay: usize,
        range_m: f64,
        rate_m_s: f64,
        frequency_hz: f64,
        gain: f64,
        arrival_fraction: f64,
    ) -> Result<Vec<[usize; 2]>, &'static str> {
        if waveform.len() % 8 != 0
            || !range_m.is_finite()
            || range_m <= 0.0
            || !rate_m_s.is_finite()
            || rate_m_s.abs() >= SPEED_OF_LIGHT_M_S
            || !frequency_hz.is_finite()
            || frequency_hz <= 0.0
            || !gain.is_finite()
            || gain < 0.0
            || !(0.0..1.0).contains(&arrival_fraction)
        {
            return Err("缺少有效的单天线模拟传播输入");
        }
        let carrier_shift = -rate_m_s * frequency_hz / SPEED_OF_LIGHT_M_S;
        let phase_step = TAU * carrier_shift / SAMPLE_RATE_HZ as f64;
        let phase0 = -TAU * ((range_m / (SPEED_OF_LIGHT_M_S / frequency_hz)) % 1.0)
            - arrival_fraction * phase_step;
        let count = (waveform.len() / 8).min(self.voltage.len().saturating_sub(delay));
        let mut runs = Vec::new();
        let mut start = None;
        for (j, sample) in waveform.chunks_exact(8).take(count).enumerate() {
            let (sin, cos) = (phase0 + phase_step * j as f64).sin_cos();
            let (a, b) = (gain * cos, gain * sin);
            let i = f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]) as f64;
            let q = f32::from_le_bytes([sample[4], sample[5], sample[6], sample[7]]) as f64;
            let (di, dq) = (a * i - b * q, b * i + a * q);
            let rx = delay + j;
            self.voltage[rx][0] += di;
            self.voltage[rx][1] += dq;
            if di != 0.0 || dq != 0.0 {
                start.get_or_insert(rx);
            } else if let Some(first) = start.take() {
                runs.push([first, rx]);
            }
        }
        if let Some(first) = start {
            runs.push([first, delay + count]);
        }
        Ok(runs)
    }

    pub fn finish(&self, out: &mut Vec<u8>) -> Result<(), &'static str> {
        self.finish_with_noise(out, 0.0, 0)
    }

    /// Add replayable diagnostic white noise in ADC-count units before quantization.
    pub(super) fn finish_with_noise(
        &self,
        out: &mut Vec<u8>,
        sigma_adc: f64,
        seed: u64,
    ) -> Result<(), &'static str> {
        if !sigma_adc.is_finite() || sigma_adc < 0.0 {
            return Err("虚拟 Ku ADC 噪声无效");
        }
        out.clear();
        let capacity = self
            .voltage
            .len()
            .checked_mul(4)
            .ok_or("ADC 字节长度超出范围")?;
        out.try_reserve_exact(capacity)
            .map_err(|_| "模拟端口 IQ 超过可用内存")?;
        let mut noise = super::gnss_broadcast::thermal::Noise(seed);
        for &[i, q] in &self.voltage {
            let [ni, nq] = if sigma_adc > 0.0 {
                noise.pair()
            } else {
                [0.0; 2]
            };
            for value in [i + sigma_adc * ni, q + sigma_adc * nq] {
                if !value.is_finite() {
                    return Err("模拟端口电压超出可表示范围");
                }
                out.extend(adc(value).to_le_bytes());
            }
        }
        Ok(())
    }
}

/// Deterministic diagnostic delay noise. The seed text preserves the existing
/// per-satellite and per-UTC random stream; it is not a measured clock error.
pub fn virtual_delay_ticks(range: f64, bias: f64, sigma: f64, key: &str) -> f64 {
    let ticks = continuous_delay_ticks(range, bias, sigma, key);
    let floor = ticks.floor();
    if ticks - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

pub(super) fn continuous_delay_ticks(range: f64, bias: f64, sigma: f64, key: &str) -> f64 {
    let mut hash = 2_166_136_261_u32;
    for ch in key.chars() {
        let mut code_units = [0; 2];
        hash = (hash ^ u32::from(ch.encode_utf16(&mut code_units)[0])).wrapping_mul(16_777_619);
    }
    let mut draw = || {
        hash = hash.wrapping_add(0x6d2b79f5);
        let mut value = (hash ^ (hash >> 15)).wrapping_mul(1 | hash);
        value ^= value.wrapping_add((value ^ (value >> 7)).wrapping_mul(61 | value));
        (f64::from(value ^ (value >> 14)) + 0.5) / 4_294_967_296.0
    };
    let first = draw();
    let second = draw();
    let normal = (-2.0 * first.ln()).sqrt() * (TAU * second).cos();
    (range + bias + sigma * normal) * (SAMPLE_RATE_HZ as f64 / SPEED_OF_LIGHT_M_S)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_coherent_voltage_before_rounding_and_checks_the_window() {
        let mut port = PortMixer::default();
        port.reset(3).unwrap();
        let mut sample = Vec::new();
        sample.extend(0.3_f32.to_le_bytes());
        sample.extend((-0.3_f32).to_le_bytes());
        let range = SPEED_OF_LIGHT_M_S;
        for _ in 0..2 {
            assert_eq!(
                port.add(&sample, 1, range, 0.0, 1.0, 1.0).unwrap(),
                [[1, 2]]
            );
        }
        let mut out = Vec::new();
        port.finish(&mut out).unwrap();
        assert_eq!(out, [0, 0, 0, 0, 1, 0, 255, 255, 0, 0, 0, 0]);
        assert!(port.add(&sample, 0, range, f64::NAN, 1.0, 1.0).is_err());
        assert_eq!([adc(-1.5), adc(0.5), adc(33_000.0)], [-1, 1, 32_767]);
    }
}
