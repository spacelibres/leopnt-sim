//! WGS84 geodetic conversion used to present decoded Earth-fixed vectors.
//!
//! The conversion uses only the published WGS84 defining constants.  It does
//! not consume TLE data, an orbit catalogue, or any capture-external state.
//! The input vectors are the real values decoded from Code 5.

/// WGS84 semi-major axis in metres.
pub const WGS84_A: f64 = 6_378_137.0;
/// WGS84 flattening.
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;
/// WGS84 first eccentricity squared.
pub const WGS84_E2: f64 = WGS84_F * (2.0 - WGS84_F);

/// A geodetic position on the WGS84 ellipsoid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geodetic {
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub height_m: f64,
}

/// Convert an Earth-centred, Earth-fixed vector to WGS84 geodetic coordinates.
///
/// The iteration is the standard fixed-point form of
/// `lat = atan2(z, p (1 - e^2 N / (N + h)))`.  It is well behaved for the LEO
/// and ground points decoded from Code 5.
pub fn ecef_to_geodetic(position: [f64; 3]) -> Geodetic {
    let [x, y, z] = position;
    let longitude = y.atan2(x);
    let horizontal = x.hypot(y);
    if horizontal == 0.0 {
        let height = z.abs() - WGS84_A * (1.0 - WGS84_F);
        return Geodetic {
            latitude_deg: if z >= 0.0 { 90.0 } else { -90.0 },
            longitude_deg: 0.0,
            height_m: height,
        };
    }

    let mut latitude = z.atan2(horizontal * (1.0 - WGS84_E2));
    for _ in 0..50 {
        let sin_latitude = latitude.sin();
        let prime_vertical = WGS84_A / (1.0 - WGS84_E2 * sin_latitude * sin_latitude).sqrt();
        let height = horizontal / latitude.cos() - prime_vertical;
        let next =
            z.atan2(horizontal * (1.0 - WGS84_E2 * prime_vertical / (prime_vertical + height)));
        if (next - latitude).abs() < 1.0e-15 {
            latitude = next;
            break;
        }
        latitude = next;
    }
    let sin_latitude = latitude.sin();
    let prime_vertical = WGS84_A / (1.0 - WGS84_E2 * sin_latitude * sin_latitude).sqrt();
    let height = horizontal / latitude.cos() - prime_vertical;

    Geodetic {
        latitude_deg: latitude.to_degrees(),
        longitude_deg: longitude.to_degrees(),
        height_m: height,
    }
}

/// Residual of `x^2 + y^2 + z^2/(1-e^2) = a^2`, normalised by `a^2`.
///
/// A point on the WGS84 ellipsoid returns zero up to floating-point rounding.
pub fn ellipsoid_residual(position: [f64; 3]) -> f64 {
    let [x, y, z] = position;
    (x * x + y * y + z * z / (1.0 - WGS84_E2)) / (WGS84_A * WGS84_A) - 1.0
}

/// Geocentric radius in metres.
pub fn geocentric_radius(position: [f64; 3]) -> f64 {
    let [x, y, z] = position;
    (x * x + y * y + z * z).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Real first frame decoded from the 250 MS/s capture.
    const SATELLITE: [f64; 3] = [-484_515.443_774, -5_784_560.493_807, 3_576_081.907_344];
    const GROUND: [f64; 3] = [
        -731_363.086_574_207_6,
        -5_463_857.085_782_833,
        3_197_359.344_471_972,
    ];

    #[test]
    fn satellite_height_matches_the_decoded_state() {
        let geodetic = ecef_to_geodetic(SATELLITE);
        assert!((geodetic.latitude_deg - 31.796_160_154_832).abs() < 1e-9);
        assert!((geodetic.longitude_deg - (-94.787_924_897_207)).abs() < 1e-9);
        assert!((geodetic.height_m - 445_702.235_828_212).abs() < 1e-3);
        assert!((geocentric_radius(SATELLITE) - 6_817_936.428).abs() < 1e-3);
    }

    #[test]
    fn h3_ground_vector_lies_on_the_ellipsoid() {
        let geodetic = ecef_to_geodetic(GROUND);
        assert!((geodetic.latitude_deg - 30.281_491_407_582).abs() < 1e-9);
        assert!((geodetic.longitude_deg - (-97.623_993_083_531)).abs() < 1e-9);
        assert!(geodetic.height_m.abs() < 1e-6);
        assert!(ellipsoid_residual(GROUND).abs() < 1e-12);
    }
}
