//! Receiver/satellite geometry over published OCM states.
//!
//! # What this module does
//!
//! * Places a WGS84 receiver at caller-supplied coordinates.
//! * Evaluates each OCM `CARTPV` state at its own printed epoch.
//! * Computes elevation, azimuth, range, and geometric range rate.
//! * Matches covariance records only at exactly equal UTC instants.
//! * Groups satellites at exactly equal UTC instants, retaining the source spelling.
//! * Computes the **theoretical** rank and GDOP of a pseudorange
//!   `[x, y, z, clock]` design matrix for the loaded satellites.
//!
//! # What this module does not do
//!
//! * It does not interpolate, propagate, or time-shift any OCM state.  Two
//!   satellites on different grids are compared only at a shared instant.
//! * It does not create pseudorange, carrier-phase, or Doppler measurements.
//! * It does not claim centimetre-level localization.  The OCM predicted
//!   covariance and the absent carrier-phase/clock observations are reported
//!   as missing inputs, not filled with a plausible number.
//! * It does not decide whether a receiver can demodulate a 250 MS/s capture.
//!   That depends on the RF chain, antenna, channel plan, and link budget,
//!   none of which are in the OCM.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::doppler::range_rate;
use crate::ephemeris::ocm::{Covariance, CovarianceEpoch, Epoch, Ocm, Trajectory};

mod coverage;
use crate::geodesy::{self, Geodetic};
use crate::{Error, Result};
pub use coverage::{orbit_coverage, printed_positions, replay_ocm_states, OrbitCoverage};

/// A WGS84 receiver site supplied by the caller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Receiver {
    /// Planetodetic latitude in degrees, `-90..=90`.
    pub latitude_deg: f64,
    /// Longitude in degrees, `-180..=180`.
    pub longitude_deg: f64,
    /// Ellipsoid height in metres (not mean-sea-level height).
    pub ellipsoid_height_m: f64,
}

impl Receiver {
    /// Validate and construct a receiver site.
    pub fn new(latitude_deg: f64, longitude_deg: f64, ellipsoid_height_m: f64) -> Result<Self> {
        if !latitude_deg.is_finite() || !(-90.0..=90.0).contains(&latitude_deg) {
            return Err(Error::Scenario {
                reason: format!("latitude {latitude_deg} is not in -90..=90 degrees"),
            });
        }
        if !longitude_deg.is_finite() || !(-180.0..=180.0).contains(&longitude_deg) {
            return Err(Error::Scenario {
                reason: format!("longitude {longitude_deg} is not in -180..=180 degrees"),
            });
        }
        if !ellipsoid_height_m.is_finite() {
            return Err(Error::Scenario {
                reason: "receiver ellipsoid height is not finite".to_string(),
            });
        }
        Ok(Self {
            latitude_deg,
            longitude_deg,
            ellipsoid_height_m,
        })
    }

    /// WGS84 geodetic representation.
    pub fn geodetic(&self) -> Geodetic {
        Geodetic {
            latitude_deg: self.latitude_deg,
            longitude_deg: self.longitude_deg,
            height_m: self.ellipsoid_height_m,
        }
    }

    /// Earth-fixed position in metres.
    pub fn ecef_m(&self) -> [f64; 3] {
        geodesy::geodetic_to_ecef(self.geodetic())
    }
}

/// Geometry options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenarioOptions {
    /// Minimum elevation for the geometric visibility flag, in degrees.
    pub elevation_mask_deg: f64,
}

impl Default for ScenarioOptions {
    fn default() -> Self {
        Self {
            elevation_mask_deg: 0.0,
        }
    }
}

/// One OCM message and its local source label.
#[derive(Clone, Debug)]
pub struct OcmInput {
    /// File path or URL used for provenance.
    pub source: String,
    /// Parsed message.
    pub ocm: Ocm,
}

/// One OCM state evaluated against the receiver.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackEpoch {
    /// Epoch exactly as printed in the OCM.
    pub epoch_raw: String,
    /// Derived POSIX nanoseconds, if representable.
    pub unix_ns: Option<i128>,
    /// Derived ET seconds past J2000, if the LSK conversion succeeded.
    pub et_seconds: Option<f64>,
    /// Satellite Earth-fixed position in metres.
    pub position_ecef_m: [f64; 3],
    /// Satellite Earth-fixed velocity in metres per second.
    pub velocity_ecef_m_s: [f64; 3],
    /// Elevation above the local horizon, in degrees.
    pub elevation_deg: f64,
    /// Azimuth clockwise from north, in degrees.
    pub azimuth_deg: Option<f64>,
    /// Geometric range in metres.
    pub range_m: f64,
    /// Geometric range rate in metres per second.
    pub range_rate_m_s: f64,
    /// `elevation_deg >= elevation_mask_deg`.
    pub visible: bool,
    /// One-sigma position uncertainty from an exactly epoch-matched `COV`
    /// record, in metres, in the satellite's `COV_REF_FRAME`.  `None` when no
    /// epoch-matched `CARTPV` covariance with declared kilometre units exists.
    pub orbit_position_sigma_m: Option<[f64; 3]>,
    /// Epoch string of the matched covariance record.
    pub covariance_epoch_raw: Option<String>,
}

/// All states of one trajectory block.
#[derive(Clone, Debug, PartialEq)]
pub struct SatelliteTrack {
    /// Source path.
    pub source: String,
    /// `META/OBJECT_NAME`, verbatim.
    pub object_name: Option<String>,
    /// `META/OBJECT_DESIGNATOR`, verbatim.
    pub object_designator: Option<String>,
    /// `TRAJ_REF_FRAME`, verbatim.
    pub ref_frame: Option<String>,
    /// Evaluated states.
    pub epochs: Vec<TrackEpoch>,
}

impl SatelliteTrack {
    /// Label used in reports: object name, or the source path if the OCM has
    /// no `OBJECT_NAME`.  A filename is not presented as a satellite identity.
    pub fn label(&self) -> &str {
        self.object_name.as_deref().unwrap_or(&self.source)
    }
}

/// An input that could not be evaluated without guessing.
#[derive(Clone, Debug, PartialEq)]
pub struct UnusableInput {
    /// Source path.
    pub source: String,
    /// Object name if present.
    pub object_name: Option<String>,
    /// Plain-language reason.
    pub reason: String,
}

/// Per-epoch geometry over the loaded satellites.
#[derive(Clone, Debug, PartialEq)]
pub struct EpochGeometry {
    /// Epoch string shared by every satellite included here.
    pub epoch_raw: String,
    /// Derived POSIX nanoseconds.
    pub unix_ns: Option<i128>,
    /// Visible satellite labels.
    pub visible_satellites: Vec<String>,
    /// Number of distinct loaded satellites that have a state at this exact
    /// epoch, whether or not they are above the elevation mask.
    pub satellite_count: usize,
    /// Number of visible satellites from the loaded set.
    pub visible_count: usize,
    /// Rank of the pseudorange `[x, y, z, clock]` design matrix, 0..=4.
    pub design_rank: usize,
    /// `design_rank == 4`.
    pub identifiable_3d: bool,
    /// Theoretical pseudorange GDOP when the rank is four.
    pub gdop: Option<f64>,
    /// Largest one-sigma covariance component among visible satellites, metres.
    pub orbit_sigma_max_m: Option<f64>,
}

/// Theoretical pseudorange geometry summary over the loaded set.
#[derive(Clone, Debug, PartialEq)]
pub struct TheoreticalGeometry {
    /// Textbook minimum for a standalone 3D position plus receiver clock with
    /// pseudoranges.  This is a mathematical requirement, not an achieved
    /// centimetre solution.
    pub pseudorange_3d_clock_min_satellites: u32,
    /// Number of distinct named satellites with a usable trajectory.
    pub loaded_satellites: usize,
    /// Number of UTC instants with any usable named orbit state.
    pub any_object_epochs: usize,
    /// Common epochs of the whole requested set, when input coverage is known.
    pub common_epochs: Option<usize>,
    /// Number of exact UTC instants with at least two distinct loaded
    /// satellites.
    pub multi_satellite_epochs: usize,
    /// Largest visible count at a shared epoch covering the entire requested set.
    pub max_visible_loaded_set: Option<usize>,
    /// Epoch of `max_visible_loaded_set`.
    pub max_visible_epoch: Option<String>,
    /// Best design-matrix rank seen.
    pub best_design_rank: usize,
    /// Number of exact epochs with rank four.
    pub epochs_with_rank_4: usize,
    /// Smallest theoretical GDOP seen at a rank-four epoch.
    pub best_gdop: Option<f64>,
    /// Epoch of `best_gdop`.
    pub best_gdop_epoch: Option<String>,
    /// Largest one-sigma orbit position component from matched covariances.
    pub orbit_sigma_max_m: Option<f64>,
    /// What the theoretical geometry does and does not establish.
    pub note: String,
}

/// Centimetre-level localization assessment.
#[derive(Clone, Debug, PartialEq)]
pub struct CentimeterAssessment {
    /// Always `unavailable` for this dataset.
    pub status: &'static str,
    /// Always `None`: no supported satellite count produces the claim.
    pub min_satellites: Option<u32>,
    /// Observable rank for the centimetre claim. Orbit inputs alone supply zero observations.
    pub rank: Option<usize>,
    /// Whether a 2-D ground fix is identifiable.
    pub identifiable_2d: bool,
    /// Missing observations and models.
    pub missing_inputs: Vec<&'static str>,
    /// Plain-language reason.
    pub reason: &'static str,
    /// Provenance of the centimetre claim.
    pub provenance: &'static str,
}

/// Assessment of the 250 MS/s capture reception question.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureAssessment {
    /// Capture sampling rate in hertz, from the repository's capture metadata.
    pub sample_rate_hz: u32,
    /// Capture duration in seconds.
    pub duration_s: f64,
    /// Whether multi-satellite simultaneous reception is established.
    pub simultaneous_reception: &'static str,
    /// Missing inputs for an RF reception/link-budget claim.
    pub missing_inputs: Vec<&'static str>,
    /// Plain-language reason.
    pub reason: &'static str,
    /// Provenance of the reception claim.
    pub provenance: &'static str,
}

/// Complete scenario report.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioReport {
    /// Time coverage of the requested files, independent of receiver geometry.
    pub orbit_coverage: OrbitCoverage,
    /// `underdetermined` when geometry exists but localization does not;
    /// `unavailable` when no usable state or no receiver is available.
    pub status: &'static str,
    /// Receiver used for the geometric evaluation.
    pub receiver: Receiver,
    /// Elevation mask.
    pub elevation_mask_deg: f64,
    /// Satellite tracks.
    pub tracks: Vec<SatelliteTrack>,
    /// Inputs that could not be evaluated.
    pub unusable: Vec<UnusableInput>,
    /// Per-epoch geometry in epoch order.
    pub epochs: Vec<EpochGeometry>,
    /// Theoretical pseudorange geometry.
    pub theoretical: TheoreticalGeometry,
    /// Centimetre-level assessment.
    pub centimeter: CentimeterAssessment,
    /// 250 MS/s reception assessment.
    pub capture: CaptureAssessment,
    /// Missing inputs for the localization claim.
    pub missing_inputs: Vec<&'static str>,
    /// Plain-language reason.
    pub reason: &'static str,
    /// Provenance for the geometry.
    pub provenance: &'static str,
}

/// Evaluate all supplied OCM messages against one receiver.
///
/// Only exact, printed OCM epochs are used.  No state is interpolated or
/// propagated.
pub fn evaluate(
    inputs: &[OcmInput],
    receiver: Receiver,
    options: ScenarioOptions,
) -> Result<ScenarioReport> {
    if !options.elevation_mask_deg.is_finite()
        || !(0.0..=90.0).contains(&options.elevation_mask_deg)
    {
        return Err(Error::Scenario {
            reason: format!(
                "elevation mask {} is not in 0..=90 degrees",
                options.elevation_mask_deg
            ),
        });
    }

    let coverage = orbit_coverage(inputs)?;
    let receiver_ecef = receiver.ecef_m();
    let mut tracks = Vec::new();
    let mut unusable = Vec::new();

    for input in inputs {
        let object_name = input.ocm.object_name().map(str::to_string);
        let object_designator = input.ocm.object_designator().map(str::to_string);

        if object_name.as_deref().map_or(true, |s| s.trim().is_empty()) {
            unusable.push(UnusableInput {
                source: input.source.clone(),
                object_name,
                reason: "OBJECT_NAME is missing. A file path cannot identify a satellite.".into(),
            });
            continue;
        }
        for trajectory in &input.ocm.trajectories {
            if let Some(reason) = trajectory_issue(&input.ocm, trajectory) {
                unusable.push(UnusableInput {
                    source: input.source.clone(),
                    object_name: object_name.clone(),
                    reason: reason.into(),
                });
                continue;
            }

            let covariance = covariance_index(&input.ocm, trajectory.ref_frame.as_deref())?;
            let mut epochs = Vec::with_capacity(trajectory.states.len());
            for state in &trajectory.states {
                let (Some(position_km), Some(velocity_km_s)) =
                    (state.position_km, state.velocity_km_s)
                else {
                    continue;
                };
                let position_ecef_m = [
                    position_km[0] * 1000.0,
                    position_km[1] * 1000.0,
                    position_km[2] * 1000.0,
                ];
                let velocity_ecef_m_s = [
                    velocity_km_s[0] * 1000.0,
                    velocity_km_s[1] * 1000.0,
                    velocity_km_s[2] * 1000.0,
                ];
                let enu = geodesy::local_enu(receiver_ecef, position_ecef_m);
                let azimuth_deg = enu.azimuth_deg(receiver_ecef);
                let covariance_epoch = covariance.get(state.epoch.canonical_utc.as_str()).copied();
                let orbit_position_sigma_m = covariance_epoch
                    .and_then(|epoch| epoch.matrix)
                    .map(|m| [m[0][0], m[1][1], m[2][2]])
                    .filter(|variances| variances.iter().all(|v| v.is_finite() && *v >= 0.0))
                    .map(|variances| variances.map(|v| v.sqrt() * 1000.0));
                epochs.push(TrackEpoch {
                    epoch_raw: state.epoch.raw.clone(),
                    unix_ns: state.epoch.unix_ns,
                    et_seconds: state.epoch.et_seconds,
                    position_ecef_m,
                    velocity_ecef_m_s,
                    elevation_deg: enu.elevation_deg,
                    azimuth_deg,
                    range_m: enu.range_m,
                    range_rate_m_s: range_rate(position_ecef_m, velocity_ecef_m_s, receiver_ecef)
                        .ok_or_else(|| Error::Scenario { reason: format!("{} at {}: range rate needs a finite velocity and a nonzero line of sight", input.source, state.epoch.raw) })?,
                    visible: enu.elevation_deg >= options.elevation_mask_deg,
                    orbit_position_sigma_m,
                    covariance_epoch_raw: covariance_epoch.map(|epoch| epoch.epoch.raw.clone()),
                });
            }

            if epochs.is_empty() {
                unusable.push(UnusableInput {
                    source: input.source.clone(),
                    object_name: object_name.clone(),
                    reason: "no CARTPV state with position, velocity, and declared units"
                        .to_string(),
                });
                continue;
            }
            tracks.push(SatelliteTrack {
                source: input.source.clone(),
                object_name: object_name.clone(),
                object_designator: object_designator.clone(),
                ref_frame: trajectory.ref_frame.clone(),
                epochs,
            });
        }
    }

    let epochs = group_epochs(&tracks, receiver_ecef)?;
    let any_object_epochs = coverage.any_object_epochs;
    let common_epochs = coverage.common_epochs;
    let mut max_visible_loaded_set = None;
    let mut max_visible_epoch = None;
    let mut best_design_rank = 0;
    let mut epochs_with_rank_4 = 0;
    let mut best_gdop: Option<f64> = None;
    let mut best_gdop_epoch = None;
    let mut multi_satellite_epochs = 0;
    let mut orbit_sigma_max_m: Option<f64> = None;

    let loaded_satellites = tracks
        .iter()
        .filter_map(|t| t.object_name.as_deref())
        .collect::<HashSet<_>>()
        .len();
    for epoch in &epochs {
        if common_epochs.is_some()
            && epoch.satellite_count == coverage.object_names.len()
            && max_visible_loaded_set.map_or(true, |v| epoch.visible_count > v)
        {
            max_visible_loaded_set = Some(epoch.visible_count);
            max_visible_epoch = Some(epoch.epoch_raw.clone());
        }
        if epoch.satellite_count >= 2 {
            multi_satellite_epochs += 1;
        }
        best_design_rank = best_design_rank.max(epoch.design_rank);
        if epoch.design_rank == 4 {
            epochs_with_rank_4 += 1;
        }
        if let Some(gdop) = epoch.gdop {
            if best_gdop.map_or(true, |best| gdop < best) {
                best_gdop = Some(gdop);
                best_gdop_epoch = Some(epoch.epoch_raw.clone());
            }
        }
        if let Some(sigma) = epoch.orbit_sigma_max_m {
            orbit_sigma_max_m = Some(orbit_sigma_max_m.map_or(sigma, |best| best.max(sigma)));
        }
    }

    let status = if tracks.is_empty() {
        "unavailable"
    } else {
        "underdetermined"
    };

    let mut missing_inputs = vec![
        "carrier_phase_observations",
        "integer_ambiguities",
        "receiver_clock_and_absolute_toa",
        "precise_satellite_clock_offsets",
        "precise_orbit_ephemeris_better_than_1e-2_m",
        "ionosphere_and_troposphere_corrections",
        "multi_satellite_measurements_at_a_common_epoch",
    ];
    if epochs.is_empty() {
        missing_inputs.push("usable_ocm_states");
    }

    Ok(ScenarioReport {
        orbit_coverage: coverage,
        status,
        receiver,
        elevation_mask_deg: options.elevation_mask_deg,
        tracks,
        unusable,
        epochs,
        theoretical: TheoreticalGeometry {
            pseudorange_3d_clock_min_satellites: 4,
            loaded_satellites,
            any_object_epochs,
            common_epochs,
            multi_satellite_epochs,
            max_visible_loaded_set,
            max_visible_epoch,
            best_design_rank,
            epochs_with_rank_4,
            best_gdop,
            best_gdop_epoch,
            orbit_sigma_max_m,
            note: "Rank and GDOP are geometric properties of a hypothetical pseudorange [x,y,z,clock] design matrix for the loaded OCM satellites. They are not a position fix and do not include carrier phase, ambiguities, clocks, atmosphere, or orbit error."
                .to_string(),
        },
        centimeter: CentimeterAssessment {
            status: "unavailable",
            min_satellites: None,
            rank: Some(0),
            identifiable_2d: false,
            missing_inputs: missing_inputs.clone(),
            reason: "No supported number of satellites yields centimetre-level localization from this input: OCM inputs provide no synchronized receiver observations, carrier-phase ambiguities or calibrated clock solution.",
            provenance: "unavailable",
        },
        capture: CaptureAssessment {
            sample_rate_hz: crate::iq::SAMPLE_RATE_HZ,
            duration_s: crate::iq::DURATION_SECONDS,
            simultaneous_reception: "unavailable",
            missing_inputs: vec![
                "receiver_rf_chain_and_antenna_pattern",
                "satellite_channel_and_beam_plan",
                "link_budget_and_snr",
                "absolute_receiver_time_and_satellite_association",
                "capture_epoch_matching_the_ocm_epoch",
            ],
            reason: "The OCM contains orbits, not RF channel assignments, EIRP, antenna patterns, or receiver hardware. Geometric visibility is not proof that a 250 MS/s capture can be demodulated.",
            provenance: "unavailable",
        },
        missing_inputs,
        reason: "The report gives geometric visibility and theoretical pseudorange rank for the loaded OCM satellites at exactly printed epochs. It is not a receiver fix and does not support a centimetre-level claim.",
        provenance: "derived",
    })
}

pub(crate) fn trajectory_issue(ocm: &Ocm, t: &Trajectory) -> Option<&'static str> {
    if ocm.time_system() != Some("UTC")
        || t.ref_frame.as_deref() != Some("ITRF2000")
        || t.center_name.as_deref() != Some("EARTH")
    {
        Some("geometry requires UTC and an EARTH-centred ITRF2000 trajectory with declared TRAJ_UNITS")
    } else if t.trajectory_type.as_deref() != Some("CARTPV") {
        Some("geometry requires TRAJ_TYPE CARTPV")
    } else if !trajectory_units_are_km(t.units.as_deref()) {
        Some("TRAJ_UNITS is missing or not [km,km,km,km/s,km/s,km/s]")
    } else {
        None
    }
}

/// Whether all six Cartesian OCM trajectory units declare km and km/s.
pub fn trajectory_units_are_km(units: Option<&[String]>) -> bool {
    units.is_some_and(|units| {
        units.len() == 6
            && units[0] == "km"
            && units[1] == "km"
            && units[2] == "km"
            && units[3] == "km/s"
            && units[4] == "km/s"
            && units[5] == "km/s"
    })
}

fn covariance_index<'a>(
    ocm: &'a Ocm,
    trajectory_frame: Option<&str>,
) -> Result<HashMap<&'a str, &'a CovarianceEpoch>> {
    let mut index = HashMap::new();
    for covariance in &ocm.covariances {
        if covariance.covariance_type.as_deref() != Some("CARTPV") {
            continue;
        }
        if !matches!(covariance.ordering.as_deref(), Some("LTM" | "UTM" | "FULL")) {
            continue;
        }
        if covariance.ref_frame.as_deref() != trajectory_frame {
            continue;
        }
        if !covariance_units_are_km(covariance) {
            continue;
        }
        for epoch in &covariance.epochs {
            if epoch.matrix.is_some() {
                let key = epoch.epoch.canonical_utc.as_str();
                if let Some(previous) = index.insert(key, epoch) {
                    if previous.matrix != epoch.matrix {
                        return Err(Error::Scenario {
                            reason: format!("conflicting OCM covariance matrices at {key}"),
                        });
                    }
                }
            }
        }
    }
    Ok(index)
}

fn covariance_units_are_km(covariance: &Covariance) -> bool {
    covariance.units.as_ref().is_some_and(|units| {
        units.len() == 6 && units[0] == "km" && units[1] == "km" && units[2] == "km"
    })
}

type EpochGroup<'a> = (&'a str, Option<i128>, &'a TrackEpoch);

fn group_epochs(tracks: &[SatelliteTrack], receiver_ecef: [f64; 3]) -> Result<Vec<EpochGeometry>> {
    let mut groups: BTreeMap<String, Vec<EpochGroup<'_>>> = BTreeMap::new();
    for track in tracks {
        for epoch in &track.epochs {
            groups
                .entry(Epoch::parse_utc(&epoch.epoch_raw)?.canonical_utc)
                .or_default()
                .push((track.label(), epoch.unix_ns, epoch));
        }
    }

    let mut result = Vec::with_capacity(groups.len());
    for entries in groups.into_values() {
        let mut present = HashSet::new();
        let mut visible: Vec<(&str, &TrackEpoch)> = Vec::new();
        let mut orbit_sigma_max_m: Option<f64> = None;
        for (label, _, epoch) in &entries {
            let first = present.insert(*label);
            if let Some(sigma) = epoch.orbit_position_sigma_m {
                let max = sigma[0].max(sigma[1]).max(sigma[2]);
                orbit_sigma_max_m = Some(orbit_sigma_max_m.map_or(max, |best| best.max(max)));
            }
            if first && epoch.visible {
                visible.push((*label, *epoch));
            }
        }
        visible.sort_by(|left, right| left.0.cmp(right.0));

        let rows = design_rows(&visible, receiver_ecef);
        let design_rank = design_rank(&rows);
        let gdop = if design_rank == 4 {
            gdop_from_rows(&rows)
        } else {
            None
        };
        result.push(EpochGeometry {
            epoch_raw: entries[0].2.epoch_raw.clone(),
            unix_ns: entries.first().and_then(|entry| entry.1),
            visible_satellites: visible
                .iter()
                .map(|(label, _)| (*label).to_string())
                .collect(),
            satellite_count: present.len(),
            visible_count: visible.len(),
            design_rank,
            identifiable_3d: design_rank == 4,
            gdop,
            orbit_sigma_max_m,
        });
    }
    Ok(result)
}

fn design_rows(visible: &[(&str, &TrackEpoch)], receiver_ecef: [f64; 3]) -> Vec<[f64; 4]> {
    let mut rows = Vec::with_capacity(visible.len());
    for (_, epoch) in visible {
        let delta = [
            epoch.position_ecef_m[0] - receiver_ecef[0],
            epoch.position_ecef_m[1] - receiver_ecef[1],
            epoch.position_ecef_m[2] - receiver_ecef[2],
        ];
        let range = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        if range <= 0.0 {
            continue;
        }
        rows.push([-delta[0] / range, -delta[1] / range, -delta[2] / range, 1.0]);
    }
    rows
}

fn design_rank(rows: &[[f64; 4]]) -> usize {
    let mut matrix = rows.to_vec();
    let mut rank = 0;
    for column in 0..4 {
        let Some(pivot) = (rank..matrix.len()).max_by(|left, right| {
            matrix[*left][column]
                .abs()
                .partial_cmp(&matrix[*right][column].abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        }) else {
            break;
        };
        if matrix[pivot][column].abs() < 1.0e-9 {
            continue;
        }
        matrix.swap(rank, pivot);
        let pivot_value = matrix[rank][column];
        for value in &mut matrix[rank][column..] {
            *value /= pivot_value;
        }
        for row in 0..matrix.len() {
            if row == rank {
                continue;
            }
            let factor = matrix[row][column];
            if factor != 0.0 {
                for index in column..4 {
                    matrix[row][index] -= factor * matrix[rank][index];
                }
            }
        }
        rank += 1;
        if rank == 4 {
            break;
        }
    }
    rank
}

fn gdop_from_rows(rows: &[[f64; 4]]) -> Option<f64> {
    let mut normal = [[0.0_f64; 4]; 4];
    for row in rows {
        for i in 0..4 {
            for j in 0..4 {
                normal[i][j] += row[i] * row[j];
            }
        }
    }
    let inverse = invert_4x4(normal)?;
    let trace = inverse[0][0] + inverse[1][1] + inverse[2][2] + inverse[3][3];
    if trace.is_finite() && trace > 0.0 {
        Some(trace.sqrt())
    } else {
        None
    }
}

fn invert_4x4(matrix: [[f64; 4]; 4]) -> Option<[[f64; 4]; 4]> {
    let mut augmented = [[0.0_f64; 8]; 4];
    for row in 0..4 {
        for column in 0..4 {
            augmented[row][column] = matrix[row][column];
        }
        augmented[row][4 + row] = 1.0;
    }
    for column in 0..4 {
        let pivot = (column..4).max_by(|left, right| {
            augmented[*left][column]
                .abs()
                .partial_cmp(&augmented[*right][column].abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if augmented[pivot][column].abs() < 1.0e-12 {
            return None;
        }
        augmented.swap(column, pivot);
        let pivot_value = augmented[column][column];
        for value in &mut augmented[column][column..] {
            *value /= pivot_value;
        }
        for row in 0..4 {
            if row == column {
                continue;
            }
            let factor = augmented[row][column];
            if factor != 0.0 {
                for index in column..8 {
                    augmented[row][index] -= factor * augmented[column][index];
                }
            }
        }
    }
    let mut inverse = [[0.0_f64; 4]; 4];
    for row in 0..4 {
        for column in 0..4 {
            inverse[row][column] = augmented[row][4 + column];
        }
    }
    Some(inverse)
}
