//! MapLibre-compatible raster tile addressing.
//!
//! MapLibre styles use Web Mercator (EPSG:3857) XYZ tiles.  This module only
//! builds and validates tile URLs and converts longitude/latitude to tile
//! indices; it does not bundle a tile provider, a style, or any external map
//! data.  The caller supplies the URL template, zoom range, subdomains, and
//! attribution, and is responsible for the provider's terms.
//!
//! Vector tiles (MVT) require a MapLibre GL renderer.  The web build includes a
//! MapLibre GL JS overlay for that purpose; this module covers the raster tile
//! arithmetic used by the native and Bevy paths.

use crate::{Error, Result};

/// Maximum Web Mercator latitude, degrees.
pub const WEB_MERCATOR_MAX_LAT_DEG: f64 = 85.051_128_779_806_6;

/// Highest zoom accepted by this module (`2^30` tiles per axis).
pub const MAX_ZOOM: u8 = 30;

/// Tile y direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileScheme {
    /// XYZ: y increases southward (MapLibre, OSM).
    Xyz,
    /// TMS: y increases northward; `{y}` is converted to `2^z - 1 - y`.
    Tms,
}

/// A caller-supplied MapLibre-compatible raster tile source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TileSource {
    /// URL template with `{z}`, `{x}`, `{y}` (or `{-y}`), and optional `{s}`.
    pub url_template: String,
    /// Attribution text required by the provider.
    pub attribution: String,
    /// Optional subdomains for `{s}`.
    pub subdomains: Vec<String>,
    /// Minimum zoom.
    pub min_zoom: u8,
    /// Maximum zoom.
    pub max_zoom: u8,
    /// Tile y direction.
    pub scheme: TileScheme,
}

impl TileSource {
    /// Validate a source.  Empty attribution is rejected: a tile display
    /// without credit is not acceptable.
    pub fn new(
        url_template: impl Into<String>,
        attribution: impl Into<String>,
        subdomains: Vec<String>,
        min_zoom: u8,
        max_zoom: u8,
        scheme: TileScheme,
    ) -> Result<Self> {
        let source = Self {
            url_template: url_template.into(),
            attribution: attribution.into(),
            subdomains,
            min_zoom,
            max_zoom,
            scheme,
        };
        source.validate()?;
        Ok(source)
    }

    /// Validate the template and zoom range.
    pub fn validate(&self) -> Result<()> {
        if self.url_template.trim().is_empty() {
            return Err(Error::Scenario {
                reason: "tile URL template is empty".to_string(),
            });
        }
        if self.attribution.trim().is_empty() {
            return Err(Error::Scenario {
                reason: "tile attribution is empty".to_string(),
            });
        }
        if self.min_zoom > self.max_zoom {
            return Err(Error::Scenario {
                reason: format!(
                    "tile min_zoom {} is greater than max_zoom {}",
                    self.min_zoom, self.max_zoom
                ),
            });
        }
        if self.max_zoom > MAX_ZOOM {
            return Err(Error::Scenario {
                reason: format!(
                    "tile max_zoom {} exceeds the supported maximum {MAX_ZOOM}",
                    self.max_zoom
                ),
            });
        }
        if !self.url_template.contains("{z}")
            || !self.url_template.contains("{x}")
            || (!self.url_template.contains("{y}") && !self.url_template.contains("{-y}"))
        {
            return Err(Error::Scenario {
                reason: "tile URL template must contain {z}, {x}, and {y} or {-y}".to_string(),
            });
        }
        if self.url_template.contains("{y}") && self.url_template.contains("{-y}") {
            return Err(Error::Scenario {
                reason: "tile URL template contains both {y} and {-y}".to_string(),
            });
        }
        if self.url_template.contains("{s}") && self.subdomains.is_empty() {
            return Err(Error::Scenario {
                reason: "tile URL template contains {s} but no subdomains were supplied"
                    .to_string(),
            });
        }
        Ok(())
    }

    /// Build the URL for a tile.
    pub fn tile_url(&self, zoom: u8, x: u32, y: u32) -> Result<String> {
        self.validate()?;
        if !(self.min_zoom..=self.max_zoom).contains(&zoom) {
            return Err(Error::Scenario {
                reason: format!(
                    "tile zoom {zoom} is outside {}..={}",
                    self.min_zoom, self.max_zoom
                ),
            });
        }
        let count = 1_u32 << zoom;
        if x >= count || y >= count {
            return Err(Error::Scenario {
                reason: format!("tile ({x}, {y}) is outside zoom {zoom} (0..{count})"),
            });
        }
        let y_xyz = y;
        let y_template = match self.scheme {
            TileScheme::Xyz => y_xyz,
            TileScheme::Tms => count - 1 - y_xyz,
        };
        let mut url = self
            .url_template
            .replace("{z}", &zoom.to_string())
            .replace("{x}", &x.to_string());
        if self.url_template.contains("{-y}") {
            url = url.replace("{-y}", &y_template.to_string());
        } else {
            url = url.replace("{y}", &y_template.to_string());
        }
        if self.url_template.contains("{s}") {
            let index = (usize::try_from(x).unwrap_or(0) + usize::try_from(y).unwrap_or(0))
                % self.subdomains.len();
            url = url.replace("{s}", &self.subdomains[index]);
        }
        Ok(url)
    }

    /// Tile containing a longitude/latitude at a zoom.
    pub fn tile_for_lonlat(
        &self,
        longitude_deg: f64,
        latitude_deg: f64,
        zoom: u8,
    ) -> Result<(u32, u32)> {
        if !(self.min_zoom..=self.max_zoom).contains(&zoom) {
            return Err(Error::Scenario {
                reason: format!(
                    "tile zoom {zoom} is outside {}..={}",
                    self.min_zoom, self.max_zoom
                ),
            });
        }
        let (x, y) = lonlat_to_tile_f64(longitude_deg, latitude_deg, zoom)?;
        let count = 1_u32 << zoom;
        let x = x.floor().clamp(0.0, f64::from(count - 1)) as u32;
        let y = y.floor().clamp(0.0, f64::from(count - 1)) as u32;
        Ok((x, y))
    }
}

/// Continuous Web Mercator tile coordinates, XYZ convention.
pub fn lonlat_to_tile_f64(longitude_deg: f64, latitude_deg: f64, zoom: u8) -> Result<(f64, f64)> {
    if !longitude_deg.is_finite() || !(-180.0..=180.0).contains(&longitude_deg) {
        return Err(Error::Scenario {
            reason: format!("longitude {longitude_deg} is not in -180..=180"),
        });
    }
    if !latitude_deg.is_finite() || !(-90.0..=90.0).contains(&latitude_deg) {
        return Err(Error::Scenario {
            reason: format!("latitude {latitude_deg} is not in -90..=90"),
        });
    }
    if zoom > MAX_ZOOM {
        return Err(Error::Scenario {
            reason: format!("zoom {zoom} exceeds {MAX_ZOOM}"),
        });
    }
    let latitude = latitude_deg.clamp(-WEB_MERCATOR_MAX_LAT_DEG, WEB_MERCATOR_MAX_LAT_DEG);
    let count = f64::from(1_u32 << zoom);
    let x = (longitude_deg + 180.0) / 360.0 * count;
    let radians = latitude.to_radians();
    let y = (1.0 - (radians.tan() + 1.0 / radians.cos()).ln() / std::f64::consts::PI) / 2.0 * count;
    Ok((x, y))
}

/// Longitude/latitude at the centre of an XYZ tile.
pub fn tile_to_lonlat(x: u32, y: u32, zoom: u8) -> Result<(f64, f64)> {
    if zoom > MAX_ZOOM {
        return Err(Error::Scenario {
            reason: format!("zoom {zoom} exceeds {MAX_ZOOM}"),
        });
    }
    let count = 1_u32 << zoom;
    if x >= count || y >= count {
        return Err(Error::Scenario {
            reason: format!("tile ({x}, {y}) is outside zoom {zoom} (0..{count})"),
        });
    }
    let x = (f64::from(x) + 0.5) / f64::from(count) * 360.0 - 180.0;
    let n =
        std::f64::consts::PI - 2.0 * std::f64::consts::PI * (f64::from(y) + 0.5) / f64::from(count);
    let y = n.sinh().atan().to_degrees();
    Ok((x, y))
}
