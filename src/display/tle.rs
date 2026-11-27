//! TLE/SGP4 display-only propagation.
//!
//! This module is deliberately outside the OCM/scenario path.  TLEs are useful
//! for drawing the full constellation because they are compact and can be
//! propagated to a common display time.  They are **not** used for:
//!
//! * receiver visibility;
//! * Doppler or range-rate calculations;
//! * pseudorange rank/GDOP;
//! * any localization or centimetre claim.
//!
//! The OCM path remains the authority for a selected satellite.  A viewer
//! should switch that satellite to OCM and use this module only for the other
//! satellites.
//!
//! SGP4 returns TEME coordinates.  The display conversion rotates TEME to
//! Earth-fixed coordinates with the AFSPC sidereal-time expression bundled in
//! `sgp4`; no EOP, UT1, polar motion, or precession/nutation model is applied.
//! Every resulting position is labelled `display_only`.

use sgp4::chrono::NaiveDateTime;
use sgp4::{afspc_epoch_to_sidereal_time, julian_years_since_j2000, Constants, MinutesSinceEpoch};

pub use sgp4::chrono;

use crate::{Error, Result};

/// One TLE satellite with precomputed SGP4 constants.
#[derive(Clone, Debug)]
pub struct TleSatellite {
    /// Object name, if the source was 3LE.
    pub object_name: Option<String>,
    /// NORAD catalogue number from the TLE.
    pub norad_id: u64,
    /// TLE epoch, UTC-like.
    pub epoch: NaiveDateTime,
    /// Precomputed SGP4 constants.
    pub constants: Constants,
}

/// A TLE that was rejected during parsing or constant construction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TleSkip {
    /// Object name, if available.
    pub object_name: Option<String>,
    /// Plain-language reason.
    pub reason: String,
}

/// A parsed TLE catalogue.  This is a display aid only.
#[derive(Clone, Debug)]
pub struct TleCatalog {
    /// Usable satellites.
    pub satellites: Vec<TleSatellite>,
    /// Entries rejected at parse/constant construction.
    pub skipped: Vec<TleSkip>,
}

/// One propagated display position.
#[derive(Clone, Debug, PartialEq)]
pub struct TlePosition {
    /// Object name, if available.
    pub object_name: Option<String>,
    /// NORAD catalogue number.
    pub norad_id: u64,
    /// Earth-fixed position in kilometres, after SGP4 TEME and an AFSPC GMST
    /// rotation.
    pub position_ecef_km: [f64; 3],
    /// Always `display_only`.
    pub provenance: &'static str,
}

/// Result of propagating a catalogue to one display time.
#[derive(Clone, Debug)]
pub struct TlePropagation {
    /// Positions in catalogue order.
    pub positions: Vec<TlePosition>,
    /// Per-satellite propagation failures.
    pub failures: Vec<TleSkip>,
    /// Display epoch.
    pub epoch: NaiveDateTime,
    /// Always `display_only`.
    pub provenance: &'static str,
}

impl TleCatalog {
    /// Parse 2LE or 3LE text and build SGP4 constants.
    ///
    /// Invalid entries are reported in `skipped`; they are not silently
    /// replaced or propagated.
    pub fn parse(text: &str) -> Result<Self> {
        let cleaned: String = text
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if cleaned.is_empty() {
            return Err(Error::Scenario {
                reason: "TLE input is empty".to_string(),
            });
        }
        let lines: Vec<&str> = cleaned.lines().collect();
        let looks_3le = lines.len() >= 3
            && !lines[0].starts_with("1 ")
            && lines[1].starts_with("1 ")
            && lines[2].starts_with("2 ");
        let elements = if looks_3le {
            sgp4::parse_3les(&cleaned)
        } else {
            sgp4::parse_2les(&cleaned)
        }
        .or_else(|first_error| {
            // A mixed/odd source can fail the first guess; try the other form.
            let alternative = if looks_3le {
                sgp4::parse_2les(&cleaned)
            } else {
                sgp4::parse_3les(&cleaned)
            };
            alternative.map_err(|_| first_error)
        })
        .map_err(|error| Error::Scenario {
            reason: format!("TLE parse failed: {error}"),
        })?;

        let mut satellites = Vec::with_capacity(elements.len());
        let mut skipped = Vec::new();
        for elements in elements {
            match Constants::from_elements(&elements) {
                Ok(constants) => satellites.push(TleSatellite {
                    object_name: elements.object_name.clone(),
                    norad_id: elements.norad_id,
                    epoch: elements.datetime,
                    constants,
                }),
                Err(error) => skipped.push(TleSkip {
                    object_name: elements.object_name.clone(),
                    reason: format!("SGP4 constants: {error}"),
                }),
            }
        }
        if satellites.is_empty() {
            return Err(Error::Scenario {
                reason: format!(
                    "TLE input produced no usable satellites ({} skipped)",
                    skipped.len()
                ),
            });
        }
        Ok(Self {
            satellites,
            skipped,
        })
    }

    /// Propagate every satellite to `datetime` and rotate TEME to Earth-fixed.
    ///
    /// This is a display calculation.  It does not feed any OCM comparison or
    /// receiver solution.
    pub fn propagate_ecef_km(&self, datetime: NaiveDateTime) -> TlePropagation {
        let theta = afspc_epoch_to_sidereal_time(julian_years_since_j2000(&datetime));
        let (sin_theta, cos_theta) = theta.sin_cos();
        let mut positions = Vec::with_capacity(self.satellites.len());
        let mut failures = Vec::new();
        for satellite in &self.satellites {
            let minutes = (datetime - satellite.epoch).num_milliseconds() as f64 / 60_000.0;
            match satellite.constants.propagate(MinutesSinceEpoch(minutes)) {
                Ok(prediction) => {
                    let [x, y, z] = prediction.position;
                    positions.push(TlePosition {
                        object_name: satellite.object_name.clone(),
                        norad_id: satellite.norad_id,
                        position_ecef_km: [
                            cos_theta * x + sin_theta * y,
                            -sin_theta * x + cos_theta * y,
                            z,
                        ],
                        provenance: "display_only",
                    });
                }
                Err(error) => failures.push(TleSkip {
                    object_name: satellite.object_name.clone(),
                    reason: format!("SGP4 propagation: {error}"),
                }),
            }
        }
        TlePropagation {
            positions,
            failures,
            epoch: datetime,
            provenance: "display_only",
        }
    }

    /// Whether a TLE entry matches a selected OCM object name.  The match is
    /// exact and case-sensitive; a near name is not treated as the same
    /// satellite.
    pub fn contains_object_name(&self, name: &str) -> bool {
        self.satellites
            .iter()
            .any(|satellite| satellite.object_name.as_deref() == Some(name))
    }
}
