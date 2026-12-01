//! TLE display-only layer tests.
//!
//! The TLE below is the public Vallado SGP4 example used here only as a parser
//! and propagation fixture.  It is not Starlink mission data and is never used
//! by the scenario or localization code.

use starlink_downlink::display::tle::TleCatalog;

const ISS_EXAMPLE: &str = "\
ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537
";

#[test]
fn parses_3le_and_marks_display_only() {
    let catalog = TleCatalog::parse(ISS_EXAMPLE).unwrap();
    assert_eq!(catalog.satellites.len(), 1);
    assert_eq!(
        catalog.satellites[0].object_name.as_deref(),
        Some("ISS (ZARYA)")
    );
    assert_eq!(catalog.satellites[0].norad_id, 25544);
    assert!(catalog.contains_object_name("ISS (ZARYA)"));
    assert!(!catalog.contains_object_name("STARLINK-31848"));
}

#[test]
fn propagation_is_finite_and_earth_fixed() {
    let catalog = TleCatalog::parse(ISS_EXAMPLE).unwrap();
    let epoch = catalog.satellites[0].epoch;
    let propagation = catalog.propagate_ecef_km(epoch);
    assert_eq!(propagation.provenance, "display_only");
    assert_eq!(propagation.positions.len(), 1);
    assert!(propagation.failures.is_empty());

    let position = &propagation.positions[0];
    assert_eq!(position.provenance, "display_only");
    let radius = (position.position_ecef_km[0].powi(2)
        + position.position_ecef_km[1].powi(2)
        + position.position_ecef_km[2].powi(2))
    .sqrt();
    assert!((6_500.0..7_000.0).contains(&radius), "radius {radius} km");
}

#[test]
fn later_propagation_stays_finite() {
    let catalog = TleCatalog::parse(ISS_EXAMPLE).unwrap();
    let epoch = catalog.satellites[0].epoch;
    let later = epoch + sgp4::chrono::TimeDelta::minutes(10);
    let propagation = catalog.propagate_ecef_km(later);
    assert_eq!(propagation.positions.len(), 1);
    assert!(propagation.positions[0]
        .position_ecef_km
        .iter()
        .all(|value| value.is_finite()));
}

#[test]
fn empty_tle_is_rejected() {
    let error = TleCatalog::parse("").unwrap_err();
    assert!(format!("{error}").contains("empty"));
}
