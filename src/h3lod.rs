//! Uber H3 level-of-detail selection for a 3-D globe.
//!
//! The resolution is chosen from the published H3 average edge length, not
//! from an arbitrary distance table.  The target ground sample distance is a
//! camera model: `2 h tan(fov/2) / viewport_px`, multiplied by the requested
//! number of pixels per cell.  The selected resolution is the H3 level whose
//! average edge length is closest to that target in log space.
//!
//! H3 cells are defined on the H3 spherical model.  Their boundary vertices
//! are converted to WGS84 ellipsoid surface points only for display; this is a
//! rendering choice, not a claim that H3 boundaries are ellipsoidal geodesics.

use h3o::{CellIndex, LatLng, Resolution};

use crate::geodesy::{self, Geodetic, WGS84_MEAN_RADIUS_M};
use crate::{Error, Result};

/// Coarsest H3 resolution.
pub const MIN_RESOLUTION: u8 = 0;
/// Finest H3 resolution.
pub const MAX_RESOLUTION: u8 = 15;

/// One selected H3 level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodResolution {
    /// Selected resolution, `0..=15`.
    pub resolution: u8,
    /// Published H3 average edge length at this resolution, metres.
    pub average_edge_m: f64,
    /// Camera ground sample distance target, metres.
    pub target_ground_sample_m: f64,
    /// Camera height above the WGS84 mean-radius sphere, metres.
    pub camera_height_m: f64,
}

/// Select an H3 resolution from a pinhole camera model.
///
/// `vertical_fov_rad` is the camera's vertical field of view.  `pixels_per_cell`
/// is the desired on-screen edge length in pixels.  A non-positive height or
/// target selects the finest resolution, which is the only sensible limit when
/// no coarser scale is requested.
pub fn select_resolution(
    camera_height_m: f64,
    vertical_fov_rad: f64,
    viewport_height_px: u32,
    pixels_per_cell: f64,
) -> Result<LodResolution> {
    if !camera_height_m.is_finite() || camera_height_m < 0.0 {
        return Err(Error::Scenario {
            reason: format!("camera height {camera_height_m} is not finite and non-negative"),
        });
    }
    if !vertical_fov_rad.is_finite()
        || vertical_fov_rad <= 0.0
        || vertical_fov_rad >= std::f64::consts::PI
    {
        return Err(Error::Scenario {
            reason: format!("vertical FOV {vertical_fov_rad} is not in (0, pi) radians"),
        });
    }
    if viewport_height_px == 0 {
        return Err(Error::Scenario {
            reason: "viewport height is zero".to_string(),
        });
    }
    if !pixels_per_cell.is_finite() || pixels_per_cell <= 0.0 {
        return Err(Error::Scenario {
            reason: format!("pixels_per_cell {pixels_per_cell} is not positive"),
        });
    }

    let ground_sample_m =
        2.0 * camera_height_m * (vertical_fov_rad / 2.0).tan() / f64::from(viewport_height_px);
    let target = ground_sample_m * pixels_per_cell;

    let mut best = (MAX_RESOLUTION, f64::INFINITY);
    for value in MIN_RESOLUTION..=MAX_RESOLUTION {
        let resolution = Resolution::try_from(value).map_err(|error| Error::Scenario {
            reason: format!("invalid H3 resolution {value}: {error}"),
        })?;
        let edge = resolution.edge_length_m();
        let score = if target <= 0.0 {
            // No finite target: choose the finest level.
            f64::from(MAX_RESOLUTION - value)
        } else {
            (edge / target).ln().abs()
        };
        if score < best.1 {
            best = (value, score);
        }
    }

    let resolution = Resolution::try_from(best.0).map_err(|error| Error::Scenario {
        reason: format!("invalid H3 resolution {}: {error}", best.0),
    })?;
    Ok(LodResolution {
        resolution: best.0,
        average_edge_m: resolution.edge_length_m(),
        target_ground_sample_m: target,
        camera_height_m,
    })
}

/// Spherical horizon distance for a camera height above the WGS84 mean radius.
///
/// This is a spherical model using the WGS84 mean radius.  It is used only to
/// bound the H3 cells to draw; it is not a line-of-sight or RF calculation.
pub fn horizon_radius_m(camera_height_m: f64) -> Result<f64> {
    if !camera_height_m.is_finite() || camera_height_m < 0.0 {
        return Err(Error::Scenario {
            reason: format!("camera height {camera_height_m} is not finite and non-negative"),
        });
    }
    if camera_height_m == 0.0 {
        return Ok(0.0);
    }
    let ratio = (WGS84_MEAN_RADIUS_M / (WGS84_MEAN_RADIUS_M + camera_height_m)).clamp(-1.0, 1.0);
    Ok(WGS84_MEAN_RADIUS_M * ratio.acos())
}

/// Ground radius of the region from which a satellite at `height_m` is seen at
/// or above `elevation_mask_deg`.
///
/// Spherical model on the WGS84 mean radius:
///
/// ```text
/// psi = acos(R cos(eps) / (R + h)) - eps
/// r   = R psi
/// ```
///
/// This is a geometric footprint defined by an elevation mask.  It is not an
/// antenna beam pattern: it contains no gain, sidelobe, terrain, refraction, or
/// ellipsoid-flattening model, and the project has no published per-beam data
/// for Starlink.  `elevation_mask_deg = 0` reproduces [`horizon_radius_m`].
pub fn elevation_mask_radius_m(height_m: f64, elevation_mask_deg: f64) -> Result<f64> {
    if !height_m.is_finite() || height_m < 0.0 {
        return Err(Error::Scenario {
            reason: format!("height {height_m} is not finite and non-negative"),
        });
    }
    if !elevation_mask_deg.is_finite() || !(0.0..90.0).contains(&elevation_mask_deg) {
        return Err(Error::Scenario {
            reason: format!("elevation mask {elevation_mask_deg} is not in [0, 90) degrees"),
        });
    }
    let eps = elevation_mask_deg.to_radians();
    let ratio =
        (WGS84_MEAN_RADIUS_M * eps.cos() / (WGS84_MEAN_RADIUS_M + height_m)).clamp(-1.0, 1.0);
    let psi = (ratio.acos() - eps).max(0.0);
    Ok(WGS84_MEAN_RADIUS_M * psi)
}

/// H3 level whose published average edge length is closest in log space to
/// `target_edge_m`, returned with that edge length.
///
/// This is used to give a geometric footprint a fixed number of cells instead
/// of a screen-space level: the cells then represent the footprint, not the
/// camera zoom.  It is a display selection, not a Starlink service-cell claim.
pub fn select_resolution_for_edge(target_edge_m: f64) -> Result<(u8, f64)> {
    if !target_edge_m.is_finite() || target_edge_m <= 0.0 {
        return Err(Error::Scenario {
            reason: format!("target H3 edge {target_edge_m} m is not finite and positive"),
        });
    }
    let mut best = (MAX_RESOLUTION, f64::INFINITY, 0.0);
    for value in MIN_RESOLUTION..=MAX_RESOLUTION {
        let resolution = Resolution::try_from(value).map_err(|error| Error::Scenario {
            reason: format!("invalid H3 resolution {value}: {error}"),
        })?;
        let edge = resolution.edge_length_m();
        let score = (edge / target_edge_m).ln().abs();
        if score < best.1 {
            best = (value, score, edge);
        }
    }
    Ok((best.0, best.2))
}

/// One H3 cell converted to WGS84 surface geometry for display.
#[derive(Clone, Debug, PartialEq)]
pub struct H3Cell {
    /// H3 index text.
    pub cell: String,
    /// Resolution.
    pub resolution: u8,
    /// Cell centre latitude, degrees.
    pub center_latitude_deg: f64,
    /// Cell centre longitude, degrees.
    pub center_longitude_deg: f64,
    /// Cell centre ECEF, metres, at zero ellipsoid height.
    pub center_ecef_m: [f64; 3],
    /// Boundary vertices as ECEF at zero ellipsoid height, metres.
    pub boundary_ecef_m: Vec<[f64; 3]>,
}

/// Build H3 cells within `radius_m` of a geographic centre.
///
/// The ring count is derived from the published average edge length.  H3 grid
/// distance is not a metric distance, so extra cells may be included; the
/// result is a display cover, not an exact geodesic disk.  `max_cells` bounds
/// the work and returns an error instead of silently truncating.
pub fn cells_around(
    latitude_deg: f64,
    longitude_deg: f64,
    radius_m: f64,
    resolution: u8,
    max_cells: usize,
) -> Result<Vec<H3Cell>> {
    if !(-90.0..=90.0).contains(&latitude_deg) || !(-180.0..=180.0).contains(&longitude_deg) {
        return Err(Error::Scenario {
            reason: format!(
                "H3 centre {latitude_deg}, {longitude_deg} is outside the valid latitude/longitude range"
            ),
        });
    }
    if !radius_m.is_finite() || radius_m < 0.0 {
        return Err(Error::Scenario {
            reason: format!("H3 display radius {radius_m} is not finite and non-negative"),
        });
    }
    if !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&resolution) {
        return Err(Error::Scenario {
            reason: format!("H3 resolution {resolution} is not in 0..=15"),
        });
    }
    if max_cells == 0 {
        return Err(Error::Scenario {
            reason: "max_cells must be greater than zero".to_string(),
        });
    }

    let resolution = Resolution::try_from(resolution).map_err(|error| Error::Scenario {
        reason: format!("invalid H3 resolution: {error}"),
    })?;
    let point = LatLng::new(latitude_deg, longitude_deg).map_err(|error| Error::Scenario {
        reason: format!("invalid H3 centre: {error}"),
    })?;
    let center = point.to_cell(resolution);
    let edge = resolution.edge_length_m();
    let ring = if radius_m == 0.0 {
        0
    } else {
        (radius_m / edge).ceil() as u32 + 1
    };
    let ring = ring.min(200);
    let cells: Vec<CellIndex> = center.grid_disk(ring);
    if cells.len() > max_cells {
        return Err(Error::Scenario {
            reason: format!(
                "H3 ring {ring} at resolution {} yields {} cells, above max_cells {max_cells}",
                u8::from(resolution),
                cells.len()
            ),
        });
    }

    Ok(cells
        .into_iter()
        .map(|cell| {
            let center = LatLng::from(cell);
            let center_ecef_m = geodesy::geodetic_to_ecef(Geodetic {
                latitude_deg: center.lat(),
                longitude_deg: center.lng(),
                height_m: 0.0,
            });
            let boundary_ecef_m = cell
                .boundary()
                .iter()
                .map(|vertex| {
                    geodesy::geodetic_to_ecef(Geodetic {
                        latitude_deg: vertex.lat(),
                        longitude_deg: vertex.lng(),
                        height_m: 0.0,
                    })
                })
                .collect();
            H3Cell {
                cell: cell.to_string(),
                resolution: u8::from(resolution),
                center_latitude_deg: center.lat(),
                center_longitude_deg: center.lng(),
                center_ecef_m,
                boundary_ecef_m,
            }
        })
        .collect())
}
