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
    (constant.is_finite() && constant.abs() < C).then(|| (constant, los.map(|v| -v / denominator)))
}

/// Light-time rate and its derivatives with respect to the receiver's
/// position and velocity. The range gradient includes receive-frame rotation.
pub(crate) fn range_rate_jacobian(
    satellite: Vector,
    receiver: Vector,
    range_m: f64,
    range_gradient: Vector,
    satellite_velocity: Vector,
    receiver_velocity: Vector,
) -> Option<(f64, Vector, Vector)> {
    let transit = range_m / C;
    let emitted = rotate_to_receive(satellite, transit);
    let (los, v_s, denominator) =
        rate_geometry(emitted, receiver, range_m, transit, satellite_velocity)?;
    let relative = sub(v_s, receiver_velocity);
    let rate = dot(los, relative) / denominator;
    let rotation_rate = |v: Vector| [OMEGA * v[1], -OMEGA * v[0], 0.0];
    let rotation = rotation_rate(emitted);
    let v_s_prime = rotation_rate(v_s);
    let rotation_prime = rotation_rate(rotation);
    let position_gradient = std::array::from_fn(|axis| {
        let d_range = range_gradient[axis];
        let d_tau = d_range / C;
        let mut d_ray = super::numerics::scale(rotation, d_tau);
        d_ray[axis] -= 1.0;
        let d_los = std::array::from_fn(|j| (d_ray[j] - los[j] * d_range) / range_m);
        let d_num = dot(d_los, relative) + dot(los, v_s_prime) * d_tau;
        let d_denom =
            (dot(d_los, sub(v_s, rotation)) + dot(los, sub(v_s_prime, rotation_prime)) * d_tau) / C;
        (d_num - rate * d_denom) / denominator
    });
    let velocity_gradient = los.map(|x| -x / denominator);
    (rate.is_finite() && rate.abs() < C && position_gradient.iter().all(|x| x.is_finite()))
        .then_some((rate, position_gradient, velocity_gradient))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_partials_match_displaced_light_paths() {
        let sat = [6_820_000.0, 550_000.0, 210_000.0];
        let rx = [6_378_100.0, -1300.0, 140.0];
        let sv = [-900.0, 7200.0, 600.0];
        let rv = [10.0, 30.0, -5.0];
        let evaluate = |p, v| {
            let d = stationary_range(sat, p, true).unwrap().0;
            range_rate(rotate_to_receive(sat, d / C), p, d, d / C, sv, v).unwrap()
        };
        let (distance, gradient) = stationary_range(sat, rx, true).unwrap();
        let (rate, dp, dv) = range_rate_jacobian(sat, rx, distance, gradient, sv, rv).unwrap();
        assert!((rate - evaluate(rx, rv)).abs() < 1e-10);
        for axis in 0..3 {
            let mut p = rx;
            p[axis] += 2.0;
            let hi = evaluate(p, rv);
            p[axis] -= 4.0;
            assert!((dp[axis] - (hi - evaluate(p, rv)) / 4.0).abs() < 1e-8);
            let mut v = rv;
            v[axis] += 0.5;
            let hi = evaluate(rx, v);
            v[axis] -= 1.0;
            assert!((dv[axis] - (hi - evaluate(rx, v))).abs() < 1e-8);
        }
    }
}
