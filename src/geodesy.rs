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
/// WGS84 semi-minor axis in metres, `b = a (1 - f)`.
pub const WGS84_B: f64 = WGS84_A * (1.0 - WGS84_F);
/// Mean Earth radius in metres, `(2a + b) / 3`.
///
/// This is the IUGG mean radius.  It is derived only from the WGS84 defining
/// constants `a` and `f` and is therefore not an independently chosen sphere.
pub const WGS84_MEAN_RADIUS_M: f64 = (2.0 * WGS84_A + WGS84_B) / 3.0;
/// Earth gravitational parameter used for the two-body consistency check.
pub const EARTH_MU_M3_S2: f64 = 3.986_004_418e14;
/// Earth rotation rate used to convert ECEF velocity to inertial velocity.
pub const EARTH_ROTATION_RAD_S: f64 = 7.292_115_0e-5;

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

/// Height above the WGS84 mean Earth radius, `|r| - (2a + b) / 3`.
///
/// Both `a` and `b` are WGS84 defining quantities, so this height does not
/// depend on an ad hoc spherical Earth radius.
pub fn height_above_mean_radius(position: [f64; 3]) -> f64 {
    geocentric_radius(position) - WGS84_MEAN_RADIUS_M
}

/// Convert WGS84 geodetic coordinates to an Earth-fixed vector.
pub fn geodetic_to_ecef(geodetic: Geodetic) -> [f64; 3] {
    if geodetic.latitude_deg.abs() == 90.0 {
        return [
            0.0,
            0.0,
            geodetic.latitude_deg.signum() * (WGS84_B + geodetic.height_m),
        ];
    }
    let latitude = geodetic.latitude_deg.to_radians();
    let longitude = geodetic.longitude_deg.to_radians();
    let sin_latitude = latitude.sin();
    let cos_latitude = latitude.cos();
    let prime_vertical = WGS84_A / (1.0 - WGS84_E2 * sin_latitude * sin_latitude).sqrt();
    let horizontal = (prime_vertical + geodetic.height_m) * cos_latitude;
    [
        horizontal * longitude.cos(),
        horizontal * longitude.sin(),
        (prime_vertical * (1.0 - WGS84_E2) + geodetic.height_m) * sin_latitude,
    ]
}

/// Local east/north/up geometry from `reference` to `target`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Enu {
    pub east_m: f64,
    pub north_m: f64,
    pub up_m: f64,
    pub range_m: f64,
    pub horizontal_m: f64,
    pub elevation_deg: f64,
}

impl Enu {
    /// Clockwise from geographic north in degrees. The longitude convention
    /// used for drawing at a pole cannot establish a physical bearing.
    pub fn azimuth_deg(&self, reference: [f64; 3]) -> Option<f64> {
        (reference[0].hypot(reference[1]) > 0.0
            && self.horizontal_m > 8.0 * f64::EPSILON * self.range_m)
            .then(|| {
                self.east_m
                    .atan2(self.north_m)
                    .to_degrees()
                    .rem_euclid(360.0)
            })
    }
}

/// Compute the local ENU vector and geometry between two Earth-fixed points.
pub fn local_enu(reference: [f64; 3], target: [f64; 3]) -> Enu {
    let delta = std::array::from_fn(|i| target[i] - reference[i]);
    let [east, north, up] = ecef_vector_to_enu(reference, delta);
    let range = (east * east + north * north + up * up).sqrt();
    let horizontal = (east * east + north * north).sqrt();
    let elevation = if range == 0.0 {
        0.0
    } else {
        (up / range).clamp(-1.0, 1.0).asin().to_degrees()
    };
    Enu {
        east_m: east,
        north_m: north,
        up_m: up,
        range_m: range,
        horizontal_m: horizontal,
        elevation_deg: elevation,
    }
}

/// Rotate an ECEF vector into the local ENU frame without translating it.
pub(crate) fn ecef_vector_to_enu(reference: [f64; 3], [dx, dy, dz]: [f64; 3]) -> [f64; 3] {
    let geodetic = ecef_to_geodetic(reference);
    let latitude = geodetic.latitude_deg.to_radians();
    let longitude = geodetic.longitude_deg.to_radians();
    let (sin_latitude, cos_latitude) = (latitude.sin(), latitude.cos());
    let (sin_longitude, cos_longitude) = (longitude.sin(), longitude.cos());
    let east = -sin_longitude * dx + cos_longitude * dy;
    let north =
        -sin_latitude * cos_longitude * dx - sin_latitude * sin_longitude * dy + cos_latitude * dz;
    let up =
        cos_latitude * cos_longitude * dx + cos_latitude * sin_longitude * dy + sin_latitude * dz;
    [east, north, up]
}

/// Two-body quantities derived from a decoded ECEF state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoBodyOrbit {
    pub inertial_velocity_m_s: [f64; 3],
    pub semi_major_axis_m: f64,
    pub eccentricity: f64,
    pub period_s: f64,
}

/// Convert the decoded ECEF velocity to inertial and evaluate a two-body orbit.
///
/// This is a consistency check only: it uses the standard Earth `GM` and
/// rotation rate, not a TLE or an orbit catalogue.
pub fn two_body_from_ecef(position: [f64; 3], velocity: [f64; 3]) -> TwoBodyOrbit {
    let [x, y, z] = position;
    let inertial_velocity = [
        velocity[0] - EARTH_ROTATION_RAD_S * y,
        velocity[1] + EARTH_ROTATION_RAD_S * x,
        velocity[2],
    ];
    let radius = geocentric_radius(position);
    let speed_squared = inertial_velocity
        .iter()
        .map(|value| value * value)
        .sum::<f64>();
    let energy = 0.5 * speed_squared - EARTH_MU_M3_S2 / radius;
    let semi_major_axis = -EARTH_MU_M3_S2 / (2.0 * energy);
    let [hx, hy, hz] = [
        y * inertial_velocity[2] - z * inertial_velocity[1],
        z * inertial_velocity[0] - x * inertial_velocity[2],
        x * inertial_velocity[1] - y * inertial_velocity[0],
    ];
    let angular_momentum_squared = hx * hx + hy * hy + hz * hz;
    let eccentricity = (1.0
        + 2.0 * energy * angular_momentum_squared / (EARTH_MU_M3_S2 * EARTH_MU_M3_S2))
        .max(0.0)
        .sqrt();
    let period = 2.0 * std::f64::consts::PI * (semi_major_axis.powi(3) / EARTH_MU_M3_S2).sqrt();
    TwoBodyOrbit {
        inertial_velocity_m_s: inertial_velocity,
        semi_major_axis_m: semi_major_axis,
        eccentricity,
        period_s: period,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Real first frame decoded from the 250 MS/s capture.
    const SATELLITE: [f64; 3] = [-484_515.443_774, -5_784_560.493_807, 3_576_081.907_344];
    const SATELLITE_VELOCITY: [f64; 3] = [6_297.977_539, 1_537.315_674, 3_331.332_275];
    const GROUND: [f64; 3] = [
        -731_363.086_574_207_6,
        -5_463_857.085_782_833,
        3_197_359.344_471_972,
    ];

    #[test]
    fn wgs84_mean_radius_is_derived_from_defining_constants() {
        assert!((WGS84_B - 6_356_752.314_245_179).abs() < 1e-6);
        assert!((WGS84_MEAN_RADIUS_M - 6_371_008.771_415_059).abs() < 1e-6);
    }

    #[test]
    fn satellite_height_above_mean_radius_uses_wgs84_constants() {
        assert!((geocentric_radius(SATELLITE) - 6_817_936.427_527_123).abs() < 1e-6);
        assert!((height_above_mean_radius(SATELLITE) - 446_927.656_112_064).abs() < 1e-6);
    }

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
        let roundtrip = geodetic_to_ecef(geodetic);
        for (left, right) in roundtrip.iter().zip(GROUND) {
            assert!((left - right).abs() < 1e-6);
        }
    }

    #[test]
    fn h3_to_satellite_geometry_is_consistent() {
        let enu = local_enu(GROUND, SATELLITE);
        assert!((enu.range_m - 554_269.983_223_601_2).abs() < 1e-3);
        assert!((enu.elevation_deg - 52.069_967_473_112_04).abs() < 1e-9);
        assert!((enu.horizontal_m - 340_709.053_166_786_44).abs() < 1e-3);
    }

    #[test]
    fn azimuth_requires_geographic_north_and_a_horizontal_sightline() {
        let rx = [WGS84_A, 0.0, 0.0];
        for (sat, bearing) in [
            ([WGS84_A, 3.0, 0.0], Some(90.0)),
            ([WGS84_A, 0.0, 3.0], Some(0.0)),
            ([WGS84_A, -3.0, 0.0], Some(270.0)),
            ([WGS84_A + 3.0, 0.0, 0.0], None),
            (rx, None),
        ] {
            assert_eq!(local_enu(rx, sat).azimuth_deg(rx), bearing);
        }
        for latitude_deg in [-90.0, 90.0] {
            let pole = geodetic_to_ecef(Geodetic {
                latitude_deg,
                longitude_deg: 120.0,
                height_m: 100.0,
            });
            assert_eq!(pole[0], 0.0);
            assert_eq!(pole[1], 0.0);
            assert!(local_enu(pole, SATELLITE).azimuth_deg(pole).is_none());
        }
    }

    #[test]
    fn two_body_check_recovers_a_near_circular_leo_orbit() {
        let orbit = two_body_from_ecef(SATELLITE, SATELLITE_VELOCITY);
        assert!((orbit.inertial_velocity_m_s[0] - 6_719.794_342_452_975).abs() < 1e-6);
        assert!((orbit.inertial_velocity_m_s[1] - 1_501.984_250_647_239_6).abs() < 1e-6);
        assert!((orbit.semi_major_axis_m - 6_823_289.360_362_284).abs() < 1e-3);
        assert!((orbit.eccentricity - 0.000_984_804_084_485_314).abs() < 1e-12);
        assert!((orbit.period_s - 5_609.209_542_305_691).abs() < 1e-3);
    }
}
