//! Diagnostic complex white thermal noise before quantization of software IQ.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(super) struct ThermalNoise {
    seed: u32,
    additional_loss_db: f64,
}

#[derive(Serialize)]
pub(super) struct NoiseLevel {
    reference_cn0_db_hz: f64,
    component_sigma: f64,
    clipped_samples: usize,
}

impl ThermalNoise {
    pub(super) fn valid(self) -> bool {
        self.additional_loss_db.is_finite() && self.additional_loss_db >= 0.0
    }

    pub(super) fn quantize(
        self,
        iq: Vec<[f64; 2]>,
        sample_rate_hz: u32,
        reference_cn0_db_hz: f64,
        signal_amplitude_bound: f64,
        gps_seconds: f64,
        carrier_hz: u64,
    ) -> Result<(Vec<i16>, NoiseLevel), &'static str> {
        let reference_cn0_db_hz = reference_cn0_db_hz - self.additional_loss_db;
        // A unit-power carrier corresponds to N0 = 1 / (C/N0). The
        // complex Nyquist band has width Fs, half its noise power in each arm.
        let sigma =
            (0.5 * f64::from(sample_rate_hz) * 10.0_f64.powf(-reference_cn0_db_hz / 10.0)).sqrt();
        if !sigma.is_finite() || sigma <= 0.0 {
            return Err("载噪比无法表示为 ADC 热噪声");
        }
        let mut noise =
            Noise(u64::from(self.seed) ^ gps_seconds.to_bits().rotate_left(19) ^ carrier_hz);
        let gain = 32767.0 / (signal_amplitude_bound + 6.0 * sigma);
        let mut clipped_samples = 0;
        let samples = iq
            .into_iter()
            .flat_map(|pair| {
                let [i, q] = noise.pair();
                let values = [pair[0] + sigma * i, pair[1] + sigma * q];
                let scaled = values.map(|component| (component * gain).round());
                clipped_samples += usize::from(scaled.iter().any(|value| value.abs() > 32767.0));
                scaled.map(|v| v.clamp(-32767.0, 32767.0) as i16)
            })
            .collect();
        Ok((
            samples,
            NoiseLevel {
                reference_cn0_db_hz,
                component_sigma: sigma,
                clipped_samples,
            },
        ))
    }
}

pub(in crate::simulation) struct Noise(pub(in crate::simulation) u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^= value >> 31;
        ((value >> 12) as f64 + 0.5) * (1.0 / 4_503_599_627_370_496.0)
    }

    pub(in crate::simulation) fn pair(&mut self) -> [f64; 2] {
        let magnitude = (-2.0 * self.uniform().ln()).sqrt();
        let (sin, cos) = (std::f64::consts::TAU * self.uniform()).sin_cos();
        [magnitude * cos, magnitude * sin]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complex_noise_matches_configured_density_and_is_repeatable() {
        const N: usize = 16_384;
        let noise = ThermalNoise {
            seed: 12,
            additional_loss_db: 0.0,
        };
        let generate = |seconds| {
            noise
                .quantize(
                    vec![[0.0, 0.0]; N],
                    4_000_000,
                    40.0,
                    1.0,
                    seconds,
                    1_575_420_000,
                )
                .unwrap()
        };
        let (samples, level) = generate(10.0);
        assert!((level.component_sigma.powi(2) - 200.0).abs() < 1e-9);
        assert_eq!(samples, generate(10.0).0);
        assert_ne!(samples, generate(10.2).0);
        let adc_sigma = level.component_sigma * 32767.0 / (1.0 + 6.0 * level.component_sigma);
        let rms = (samples.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>()
            / samples.len() as f64)
            .sqrt();
        assert!((rms / adc_sigma - 1.0).abs() < 0.025);
    }
}
