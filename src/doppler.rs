//! Doppler/geometry observability for the decoded satellite states.
//!
//! The measured carrier frequency is modelled as
//!
//! ```text
//! f_i = offset + scale * range_rate_i(receiver)
//! ```
//!
//! where `scale = -carrier / c` and `range_rate` is the ECEF projection of the
//! satellite velocity on the line of sight.  The receiver is fixed on the WGS84
//! ellipsoid; its height is zero.
//!
//! The receiver position is linearised around the decoded H3 beam centre.  The
//! unknown frequency offset is always removed; the unknown scale is removed as
//! well when no carrier frequency is supplied.  The remaining 2x2 Gram matrix
//! tells us which ground directions the Doppler curve actually observes.  This
//! is deliberately an observability analysis, not a fabricated point fix: a
//! single satellite over 50 ms does not observe two independent ground
//! directions, and the report says so.

use crate::geodesy;

/// Speed of light in metres per second.
pub const SPEED_OF_LIGHT_M_S: f64 = 299_792_458.0;

/// One measured carrier frequency with the satellite state at that epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DopplerMeasurement {
    /// Satellite ECEF position in metres.
    pub satellite_position_ecef_m: [f64; 3],
    /// Satellite ECEF velocity in metres per second.
    pub satellite_velocity_ecef_m_s: [f64; 3],
    /// Measured baseband carrier frequency in hertz.
    pub measured_frequency_hz: f64,
    /// One-sigma measurement uncertainty in hertz.
    pub uncertainty_hz: f64,
}

/// One eigen-direction of the observable position plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DopplerAxis {
    /// Eigenvalue of the weighted, nuisance-projected Gram matrix.
    pub eigenvalue: f64,
    /// One-sigma position uncertainty in metres for this axis.
    pub sigma_m: f64,
    /// Ground bearing of the axis in degrees, clockwise from north.
    pub bearing_deg: f64,
    /// Unit direction in latitude degrees.
    pub dlat: f64,
    /// Unit direction in longitude degrees.
    pub dlon: f64,
}

/// Result of the Doppler/geometry observability analysis.
#[derive(Clone, Debug, PartialEq)]
pub struct DopplerGeometry {
    pub measurements: usize,
    pub initial_latitude_deg: f64,
    pub initial_longitude_deg: f64,
    pub range_rates_m_s: Vec<f64>,
    pub offset_hz: f64,
    pub scale_hz_per_mps: f64,
    pub residual_rms_hz: f64,
    pub carrier_hz: Option<f64>,
    pub axes: [DopplerAxis; 2],
    pub observable_rank: usize,
    pub fix_dimension: usize,
    pub identifiable_2d: bool,
    pub refinement_trusted: bool,
    pub refined_latitude_deg: Option<f64>,
    pub refined_longitude_deg: Option<f64>,
    pub correction_m: Option<f64>,
    pub note: &'static str,
}

/// Line-of-sight range rate in metres per second.
///
/// The receiver is fixed in the Earth-fixed frame; the Earth-rotation term is
/// orthogonal to the line of sight and cancels, so the ECEF velocity projection
/// is the correct range rate.
pub fn range_rate(
    satellite_position_ecef_m: [f64; 3],
    satellite_velocity_ecef_m_s: [f64; 3],
    receiver_ecef_m: [f64; 3],
) -> f64 {
    let rho = [
        satellite_position_ecef_m[0] - receiver_ecef_m[0],
        satellite_position_ecef_m[1] - receiver_ecef_m[1],
        satellite_position_ecef_m[2] - receiver_ecef_m[2],
    ];
    let distance = (rho[0] * rho[0] + rho[1] * rho[1] + rho[2] * rho[2]).sqrt();
    if distance == 0.0 {
        return 0.0;
    }
    (rho[0] * satellite_velocity_ecef_m_s[0]
        + rho[1] * satellite_velocity_ecef_m_s[1]
        + rho[2] * satellite_velocity_ecef_m_s[2])
        / distance
}

/// Analyse the Doppler/geometry observability around an initial H3 centre.
pub fn analyze(
    measurements: &[DopplerMeasurement],
    initial_latitude_deg: f64,
    initial_longitude_deg: f64,
    carrier_hz: Option<f64>,
) -> Option<DopplerGeometry> {
    if measurements.len() < 4 {
        return None;
    }
    let weights: Vec<f64> = measurements
        .iter()
        .map(|measurement| {
            if measurement.uncertainty_hz.is_finite() && measurement.uncertainty_hz > 0.0 {
                1.0 / (measurement.uncertainty_hz * measurement.uncertainty_hz)
            } else {
                1.0
            }
        })
        .collect();
    let receiver = geodesy::geodetic_to_ecef(geodesy::Geodetic {
        latitude_deg: initial_latitude_deg,
        longitude_deg: initial_longitude_deg,
        height_m: 0.0,
    });
    let rates_at_initial: Vec<f64> = measurements
        .iter()
        .map(|measurement| {
            range_rate(
                measurement.satellite_position_ecef_m,
                measurement.satellite_velocity_ecef_m_s,
                receiver,
            )
        })
        .collect();

    let (offset_hz, scale_hz_per_mps, residual_rms_hz) = if let Some(carrier) = carrier_hz {
        let scale = -carrier / SPEED_OF_LIGHT_M_S;
        let (offset, rms) = fit_offset(&rates_at_initial, measurements, &weights, scale);
        (offset, scale, rms)
    } else {
        let (offset, scale, rms) = fit_offset_and_scale(&rates_at_initial, measurements, &weights);
        (offset, scale, rms)
    };

    // Numerical latitude/longitude gradients of the range-rate vector.
    let step = 1.0e-5;
    let rates_lat_plus = rates_at(
        measurements,
        initial_latitude_deg + step,
        initial_longitude_deg,
    );
    let rates_lat_minus = rates_at(
        measurements,
        initial_latitude_deg - step,
        initial_longitude_deg,
    );
    let rates_lon_plus = rates_at(
        measurements,
        initial_latitude_deg,
        initial_longitude_deg + step,
    );
    let rates_lon_minus = rates_at(
        measurements,
        initial_latitude_deg,
        initial_longitude_deg - step,
    );
    let mut gradient_lat: Vec<f64> = rates_lat_plus
        .iter()
        .zip(&rates_lat_minus)
        .map(|(plus, minus)| (plus - minus) / (2.0 * step))
        .collect();
    let mut gradient_lon: Vec<f64> = rates_lon_plus
        .iter()
        .zip(&rates_lon_minus)
        .map(|(plus, minus)| (plus - minus) / (2.0 * step))
        .collect();
    if carrier_hz.is_some() {
        for value in &mut gradient_lat {
            *value *= scale_hz_per_mps;
        }
        for value in &mut gradient_lon {
            *value *= scale_hz_per_mps;
        }
    }

    // Nuisance space: offset always; the range-rate column additionally when
    // the scale is free.  The latter makes the scale/position product the only
    // observable combination.
    let ones = vec![1.0; measurements.len()];
    let basis = if carrier_hz.is_some() {
        orthonormal_basis(&[ones], &weights)
    } else {
        orthonormal_basis(&[ones, rates_at_initial.clone()], &weights)
    };
    let projected_lat = project_out(&gradient_lat, &basis, &weights);
    let projected_lon = project_out(&gradient_lon, &basis, &weights);
    let a = dot(&projected_lat, &projected_lat, &weights);
    let b = dot(&projected_lat, &projected_lon, &weights);
    let c = dot(&projected_lon, &projected_lon, &weights);
    let (lambda1, lambda2, axis1, axis2) = eigen_2x2(a, b, c);

    let residual = residual_vector(measurements, &rates_at_initial, offset_hz, scale_hz_per_mps);
    let dof = (measurements.len() as f64 - 3.0).max(1.0);
    let chi_square: f64 = residual
        .iter()
        .zip(&weights)
        .map(|(value, weight)| weight * value * value)
        .sum();
    let scaling = (chi_square / dof).sqrt();

    let sigma_for = |eigenvalue: f64| -> f64 {
        if carrier_hz.is_none() {
            return f64::INFINITY;
        }
        if !eigenvalue.is_finite() || eigenvalue <= 0.0 {
            return f64::INFINITY;
        }
        // Eigenvalue has units 1/deg^2; scaling is dimensionless.
        let sigma_deg = scaling / eigenvalue.sqrt();
        sigma_deg * 111_320.0
    };
    let sigma1 = sigma_for(lambda1);
    let sigma2 = sigma_for(lambda2);
    let rank_threshold_m = 1.0e7;
    let observable_rank = [sigma1, sigma2]
        .iter()
        .filter(|sigma| sigma.is_finite() && **sigma < rank_threshold_m)
        .count();

    let bearing = ground_bearing(initial_latitude_deg, axis1);
    let axes = [
        DopplerAxis {
            eigenvalue: lambda1,
            sigma_m: sigma1,
            bearing_deg: bearing,
            dlat: axis1[0],
            dlon: axis1[1],
        },
        DopplerAxis {
            eigenvalue: lambda2,
            sigma_m: sigma2,
            bearing_deg: ground_bearing(initial_latitude_deg, axis2),
            dlat: axis2[0],
            dlon: axis2[1],
        },
    ];

    let (refined_latitude_deg, refined_longitude_deg, correction_m) =
        if carrier_hz.is_some() && observable_rank > 0 && sigma1.is_finite() && sigma1 < 1_000.0 {
            let projected_residual = residual_projected(&residual, &basis, &weights);
            let rhs = [
                dot(&projected_lat, &projected_residual, &weights),
                dot(&projected_lon, &projected_residual, &weights),
            ];
            let (dlat, dlon) = if observable_rank == 2 {
                solve_2x2(a, b, c, rhs[0], rhs[1]).unwrap_or((0.0, 0.0))
            } else {
                let dot_rhs = axis1[0] * rhs[0] + axis1[1] * rhs[1];
                let factor = if lambda1 > 0.0 {
                    dot_rhs / lambda1
                } else {
                    0.0
                };
                (factor * axis1[0], factor * axis1[1])
            };
            let dlat = dlat.clamp(-0.05, 0.05);
            let dlon = dlon.clamp(-0.05, 0.05);
            let refined_lat = initial_latitude_deg + dlat;
            let refined_lon = initial_longitude_deg + dlon;
            let refined = geodesy::geodetic_to_ecef(geodesy::Geodetic {
                latitude_deg: refined_lat,
                longitude_deg: refined_lon,
                height_m: 0.0,
            });
            (
                Some(refined_lat),
                Some(refined_lon),
                Some(geodesy::local_enu(receiver, refined).range_m),
            )
        } else {
            (None, None, None)
        };

    let refinement_trusted =
        carrier_hz.is_some() && observable_rank > 0 && sigma1.is_finite() && sigma1 < 1_000.0;

    let note = if carrier_hz.is_none() {
        "The carrier scale is unknown and degenerate with position; the free-scale Doppler geometry has no separable 2-D position. Supply a carrier frequency to fix the scale, or use the H3 beam cell for the orthogonal direction."
    } else if observable_rank < 2 {
        "A single satellite over this short arc observes only one ground direction. The Doppler fix is one-dimensional; the orthogonal direction must come from the H3 beam cell or another satellite/beam."
    } else {
        "The Doppler/geometry system observes two ground directions; the linearised fix is two-dimensional."
    };

    Some(DopplerGeometry {
        measurements: measurements.len(),
        initial_latitude_deg,
        initial_longitude_deg,
        range_rates_m_s: rates_at_initial,
        offset_hz,
        scale_hz_per_mps,
        residual_rms_hz,
        carrier_hz,
        axes,
        observable_rank,
        fix_dimension: if carrier_hz.is_some() {
            observable_rank
        } else {
            0
        },
        identifiable_2d: carrier_hz.is_some() && observable_rank == 2,
        refinement_trusted,
        refined_latitude_deg,
        refined_longitude_deg,
        correction_m,
        note,
    })
}

fn rates_at(
    measurements: &[DopplerMeasurement],
    latitude_deg: f64,
    longitude_deg: f64,
) -> Vec<f64> {
    let receiver = geodesy::geodetic_to_ecef(geodesy::Geodetic {
        latitude_deg,
        longitude_deg,
        height_m: 0.0,
    });
    measurements
        .iter()
        .map(|measurement| {
            range_rate(
                measurement.satellite_position_ecef_m,
                measurement.satellite_velocity_ecef_m_s,
                receiver,
            )
        })
        .collect()
}

fn fit_offset(
    rates: &[f64],
    measurements: &[DopplerMeasurement],
    weights: &[f64],
    scale: f64,
) -> (f64, f64) {
    let sum_w: f64 = weights.iter().sum();
    let mut numerator = 0.0;
    for ((weight, measurement), rate) in weights.iter().zip(measurements).zip(rates) {
        numerator += weight * (measurement.measured_frequency_hz - scale * rate);
    }
    let offset = numerator / sum_w;
    let chi_square: f64 = weights
        .iter()
        .zip(measurements)
        .zip(rates)
        .map(|((weight, measurement), rate)| {
            let model = offset + scale * rate;
            let residual = measurement.measured_frequency_hz - model;
            weight * residual * residual
        })
        .sum();
    (offset, (chi_square / sum_w).sqrt())
}

fn fit_offset_and_scale(
    rates: &[f64],
    measurements: &[DopplerMeasurement],
    weights: &[f64],
) -> (f64, f64, f64) {
    let sum_w: f64 = weights.iter().sum();
    let sum_wr: f64 = weights
        .iter()
        .zip(rates)
        .map(|(weight, rate)| weight * rate)
        .sum();
    let sum_wf: f64 = weights
        .iter()
        .zip(measurements)
        .map(|(weight, measurement)| weight * measurement.measured_frequency_hz)
        .sum();
    let sum_wrr: f64 = weights
        .iter()
        .zip(rates)
        .map(|(weight, rate)| weight * rate * rate)
        .sum();
    let sum_wrf: f64 = weights
        .iter()
        .zip(rates)
        .zip(measurements)
        .map(|((weight, rate), measurement)| weight * rate * measurement.measured_frequency_hz)
        .sum();
    let determinant = sum_w * sum_wrr - sum_wr * sum_wr;
    if determinant == 0.0 {
        return (0.0, 0.0, f64::INFINITY);
    }
    let scale = (sum_w * sum_wrf - sum_wr * sum_wf) / determinant;
    let offset = (sum_wf - scale * sum_wr) / sum_w;
    let chi_square: f64 = weights
        .iter()
        .zip(rates)
        .zip(measurements)
        .map(|((weight, rate), measurement)| {
            let model = offset + scale * rate;
            let residual = measurement.measured_frequency_hz - model;
            weight * residual * residual
        })
        .sum();
    (offset, scale, (chi_square / sum_w).sqrt())
}

fn residual_vector(
    measurements: &[DopplerMeasurement],
    rates: &[f64],
    offset: f64,
    scale: f64,
) -> Vec<f64> {
    measurements
        .iter()
        .zip(rates)
        .map(|(measurement, rate)| measurement.measured_frequency_hz - (offset + scale * rate))
        .collect()
}

fn residual_projected(vector: &[f64], basis: &[Vec<f64>], weights: &[f64]) -> Vec<f64> {
    project_out(vector, basis, weights)
}

fn dot(left: &[f64], right: &[f64], weights: &[f64]) -> f64 {
    left.iter()
        .zip(right)
        .zip(weights)
        .map(|((left, right), weight)| weight * left * right)
        .sum()
}

fn project_out(vector: &[f64], basis: &[Vec<f64>], weights: &[f64]) -> Vec<f64> {
    let mut output = vector.to_vec();
    for direction in basis {
        let coefficient = dot(&output, direction, weights);
        for (value, direction) in output.iter_mut().zip(direction) {
            *value -= coefficient * direction;
        }
    }
    output
}

fn orthonormal_basis(vectors: &[Vec<f64>], weights: &[f64]) -> Vec<Vec<f64>> {
    let mut basis: Vec<Vec<f64>> = Vec::new();
    for vector in vectors {
        let projected = project_out(vector, &basis, weights);
        let norm = dot(&projected, &projected, weights).sqrt();
        if norm > 1.0e-12 {
            basis.push(projected.iter().map(|value| value / norm).collect());
        }
    }
    basis
}

/// Eigen-decomposition of a symmetric 2x2 matrix `[[a, b], [b, c]]`.
fn eigen_2x2(a: f64, b: f64, c: f64) -> (f64, f64, [f64; 2], [f64; 2]) {
    let trace = a + c;
    let determinant = a * c - b * b;
    let discriminant = (trace * trace / 4.0 - determinant).max(0.0).sqrt();
    let lambda1 = trace / 2.0 + discriminant;
    let lambda2 = trace / 2.0 - discriminant;
    let vector1 = if b.abs() > 1.0e-30 {
        normalize_2([b, lambda1 - a])
    } else if a >= c {
        [1.0, 0.0]
    } else {
        [0.0, 1.0]
    };
    let vector2 = [-vector1[1], vector1[0]];
    (lambda1, lambda2, vector1, vector2)
}

fn normalize_2(vector: [f64; 2]) -> [f64; 2] {
    let norm = (vector[0] * vector[0] + vector[1] * vector[1]).sqrt();
    if norm == 0.0 {
        [1.0, 0.0]
    } else {
        [vector[0] / norm, vector[1] / norm]
    }
}

fn solve_2x2(a: f64, b: f64, c: f64, rhs0: f64, rhs1: f64) -> Option<(f64, f64)> {
    let determinant = a * c - b * b;
    if determinant.abs() < 1.0e-30 {
        return None;
    }
    Some((
        (c * rhs0 - b * rhs1) / determinant,
        (a * rhs1 - b * rhs0) / determinant,
    ))
}

fn ground_bearing(latitude_deg: f64, direction: [f64; 2]) -> f64 {
    let north = direction[0] * 110_574.0;
    let east = direction[1] * 111_320.0 * latitude_deg.to_radians().cos();
    east.atan2(north).to_degrees().rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver(latitude_deg: f64, longitude_deg: f64) -> [f64; 3] {
        geodesy::geodetic_to_ecef(geodesy::Geodetic {
            latitude_deg,
            longitude_deg,
            height_m: 0.0,
        })
    }

    /// A synthetic satellite crossing the sky over ten minutes.  The geometry
    /// changes enough to observe two ground directions when the carrier is
    /// fixed.
    fn synthetic_measurements(
        true_latitude_deg: f64,
        true_longitude_deg: f64,
        carrier_hz: f64,
    ) -> Vec<DopplerMeasurement> {
        let target = receiver(true_latitude_deg, true_longitude_deg);
        let mut measurements = Vec::new();
        for index in 0..60 {
            let seconds = index as f64 * 10.0;
            let angle = seconds / 600.0 * std::f64::consts::PI;
            let altitude = 550_000.0;
            let ground_radius = 6_371_000.0 + altitude;
            let satellite = [
                ground_radius * angle.cos() - target[0] * 0.02,
                ground_radius * angle.sin() * 0.6,
                ground_radius * 0.8 + seconds * 10.0,
            ];
            let velocity = [-7_500.0 * angle.sin(), 7_500.0 * angle.cos() * 0.6, 10.0];
            let rate = range_rate(satellite, velocity, target);
            let scale = -carrier_hz / SPEED_OF_LIGHT_M_S;
            let frequency = 1_000.0 + scale * rate;
            measurements.push(DopplerMeasurement {
                satellite_position_ecef_m: satellite,
                satellite_velocity_ecef_m_s: velocity,
                measured_frequency_hz: frequency,
                uncertainty_hz: 1.0,
            });
        }
        measurements
    }

    #[test]
    fn range_rate_is_zero_for_perpendicular_motion() {
        let rate = range_rate([1.0e6, 0.0, 0.0], [0.0, 7_500.0, 0.0], [0.0, 0.0, 0.0]);
        assert!(rate.abs() < 1.0e-12);
    }

    #[test]
    fn fixed_carrier_can_observe_two_directions_in_a_long_arc() {
        let measurements = synthetic_measurements(30.0, -97.0, 11.325e9);
        let geometry = analyze(&measurements, 30.02, -97.02, Some(11.325e9)).unwrap();
        assert_eq!(geometry.observable_rank, 2);
        assert!(geometry.identifiable_2d);
        assert!(geometry.correction_m.unwrap() > 0.0);
    }

    #[test]
    fn free_scale_has_no_separable_position() {
        let measurements = synthetic_measurements(30.0, -97.0, 11.325e9);
        let geometry = analyze(&measurements, 30.0, -97.0, None).unwrap();
        assert_eq!(geometry.fix_dimension, 0);
        assert!(!geometry.identifiable_2d);
    }

    #[test]
    fn real_short_arc_has_one_or_zero_observable_directions() {
        // Ten minutes is enough; fifty milliseconds is not.  The second case
        // uses very close epochs so the range-rate curve is almost a line.
        let target = receiver(30.281_491_407_582, -97.623_993_083_531);
        let mut measurements = Vec::new();
        for index in 0..10 {
            let seconds = index as f64 * 5.33e-3;
            let satellite = [
                -484_515.0 + 6_298.0 * seconds,
                -5_784_560.0 + 1_537.0 * seconds,
                3_576_082.0 + 3_331.0 * seconds,
            ];
            let velocity = [6_298.0, 1_537.0, 3_331.0];
            let rate = range_rate(satellite, velocity, target);
            let scale = -11.325e9 / SPEED_OF_LIGHT_M_S;
            let noise = 0.5 * ((index as f64) * 1.7).sin();
            measurements.push(DopplerMeasurement {
                satellite_position_ecef_m: satellite,
                satellite_velocity_ecef_m_s: velocity,
                measured_frequency_hz: 1_000.0 + scale * rate + noise,
                uncertainty_hz: 1.0,
            });
        }
        let geometry = analyze(
            &measurements,
            30.281_491_407_582,
            -97.623_993_083_531,
            Some(11.325e9),
        )
        .unwrap();
        assert!(
            geometry.observable_rank <= 1,
            "rank {:?}, sigma {:?}",
            geometry.observable_rank,
            geometry.axes.map(|axis| axis.sigma_m)
        );
        assert!(!geometry.identifiable_2d);
    }
}
