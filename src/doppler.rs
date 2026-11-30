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
    /// Eigenvalue of the weighted, nuisance-projected north/east Gram matrix (1/m²).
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
    /// Dimensionless condition number of the weighted north/east design matrix.
    pub condition_number: Option<f64>,
    pub observable_rank: usize,
    pub fix_dimension: usize,
    pub identifiable_2d: bool,
    pub refinement_trusted: bool,
    pub refined_latitude_deg: Option<f64>,
    pub refined_longitude_deg: Option<f64>,
    pub correction_m: Option<f64>,
    pub note: &'static str,
}

/// Line-of-sight range rate in metres per second, when the projection is defined.
///
/// The receiver is fixed in the Earth-fixed frame; the Earth-rotation term is
/// orthogonal to the line of sight and cancels, so the ECEF velocity projection
/// is the correct range rate.
pub fn range_rate(
    satellite_position_ecef_m: [f64; 3],
    satellite_velocity_ecef_m_s: [f64; 3],
    receiver_ecef_m: [f64; 3],
) -> Option<f64> {
    let (los, _) = line_of_sight(satellite_position_ecef_m, receiver_ecef_m)?;
    let rate = dot3(los, satellite_velocity_ecef_m_s);
    rate.is_finite().then_some(rate)
}

fn line_of_sight(satellite: [f64; 3], receiver: [f64; 3]) -> Option<([f64; 3], f64)> {
    let delta: [f64; 3] = std::array::from_fn(|i| satellite[i] - receiver[i]);
    let distance = delta[0].hypot(delta[1]).hypot(delta[2]);
    if distance == 0.0 || !distance.is_finite() {
        return None;
    }
    Some((delta.map(|v| v / distance), distance))
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Analyse the Doppler/geometry observability around an initial H3 centre.
pub fn analyze(
    measurements: &[DopplerMeasurement],
    initial_latitude_deg: f64,
    initial_longitude_deg: f64,
    carrier_hz: Option<f64>,
) -> Option<DopplerGeometry> {
    if measurements.len() < 4
        || !initial_latitude_deg.is_finite()
        || initial_latitude_deg.abs() >= 90.0
        || !initial_longitude_deg.is_finite()
        || carrier_hz.is_some_and(|hz| !hz.is_finite() || hz <= 0.0)
        || measurements.iter().any(|m| {
            !m.measured_frequency_hz.is_finite()
                || !m
                    .satellite_velocity_ecef_m_s
                    .iter()
                    .chain(&m.satellite_position_ecef_m)
                    .all(|v| v.is_finite())
        })
    {
        return None;
    }
    let weights: Vec<_> = measurements
        .iter()
        .map(|m| inverse_variance(m.uncertainty_hz))
        .collect::<Option<_>>()?;
    let receiver = geodesy::geodetic_to_ecef(geodesy::Geodetic {
        latitude_deg: initial_latitude_deg,
        longitude_deg: initial_longitude_deg,
        height_m: 0.0,
    });
    // drate/dreceiver = (rate * line_of_sight - satellite_velocity) / distance.
    // Differentiate in perpendicular north/east metres on the WGS84 ellipsoid.
    let (sin_lat, cos_lat) = initial_latitude_deg.to_radians().sin_cos();
    let (sin_lon, cos_lon) = initial_longitude_deg.to_radians().sin_cos();
    let north = [-sin_lat * cos_lon, -sin_lat * sin_lon, cos_lat];
    let east = [-sin_lon, cos_lon, 0.0];
    let mut rates_at_initial = Vec::with_capacity(measurements.len());
    let mut gradient_north = Vec::with_capacity(measurements.len());
    let mut gradient_east = Vec::with_capacity(measurements.len());
    for m in measurements {
        let (los, distance) = line_of_sight(m.satellite_position_ecef_m, receiver)?;
        let rate = dot3(los, m.satellite_velocity_ecef_m_s);
        let gradient: [f64; 3] =
            std::array::from_fn(|i| (rate * los[i] - m.satellite_velocity_ecef_m_s[i]) / distance);
        rates_at_initial.push(rate);
        gradient_north.push(dot3(gradient, north));
        gradient_east.push(dot3(gradient, east));
    }

    let (offset_hz, scale_hz_per_mps, residual_rms_hz) = if let Some(carrier) = carrier_hz {
        let scale = -carrier / SPEED_OF_LIGHT_M_S;
        let (offset, rms) = fit_offset(&rates_at_initial, measurements, &weights, scale);
        (offset, scale, rms)
    } else {
        fit_offset_and_scale(&rates_at_initial, measurements, &weights)?
    };

    if ![offset_hz, scale_hz_per_mps, residual_rms_hz]
        .iter()
        .all(|v| v.is_finite())
    {
        return None;
    }
    for g in gradient_north.iter_mut().chain(&mut gradient_east) {
        *g *= scale_hz_per_mps;
    }

    // Nuisance space: offset always; the range-rate column additionally when
    // the scale is free. Free-scale fits here report nuisance parameters only.
    let ones = vec![1.0; measurements.len()];
    let basis = if carrier_hz.is_some() {
        orthonormal_basis(&[ones], &weights)
    } else {
        orthonormal_basis(&[ones, rates_at_initial.clone()], &weights)
    };
    let projected_north = project_out(&gradient_north, &basis, &weights);
    let projected_east = project_out(&gradient_east, &basis, &weights);
    let a = dot(&projected_north, &projected_north, &weights);
    let b = dot(&projected_north, &projected_east, &weights);
    let c = dot(&projected_east, &projected_east, &weights);
    if ![a, b, c].iter().all(|v| v.is_finite()) {
        return None;
    }
    let angle = 0.5 * (2.0 * b).atan2(a - c);
    let (sin, cos) = angle.sin_cos();
    let axis1 = [cos, sin];
    let axis2 = [-sin, cos];
    // Accumulate each projected column norm directly. Subtracting nearly
    // equal Gram eigenvalues loses the weak direction on short arcs.
    let eigenvalue = |axis: [f64; 2]| {
        projected_north
            .iter()
            .zip(&projected_east)
            .zip(&weights)
            .map(|((n, e), w)| w * (axis[0] * n + axis[1] * e).powi(2))
            .sum::<f64>()
    };
    let lambda1 = eigenvalue(axis1);
    let lambda2 = eigenvalue(axis2);
    let singular_cutoff = (measurements.len() as f64 * f64::EPSILON).powi(2) * lambda1;
    let condition_number = if carrier_hz.is_some() && lambda2 > singular_cutoff {
        Some(lambda1.sqrt() / lambda2.sqrt())
    } else {
        None
    };

    let residual = residual_vector(measurements, &rates_at_initial, offset_hz, scale_hz_per_mps);
    let dof = (measurements.len() - basis.len()) as f64;
    let chi_square: f64 = residual
        .iter()
        .zip(&weights)
        .map(|(value, weight)| weight * value * value)
        .sum();
    let scaling = (chi_square / dof).sqrt().max(1.0);

    let sigma_for = |eigenvalue: f64| -> f64 {
        if carrier_hz.is_none() {
            return f64::INFINITY;
        }
        if !eigenvalue.is_finite() || eigenvalue <= singular_cutoff {
            return f64::INFINITY;
        }
        scaling / eigenvalue.sqrt()
    };
    let sigma1 = sigma_for(lambda1);
    let sigma2 = sigma_for(lambda2);
    let rank_threshold_m = 1.0e7;
    let observable_rank = [sigma1, sigma2]
        .iter()
        .filter(|sigma| sigma.is_finite() && **sigma < rank_threshold_m)
        .count();

    let w = (1.0 - geodesy::WGS84_E2 * sin_lat.powi(2)).sqrt();
    let north_m_per_rad = geodesy::WGS84_A * (1.0 - geodesy::WGS84_E2) / w.powi(3);
    let east_m_per_rad = geodesy::WGS84_A * cos_lat / w;
    let axis_info = |eigenvalue, sigma_m, [n, e]: [f64; 2]| {
        let dlat = n / north_m_per_rad;
        let dlon = e / east_m_per_rad;
        let norm = dlat.hypot(dlon);
        DopplerAxis {
            eigenvalue,
            sigma_m,
            bearing_deg: e.atan2(n).to_degrees().rem_euclid(360.0),
            dlat: dlat / norm,
            dlon: dlon / norm,
        }
    };
    let axes = [
        axis_info(lambda1, sigma1, axis1),
        axis_info(lambda2, sigma2, axis2),
    ];
    let refinement = if observable_rank == 2 && sigma1.max(sigma2) < 1_000.0 {
        let rhs = [
            dot(&projected_north, &residual, &weights),
            dot(&projected_east, &residual, &weights),
        ];
        let along = |axis: [f64; 2], lambda: f64| (axis[0] * rhs[0] + axis[1] * rhs[1]) / lambda;
        let major = along(axis1, lambda1);
        let minor = along(axis2, lambda2);
        let dlat = ((major * axis1[0] + minor * axis2[0]) / north_m_per_rad).to_degrees();
        let dlon = ((major * axis1[1] + minor * axis2[1]) / east_m_per_rad).to_degrees();
        let lat = initial_latitude_deg + dlat;
        let lon = (initial_longitude_deg + dlon + 180.0).rem_euclid(360.0) - 180.0;
        // A step beyond the existing local linearisation window is unsupported.
        if dlat.abs() <= 0.05 && dlon.abs() <= 0.05 && lat.abs() < 90.0 {
            let refined = geodesy::geodetic_to_ecef(geodesy::Geodetic {
                latitude_deg: lat,
                longitude_deg: lon,
                height_m: 0.0,
            });
            Some((lat, lon, geodesy::local_enu(receiver, refined).range_m))
        } else {
            None
        }
    } else {
        None
    };
    let note = match (carrier_hz, observable_rank) {
        (None, _) => "The free-scale model provides no calibrated position uncertainty. Independent geometry and a calibrated frequency scale are missing.",
        (_, 0) => "Neither ground direction meets the uncertainty criterion under the supplied carrier.",
        (_, 1) => "One ground direction meets the uncertainty criterion under the supplied carrier. Independent geometry is needed to constrain the second.",
        _ => "Two ground directions meet the uncertainty criterion under the supplied carrier.",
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
        condition_number,
        observable_rank,
        fix_dimension: observable_rank,
        identifiable_2d: carrier_hz.is_some() && observable_rank == 2,
        refinement_trusted: refinement.is_some(),
        refined_latitude_deg: refinement.map(|r| r.0),
        refined_longitude_deg: refinement.map(|r| r.1),
        correction_m: refinement.map(|r| r.2),
        note,
    })
}

pub(crate) fn inverse_variance(sigma: f64) -> Option<f64> {
    let weight = 1.0 / (sigma * sigma);
    (sigma > 0.0 && weight.is_finite() && weight > 0.0).then_some(weight)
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
) -> Option<(f64, f64, f64)> {
    // Centre on an observed rate before taking differences so a constant
    // design is exactly singular even when its weighted mean rounds.
    let first = rates[0];
    let sum_w: f64 = weights.iter().sum();
    let mean_delta = rates
        .iter()
        .zip(weights)
        .map(|(r, w)| w * (r - first))
        .sum::<f64>()
        / sum_w;
    let mean_frequency = measurements
        .iter()
        .zip(weights)
        .map(|(m, w)| w * m.measured_frequency_hz)
        .sum::<f64>()
        / sum_w;
    let mut variance = 0.0;
    let mut covariance = 0.0;
    for ((rate, measurement), weight) in rates.iter().zip(measurements).zip(weights) {
        let delta = (rate - first) - mean_delta;
        variance += weight * delta * delta;
        covariance += weight * delta * (measurement.measured_frequency_hz - mean_frequency);
    }
    if variance <= 0.0 || !variance.is_finite() {
        return None;
    }
    let scale = covariance / variance;
    let (offset, rms) = fit_offset(rates, measurements, weights, scale);
    Some((offset, scale, rms))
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
        if norm.is_finite() && norm > 0.0 {
            basis.push(projected.iter().map(|value| value / norm).collect());
        }
    }
    basis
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
            let rate = range_rate(satellite, velocity, target).unwrap();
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
        assert_eq!(rate, Some(0.0));
        assert_eq!(range_rate([0.0; 3], [0.0; 3], [0.0; 3]), None);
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
    fn precise_rank_one_geometry_never_yields_a_point() {
        // Equatorial synthetic geometry has identically zero north sensitivity.
        let target = receiver(0.0, 0.0);
        let carrier = 11.325e9;
        let mut measurements = synthetic_measurements(0.0, 0.0, carrier);
        for m in &mut measurements {
            m.satellite_position_ecef_m[2] = 0.0;
            m.satellite_velocity_ecef_m_s[2] = 0.0;
            m.measured_frequency_hz = -carrier / SPEED_OF_LIGHT_M_S
                * range_rate(
                    m.satellite_position_ecef_m,
                    m.satellite_velocity_ecef_m_s,
                    target,
                )
                .unwrap();
        }
        let geometry = analyze(&measurements, 0.0, 0.0, Some(carrier)).unwrap();
        assert_eq!(geometry.observable_rank, 1);
        assert!(geometry.axes[0].sigma_m > 0.0 && geometry.axes[0].sigma_m < 1_000.0);
        assert_eq!(geometry.condition_number, None);
        assert!(!geometry.identifiable_2d && !geometry.refinement_trusted);
        assert_eq!(
            (
                geometry.refined_latitude_deg,
                geometry.refined_longitude_deg,
                geometry.correction_m
            ),
            (None, None, None)
        );
    }

    #[test]
    fn invalid_weights_or_a_singular_free_scale_leave_the_fit_unavailable() {
        let mut observations = synthetic_measurements(30.0, -97.0, 11.325e9);
        assert!(analyze(&observations[..3], 30.0, -97.0, None).is_none());
        assert!(analyze(&[observations[0]; 4], 30.0, -97.0, None).is_none());
        for value in [0.0, -1.0, f64::INFINITY, f64::NAN] {
            assert!(analyze(&observations, 30.0, -97.0, Some(value)).is_none());
            observations[0].uncertainty_hz = value;
            assert!(analyze(&observations, 30.0, -97.0, None).is_none());
            observations[0].uncertainty_hz = 1.0;
        }
    }

    #[test]
    fn free_scale_has_no_separable_position() {
        let measurements = synthetic_measurements(30.0, -97.0, 11.325e9);
        let geometry = analyze(&measurements, 30.0, -97.0, None).unwrap();
        assert_eq!(geometry.observable_rank, 0);
        assert_eq!(geometry.condition_number, None);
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
            let rate = range_rate(satellite, velocity, target).unwrap();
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
