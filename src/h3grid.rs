//! Uber H3 indexing for the decoded Code 5 ground vector.
//!
//! The decoded 192-bit vector is a WGS84 ECEF point that lies on the H3 cell
//! centre for the capture's ground cell.  The H3 grid is a deterministic
//! geospatial indexing scheme; using its official Rust implementation does not
//! introduce TLE, orbit-catalogue, or other capture-external measurement data.

use h3o::{LatLng, Resolution};

use crate::geodesy::{self, Geodetic};

/// One H3 cell whose centre was compared with the decoded vector.
#[derive(Clone, Debug, PartialEq)]
pub struct H3Match {
    pub resolution: u8,
    pub cell: String,
    pub center_latitude_deg: f64,
    pub center_longitude_deg: f64,
    pub center_ecef_m: [f64; 3],
    pub distance_m: f64,
    /// H3 cell area in square kilometres at this resolution.
    pub area_km2: f64,
    /// Largest centre-to-boundary distance in metres.
    pub boundary_radius_m: f64,
    /// Number of boundary vertices (5 or 6, more for pentagon crossings).
    pub boundary_vertices: usize,
}

/// Evaluate every H3 resolution for a decoded ground vector.
///
/// The decoded vector is the cell centre, so the Euclidean distance to the
/// centre should be zero for the correct resolution.  A tolerance of one
/// millimetre keeps the check strict while absorbing ECEF round-off.
pub fn matches(vector: [f64; 3]) -> Vec<H3Match> {
    let geodetic = geodesy::ecef_to_geodetic(vector);
    let point = LatLng::new(geodetic.latitude_deg, geodetic.longitude_deg)
        .expect("decoded ground point is a valid latitude/longitude");
    let mut result = Vec::with_capacity(16);
    for value in 0..=15u8 {
        let resolution = Resolution::try_from(value).expect("H3 resolution 0..15");
        let cell = point.to_cell(resolution);
        let center = LatLng::from(cell);
        let center_ecef = geodesy::geodetic_to_ecef(Geodetic {
            latitude_deg: center.lat(),
            longitude_deg: center.lng(),
            height_m: 0.0,
        });
        let distance = ((center_ecef[0] - vector[0]).powi(2)
            + (center_ecef[1] - vector[1]).powi(2)
            + (center_ecef[2] - vector[2]).powi(2))
        .sqrt();
        let boundary = cell.boundary();
        let mut boundary_radius_m = 0.0f64;
        for vertex in boundary.iter() {
            let vertex_ecef = geodesy::geodetic_to_ecef(Geodetic {
                latitude_deg: vertex.lat(),
                longitude_deg: vertex.lng(),
                height_m: 0.0,
            });
            let range = geodesy::local_enu(center_ecef, vertex_ecef).range_m;
            boundary_radius_m = boundary_radius_m.max(range);
        }
        result.push(H3Match {
            resolution: value,
            cell: cell.to_string(),
            center_latitude_deg: center.lat(),
            center_longitude_deg: center.lng(),
            center_ecef_m: center_ecef,
            distance_m: distance,
            area_km2: cell.area_km2(),
            boundary_radius_m,
            boundary_vertices: boundary.len(),
        });
    }
    result
}

/// Resolutions whose H3 centre coincides with the decoded vector.
pub fn matching_resolutions(vector: [f64; 3]) -> Vec<H3Match> {
    matches(vector)
        .into_iter()
        .filter(|entry| entry.distance_m < 1.0e-3)
        .collect()
}

pub(crate) fn search_reference(ground: Option<[f64; 3]>) -> serde_json::Value {
    let candidates: Vec<_> = ground
        .into_iter()
        .flat_map(matching_resolutions)
        .map(|m| serde_json::json!({"resolution": m.resolution, "cell": m.cell}))
        .collect();
    let available = !candidates.is_empty();
    serde_json::json!({
        "status": if available { "available" } else { "unavailable" },
        "provenance": if available { "derived" } else { "unavailable" },
        "role": "beam_center_search_reference",
        "matching_cells": candidates,
        "encoded_resolution": null,
        "reason": if available { "The matched H3 centre can initialize a search. The vector encodes neither a resolution nor a receiver footprint." }
          else if ground.is_some() { "No H3 centre matched the decoded ground vector." }
          else { "Missing decoded ground vector." }
    })
}

/// The coarsest H3 cell whose centre coincides with the decoded vector.
pub fn coarsest_match(vector: [f64; 3]) -> Option<H3Match> {
    matching_resolutions(vector).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_or_unmatched_ground_vector_has_no_search_cell() {
        for ground in [None, Some([geodesy::WGS84_A * 2.0, 0.0, 0.0])] {
            let reference = search_reference(ground);
            assert_eq!(reference["status"], "unavailable");
            assert!(reference["encoded_resolution"].is_null());
            assert!(reference["matching_cells"].as_array().unwrap().is_empty());
        }
    }

    const GROUND: [f64; 3] = [
        -731_363.086_574_207_6,
        -5_463_857.085_782_833,
        3_197_359.344_471_972,
    ];

    #[test]
    fn h3_cell_centres_match_the_decoded_vector() {
        let matches = matching_resolutions(GROUND);
        let resolutions: Vec<u8> = matches.iter().map(|entry| entry.resolution).collect();
        assert_eq!(resolutions, vec![6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        for entry in &matches {
            assert!(entry.distance_m < 1.0e-3, "{entry:?}");
            assert!(entry.area_km2 > 0.0, "{entry:?}");
            assert!(entry.boundary_radius_m > 0.0, "{entry:?}");
            assert!((5..=10).contains(&entry.boundary_vertices), "{entry:?}");
        }
        assert_eq!(matches[0].cell, "86489e227ffffff");
        assert_eq!(matches.last().unwrap().cell, "8f489e220000000");
    }

    #[test]
    fn coarser_resolutions_have_a_different_centre() {
        let all = matches(GROUND);
        for entry in &all[..6] {
            assert!(entry.distance_m > 1.0, "{entry:?}");
        }
        assert_eq!(coarsest_match(GROUND).unwrap().resolution, 6);
    }
}
