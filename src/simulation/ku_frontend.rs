//! Simulated two-port transfer of the uniform section of the Ku waveguide.
//! Both reference planes are at the waveguide faces, in the native TE10 mode.

use crate::complex::Complex64;
use std::{f64::consts::TAU, sync::OnceLock};

const CSV: &str = include_str!("../../data/hfss/ku-waveguide-through-s21.csv");
const CENTER_HZ: f64 = 11.70e9;
const STEP_HZ: f64 = 5e6;
const INVALID: &str = "HFSS 双端口波导的复数 S21 数据缺失或格式不符";
const OUT_OF_BAND: &str = "接收频率超出 HFSS 双端口波导的 S21 扫频范围";

struct FrequencyPoint {
    hz: f64,
    s21: Complex64,
}

struct Transfer(Vec<FrequencyPoint>);

impl Transfer {
    fn parse(csv: &str) -> Result<Self, &'static str> {
        let mut lines = csv.lines();
        let header = lines.next().ok_or(INVALID)?;
        if !header.contains("Freq [GHz]")
            || !header.contains("re(S(Plane2,Plane1))")
            || !header.contains("im(S(Plane2,Plane1))")
        {
            return Err(INVALID);
        }
        let mut points = Vec::new();
        for line in lines.filter(|line| !line.trim().is_empty()) {
            let mut values = line
                .split(',')
                .map(|field| field.trim().trim_matches('"').parse::<f64>().ok());
            let (Some(Some(ghz)), Some(Some(re)), Some(Some(im)), None) =
                (values.next(), values.next(), values.next(), values.next())
            else {
                return Err(INVALID);
            };
            let hz = ghz * 1e9;
            if !hz.is_finite()
                || hz <= 0.0
                || ![re, im].iter().all(|v| v.is_finite())
                || points
                    .last()
                    .is_some_and(|point: &FrequencyPoint| point.hz >= hz)
            {
                return Err(INVALID);
            }
            points.push(FrequencyPoint {
                hz,
                s21: Complex64::new(re, im),
            });
        }
        if points.len() < 2 {
            return Err(INVALID);
        }
        Ok(Self(points))
    }

    fn response(&self, hz: f64) -> Result<Complex64, &'static str> {
        if !(self.0[0].hz..=self.0.last().unwrap().hz).contains(&hz) {
            return Err(OUT_OF_BAND);
        }
        let right = self.0.partition_point(|sample| sample.hz < hz).max(1);
        let (a, b) = (&self.0[right - 1], &self.0[right]);
        let fraction = (hz - a.hz) / (b.hz - a.hz);
        Ok(a.s21 + (b.s21 - a.s21) * fraction)
    }
}

fn transfer() -> Result<&'static Transfer, &'static str> {
    static TRANSFER: OnceLock<Result<Transfer, &'static str>> = OnceLock::new();
    TRANSFER
        .get_or_init(|| Transfer::parse(CSV))
        .as_ref()
        .map_err(|reason| *reason)
}

pub(super) fn occupied_response(
    center_hz: f64,
    doppler_scale: f64,
    first: i16,
    last: i16,
) -> Result<Vec<Complex64>, &'static str> {
    let result = transfer()?;
    let spacing = f64::from(crate::grid::SUBCARRIER_SPACING_HZ);
    (first..=last)
        .map(|k| result.response((center_hz + f64::from(k) * spacing) * doppler_scale))
        .collect()
}

pub(super) fn info() -> Result<serde_json::Value, &'static str> {
    let model = transfer()?;
    let center = model.response(CENTER_HZ)?;
    let low = model.response(CENTER_HZ - STEP_HZ)?;
    let high = model.response(CENTER_HZ + STEP_HZ)?;
    let delay_s = -(high * low.conj()).arg() / (TAU * (2.0 * STEP_HZ));
    Ok(serde_json::json!({
        "diagnostic": true,
        "provenance": "derived",
        "model": "hfss_uniform_waveguide",
        "source": "HFSS 2023 R2, two-port waveguide sweep",
        "reference_planes": ["TE10 wave port at z = -25 mm", "TE10 wave port at z = 0 mm"],
        "frequency_band_hz": [model.0[0].hz, model.0.last().unwrap().hz],
        "frequency_points": model.0.len(),
        "center_hz": CENTER_HZ,
        "center_transmission_db": 20.0 * center.abs().log10(),
        "center_group_delay_ns": delay_s * 1e9,
        "measured_receiver_delay_ns": null,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hfss_fixture_agrees_with_uniform_te10_delay_and_checks_band_edges() {
        let frequency = CENTER_HZ;
        let c = crate::doppler::SPEED_OF_LIGHT_M_S;
        let width_m = 0.020;
        let length_m = 0.025;
        let cutoff = c / (2.0 * width_m);
        let expected_ns = 1e9 * length_m / (c * (1.0 - (cutoff / frequency).powi(2)).sqrt());
        let model = info().unwrap();
        let group_delay = model["center_group_delay_ns"].as_f64().unwrap();
        assert!((group_delay - expected_ns).abs() < 0.005);
        assert!(model["center_transmission_db"].as_f64().unwrap().abs() < 0.05);
        assert!(model["measured_receiver_delay_ns"].is_null());
        assert_eq!(model["frequency_points"], 61);
        assert!(occupied_response(CENTER_HZ, 1.0, -511, 511).is_ok());
        assert!(occupied_response(12.075e9, 1.0, -511, 511).is_err());
        assert!(Transfer::parse("Freq,Reflection\n11.7,0").is_err());
    }
}
