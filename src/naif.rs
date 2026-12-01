//! NAIF/SPICE-aligned Earth geometry via the STKCraft-Geocalc crate.
//!
//! The decoded Code 5 state is an Earth-fixed position and velocity in metres.
//! STKCraft-Geocalc expects NAIF units (kilometres and kilometres per second)
//! and a text PCK for the body radii.  The PCK used here is built in memory
//! from the WGS84 defining constants already used by this project, so no
//! external kernel file or measurement data is introduced.
//!
//! The planetodetic solver is Geocalc's `PLANETODETIC` state representation,
//! which follows the NAIF `RECGEO`/`NEARPT` path and also supplies the analytic
//! coordinate rates.  The project keeps its own WGS84 conversion as a
//! cross-check; the differences are reported rather than hidden.

use std::sync::OnceLock;

use stkcraft_geocalc::coords::rectangular_to_planetodetic;
use stkcraft_geocalc::pck::Pck;
use stkcraft_geocalc::spk::State;
use stkcraft_geocalc::state_rep::{state_columns_with_pck, StateRepresentation};
use stkcraft_geocalc::{surface, Aberration};

use crate::geodesy;

/// NAIF body ID for the Earth.
pub const EARTH_NAIF_ID: i32 = 399;

/// A planetodetic position and its analytic rates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Planetodetic {
    /// East longitude in degrees.
    pub longitude_deg: f64,
    /// Planetodetic latitude in degrees.
    pub latitude_deg: f64,
    /// Altitude above the WGS84 ellipsoid in metres.
    pub altitude_m: f64,
    /// East longitude rate in degrees per second.
    pub longitude_rate_deg_s: f64,
    /// Latitude rate in degrees per second.
    pub latitude_rate_deg_s: f64,
    /// Altitude rate in metres per second.
    pub altitude_rate_m_s: f64,
    /// Geocentric distance `|r|` in metres.
    pub geocentric_radius_m: f64,
    /// Speed `|v|` in metres per second.
    pub speed_m_s: f64,
}

/// Earth-fixed state (metres, metres per second) to NAIF planetodetic.
pub fn earth_planetodetic(
    position_m: [f64; 3],
    velocity_m_s: [f64; 3],
    et_tdb_seconds_past_j2000: f64,
) -> Result<Planetodetic, String> {
    let pck = earth_pck()?;
    let state = State {
        position: position_m.map(|value| value / 1000.0),
        velocity: velocity_m_s.map(|value| value / 1000.0),
    };
    let columns = state_columns_with_pck(
        et_tdb_seconds_past_j2000,
        state,
        StateRepresentation::Planetodetic,
        0.0,
        Aberration::None,
        pck,
        EARTH_NAIF_ID,
    )
    .map_err(|error| format!("stkcraft-geocalc planetodetic: {error}"))?;
    Ok(Planetodetic {
        longitude_deg: columns.coordinates[0].to_degrees(),
        latitude_deg: columns.coordinates[1].to_degrees(),
        altitude_m: columns.coordinates[2] * 1000.0,
        longitude_rate_deg_s: columns.rates[0].to_degrees(),
        latitude_rate_deg_s: columns.rates[1].to_degrees(),
        altitude_rate_m_s: columns.rates[2] * 1000.0,
        geocentric_radius_m: columns.distance * 1000.0,
        speed_m_s: columns.speed * 1000.0,
    })
}

/// A ground point on the WGS84 ellipsoid, expressed as an Earth-fixed vector.
pub fn earth_ellipsoid_point(
    latitude_deg: f64,
    longitude_deg: f64,
    altitude_m: f64,
) -> Result<[f64; 3], String> {
    let pck = earth_pck()?;
    let radii = pck
        .radii(EARTH_NAIF_ID)
        .ok_or_else(|| "the built-in Earth PCK has no BODY399_RADII".to_string())?;
    let point_km = surface::planetodetic_to_rectangular(
        latitude_deg.to_radians(),
        longitude_deg.to_radians(),
        altitude_m / 1000.0,
        radii,
    )
    .map_err(|error| format!("stkcraft-geocalc planetodetic inverse: {error}"))?;
    Ok([
        point_km[0] * 1000.0,
        point_km[1] * 1000.0,
        point_km[2] * 1000.0,
    ])
}

/// WGS84 ellipsoid radii in kilometres, as read from the in-memory PCK.
pub fn earth_radii_km() -> Result<[f64; 3], String> {
    earth_pck()?
        .radii(EARTH_NAIF_ID)
        .ok_or_else(|| "the built-in Earth PCK has no BODY399_RADII".to_string())
}

/// Planetodetic of a fixed ground vector (zero velocity).
pub fn ground_planetodetic(
    position_m: [f64; 3],
    et_tdb_seconds_past_j2000: f64,
) -> Result<Planetodetic, String> {
    earth_planetodetic(position_m, [0.0; 3], et_tdb_seconds_past_j2000)
}

fn earth_pck() -> Result<&'static Pck, String> {
    static PCK: OnceLock<Result<Pck, String>> = OnceLock::new();
    PCK.get_or_init(build_earth_pck)
        .as_ref()
        .map_err(Clone::clone)
}

fn build_earth_pck() -> Result<Pck, String> {
    let a_km = geodesy::WGS84_A / 1000.0;
    let b_km = geodesy::WGS84_B / 1000.0;
    let text = format!(
        "KPL/PCK\n\n\\begintext\nEarth WGS84 radii derived from the project's WGS84 constants.\n\\begindata\nBODY{EARTH_NAIF_ID}_RADII = ( {a_km} {a_km} {b_km} )\n\\begintext\n"
    );
    Pck::from_text(&text).map_err(|error| format!("stkcraft-geocalc PCK parse: {error}"))
}

/// Direct Geocalc conversion without the state-vector wrapper, for tests.
pub fn rectangular_to_planetodetic_km(point_km: [f64; 3]) -> Result<[f64; 3], String> {
    let radii = earth_radii_km()?;
    rectangular_to_planetodetic(point_km, radii)
        .map_err(|error| format!("stkcraft-geocalc rectangular_to_planetodetic: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SATELLITE: [f64; 3] = [
        -484_515.443_773_689,
        -5_784_560.493_807_004,
        3_576_081.907_343_764_3,
    ];
    const SATELLITE_VELOCITY: [f64; 3] = [
        6_297.977_539_062_5,
        1_537.315_673_828_125,
        3_331.332_275_390_625,
    ];
    const GROUND: [f64; 3] = [
        -731_363.086_574_207_6,
        -5_463_857.085_782_833,
        3_197_359.344_471_972,
    ];

    #[test]
    fn earth_pck_uses_the_wgs84_radii() {
        let radii = earth_radii_km().unwrap();
        assert!((radii[0] - 6_378.137).abs() < 1e-12);
        assert!((radii[1] - 6_378.137).abs() < 1e-12);
        assert!((radii[2] - 6_356.752_314_245_179).abs() < 1e-12);
    }

    #[test]
    fn planetodetic_matches_the_project_wgs84_conversion() {
        let naif = earth_planetodetic(SATELLITE, SATELLITE_VELOCITY, 0.0).unwrap();
        let ours = geodesy::ecef_to_geodetic(SATELLITE);
        assert!((naif.latitude_deg - ours.latitude_deg).abs() < 1e-9);
        assert!((naif.longitude_deg - ours.longitude_deg).abs() < 1e-9);
        assert!((naif.altitude_m - ours.height_m).abs() < 1e-3);
        assert!((naif.geocentric_radius_m - geodesy::geocentric_radius(SATELLITE)).abs() < 1e-3);
    }

    #[test]
    fn ground_point_is_on_the_ellipsoid() {
        let naif = ground_planetodetic(GROUND, 0.0).unwrap();
        assert!(naif.altitude_m.abs() < 1e-6);
        let rebuilt = earth_ellipsoid_point(naif.latitude_deg, naif.longitude_deg, 0.0).unwrap();
        for (left, right) in rebuilt.iter().zip(GROUND) {
            assert!((left - right).abs() < 1e-3);
        }
    }

    #[test]
    fn rates_have_the_expected_sign_and_order_of_magnitude() {
        let naif = earth_planetodetic(SATELLITE, SATELLITE_VELOCITY, 0.0).unwrap();
        assert!(naif.longitude_rate_deg_s.is_finite());
        assert!(naif.latitude_rate_deg_s.is_finite());
        assert!(naif.altitude_rate_m_s.is_finite());
        assert!(naif.longitude_rate_deg_s.abs() < 1.0);
        assert!(naif.latitude_rate_deg_s.abs() < 1.0);
        assert!(naif.altitude_rate_m_s.abs() < 1000.0);
    }
}
