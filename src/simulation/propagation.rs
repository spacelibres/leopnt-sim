//! Diagnostic one-way vacuum propagation and receive-time range rate.
//! ENU/ECEF positions here are simulated or tied to the supplied OCM epoch.

use super::numerics::{dot, norm, sub, Vector};
use crate::{doppler::SPEED_OF_LIGHT_M_S as C, geodesy::EARTH_ROTATION_RAD_S as OMEGA};

pub fn rotate_to_receive(satellite: Vector, transit_s: f64) -> Vector {
    let (sin, cos) = (OMEGA * transit_s).sin_cos();
    [
        cos * satellite[0] + sin * satellite[1],
        -sin * satellite[0] + cos * satellite[1],
        satellite[2],
    ]
}

/// Evaluate a single light-time iterate when the host supplies receiver motion.
pub fn light_step(satellite: Vector, receiver: Vector, transit_s: f64) -> [f64; 4] {
    let emitted = rotate_to_receive(satellite, transit_s);
    [
        emitted[0],
        emitted[1],
        emitted[2],
        norm(sub(emitted, receiver)),
    ]
}

/// Receive-time derivative of c*tau for two moving ECEF endpoints.
pub fn range_rate(
    emitted: Vector,
    receiver: Vector,
    range_m: f64,
    transit_s: f64,
    emission_velocity: Vector,
    reception_velocity: Vector,
) -> Option<f64> {
    let (los, vs, denominator) =
        rate_geometry(emitted, receiver, range_m, transit_s, emission_velocity)?;
    let rate = dot(los, sub(vs, reception_velocity)) / denominator;
    (rate.is_finite() && rate.abs() < C).then_some(rate)
}

fn rate_geometry(
    emitted: Vector,
    receiver: Vector,
    range_m: f64,
    transit_s: f64,
    emission_velocity: Vector,
) -> Option<(Vector, Vector, f64)> {
    let los = sub(emitted, receiver).map(|v| v / range_m);
    let vs = rotate_to_receive(emission_velocity, transit_s);
    let rotation = [OMEGA * emitted[1], -OMEGA * emitted[0], 0.0];
    let denominator = 1.0 + dot(los, sub(vs, rotation)) / C;
    (denominator.is_finite() && denominator > 0.0).then_some((los, vs, denominator))
}

/// Constant term and receiver-velocity coefficients of the light-time derivative.
pub(crate) fn range_rate_terms(
    emitted: Vector,
    receiver: Vector,
    range_m: f64,
    transit_s: f64,
    emission_velocity: Vector,
) -> Option<(f64, Vector)> {
    let (los, vs, denominator) =
        rate_geometry(emitted, receiver, range_m, transit_s, emission_velocity)?;
    let constant = dot(los, vs) / denominator;
    (constant.is_finite() && constant.abs() < C)
        .then(|| (constant, los.map(|v| -v / denominator)))
}

/// Solve with a constant receiver phase center and obtain the position Jacobian.
pub fn stationary_range(
    satellite: Vector,
    receiver: Vector,
    rotating: bool,
) -> Option<(f64, Vector)> {
    let frozen = norm(sub(satellite, receiver));
    if !(frozen > 0.0 && frozen.is_finite()) {
        return None;
    }
    if !rotating {
        return Some((frozen, sub(receiver, satellite).map(|v| v / frozen)));
    }
    let mut transit = frozen / C;
    for _ in 0..12 {
        let [x, y, z, range] = light_step(satellite, receiver, transit);
        if !(range > 0.0 && range.is_finite()) {
            return None;
        }
        if (range - C * transit).abs() <= 1e-7 {
            let u = sub(receiver, [x, y, z]).map(|v| v / range);
            let denominator = 1.0 + (OMEGA / C) * (u[0] * y - u[1] * x);
            return (denominator.is_finite() && denominator > 0.0)
                .then(|| (range, u.map(|v| v / denominator)));
        }
        transit = range / C;
    }
    None
}
