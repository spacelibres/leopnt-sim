//! Opt-in response from the locally solved HFSS open-waveguide case.

use std::sync::OnceLock;

use super::numerics::Vector;
use serde::Serialize;

const CSV: &str = include_str!("../../data/hfss/ku-open-waveguide.csv");
const HEADER: &str = "\"Freq [GHz]\",\"Phi [deg]\",\"Theta [deg]\",\"dB(RealizedGainTotal) []\"";
const FREQUENCIES_HZ: [f64; 3] = [11.55e9, 11.70e9, 11.85e9];
const STEP_DEG: usize = 5;
const THETA: usize = 90 / STEP_DEG + 1;
const PHI: usize = 360 / STEP_DEG + 1;
const MISSING: &str = "HFSS 实现增益表缺少所需频率或来向数据";

struct Pattern {
    gain_dbi: Vec<f64>,
}

#[derive(Serialize)]
pub struct Info {
    diagnostic: bool,
    provenance: &'static str,
    solver: &'static str,
    frequencies_hz: [f64; 3],
    angle_step_deg: usize,
    theta_coverage_deg: [u8; 2],
    boresight_dbi: f64,
}

impl Pattern {
    fn load(csv: &str) -> Result<Self, &'static str> {
        let mut lines = csv.lines();
        if lines.next() != Some(HEADER) {
            return Err(MISSING);
        }
        let mut gain_dbi = vec![f64::NAN; FREQUENCIES_HZ.len() * PHI * THETA];
        for line in lines {
            let mut fields = line.split(',').map(str::parse::<f64>);
            let [Some(Ok(ghz)), Some(Ok(phi)), Some(Ok(theta)), Some(Ok(gain))] =
                std::array::from_fn(|_| fields.next())
            else {
                return Err(MISSING);
            };
            let Some(f) = FREQUENCIES_HZ
                .iter()
                .position(|&hz| (ghz * 1e9 - hz).abs() < 0.5)
            else {
                return Err(MISSING);
            };
            let p = (phi + 180.0) / STEP_DEG as f64;
            let t = theta / STEP_DEG as f64;
            if fields.next().is_some()
                || !gain.is_finite()
                || !valid_index(p, PHI)
                || !valid_index(t, THETA)
            {
                return Err(MISSING);
            }
            let slot = &mut gain_dbi[index(f, p as usize, t as usize)];
            if !slot.is_nan() {
                return Err(MISSING);
            }
            *slot = gain;
        }
        if gain_dbi.iter().any(|g| !g.is_finite()) {
            return Err(MISSING);
        }
        Ok(Self { gain_dbi })
    }

    fn boresight(&self) -> f64 {
        self.gain_dbi[index(1, PHI / 2, 0)]
    }

    fn directional(&self, [x, y, z]: Vector) -> Result<Directional, &'static str> {
        if z < 0.0 || ![x, y, z].iter().all(|v| v.is_finite()) {
            return Err(MISSING);
        }
        let theta = x.hypot(y).atan2(z).to_degrees();
        let phi = if theta == 0.0 {
            0.0
        } else {
            y.atan2(x).to_degrees()
        };
        let (p, dp) = cell((phi + 180.0) / STEP_DEG as f64, PHI);
        let (t, dt) = cell(theta / STEP_DEG as f64, THETA);
        let reference = self.boresight();
        let at = |f, p, t| 10.0_f64.powf((self.gain_dbi[index(f, p, t)] - reference) / 20.0);
        let voltage = std::array::from_fn(|f| {
            let first = lerp(at(f, p, t), at(f, p, t + 1), dt);
            let second = lerp(at(f, p + 1, t), at(f, p + 1, t + 1), dt);
            lerp(first, second, dp)
        });
        Ok(Directional(voltage))
    }
}

fn valid_index(value: f64, len: usize) -> bool {
    value >= 0.0 && value < len as f64 && value.fract() == 0.0
}

fn index(frequency: usize, phi: usize, theta: usize) -> usize {
    (frequency * PHI + phi) * THETA + theta
}

fn cell(point: f64, len: usize) -> (usize, f64) {
    let lower = (point.floor() as usize).min(len - 2);
    (lower, point - lower as f64)
}

fn lerp(a: f64, b: f64, fraction: f64) -> f64 {
    a + (b - a) * fraction
}

fn pattern() -> Result<&'static Pattern, &'static str> {
    static PATTERN: OnceLock<Result<Pattern, &'static str>> = OnceLock::new();
    PATTERN
        .get_or_init(|| Pattern::load(CSV))
        .as_ref()
        .map_err(|err| *err)
}

pub(super) struct Directional([f64; 3]);

impl Directional {
    pub(super) fn voltage(&self, frequency_hz: f64) -> Result<f64, &'static str> {
        let [start, middle, end] = FREQUENCIES_HZ;
        if !(start..=end).contains(&frequency_hz) {
            return Err(MISSING);
        }
        let low = usize::from(frequency_hz > middle);
        let fraction = (frequency_hz - FREQUENCIES_HZ[low]) / (middle - start);
        Ok(lerp(self.0[low], self.0[low + 1], fraction))
    }
}

pub(super) fn directional(local: Vector) -> Result<Directional, &'static str> {
    pattern()?.directional(local)
}

pub(super) fn info() -> Result<Info, &'static str> {
    Ok(Info {
        diagnostic: true,
        provenance: "derived",
        solver: "Ansys HFSS 2023 R2",
        frequencies_hz: FREQUENCIES_HZ,
        angle_step_deg: STEP_DEG,
        theta_coverage_deg: [0, 90],
        boresight_dbi: pattern()?.boresight(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hfss_grid_returns_exact_nodes_and_rejects_missing_support() {
        let p = pattern().unwrap();
        assert!((p.boresight() - 8.0124088431886).abs() < 1e-12);
        let axis = p.directional([0.0, 0.0, 1.0]).unwrap();
        assert_eq!(axis.voltage(FREQUENCIES_HZ[1]).unwrap(), 1.0);
        let x = p.directional([1.0, 0.0, 0.0]).unwrap();
        let db = 20.0 * x.voltage(FREQUENCIES_HZ[1]).unwrap().log10() + p.boresight();
        assert!((db - p.gain_dbi[index(1, PHI / 2, THETA - 1)]).abs() < 1e-12);
        assert!(axis.voltage(11.9e9).is_err());
        assert!(p.directional([0.0, 0.0, -1.0]).is_err());
        assert!(Pattern::load(HEADER).is_err());
    }
}
