//! H3 LOD and MapLibre tile arithmetic.

use starlink_downlink::h3lod::{
    cells_around, elevation_mask_radius_m, horizon_radius_m, select_resolution,
    select_resolution_for_edge, MAX_RESOLUTION,
};
use starlink_downlink::maplibre::{
    lonlat_to_tile_f64, tile_to_lonlat, TileScheme, TileSource, WEB_MERCATOR_MAX_LAT_DEG,
};

#[test]
fn lod_resolution_is_monotonic_in_camera_height() {
    let near = select_resolution(10_000.0, 60_f64.to_radians(), 1080, 8.0).unwrap();
    let far = select_resolution(2_000_000.0, 60_f64.to_radians(), 1080, 8.0).unwrap();
    assert!(near.resolution <= MAX_RESOLUTION);
    assert!(far.resolution <= near.resolution);
    assert!(near.average_edge_m > 0.0);
    assert!(far.target_ground_sample_m > near.target_ground_sample_m);
}

#[test]
fn lod_rejects_invalid_camera_inputs() {
    assert!(select_resolution(-1.0, 1.0, 1080, 8.0).is_err());
    assert!(select_resolution(1000.0, 0.0, 1080, 8.0).is_err());
    assert!(select_resolution(1000.0, 1.0, 0, 8.0).is_err());
    assert!(select_resolution(1000.0, 1.0, 1080, 0.0).is_err());
}

#[test]
fn horizon_radius_is_finite_and_positive() {
    let zero = horizon_radius_m(0.0).unwrap();
    let high = horizon_radius_m(400_000.0).unwrap();
    assert_eq!(zero, 0.0);
    assert!(high > 0.0);
    assert!(high < std::f64::consts::FRAC_PI_2 * 6_371_008.8 + 1.0);
}

#[test]
fn footprint_edge_selection_picks_the_nearest_published_level() {
    // h3o average hexagon edge lengths: r0 1281.3 km, r1 483.1 km,
    // r2 182.5 km (pentagons excluded).
    let (r, edge) = select_resolution_for_edge(483_056.8).unwrap();
    assert_eq!(r, 1);
    assert!((edge - 483_056.8).abs() < 5_000.0);
    let (r, edge) = select_resolution_for_edge(1_281_256.0).unwrap();
    assert_eq!(r, 0);
    assert!(edge > 1_200_000.0);
    // Round-to-nearest in log space, not down.
    let (r, _) = select_resolution_for_edge(200_000.0).unwrap();
    assert_eq!(r, 2);
    assert!(select_resolution_for_edge(0.0).is_err());
    assert!(select_resolution_for_edge(f64::NAN).is_err());
}

#[test]
fn elevation_mask_radius_reduces_to_the_horizon_at_zero_degrees() {
    let horizon = horizon_radius_m(476_900.0).unwrap();
    let masked = elevation_mask_radius_m(476_900.0, 0.0).unwrap();
    assert!((horizon - masked).abs() < 1e-6);
}

#[test]
fn elevation_mask_radius_matches_the_spherical_ground_range() {
    // Spherical ground range, WGS84 mean radius.  STARLINK-38122's first
    // printed OCM epoch is at 476.9 km: the horizon is 2391.6 km and the
    // region above 25 deg is 836.3 km.
    let horizon = elevation_mask_radius_m(476_900.0, 0.0).unwrap();
    assert!((horizon - 2_391_600.0).abs() < 800.0);
    let masked = elevation_mask_radius_m(476_900.0, 25.0).unwrap();
    assert!((masked - 836_340.0).abs() < 800.0);
    let at_550 = elevation_mask_radius_m(550_000.0, 25.0).unwrap();
    assert!((at_550 - 940_546.0).abs() < 800.0);
}

#[test]
fn elevation_mask_radius_is_monotonic_and_validated() {
    let horizon = elevation_mask_radius_m(500_000.0, 0.0).unwrap();
    let ten = elevation_mask_radius_m(500_000.0, 10.0).unwrap();
    let twenty_five = elevation_mask_radius_m(500_000.0, 25.0).unwrap();
    assert!(horizon > ten);
    assert!(ten > twenty_five);
    assert!(twenty_five > 0.0);
    assert!((twenty_five - 869_795.0).abs() < 800.0);
    assert!(elevation_mask_radius_m(500_000.0, -1.0).is_err());
    assert!(elevation_mask_radius_m(500_000.0, 90.0).is_err());
    assert!(elevation_mask_radius_m(-1.0, 0.0).is_err());
}

#[test]
fn h3_cells_are_real_h3_boundaries_on_the_wgs84_surface() {
    let cells = cells_around(0.0, 0.0, 100_000.0, 6, 20_000).unwrap();
    assert!(!cells.is_empty());
    for cell in &cells {
        assert_eq!(cell.cell.len(), 15);
        assert_eq!(cell.resolution, 6);
        assert!(cell.boundary_ecef_m.len() >= 5);
        let radius = (cell.center_ecef_m[0].powi(2)
            + cell.center_ecef_m[1].powi(2)
            + cell.center_ecef_m[2].powi(2))
        .sqrt();
        assert!((6_356_752.0..=6_378_137.0).contains(&radius));
    }
}

#[test]
fn h3_cell_limit_is_enforced_not_truncated() {
    let error = cells_around(0.0, 0.0, 1_000_000.0, 12, 100).unwrap_err();
    assert!(format!("{error}").contains("max_cells"));
}

#[test]
fn h3_resolution_range_is_validated() {
    assert!(cells_around(0.0, 0.0, 1.0, 16, 100).is_err());
    assert!(cells_around(91.0, 0.0, 1.0, 6, 100).is_err());
}

#[test]
fn maplibre_xyz_and_tms_urls() {
    let xyz = TileSource::new(
        "https://tiles.example/{z}/{x}/{y}.png",
        "Example",
        vec![],
        0,
        19,
        TileScheme::Xyz,
    )
    .unwrap();
    assert_eq!(
        xyz.tile_url(2, 1, 3).unwrap(),
        "https://tiles.example/2/1/3.png"
    );

    let tms = TileSource::new(
        "https://tiles.example/{z}/{x}/{y}.png",
        "Example",
        vec![],
        0,
        19,
        TileScheme::Tms,
    )
    .unwrap();
    assert_eq!(
        tms.tile_url(2, 1, 3).unwrap(),
        "https://tiles.example/2/1/0.png"
    );
}

#[test]
fn maplibre_subdomains_and_attribution_are_required() {
    let source = TileSource::new(
        "https://{s}.example/{z}/{x}/{y}.png",
        "Example",
        vec!["a".to_string(), "b".to_string()],
        0,
        19,
        TileScheme::Xyz,
    )
    .unwrap();
    let url = source.tile_url(1, 1, 0).unwrap();
    assert!(url.starts_with("https://a.example/") || url.starts_with("https://b.example/"));

    assert!(TileSource::new(
        "https://tiles.example/{z}/{x}/{y}.png",
        "",
        vec![],
        0,
        19,
        TileScheme::Xyz,
    )
    .is_err());
    assert!(TileSource::new(
        "https://tiles.example/{z}/{x}.png",
        "Example",
        vec![],
        0,
        19,
        TileScheme::Xyz,
    )
    .is_err());
}

#[test]
fn web_mercator_tile_round_trip() {
    let (x, y) = lonlat_to_tile_f64(0.0, 0.0, 1).unwrap();
    assert!((x - 1.0).abs() < 1.0e-12);
    assert!((y - 1.0).abs() < 1.0e-12);
    let (lon, lat) = tile_to_lonlat(0, 0, 0).unwrap();
    assert!(lon.abs() < 1.0e-9);
    assert!(lat.abs() < 1.0e-9);
    let (lon, lat) = tile_to_lonlat(1, 1, 1).unwrap();
    assert!((lon - 90.0).abs() < 1.0e-9);
    assert!((lat + 66.513_260_443_111_86).abs() < 1.0e-9);

    let (x, y) = lonlat_to_tile_f64(-180.0, WEB_MERCATOR_MAX_LAT_DEG, 0).unwrap();
    assert!(x.abs() < 1.0e-9);
    assert!(y.abs() < 1.0e-9);
    assert!(lonlat_to_tile_f64(181.0, 0.0, 0).is_err());
}
