//! Passive receiver geometry at explicitly supplied aircraft poses. All joins
//! use UTC instants printed in both inputs. No attitude or orbit is propagated.
mod comparison;
mod uncertainty;
pub use uncertainty::position_ellipsoid_basis;

use std::collections::{BTreeMap, BTreeSet};
use uncertainty::PoseUncertainty;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ephemeris::ocm::{Epoch, StateVector};
use crate::geodesy;
use crate::scenario::{orbit_coverage, trajectory_issue, OcmInput};
use crate::{Error, Result};

use super::DOWNLINK_BAND_HZ;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PoseSource {
    Telemetry,
    StructuralFem,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flight {
    pub schema: String,
    pub source: String,
    pub source_kind: PoseSource,
    pub frame: String,
    pub receiver_id: Option<String>,
    pub clock_id: Option<String>,
    /// Identifiers of the physical frames and their axis conventions.
    pub body_frame_id: Option<String>,
    pub antenna_frame_id: Option<String>,
    /// Optional origin identity when datasets use different antenna axis conventions.
    pub antenna_phase_centre_id: Option<String>,
    pub samples: Vec<Pose>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub utc: String,
    pub receiver_tick: Option<u64>,
    pub antenna_position_ecef_m: Option<[f64; 3]>,
    pub antenna_velocity_ecef_m_s: Option<[f64; 3]>,
    pub position_covariance_ecef_m2: Option<[[f64; 3]; 3]>,
    pub body_from_ecef_wxyz: Option<[f64; 4]>,
    pub antenna_from_body_wxyz: Option<[f64; 4]>,
    /// Covariance of the combined small rotation error, resolved in antenna axes.
    pub attitude_covariance_antenna_rad2: Option<[[f64; 3]; 3]>,
    /// Rows are ECEF position errors, columns are active rotation errors in antenna axes.
    pub position_attitude_cross_covariance_m_rad: Option<[[f64; 3]; 3]>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternSource {
    Calibration,
    ElectromagneticFem,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Antenna {
    pub schema: String,
    pub source: String,
    pub source_kind: PatternSource,
    pub receiver_threshold_dbm: Option<f64>,
    pub receiver_threshold_source: Option<String>,
    #[serde(default)]
    pub cells: Vec<GainCell>,
    #[serde(default)]
    pub links: Vec<Link>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GainCell {
    /// Optional UTC scope of this directional solution.
    pub utc: Option<String>,
    pub frequency_hz: u64,
    pub azimuth_deg: [f64; 2],
    pub elevation_deg: [f64; 2],
    pub gain_bounds_dbi: [f64; 2],
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkProvenance {
    Measured,
    Derived,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub utc: String,
    pub object_name: String,
    pub frequency_hz: u64,
    pub source: String,
    pub provenance: LinkProvenance,
    pub eirp_towards_receiver_dbm: Option<f64>,
    pub additional_loss_db: Option<f64>,
}

fn invalid(reason: &str) -> Error {
    Error::Scenario {
        reason: reason.into(),
    }
}

/// Canonical UTC spelling preserves leap-second labels and all encoded digits.
pub(crate) fn time_key(s: &str) -> Result<String> {
    Ok(Epoch::parse_utc(s)?.canonical_utc)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let norm = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    let [w, x, y, z] = q.map(|v| v / norm);
    let cross = [
        y * v[2] - z * v[1],
        z * v[0] - x * v[2],
        x * v[1] - y * v[0],
    ];
    [
        v[0] + 2.0 * (w * cross[0] + y * cross[2] - z * cross[1]),
        v[1] + 2.0 * (w * cross[1] + z * cross[0] - x * cross[2]),
        v[2] + 2.0 * (w * cross[2] + x * cross[1] - y * cross[0]),
    ]
}

fn ordered(v: [f64; 2], bounds: [f64; 2]) -> bool {
    v[0] >= bounds[0] && v[0] < v[1] && v[1] <= bounds[1]
}

impl Antenna {
    fn link_index(&self) -> Result<BTreeMap<(String, &str), &Link>> {
        if self.schema != "leopnt-antenna/v1" || self.source.trim().is_empty() {
            return Err(invalid(
                "antenna input requires a source and schema leopnt-antenna/v1",
            ));
        }
        let band = DOWNLINK_BAND_HZ[0]..=DOWNLINK_BAND_HZ[1];
        if self.receiver_threshold_dbm.is_some_and(|v| {
            !v.is_finite()
                || self
                    .receiver_threshold_source
                    .as_deref()
                    .map_or(true, |s| s.trim().is_empty())
        }) {
            return Err(invalid(
                "receiver sensitivity requires a finite value and a calibration source",
            ));
        }
        for cell in &self.cells {
            if !band.contains(&cell.frequency_hz)
                || !ordered(cell.azimuth_deg, [0.0, 360.0])
                || !ordered(cell.elevation_deg, [-90.0, 90.0])
                || !cell.gain_bounds_dbi.iter().all(|v| v.is_finite())
                || cell.gain_bounds_dbi[0] > cell.gain_bounds_dbi[1]
            {
                return Err(invalid(
                    "invalid antenna cell boundaries, frequency or gain interval",
                ));
            }
        }
        let mut result = BTreeMap::new();
        for link in &self.links {
            if !band.contains(&link.frequency_hz)
                || link
                    .additional_loss_db
                    .is_some_and(|v| !v.is_finite() || v < 0.0)
                || link
                    .eirp_towards_receiver_dbm
                    .is_some_and(|v| !v.is_finite())
                || link.source.trim().is_empty()
                || link.object_name.trim().is_empty()
            {
                return Err(invalid(
                    "invalid frequency, loss or identity for an antenna link",
                ));
            }
            if result
                .insert((time_key(&link.utc)?, link.object_name.as_str()), link)
                .is_some()
            {
                return Err(invalid("ambiguous links at the same epoch and satellite"));
            }
        }
        Ok(result)
    }

    fn gain_cell(
        &self,
        link: &Link,
        dir: [f64; 3],
        cell_epochs: &[Option<String>],
        instant: &str,
    ) -> Option<(&GainCell, f64, f64)> {
        let horizontal = dir[0].hypot(dir[1]);
        let az = dir[1].atan2(dir[0]).to_degrees();
        let el = dir[2].atan2(horizontal).to_degrees();
        let mut cells = self.cells.iter().zip(cell_epochs).filter(|(c, epoch)| {
            epoch.as_deref().map_or(true, |v| v == instant)
                && c.frequency_hz == link.frequency_hz
                && (if horizontal <= f64::EPSILON {
                    c.azimuth_deg == [0.0, 360.0]
                } else {
                    let [lo, hi] = c.azimuth_interval(az);
                    lo <= az && az < hi
                })
                && c.elevation_deg[0] <= el
                && (el < c.elevation_deg[1] || el == 90.0 && c.elevation_deg[1] == 90.0)
        });
        let cell = cells.next()?.0;
        cells.next().is_none().then_some((cell, az, el))
    }
}

impl GainCell {
    // Shift the cell, preserving even very small negative angles at the 360° seam.
    fn azimuth_interval(&self, az: f64) -> [f64; 2] {
        if az < 0.0 {
            self.azimuth_deg.map(|v| v - 360.0)
        } else {
            self.azimuth_deg
        }
    }

    fn contains_one_sigma(&self, az: f64, el: f64, covariance: [[f64; 2]; 2]) -> bool {
        let az_sigma = covariance[0][0].sqrt().to_degrees();
        let el_sigma = covariance[1][1].sqrt().to_degrees();
        let [lo, hi] = self.azimuth_interval(az);
        let az_ok = self.azimuth_deg == [0., 360.] || (az_sigma <= az - lo && az_sigma < hi - az);
        az_ok
            && el_sigma <= el - self.elevation_deg[0]
            && (el_sigma < self.elevation_deg[1] - el
                || (self.elevation_deg[1] == 90. && el_sigma <= 90. - el))
    }

    fn power_bounds(&self, link: &Link, range: f64) -> Option<[f64; 2]> {
        let loss = 20.0
            * (4.0 * std::f64::consts::PI * range * link.frequency_hz as f64
                / crate::doppler::SPEED_OF_LIGHT_M_S)
                .log10();
        let eirp = link.eirp_towards_receiver_dbm?;
        let additional_loss = link.additional_loss_db?;
        let power = self
            .gain_bounds_dbi
            .map(|g| eirp + g - loss - additional_loss);
        power.iter().all(|v| v.is_finite()).then_some(power)
    }
}

/// Evaluate a nominal pose and propagate the supplied receiver covariance to
/// line-of-sight range. Gain bounds and receiver sensitivity are conditional
/// model inputs. They cannot establish a decoded RF observation.
pub fn evaluate(
    inputs: &[OcmInput],
    flight: &Flight,
    antenna: Option<&Antenna>,
    mask_deg: f64,
) -> Result<Value> {
    evaluate_inputs(inputs, Some(flight), antenna, mask_deg)
}

type PoseIndex<'a> = BTreeMap<String, (&'a Pose, PoseUncertainty)>;

fn index_poses(flight: Option<&Flight>) -> Result<PoseIndex<'_>> {
    if flight.is_some_and(|f| {
        f.schema != "leopnt-flight/v1" || f.frame != "ITRF2000" || f.source.trim().is_empty()
    }) {
        return Err(invalid(
            "flight telemetry requires a source, leopnt-flight/v1 and ITRF2000",
        ));
    }
    let mut poses = BTreeMap::new();
    let mut receiver_ticks = BTreeSet::new();
    for pose in flight.into_iter().flat_map(|f| &f.samples) {
        if pose
            .receiver_tick
            .is_some_and(|tick| !receiver_ticks.insert(tick))
        {
            return Err(invalid(
                "multiple flight epochs declare the same receiver tick",
            ));
        }
        for q in [pose.body_from_ecef_wxyz, pose.antenna_from_body_wxyz]
            .into_iter()
            .flatten()
        {
            if !q.iter().all(|v| v.is_finite())
                || (q.iter().map(|v| v * v).sum::<f64>() - 1.0).abs() > 1e-8
            {
                return Err(invalid(
                    "attitude and mount rotations require unit quaternions",
                ));
            }
        }
        if [pose.antenna_position_ecef_m, pose.antenna_velocity_ecef_m_s]
            .into_iter()
            .flatten()
            .flatten()
            .any(|v| !v.is_finite())
            || pose.antenna_position_ecef_m == Some([0.0; 3])
        {
            return Err(invalid("invalid antenna phase centre or velocity"));
        }
        if poses
            .insert(
                time_key(&pose.utc)?,
                (pose, PoseUncertainty::from_pose(pose)?),
            )
            .is_some()
        {
            return Err(invalid("duplicate flight epoch"));
        }
    }
    Ok(poses)
}

/// Evaluate the available sources without manufacturing a pose or its provenance.
pub fn evaluate_inputs(
    inputs: &[OcmInput],
    flight: Option<&Flight>,
    antenna: Option<&Antenna>,
    mask_deg: f64,
) -> Result<Value> {
    evaluate_with_reference(inputs, flight, antenna, mask_deg, None)
}

/// Optionally compare structural FEM poses with an explicitly supplied telemetry reference.
pub fn evaluate_with_reference(
    inputs: &[OcmInput],
    flight: Option<&Flight>,
    antenna: Option<&Antenna>,
    mask_deg: f64,
    reference: Option<&Flight>,
) -> Result<Value> {
    if !(0.0..=90.0).contains(&mask_deg) {
        return Err(invalid(
            "elevation mask must be finite and in 0..=90 degrees",
        ));
    }
    let coverage = orbit_coverage(inputs)?;
    let links = antenna
        .map(Antenna::link_index)
        .transpose()?
        .unwrap_or_default();
    let cell_epochs: Vec<_> = antenna
        .into_iter()
        .flat_map(|a| &a.cells)
        .map(|c| c.utc.as_deref().map(time_key).transpose())
        .collect::<Result<_>>()?;
    let poses = index_poses(flight)?;
    let comparison = reference
        .map(|r| comparison::evaluate(flight, &poses, r))
        .transpose()?;
    let mut states: BTreeMap<String, BTreeMap<&str, &StateVector>> = BTreeMap::new();
    let names = &coverage.object_names;
    if !poses.is_empty() {
        for input in inputs {
            let name = input
                .ocm
                .object_name()
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| invalid("each flight OCM requires a recorded OBJECT_NAME"))?;
            for t in &input.ocm.trajectories {
                if let Some(reason) = trajectory_issue(&input.ocm, t) {
                    return Err(invalid(reason));
                }
                for s in &t.states {
                    let key = &s.epoch.canonical_utc;
                    if poses.contains_key(key) {
                        states.entry(key.clone()).or_default().insert(name, s);
                    }
                }
            }
        }
    }
    let mut geometry_available = false;
    let mut epochs = Vec::new();
    for (key, (pose, uncertainty)) in poses {
        let mut sats = Vec::new();
        let mut visible = 0usize;
        let mut detectable = 0usize;
        let mut evaluated_links = 0usize;
        let mut missing = BTreeSet::new();
        if pose.antenna_position_ecef_m.is_none() {
            missing.insert("antenna_position_ecef_m");
        }
        if pose.body_from_ecef_wxyz.is_none() {
            missing.insert("body_from_ecef_wxyz");
        }
        if pose.antenna_from_body_wxyz.is_none() {
            missing.insert("antenna_from_body_wxyz");
        }
        if pose.antenna_velocity_ecef_m_s.is_none() {
            missing.insert("antenna_velocity_ecef_m_s");
        }
        if pose.attitude_covariance_antenna_rad2.is_none() {
            missing.insert("attitude_covariance_antenna_rad2");
        }
        if pose.position_attitude_cross_covariance_m_rad.is_none() && !uncertainty.cross_forced_zero
        {
            missing.insert("position_attitude_cross_covariance_m_rad");
        }
        if pose.position_covariance_ecef_m2.is_none() {
            missing.insert("position_covariance_ecef_m2");
        }
        if let Some(rx) = pose.antenna_position_ecef_m {
            for (&name, state) in states.get(&key).into_iter().flatten() {
                let Some(sat) = state.position_km else {
                    continue;
                };
                let sat = sat.map(|v| v * 1000.0);
                let enu = geodesy::local_enu(rx, sat);
                if !enu.range_m.is_finite() || enu.range_m == 0.0 {
                    return Err(invalid("undefined satellite line of sight"));
                }
                let los: [f64; 3] = std::array::from_fn(|i| (sat[i] - rx[i]) / enu.range_m);
                let direction = pose
                    .body_from_ecef_wxyz
                    .zip(pose.antenna_from_body_wxyz)
                    .map(|(body, mount)| rotate(mount, rotate(body, los)));
                let pointing = uncertainty.pointing(pose, los, enu.range_m);
                let range_sigma = uncertainty.range_sigma(los);
                let rate = pose
                    .antenna_velocity_ecef_m_s
                    .zip(state.velocity_km_s)
                    .map(|(v, w)| dot(los, std::array::from_fn(|i| w[i] * 1000.0 - v[i])));
                let above = enu.elevation_deg >= mask_deg;
                let azimuth = enu.azimuth_deg(rx);
                visible += usize::from(above);
                let link = links.get(&(key.clone(), name));
                let cell = antenna
                    .zip(link)
                    .zip(direction)
                    .and_then(|((a, l), d)| a.gain_cell(l, d, &cell_epochs, &key));
                let cell_contains_sigma = cell
                    .zip(pointing.az_el_rad2)
                    .map(|((c, az, el), cov)| c.contains_one_sigma(az, el, cov));
                let power = cell
                    .zip(link)
                    .and_then(|((c, _, _), l)| c.power_bounds(l, enu.range_m));
                let threshold = antenna.and_then(|a| a.receiver_threshold_dbm);
                let passes = if !above {
                    Some(false)
                } else {
                    power.zip(threshold).and_then(|(p, t)| {
                        if p[0] >= t {
                            Some(true)
                        } else if p[1] < t {
                            Some(false)
                        } else {
                            None
                        }
                    })
                };
                evaluated_links += usize::from(passes.is_some());
                detectable += usize::from(passes == Some(true));
                if above && passes.is_none() {
                    missing.insert("unambiguous_directional_gain_link_budget_and_sensitivity");
                }
                sats.push(json!({
                    "object_name": name,
                    "ocm_utc": state.epoch.raw,
                    "position_ecef_m": sat,
                    "range_m": enu.range_m,
                    "range_rate_m_s": rate,
                    "rx_position_range_sigma_m": range_sigma,
                    "elevation_deg": enu.elevation_deg,
                    "azimuth_deg": azimuth,
                    "azimuth_reason": azimuth.is_none().then_some(if rx[0] == 0.0 && rx[1] == 0.0 {
                        "Geographic north is undefined at a pole."
                    } else {
                        "The sightline has no resolvable horizontal projection."
                    }),
                    "above_mask": above,
                    "los_antenna_xyz": direction,
                    "los_cov_from_rx_position": pointing.position,
                    "los_cov_from_attitude": pointing.attitude,
                    "los_cov_from_receiver_pose": pointing.joint,
                    "pointing_az_el_cov_rad2": pointing.az_el_rad2,
                    "nominal_gain_cell_contains_linearized_1sigma": cell_contains_sigma,
                    "pointing_reason": match (pointing.joint, pointing.az_el_rad2, cell) {
                        (None,_,_) => "Combined pointing uncertainty requires rotations, both marginal covariances, known cross covariance and a representable projection.",
                        (_,None,_) => "The local azimuth/elevation chart is singular or its covariance is not representable.",
                        (_,_,None) => "A unique antenna gain cell is unavailable for this epoch, direction and frequency.",
                        _ => "First-order receiver pose covariance at the nominal orbit. Cell containment uses the coordinate extrema of the unit covariance ellipse."
                    },
                    "frequency_hz": link.map(|l| l.frequency_hz),
                    "link_source": link.map(|l| &l.source),
                    "link_input_provenance": link.map(|l| &l.provenance),
                    "received_power_bounds_dbm": power,
                    "passes_nominal_link_model": passes,
                    "provenance": "derived"
                }));
            }
        }
        let complete = !names.is_empty() && sats.len() == names.len();
        if !complete {
            missing.insert("paired_aircraft_and_ocm_states_for_loaded_set");
        }
        geometry_available |= !sats.is_empty();
        epochs.push(json!({
            "utc": pose.utc,
            "receiver_tick": pose.receiver_tick,
            "actual_simultaneously_received_count": null,
            "actual_in_band_simultaneously_received_count": null,
            "reception_provenance": "unavailable",
            "reception_reason": "No hardware channel snapshot supplied.",
            "receiver_clock_join_status": "no_log",
            "antenna_position_ecef_m": pose.antenna_position_ecef_m,
            "body_from_ecef_wxyz": pose.body_from_ecef_wxyz,
            "antenna_from_body_wxyz": pose.antenna_from_body_wxyz,
            "antenna_velocity_ecef_m_s": pose.antenna_velocity_ecef_m_s,
            "position_covariance_ecef_m2": pose.position_covariance_ecef_m2,
            "attitude_covariance_antenna_rad2": pose.attitude_covariance_antenna_rad2,
            "position_attitude_cross_covariance_m_rad": pose.position_attitude_cross_covariance_m_rad,
            "cross_covariance_basis": if uncertainty.cross_forced_zero { "derived_zero_from_zero_marginal" }
                else if pose.position_attitude_cross_covariance_m_rad.is_some() { "supplied" } else { "unavailable" },
            "satellites": sats,
            "geometrically_visible_loaded_count": complete.then_some(visible),
            "nominal_link_eligible_loaded_count": (complete && evaluated_links == names.len()).then_some(detectable),
            "missing_inputs": missing
        }));
    }
    let pose_fields = match flight
        .filter(|f| !f.samples.is_empty())
        .map(|f| &f.source_kind)
    {
        Some(PoseSource::Telemetry) => "measured",
        Some(PoseSource::StructuralFem) => "derived",
        None => "unavailable",
    };
    let mut report = json!({
        "schema": "leopnt-flight-report/v1",
        "geometry_status": if geometry_available { "available" } else { "unavailable" },
        "geometry_reason": if geometry_available {
            "See each epoch for loaded-set coverage."
        } else if flight.is_none() {
            "No aircraft telemetry or structural FEM pose file was supplied."
        } else if flight.is_some_and(|f| f.samples.is_empty()) {
            "The supplied aircraft pose file contains no samples."
        } else {
            "No aircraft antenna position was paired with a named OCM state."
        },
        "field_provenance": {
            "pose_and_covariance": pose_fields,
            "receiver_tick": if flight.is_some_and(|f| f.samples.iter().any(|p| p.receiver_tick.is_some())) {"measured"} else {"unavailable"},
            "frequency_hz": "see link_input_provenance",
            "ocm_identity_and_epoch": "decoded",
            "position_ecef_m": "derived",
            "range_m": "derived",
            "range_rate_m_s": "derived",
            "rx_position_range_sigma_m": "derived",
            "elevation_deg": "derived",
            "azimuth_deg": "derived",
            "los_antenna_xyz": "derived",
            "los_cov_from_rx_position": "derived",
            "los_cov_from_attitude": "derived",
            "los_cov_from_receiver_pose": "derived",
            "pointing_az_el_cov_rad2": "derived",
            "nominal_gain_cell_contains_linearized_1sigma": "derived",
            "received_power_bounds_dbm": "derived",
            "geometrically_visible_loaded_count": "derived",
            "nominal_link_eligible_loaded_count": "derived",
            "actual_simultaneously_received_count": "unavailable",
            "actual_in_band_simultaneously_received_count": "unavailable",
            "fitted_nuisance": []
        },
        "flight_source": flight.map(|f| &f.source),
        "receiver_id": flight.and_then(|f| f.receiver_id.as_deref()),
        "clock_id": flight.and_then(|f| f.clock_id.as_deref()),
        "body_frame_id": flight.and_then(|f| f.body_frame_id.as_deref()),
        "antenna_frame_id": flight.and_then(|f| f.antenna_frame_id.as_deref()),
        "antenna_phase_centre_id": flight.and_then(|f| f.antenna_phase_centre_id.as_deref()),
        "pose_source_kind": flight.map(|f| &f.source_kind),
        "threshold_source": antenna.and_then(|a| a.receiver_threshold_source.as_deref()),
        "antenna_source": antenna.map(|a| &a.source),
        "antenna_source_kind": antenna.map(|a| &a.source_kind),
        "ocm_sources": inputs.iter().map(|i| &i.source).collect::<Vec<_>>(),
        "loaded_objects": names,
        "orbit_coverage": coverage,
        "configured_downlink_band_hz": DOWNLINK_BAND_HZ,
        "band_source": "user_supplied",
        "elevation_mask_deg": mask_deg,
        "epochs": epochs,
        "actual_simultaneously_received_count": null,
        "actual_in_band_simultaneously_received_count": null,
        "reception_reason": "Synchronized receiver observations and channel associations are required.",
        "localization": {
            "status": "unavailable",
            "rank": 0,
            "identifiable_2d": false,
            "position": null,
            "condition_number": null,
            "uncertainty": {"axes": []},
            "missing_inputs": ["receiver_observables", "clock_state", "measurement_covariance"],
            "reason": "Input poses condition the geometry. No navigation observations were supplied.",
            "provenance": "unavailable"
        }
    });
    if let Some(comparison) = comparison {
        report["pose_comparison"] = comparison;
    }
    Ok(report)
}
