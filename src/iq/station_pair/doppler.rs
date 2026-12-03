//! Fixed-station Doppler check assuming a single shared emission.

use super::{vector, Station, C};
use crate::{
    iq::carrier::calibration::Reading,
    simulation::propagation::{range_rate, rotate_to_receive, stationary_range},
};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(super) struct Comparison {
    reference_geometry_m_s: f64,
    second_geometry_m_s: f64,
    geometry_second_minus_reference_m_s: f64,
    frequency_derived_second_minus_reference_m_s: f64,
    frequency_derived_calibration_interval_m_s: [f64; 2],
    frequency_derived_formal_sigma_sum_m_s: f64,
    pub(super) frequency_minus_geometry_m_s: f64,
}

pub(super) fn compare(
    reference: &Station<'_>,
    second: &Station<'_>,
    a: &Value,
    b: &Value,
    frequencies: [Reading; 2],
) -> Result<Comparison, &'static str> {
    let satellite = vector(&a["satellite_ecef_m"]).ok_or("shared_satellite_state_missing")?;
    let velocity =
        vector(&a["satellite_velocity_ecef_m_s"]).ok_or("shared_satellite_velocity_unavailable")?;
    let other =
        vector(&b["satellite_velocity_ecef_m_s"]).ok_or("shared_satellite_velocity_unavailable")?;
    if velocity != other {
        return Err("shared_satellite_velocity_mismatch");
    }
    let projected = |receiver| fixed_geometry_rate(satellite, velocity, receiver);
    let reference_rate = projected(reference.site_ecef).ok_or("invalid_rate_geometry")?;
    let second_rate = projected(second.site_ecef).ok_or("invalid_rate_geometry")?;
    compare_frequencies(frequencies, reference_rate, second_rate)
}

pub(super) fn fixed_geometry_rate(
    satellite: [f64; 3],
    velocity: [f64; 3],
    receiver: [f64; 3],
) -> Option<f64> {
    let (distance, _) = stationary_range(satellite, receiver, true)?;
    let delay = distance / C;
    range_rate(
        rotate_to_receive(satellite, delay),
        receiver,
        distance,
        delay,
        velocity,
        [0.0; 3],
    )
}

fn compare_frequencies(
    frequencies: [Reading; 2],
    reference_rate: f64,
    second_rate: f64,
) -> Result<Comparison, &'static str> {
    let frequency = from_frequencies(frequencies, reference_rate)?;
    let geometric = second_rate - reference_rate;
    Ok(Comparison {
        reference_geometry_m_s: reference_rate,
        second_geometry_m_s: second_rate,
        geometry_second_minus_reference_m_s: geometric,
        frequency_derived_second_minus_reference_m_s: frequency.differential_m_s,
        frequency_derived_calibration_interval_m_s: frequency.calibration_interval_m_s,
        frequency_derived_formal_sigma_sum_m_s: frequency.formal_sigma_sum_m_s,
        frequency_minus_geometry_m_s: frequency.differential_m_s - geometric,
    })
}

#[derive(Serialize)]
pub(super) struct FrequencyRate {
    pub(super) differential_m_s: f64,
    pub(super) calibration_interval_m_s: [f64; 2],
    pub(super) formal_sigma_sum_m_s: f64,
}

pub(super) fn from_frequencies(
    [a, b]: [Reading; 2],
    reference_rate: f64,
) -> Result<FrequencyRate, &'static str> {
    let band_a = [a.hz - a.calibration_bound_hz, a.hz + a.calibration_bound_hz];
    let band_b = [b.hz - b.calibration_bound_hz, b.hz + b.calibration_bound_hz];
    if band_a[0] <= 0.0 || band_b[0] <= 0.0 || !band_a[1].is_finite() || !band_b[1].is_finite() {
        return Err("rf_frequency_interval_invalid");
    }
    // With emission time t_e and reception time t_r, f_r/f_e = dt_e/dt_r
    // = 1 - d(c*tau)/dt_r / c. The common unknown f_e cancels in the ratio.
    let scale = C - reference_rate;
    let from_frequencies = |a: f64, b: f64| -scale * (b - a) / a;
    let observed = from_frequencies(a.hz, b.hz);
    let interval = [
        from_frequencies(band_a[0], band_b[1]),
        from_frequencies(band_a[1], band_b[0]),
    ];
    let sigma = (scale / a.hz) * ((b.hz / a.hz) * a.formal_sigma_hz + b.formal_sigma_hz);
    if ![observed, sigma, interval[0], interval[1]]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err("rf_frequency_interval_invalid");
    }
    Ok(FrequencyRate {
        differential_m_s: observed,
        calibration_interval_m_s: interval,
        formal_sigma_sum_m_s: sigma,
    })
}
