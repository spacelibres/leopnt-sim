//! Single-epoch code positioning with receiver-clock parameters per constellation.
mod atmosphere_comparison;
pub(crate) mod carrier_smoothing;
mod code_quality;
mod code_weights;
mod doppler_atmosphere;
mod dual_frequency;
pub(super) mod ionosphere;
mod navigation_receipts;
mod rinex_origin;
mod solution_separation;
mod tdcp;
mod validation;
mod velocity;
mod velocity_handoff;

use super::{
    checked_ecef, observations, orbit, propagation, rinex, rtk_reference, scale, Vector, C,
};
use crate::{
    geodesy::{ecef_to_geodetic, geodetic_to_ecef, local_enu, Geodetic, WGS84_MEAN_RADIUS_M},
    navigation::{
        stationary::{fit_code_epoch, CodeEpochFit},
        RangeObservation,
    },
    simulation::atmosphere::{SlantDelay, SlantMapping, Weather},
    simulation::{
        numerics::{norm, sub},
        rinex_observations::RinexObservations,
    },
};
use dual_frequency::GroupDelay;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// Publication policy for this unweighted single-frequency baseline.
const MAX_GEOMETRY_DOP: f64 = 20.0;
const INSUFFICIENT_ELEVATION_GEOMETRY: &str = "sufficient_code_geometry_above_minimum_elevation";
const MISSING_NAVIGATION_RECEPTION_EPOCH: &str = "缺少核对星历收件截止时间所需的 RINEX 接收时标";

#[derive(Deserialize, Serialize)]
pub(in crate::simulation) struct Request {
    #[serde(skip_serializing)]
    observation: String,
    #[serde(skip_serializing)]
    original_observation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observation_archive_name: Option<String>,
    #[serde(skip_serializing)]
    navigation: Vec<String>,
    static_reference: Option<Coordinates>,
    #[serde(skip_serializing)]
    rtk_reference: Option<String>,
    #[serde(skip_serializing)]
    position_reference: Option<String>,
    #[serde(skip_serializing)]
    velocity_reference: Option<String>,
    reference_error_budget: Option<validation::reference_budget::Budget>,
    #[serde(skip_serializing)]
    field_acceptance_plan: Option<validation::acceptance::Submission>,
    #[serde(default)]
    gps_ionosphere: bool,
    #[serde(default)]
    bds_ionosphere: bool,
    navigation_available_gps_s: Option<Vec<Option<f64>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigation_receipts: Option<navigation_receipts::Manifest>,
    troposphere: Option<Vec<Weather>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    troposphere_mapping: Option<SlantMapping>,
    #[serde(default)]
    compare_atmosphere: bool,
    #[serde(default)]
    compare_dual_frequency: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    compare_dual_doppler: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    bds_dual_secondary: Option<observations::BdsSecondary>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gps_dual_civil: bool,
    dual_phase_doppler_limit_m: Option<f64>,
    #[serde(default)]
    dual_phase_doppler_common_mode: bool,
    dual_carrier_smoothing_window_s: Option<f64>,
    dual_smoothing_startup_limit_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dual_smoothing_code_limit_m: Option<f64>,
    #[serde(default)]
    correct_doppler_atmosphere: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_residual_limit_m_s: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    compare_doppler_cn0: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    apply_doppler_cn0: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    minimum_elevation_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallback_elevation_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    same_toe_orbit_limit_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pre_toe_orbit_limit_m: Option<f64>,
    code_residual_limit_m: Option<f64>,
    code_residual_standardized_limit: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    code_double_exclusion: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    compare_code_solution_separation: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    export_velocity_observations: bool,
    code_weight_calibration: Option<code_weights::Calibration>,
    code_weight_training: Option<code_weights::Training>,
    #[serde(default)]
    compare_code_weights: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    apply_dual_code_weights: bool,
    tdcp_residual_limit_m: Option<f64>,
    tdcp_doppler_limit_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tdcp_ephemeris_overlap_limit_m: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    tdcp_single_fault_exclusion: bool,
    carrier_smoothing_window_s: Option<f64>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
struct Coordinates {
    longitude_deg: f64,
    latitude_deg: f64,
    ellipsoid_height_m: f64,
}

impl From<Vector> for Coordinates {
    fn from(point: Vector) -> Self {
        let location = ecef_to_geodetic(point);
        Self {
            longitude_deg: location.longitude_deg,
            latitude_deg: location.latitude_deg,
            ellipsoid_height_m: location.height_m,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Report {
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    rinex_observation_lineage: Option<rinex_origin::Summary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rinex_archive_cadence: Option<observations::ArchiveCadence>,
    navigation_availability: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigation_receipts: Option<navigation_receipts::Coverage>,
    static_reference: Option<Coordinates>,
    rtk_coverage: Option<ReferenceCoverage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position_reference_coverage: Option<validation::position_reference::Coverage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_trajectory_pairing: Option<validation::trajectory_pairing::Coverage>,
    available_epochs: usize,
    velocity_epochs: usize,
    compared_epochs: usize,
    reference_rmse_m: Option<[f64; 3]>,
    reference_p95_3d_m: Option<f64>,
    reference_p99_3d_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    field_validation: Option<validation::Validation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    acceptance: Option<validation::acceptance::Assessment>,
    gps_ionosphere: Option<IonosphereComparison>,
    bds_ionosphere: Option<IonosphereComparison>,
    troposphere: Option<TroposphereCoverage>,
    atmosphere_comparison: Option<atmosphere_comparison::Comparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dual_frequency_comparison: Option<dual_frequency::Comparison>,
    code_quality: Option<CodeQualityComparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code_solution_separation: Option<solution_separation::Summary>,
    code_weight_source: Option<String>,
    code_weight_training: Option<code_weights::TrainingReport>,
    code_weight_holdout: Option<code_weights::Holdout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_atmosphere: Option<doppler_atmosphere::Summary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dual_doppler_comparison: Option<velocity::dual::Summary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_residual_screen: Option<DopplerScreenSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_cn0_comparison: Option<velocity::cn0::Summary>,
    tdcp: Option<tdcp::Summary>,
    carrier_smoothing: Option<carrier_smoothing::Summary>,
    epochs: Vec<Fix>,
}

#[derive(Serialize)]
struct Fix {
    original_time: String,
    gps_seconds: i64,
    gps_picoseconds: u64,
    reference_epoch: Option<observations::ReferenceEpoch>,
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    rank: usize,
    identifiable_2d: bool,
    condition_number: Option<f64>,
    pdop: Option<f64>,
    uncertainty: Uncertainty,
    missing_inputs: Vec<&'static str>,
    position_ecef_m: Option<Vector>,
    position_wgs84: Option<Coordinates>,
    rinex_observations: Option<RinexObservations>,
    clock_biases: Vec<ClockBias>,
    used_counts: [usize; 2],
    residual_degrees_of_freedom: Option<usize>,
    code_residual_rms_m: Option<f64>,
    code_weight_status: Option<&'static str>,
    standardized_residual_sigma: Option<f64>,
    reference_epoch_matched: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_position_epoch: Option<validation::trajectory_pairing::Timing>,
    reference_error: Option<ReferenceError>,
    gps_ionosphere: Option<IonosphereEpoch>,
    bds_ionosphere: Option<IonosphereEpoch>,
    troposphere: Option<TroposphereEpoch>,
    code_quality: Option<CodeQualityEpoch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code_solution_separation: Option<solution_separation::Epoch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elevation_fallback: Option<ElevationFallback>,
    velocity: velocity::Velocity,
    #[serde(skip_serializing_if = "Option::is_none")]
    velocity_observations: Option<velocity_handoff::Handoff>,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_atmosphere: Option<doppler_atmosphere::EpochAudit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_reference: Option<validation::velocity_reference::EpochScore>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dual_doppler: Option<velocity::dual::EpochComparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_cn0: Option<velocity::cn0::Comparison>,
    tdcp: Option<tdcp::Solution>,
    carrier_smoothing: Option<carrier_smoothing::Solution>,
    ranges: Vec<Range>,
}

#[derive(Clone, Copy, Serialize)]
struct ElevationFallback {
    minimum_elevation_deg: f64,
    recovered: bool,
    reason: &'static str,
}

#[derive(Default, Serialize)]
struct Uncertainty {
    axes: Vec<f64>,
    range_residual_sigma_m: Option<f64>,
    formal_position_covariance_ecef_m2: Option<[[f64; 3]; 3]>,
}

impl Uncertainty {
    fn code_fit(
        fit: &CodeEpochFit,
        calibrated: bool,
        residual_sigma_m: Option<f64>,
        standardized_residual_sigma: Option<f64>,
    ) -> Self {
        let residual_sigma_m = residual_sigma_m.filter(|sigma| *sigma > 0.0);
        let (unit_axes, unit_covariance, scale) = if calibrated {
            (
                &fit.weighted_axes_m,
                fit.weighted_covariance_m2,
                Some(standardized_residual_sigma.unwrap_or(1.0).max(1.0)),
            )
        } else {
            (&fit.unit_axes, fit.unit_covariance, residual_sigma_m)
        };
        Self {
            axes: scale.map_or_else(Vec::new, |scale| {
                unit_axes.iter().map(|axis| axis * scale).collect()
            }),
            range_residual_sigma_m: residual_sigma_m,
            formal_position_covariance_ecef_m2: unit_covariance
                .zip(scale)
                .map(|(matrix, scale)| matrix.map(|row| row.map(|value| value * scale.powi(2))))
                .and_then(crate::navigation::inertial::position_covariance),
        }
    }
}

#[derive(Serialize)]
struct ClockBias {
    system: rinex::System,
    bias_m: f64,
    provenance: &'static str,
}

#[derive(Serialize)]
struct ReferenceError {
    reference_ecef_m: Vector,
    horizontal_m: f64,
    up_m: f64,
    spatial_m: f64,
}

#[derive(Serialize)]
struct ReferenceCoverage {
    fixed_epochs: usize,
    nonfixed_rows: usize,
    conflicting_quality_epochs: usize,
    matched_observation_epochs: usize,
    epochs_without_clock_reference: usize,
}

#[derive(Serialize)]
struct IonosphereEpoch {
    model_product_gps_s: Option<f64>,
    transmitted_gps_s: Option<f64>,
    file_generated_gps_s: Option<f64>,
    source_prn: Option<u8>,
    source_hour_bdt: Option<u8>,
    applied_satellites: usize,
    reason: &'static str,
    baseline_reference_error_3d_m: Option<f64>,
    corrected_reference_error_3d_m: Option<f64>,
}

impl IonosphereEpoch {
    fn new(model: Result<rinex::BroadcastIonosphere, &'static str>) -> Self {
        Self {
            model_product_gps_s: model.ok().and_then(rinex::BroadcastIonosphere::dated_gps_s),
            transmitted_gps_s: model.ok().and_then(|value| value.transmitted_gps_s),
            file_generated_gps_s: model.ok().and_then(|value| value.file_generated_gps_s),
            source_prn: model.ok().and_then(|value| value.source_prn),
            source_hour_bdt: model.ok().and_then(|value| value.source_hour_bdt),
            applied_satellites: 0,
            reason: model.err().unwrap_or("缺少有效位置用于确定电离层视线"),
            baseline_reference_error_3d_m: None,
            corrected_reference_error_3d_m: None,
        }
    }
}

#[derive(Serialize)]
struct IonosphereComparison {
    applied_epochs: usize,
    paired_reference_epochs: usize,
    baseline_rmse_3d_m: Option<f64>,
    corrected_rmse_3d_m: Option<f64>,
}

#[derive(Serialize)]
struct TroposphereEpoch {
    source: Option<String>,
    validity_gps_s: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    weather_available_gps_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    weather_selection_rejection: Option<&'static str>,
    reason: &'static str,
    hydrostatic_satellites: usize,
    wet_satellites: usize,
    wet_budget_source: Option<String>,
    remaining_wet_bounded_satellites: usize,
    remaining_wet_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mapping: Option<SlantMapping>,
}

#[derive(Serialize)]
struct TroposphereCoverage {
    model: &'static str,
    records_expired_at_arrival: usize,
    hydrostatic_epochs: usize,
    wet_epochs: usize,
    remaining_wet_bounded_epochs: usize,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    weather_selection_rejections: BTreeMap<&'static str, usize>,
}

type Meteorology<'a> = Option<Result<(&'a Weather, SlantMapping), &'static str>>;

#[derive(Serialize)]
struct CodeQualityEpoch {
    status: &'static str,
    reason: &'static str,
    baseline_residual_sigma_m: Option<f64>,
    baseline_residual_degrees_of_freedom: Option<usize>,
    baseline_reference_error_3d_m: Option<f64>,
    excluded_satellite: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    excluded_satellites: Option<Vec<String>>,
    residual_test: Option<code_quality::ResidualTest>,
    isolation_failure: Option<code_quality::IsolationFailure>,
}

#[derive(Default, Serialize)]
struct IsolationFailures {
    insufficient_redundancy: usize,
    ambiguous_candidates: usize,
    no_passing_candidate: usize,
}

#[derive(Serialize)]
struct CodeQualityComparison {
    provenance: &'static str,
    residual_limit_m: Option<f64>,
    standardized_residual_limit: Option<f64>,
    available_position_epochs: usize,
    no_baseline_position_epochs: usize,
    unchecked_epochs: usize,
    tested_epochs: usize,
    detected_anomaly_epochs: usize,
    consistent_epochs: usize,
    excluded_epochs: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    double_excluded_epochs: Option<usize>,
    withheld_epochs: usize,
    isolation_failures: IsolationFailures,
    paired_reference_epochs: usize,
    baseline_rmse_3d_m: Option<f64>,
    filtered_rmse_3d_m: Option<f64>,
    baseline_p95_3d_m: Option<f64>,
    filtered_p95_3d_m: Option<f64>,
}

#[derive(Serialize)]
struct Range {
    id: String,
    code: &'static str,
    observed_pseudorange_m: Option<f64>,
    observed_doppler_hz: Option<f64>,
    observed_carrier_phase: Option<observations::CarrierPhase>,
    cn0_db_hz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_pair: Option<observations::DualSignal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    secondary_cn0_db_hz: Option<f64>,
    elevation_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elevation_at_screen_deg: Option<f64>,
    code_sigma_m: Option<f64>,
    corrected_pseudorange_m: Option<f64>,
    ionospheric_delay_m: Option<f64>,
    tropospheric_delay: Option<SlantDelay>,
    atmospheric_range_rate_m_s: Option<f64>,
    satellite_ecef_at_emission_m: Option<Vector>,
    emission_gps_s: Option<f64>,
    ephemeris_toe_gps_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ephemeris_file_available_gps_s: Option<f64>,
    residual_m: Option<f64>,
    standardized_residual: Option<f64>,
    used: bool,
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    broadcast_health_exclusion: Option<rinex::UnhealthyBroadcast>,
    #[serde(skip_serializing_if = "Option::is_none")]
    broadcast_orbit_exclusion: Option<OrbitDisagreement>,
    doppler_used: bool,
    range_rate_residual_m_s: Option<f64>,
    doppler_reason: Option<&'static str>,
    tdcp_residual_m: Option<f64>,
    tdcp_doppler_difference_m: Option<f64>,
    tdcp_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tdcp_ephemeris_overlap: Option<tdcp::EphemerisOverlap>,
    carrier_smoothing: Option<carrier_smoothing::SmoothedRange>,
    #[serde(skip)]
    nav_record_index: Option<usize>,
    #[serde(skip)]
    satellite_clock_s: Option<f64>,
    #[serde(skip)]
    code_group_delay_s: Option<f64>,
    #[serde(skip)]
    gps_cnav_evidence: Option<GpsCnavEvidence>,
    #[serde(skip)]
    ionosphere_model: Option<rinex::BroadcastIonosphere>,
}

impl Range {
    fn unavailable(observation: &observations::RecordedObservation) -> Self {
        Self {
            id: observation.id.clone(),
            code: observation.code,
            observed_pseudorange_m: observation.pseudorange_m,
            observed_doppler_hz: observation.doppler_hz,
            observed_carrier_phase: observation.carrier_phase,
            cn0_db_hz: observation.cn0_db_hz,
            ionosphere_free_pair: None,
            secondary_cn0_db_hz: None,
            elevation_deg: None,
            elevation_at_screen_deg: None,
            code_sigma_m: None,
            corrected_pseudorange_m: None,
            ionospheric_delay_m: None,
            tropospheric_delay: None,
            atmospheric_range_rate_m_s: None,
            satellite_ecef_at_emission_m: None,
            emission_gps_s: None,
            ephemeris_toe_gps_s: None,
            ephemeris_file_available_gps_s: None,
            residual_m: None,
            standardized_residual: None,
            used: false,
            reason: None,
            broadcast_health_exclusion: None,
            broadcast_orbit_exclusion: None,
            doppler_used: false,
            range_rate_residual_m_s: None,
            doppler_reason: None,
            tdcp_residual_m: None,
            tdcp_doppler_difference_m: None,
            tdcp_reason: None,
            tdcp_ephemeris_overlap: None,
            carrier_smoothing: None,
            nav_record_index: None,
            satellite_clock_s: None,
            code_group_delay_s: None,
            gps_cnav_evidence: None,
            ionosphere_model: None,
        }
    }

    /// Carrier phase includes neutral delay and first-order ionospheric advance.
    fn phase_atmosphere_delta(&self, previous: &Self) -> Result<Option<f64>, &'static str> {
        if self.ionosphere_model != previous.ionosphere_model {
            return Err("电离层产品切换，缺少连续改正");
        }
        let difference = |current: Option<f64>, previous: Option<f64>| match (current, previous) {
            (Some(current), Some(previous)) => Ok(Some(current - previous)),
            (None, None) => Ok(None),
            _ => Err("两端大气改正覆盖不一致"),
        };
        let ionosphere = difference(self.ionospheric_delay_m, previous.ionospheric_delay_m)?;
        let hydrostatic = difference(
            self.tropospheric_delay.map(|delay| delay.hydrostatic_m),
            previous.tropospheric_delay.map(|delay| delay.hydrostatic_m),
        )?;
        let wet = difference(
            self.tropospheric_delay.and_then(|delay| delay.wet_m),
            previous.tropospheric_delay.and_then(|delay| delay.wet_m),
        )?;
        Ok(
            (ionosphere.is_some() || hydrostatic.is_some() || wet.is_some()).then(|| {
                hydrostatic.unwrap_or(0.0) + wet.unwrap_or(0.0) - ionosphere.unwrap_or(0.0)
            }),
        )
    }
}

#[derive(Clone, Copy, Default)]
struct CodePolicy<'a> {
    minimum_elevation_deg: Option<f64>,
    fallback_elevation_deg: Option<f64>,
    metric_limit: Option<f64>,
    standardized_limit: Option<f64>,
    double_exclusion: bool,
    compare_solution_separation: bool,
    compare_dual_doppler: bool,
    doppler: velocity::Policy,
    calibration: Option<&'a code_weights::Calibration>,
}

impl CodePolicy<'_> {
    fn residual_limit(self, calibrated: bool) -> Option<code_quality::Limit> {
        if calibrated {
            if let Some(limit) = self.standardized_limit {
                return Some(code_quality::Limit::Standardized(limit));
            }
        }
        self.metric_limit.map(code_quality::Limit::Meters)
    }
}

#[derive(Default)]
struct NavIndex {
    orbits: BTreeMap<String, Vec<rinex::Ephemeris>>,
    unhealthy: BTreeMap<String, Vec<rinex::UnhealthyBroadcast>>,
    gps_cnav_orbits: BTreeMap<String, Vec<rinex::Ephemeris>>,
    gps_cnav_unhealthy: BTreeMap<String, Vec<rinex::UnhealthyBroadcast>>,
    same_toe_orbit_limit_m: Option<f64>,
    pre_toe_orbit_limit_m: Option<f64>,
    receipts_required: bool,
}

#[derive(Debug)]
enum CodeUnavailable {
    Other(&'static str),
    Health(rinex::UnhealthyBroadcast),
    OrbitDisagreement(OrbitDisagreement),
}

#[derive(Clone, Copy, Debug, Serialize)]
struct OrbitDisagreement {
    toe_gps_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    earlier_toe_gps_s: Option<f64>,
    emission_gps_s: f64,
    selected_transmission_gps_s: f64,
    earlier_transmission_gps_s: f64,
    selected_file_available_gps_s: Option<f64>,
    earlier_file_available_gps_s: Option<f64>,
    separation_m: f64,
    limit_m: f64,
    provenance: &'static str,
}

fn orbit_disagreement(
    selected: rinex::Ephemeris,
    earlier: rinex::Ephemeris,
    selected_position: Vector,
    tx: f64,
    limit_m: f64,
) -> Option<OrbitDisagreement> {
    let separation_m = norm(sub(selected_position, orbit(earlier, tx).position));
    if !separation_m.is_finite() || separation_m <= limit_m {
        return None;
    }
    let offset = selected.system.epoch_in_gps();
    Some(OrbitDisagreement {
        toe_gps_s: selected.toe + offset,
        earlier_toe_gps_s: (earlier.toe != selected.toe).then_some(earlier.toe + offset),
        emission_gps_s: tx,
        selected_transmission_gps_s: selected.transmitted_gps_s()?,
        earlier_transmission_gps_s: earlier.transmitted_gps_s()?,
        selected_file_available_gps_s: selected.available_gps_s,
        earlier_file_available_gps_s: earlier.available_gps_s,
        separation_m,
        limit_m,
        provenance: "derived",
    })
}

fn same_toe_disagreement(
    records: &[rinex::Ephemeris],
    selected: rinex::Ephemeris,
    selected_position: Vector,
    tx: f64,
    available_by_gps: f64,
    unhealthy: Option<rinex::UnhealthyBroadcast>,
    limit_m: f64,
) -> Option<OrbitDisagreement> {
    let selected_time = selected.transmitted_gps_s()?;
    // Anchor at the first eligible transmission for this reference epoch.
    // Repeating the disagreeing orbit must not validate it.
    let mut earlier = records
        .iter()
        .filter_map(|&record| {
            let transmitted = record.transmitted_gps_s()?;
            (transmitted < selected_time
                && record.toe == selected.toe
                && record.available(tx, tx)
                && record
                    .available_gps_s
                    .map_or(true, |at| at <= available_by_gps)
                && !unhealthy.is_some_and(|notice| notice.supersedes(record)))
            .then_some((transmitted, record))
        })
        .peekable();
    let first_time = earlier.peek()?.0;
    earlier
        .take_while(|(time, _)| *time == first_time)
        .filter_map(|(_, record)| {
            orbit_disagreement(selected, record, selected_position, tx, limit_m)
        })
        .max_by(|a, b| a.separation_m.total_cmp(&b.separation_m))
}

fn pre_toe_disagreement(
    records: &[rinex::Ephemeris],
    selected: rinex::Ephemeris,
    selected_position: Vector,
    tx: f64,
    available_by_gps: f64,
    unhealthy: Option<rinex::UnhealthyBroadcast>,
    limit_m: f64,
) -> Option<OrbitDisagreement> {
    let offset = selected.system.epoch_in_gps();
    if tx >= selected.toe + offset {
        return None;
    }
    let selected_time = selected.transmitted_gps_s()?;
    // Compare with a prior orbit broadcast at or after its own reference time.
    // Another early transmission cannot validate this one.
    let mut previous = records
        .iter()
        .rev()
        .filter_map(|&record| {
            let transmitted = record.transmitted_gps_s()?;
            (transmitted < selected_time
                && transmitted >= record.toe + offset
                && record.available(tx, tx)
                && record
                    .available_gps_s
                    .map_or(true, |at| at <= available_by_gps)
                && !unhealthy.is_some_and(|notice| notice.supersedes(record)))
            .then_some((transmitted, record))
        })
        .peekable();
    let last_time = previous.peek()?.0;
    previous
        .take_while(|(time, _)| *time == last_time)
        .filter_map(|(_, record)| {
            orbit_disagreement(selected, record, selected_position, tx, limit_m)
        })
        .max_by(|a, b| a.separation_m.total_cmp(&b.separation_m))
}

impl From<&'static str> for CodeUnavailable {
    fn from(reason: &'static str) -> Self {
        Self::Other(reason)
    }
}

struct MatchedCode {
    range: RangeObservation,
    eph: rinex::Ephemeris,
    emission_gps_s: f64,
    ephemeris_toe_gps_s: f64,
    nav_record_index: usize,
    satellite_clock_s: f64,
    code_group_delay_s: f64,
}

#[derive(Clone, Copy, Serialize)]
struct GpsCnavEvidence {
    toe_gps_s: f64,
    transmission_gps_s: f64,
    file_available_gps_s: Option<f64>,
    tgd_s: f64,
    l1ca_isc_s: Option<f64>,
    l2c_isc_s: Option<f64>,
}

fn code_observation(
    nav: &NavIndex,
    rx_tag_gps: f64,
    available_by_gps: f64,
    id: &str,
    observed_range_m: f64,
    delay: GroupDelay,
) -> Result<MatchedCode, CodeUnavailable> {
    let apparent_tx = rx_tag_gps - observed_range_m / C;
    let cnav = matches!(delay, GroupDelay::GpsCnav { .. });
    let (orbits, unhealthy) = if cnav {
        (&nav.gps_cnav_orbits, &nav.gps_cnav_unhealthy)
    } else {
        (&nav.orbits, &nav.unhealthy)
    };
    let latest_unhealthy = |tx| rinex::latest_unhealthy(unhealthy.get(id)?, tx, available_by_gps);
    let notice = latest_unhealthy(apparent_tx);
    let Some(records) = orbits.get(id) else {
        let missing = if cnav {
            "缺少该卫星的 GPS CNAV 星历"
        } else {
            "缺少该卫星的健康广播星历"
        };
        return Err(notice.map_or(missing.into(), CodeUnavailable::Health));
    };
    let mut in_fit = records
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| {
            e.available_gps_s
                .map_or(true, |available| available <= available_by_gps)
                && e.available(apparent_tx, apparent_tx)
        })
        .peekable();
    if in_fit.peek().is_none() {
        if nav.receipts_required
            && records.iter().any(|record| {
                record.available(apparent_tx, apparent_tx)
                    && record
                        .available_gps_s
                        .is_some_and(|at| at > available_by_gps)
            })
        {
            return Err("覆盖发射历元的广播星历尚未收到".into());
        }
        return Err("缺少覆盖发射历元的健康广播星历".into());
    }
    let mut candidates =
        in_fit.filter(|(_, record)| !notice.is_some_and(|notice| notice.supersedes(**record)));
    let (nav_record_index, eph) = candidates.next().ok_or_else(|| {
        notice.map_or(
            "缺少覆盖发射历元的健康广播星历".into(),
            CodeUnavailable::Health,
        )
    })?;
    let orbit_parameters = |e: rinex::Ephemeris| rinex::Ephemeris {
        product_epoch: None,
        available_gps_s: None,
        transmission: None,
        fit_half_s: 0.0,
        bds_tgd2_s: match delay {
            GroupDelay::Legacy([_, secondary]) if secondary != 0.0 => e.bds_tgd2_s,
            _ => None,
        },
        ..e
    };
    if candidates
        .take_while(|(_, other)| other.recency() == eph.recency())
        .any(|(_, other)| orbit_parameters(*other) != orbit_parameters(*eph))
    {
        return Err("同发射历元的广播星历参数冲突".into());
    }

    // An observed code range connects receiver-clock reception time to
    // satellite-code-clock transmission time. Solve for system transmit time.
    let code_group_delay_s = match delay {
        GroupDelay::Legacy([primary, 0.0]) => primary * eph.tgd,
        GroupDelay::Legacy([primary, secondary]) => {
            let tgd2 = eph.bds_tgd2_s.ok_or("北斗 B1I/B2I 组合缺少广播 TGD2")?;
            primary * eph.tgd + secondary * tgd2
        }
        GroupDelay::GpsCnav { l2c_weight } => {
            let cnav = eph.gps_cnav.ok_or("缺少 GPS CNAV 钟差基准")?;
            let l1ca = cnav.l1ca_isc_s.ok_or("GPS CNAV 缺少 L1 C/A 码偏差")?;
            // IS-GPS-200 §30.3.3.3.1.1–2: clock - TGD + weighted ISC.
            if l2c_weight == 0.0 {
                eph.tgd - l1ca
            } else {
                let l2c = cnav.l2c_isc_s.ok_or("GPS CNAV 缺少 L2C 码偏差")?;
                eph.tgd - (l1ca + l2c_weight * (l2c - l1ca))
            }
        }
    };
    let tx = code_emission_time(*eph, apparent_tx, code_group_delay_s);
    if !eph.available(tx, tx) {
        return Err("钟差修正后的发射时刻超出星历适用范围".into());
    }
    let unhealthy = latest_unhealthy(tx);
    if let Some(notice) = unhealthy.filter(|notice| notice.supersedes(*eph)) {
        return Err(CodeUnavailable::Health(notice));
    }
    let state = orbit(*eph, tx);
    let pseudorange_m = observed_range_m + C * (state.clock_s - code_group_delay_s);
    if !pseudorange_m.is_finite()
        || pseudorange_m <= 0.0
        || !state.position.iter().all(|x| x.is_finite())
    {
        return Err("广播星历或修正后的伪距无效".into());
    }
    let same_toe = nav.same_toe_orbit_limit_m.and_then(|limit| {
        same_toe_disagreement(
            &records[..nav_record_index],
            *eph,
            state.position,
            tx,
            available_by_gps,
            unhealthy,
            limit,
        )
    });
    let disagreement = same_toe.or_else(|| {
        nav.pre_toe_orbit_limit_m.and_then(|limit| {
            pre_toe_disagreement(
                &records[..nav_record_index],
                *eph,
                state.position,
                tx,
                available_by_gps,
                unhealthy,
                limit,
            )
        })
    });
    if let Some(disagreement) = disagreement {
        return Err(CodeUnavailable::OrbitDisagreement(disagreement));
    }
    // Equal weights. The unit scale is for DOP, never a measured sigma.
    Ok(MatchedCode {
        eph: *eph,
        range: RangeObservation {
            satellite_m: state.position,
            pseudorange_m,
            sigma_m: 1.0,
        },
        emission_gps_s: tx,
        ephemeris_toe_gps_s: eph.toe + eph.system.epoch_in_gps(),
        nav_record_index,
        satellite_clock_s: state.clock_s,
        code_group_delay_s,
    })
}

fn code_emission_time(eph: rinex::Ephemeris, apparent_tx: f64, code_group_delay_s: f64) -> f64 {
    let mut tx = apparent_tx;
    for _ in 0..3 {
        tx = apparent_tx - (orbit(eph, tx).clock_s - code_group_delay_s);
    }
    tx
}

fn navigation_receipt_cutoff(
    nav: &NavIndex,
    reference_epoch: Option<observations::ReferenceEpoch>,
    rx_tag_gps: f64,
) -> Option<f64> {
    if nav.receipts_required {
        reference_epoch.map(observations::ReferenceEpoch::gps_receipt_cutoff)
    } else {
        Some(reference_epoch.map_or(rx_tag_gps, |epoch| {
            epoch.gps_seconds as f64 + epoch.gps_picoseconds as f64 * 1e-12
        }))
    }
}

fn constellation_seed(groups: &[Vec<RangeObservation>]) -> Option<Vector> {
    let direction = groups
        .iter()
        .filter(|group| group.len() > 1)
        .flatten()
        .map(|sample| scale(sample.satellite_m, 1.0 / norm(sample.satellite_m)))
        .fold([0.0; 3], |sum, ray| {
            std::array::from_fn(|i| sum[i] + ray[i])
        });
    let magnitude = norm(direction);
    (magnitude.is_finite() && magnitude > 1e-6)
        .then(|| scale(direction, WGS84_MEAN_RADIUS_M / magnitude))
}

fn pdop(fit: &CodeEpochFit) -> Option<f64> {
    let axes: Vector = fit.unit_axes.as_slice().try_into().ok()?;
    (fit.spatial_rank == 3).then(|| norm(axes))
}

struct IonosphericFit {
    position_fit: CodeEpochFit,
    point: Vector,
    corrected_ranges: Vec<RangeObservation>,
    delays_m: Vec<f64>,
}

fn refit_troposphere(
    weather: &Weather,
    mapping: SlantMapping,
    groups: &mut [Vec<RangeObservation>; 2],
    mut point: Vector,
) -> Result<(CodeEpochFit, Vector, [Vec<Option<SlantDelay>>; 2]), &'static str> {
    let mut corrected = groups.clone();
    for _ in 0..4 {
        let receiver = ecef_to_geodetic(point);
        let delays = std::array::from_fn(|i| {
            groups[i]
                .iter()
                .map(|range| {
                    let (distance, _) =
                        propagation::stationary_range(range.satellite_m, point, true)?;
                    let satellite = propagation::rotate_to_receive(range.satellite_m, distance / C);
                    weather.slant_with_mapping(
                        receiver,
                        local_enu(point, satellite).elevation_deg,
                        mapping,
                    )
                })
                .collect::<Vec<_>>()
        });
        if delays.iter().flatten().all(Option::is_none) {
            return Err("没有适用对流层映射的卫星视线");
        }
        for ((result, original), delays) in corrected.iter_mut().zip(groups.iter()).zip(&delays) {
            for ((result, original), delay) in result.iter_mut().zip(original).zip(delays) {
                result.pseudorange_m =
                    original.pseudorange_m - delay.map_or(0.0, SlantDelay::applied_m);
            }
        }
        let fit = fit_code_epoch(&corrected, point);
        let updated = fit
            .position
            .filter(|&position| checked_ecef(position))
            .filter(|_| pdop(&fit).is_some_and(|dop| dop <= MAX_GEOMETRY_DOP))
            .ok_or("对流层改正后的解未通过几何和位置门限")?;
        if local_enu(point, updated).range_m < 0.01 {
            *groups = corrected;
            return Ok((fit, updated, delays));
        }
        point = updated;
    }
    Err("对流层视线迭代未收敛")
}

fn corrected_ionospheric_fit(
    model: rinex::BroadcastIonosphere,
    gps_s: f64,
    mut point: Vector,
    groups: &[Vec<RangeObservation>; 2],
) -> Result<IonosphericFit, &'static str> {
    let group_index = usize::from(model.system == rinex::System::Bds);
    let ranges = &groups[group_index];
    if ranges.len() < 2 {
        return Err("缺少可约束位置的该星座伪距");
    }
    let mut corrected = (*groups).clone();
    for _ in 0..4 {
        let delays_m =
            ionosphere::delays(model, gps_s, point, ranges).ok_or("有卫星缺少有效电离层视线")?;
        corrected[group_index]
            .iter_mut()
            .zip(ranges)
            .zip(&delays_m)
            .for_each(|((current, original), delay)| {
                current.pseudorange_m = original.pseudorange_m - delay
            });
        let fit = fit_code_epoch(&corrected, point);
        let updated = fit
            .position
            .filter(|&position| checked_ecef(position))
            .filter(|_| pdop(&fit).is_some_and(|dop| dop <= MAX_GEOMETRY_DOP))
            .ok_or("电离层改正后的解未通过几何和位置门限")?;
        let shift = norm(std::array::from_fn(|i| updated[i] - point[i]));
        point = updated;
        if shift < 0.01 {
            return Ok(IonosphericFit {
                position_fit: fit,
                point,
                corrected_ranges: std::mem::take(&mut corrected[group_index]),
                delays_m,
            });
        }
    }
    Err("电离层视线迭代未收敛")
}

fn solve_epoch(
    epoch: &observations::RecordedEpoch,
    source: &observations::ObservationFile,
    nav: &NavIndex,
    seed: Option<Vector>,
    reference: Option<Vector>,
    ionosphere_models: [Option<Result<rinex::BroadcastIonosphere, &'static str>>; 2],
    meteorology: Meteorology<'_>,
    code_policy: Option<CodePolicy<'_>>,
) -> Fix {
    solve_code_epoch(
        epoch,
        source,
        nav,
        seed,
        reference,
        ionosphere_models,
        meteorology,
        code_policy,
        dual_frequency::Selection::Regular,
    )
}

fn solve_code_epoch(
    epoch: &observations::RecordedEpoch,
    source: &observations::ObservationFile,
    nav: &NavIndex,
    seed: Option<Vector>,
    reference: Option<Vector>,
    ionosphere_models: [Option<Result<rinex::BroadcastIonosphere, &'static str>>; 2],
    meteorology: Meteorology<'_>,
    code_policy: Option<CodePolicy<'_>>,
    selection: dual_frequency::Selection<'_>,
) -> Fix {
    let solve = |policy| {
        solve_code_epoch_once(
            epoch,
            source,
            nav,
            seed,
            reference,
            ionosphere_models,
            meteorology,
            policy,
            selection,
        )
    };
    let mut primary = solve(code_policy);
    let Some((policy, minimum)) = code_policy
        .filter(|policy| policy.metric_limit.is_some())
        .and_then(|policy| Some((policy, policy.fallback_elevation_deg?)))
    else {
        return primary;
    };
    if !primary
        .missing_inputs
        .contains(&INSUFFICIENT_ELEVATION_GEOMETRY)
    {
        return primary;
    }
    let mut retry = solve(Some(CodePolicy {
        minimum_elevation_deg: Some(minimum),
        fallback_elevation_deg: None,
        ..policy
    }));
    let passed = retry.position_ecef_m.is_some()
        && retry.rank == 3
        && retry
            .code_quality
            .as_ref()
            .is_some_and(|check| matches!(check.status, "consistent" | "excluded"));
    if passed {
        retry.elevation_fallback = Some(ElevationFallback {
            minimum_elevation_deg: minimum,
            recovered: true,
            reason: "仰角回退后通过伪距残差检验",
        });
        retry
    } else {
        primary.elevation_fallback = Some(ElevationFallback {
            minimum_elevation_deg: minimum,
            recovered: false,
            reason: retry.code_quality.as_ref().map_or(retry.reason, |check| {
                if matches!(check.status, "unchecked" | "withheld") {
                    check.reason
                } else {
                    retry.reason
                }
            }),
        });
        primary
    }
}

fn solve_code_epoch_once(
    epoch: &observations::RecordedEpoch,
    source: &observations::ObservationFile,
    nav: &NavIndex,
    seed: Option<Vector>,
    reference: Option<Vector>,
    ionosphere_models: [Option<Result<rinex::BroadcastIonosphere, &'static str>>; 2],
    meteorology: Meteorology<'_>,
    code_policy: Option<CodePolicy<'_>>,
    selection: dual_frequency::Selection<'_>,
) -> Fix {
    let rx_tag_gps = epoch.gps_seconds as f64 + epoch.gps_picoseconds as f64 * 1e-12;
    let reference_epoch = source.reference_epoch(epoch);
    let available_by_gps = navigation_receipt_cutoff(nav, reference_epoch, rx_tag_gps);
    let mut groups = [Vec::new(), Vec::new()];
    let mut indices = [Vec::new(), Vec::new()];
    let mut ranges = Vec::with_capacity(epoch.observations.len());
    let mut ephemerides = Vec::with_capacity(epoch.observations.len());
    for observation in &epoch.observations {
        let Some(code) = selection.pick(observation) else {
            continue;
        };
        let mut range = Range::unavailable(observation);
        if !matches!(selection, dual_frequency::Selection::Regular) {
            range.code = code.primary_code;
            range.observed_pseudorange_m = observation.dual_code.map(|pair| pair.pseudoranges_m[0]);
            range.observed_doppler_hz = None;
            range.observed_carrier_phase = None;
            range.cn0_db_hz = None;
        }
        if selection.is_ionosphere_free() {
            if let Some(pair) = observation.dual_code {
                range.ionosphere_free_pair = Some(pair.signal);
                [range.cn0_db_hz, range.secondary_cn0_db_hz] = pair.cn0_db_hz;
            }
        }
        let code_bias_applied = source
            .applied_code_biases
            .contains(&observation.id.as_bytes()[0]);
        let corrected = match (code.range_m, code_bias_applied) {
            (None, _) => Err("缺少该信号的码伪距".into()),
            (Some(_), true) => Err("观测已应用码偏差修正，无法核对与广播群时延的基准".into()),
            (Some(value), false) => available_by_gps
                .ok_or(MISSING_NAVIGATION_RECEPTION_EPOCH.into())
                .and_then(|cutoff| {
                    code_observation(
                        nav,
                        rx_tag_gps,
                        cutoff,
                        &observation.id,
                        value,
                        code.group_delay,
                    )
                }),
        };
        match corrected {
            Ok(value) => {
                range.corrected_pseudorange_m = Some(value.range.pseudorange_m);
                range.satellite_ecef_at_emission_m = Some(value.range.satellite_m);
                range.emission_gps_s = Some(value.emission_gps_s);
                range.ephemeris_toe_gps_s = Some(value.ephemeris_toe_gps_s);
                range.ephemeris_file_available_gps_s = value.eph.available_gps_s;
                range.nav_record_index = Some(value.nav_record_index);
                range.satellite_clock_s = Some(value.satellite_clock_s);
                range.code_group_delay_s = Some(value.code_group_delay_s);
                range.gps_cnav_evidence =
                    value
                        .eph
                        .gps_cnav
                        .zip(value.eph.transmission)
                        .map(|(cnav, time)| GpsCnavEvidence {
                            toe_gps_s: value.eph.toe,
                            transmission_gps_s: time,
                            file_available_gps_s: value.eph.available_gps_s,
                            tgd_s: value.eph.tgd,
                            l1ca_isc_s: cnav.l1ca_isc_s,
                            l2c_isc_s: cnav.l2c_isc_s,
                        });
                let group = usize::from(observation.system == rinex::System::Bds);
                groups[group].push(value.range);
                indices[group].push(ranges.len());
                ephemerides.push(Some(value.eph));
            }
            Err(reason) => {
                range.reason = Some(match reason {
                    CodeUnavailable::Other(reason) => reason,
                    CodeUnavailable::Health(notice) => {
                        range.broadcast_health_exclusion = Some(notice);
                        if notice.gps_cnav_alert {
                            "GPS CNAV 广播告警，缺少之后播发的可用健康星历"
                        } else {
                            "广播报告该星不健康，缺少之后播发的可用健康星历"
                        }
                    }
                    CodeUnavailable::OrbitDisagreement(disagreement) => {
                        range.broadcast_orbit_exclusion = Some(disagreement);
                        if disagreement.earlier_toe_gps_s.is_some() {
                            "新星历参考时刻前的两次广播星位超限"
                        } else {
                            "相同轨道参考时刻的两次广播星位超限"
                        }
                    }
                });
                ephemerides.push(None);
            }
        }
        ranges.push(range);
    }
    let mut fix = Fix {
        original_time: epoch.original_time.clone(),
        gps_seconds: epoch.gps_seconds,
        gps_picoseconds: epoch.gps_picoseconds,
        reference_epoch,
        status: "unavailable",
        reason: if available_by_gps.is_none() {
            MISSING_NAVIGATION_RECEPTION_EPOCH
        } else {
            "缺少同历元实测伪距或匹配的广播星历"
        },
        provenance: "unavailable",
        rank: 0,
        identifiable_2d: false,
        condition_number: None,
        pdop: None,
        uncertainty: Uncertainty::default(),
        missing_inputs: vec!["matched_code_and_broadcast_ephemeris"],
        position_ecef_m: None,
        position_wgs84: None,
        rinex_observations: None,
        clock_biases: Vec::new(),
        used_counts: [0; 2],
        residual_degrees_of_freedom: None,
        code_residual_rms_m: None,
        code_weight_status: code_policy
            .and_then(|policy| policy.calibration)
            .map(|_| "缺少有效位置以检查权重覆盖"),
        standardized_residual_sigma: None,
        reference_epoch_matched: reference.is_some(),
        reference_position_epoch: None,
        reference_error: None,
        gps_ionosphere: ionosphere_models[0].map(IonosphereEpoch::new),
        bds_ionosphere: ionosphere_models[1].map(IonosphereEpoch::new),
        troposphere: meteorology.map(|weather| {
            let wet_budget = weather.and_then(|(record, _)| record.wet_budget());
            TroposphereEpoch {
                source: weather.ok().map(|(record, _)| record.source.clone()),
                validity_gps_s: weather
                    .ok()
                    .map(|(record, _)| [record.valid_from_gps_s, record.valid_until_gps_s]),
                weather_available_gps_s: weather.ok().map(|(record, _)| record.available_gps_s),
                weather_selection_rejection: weather.err(),
                reason: weather.err().unwrap_or("缺少有效位置用于确定对流层视线"),
                hydrostatic_satellites: 0,
                wet_satellites: 0,
                wet_budget_source: wet_budget.ok().map(|budget| budget.source.clone()),
                remaining_wet_bounded_satellites: 0,
                remaining_wet_reason: Some(
                    wet_budget
                        .err()
                        .unwrap_or("本历元缺少可评估湿延迟界限的视线"),
                ),
                mapping: weather
                    .ok()
                    .map(|(_, mapping)| mapping)
                    .filter(|&mapping| mapping != SlantMapping::default()),
            }
        }),
        code_quality: code_policy
            .filter(|policy| policy.metric_limit.is_some() || policy.standardized_limit.is_some())
            .map(|_| CodeQualityEpoch {
                status: "no_position",
                reason: "缺少可检验的基线位置",
                baseline_residual_sigma_m: None,
                baseline_residual_degrees_of_freedom: None,
                baseline_reference_error_3d_m: None,
                excluded_satellite: None,
                excluded_satellites: None,
                residual_test: None,
                isolation_failure: None,
            }),
        code_solution_separation: code_policy
            .is_some_and(|policy| policy.compare_solution_separation)
            .then(|| solution_separation::Epoch::unavailable("no_usable_full_code_solution")),
        elevation_fallback: None,
        velocity: velocity::Velocity::awaiting_position(),
        velocity_observations: None,
        doppler_atmosphere: None,
        doppler_reference: None,
        dual_doppler: None,
        doppler_cn0: None,
        tdcp: None,
        carrier_smoothing: None,
        ranges,
    };
    if groups.iter().all(Vec::is_empty) {
        return fix;
    }
    fix.status = "underdetermined";
    fix.reason = "匹配伪距不足以同时估计三维位置和各星座钟差";
    fix.missing_inputs = vec!["independent_code_geometry_and_constellation_clock_support"];
    for (group, group_indices) in groups.iter().zip(&indices) {
        if group.len() == 1 {
            fix.ranges[group_indices[0]].reason = Some("该星座仅有一条伪距，无法约束位置");
        }
    }
    let Some(initial) = seed.or_else(|| constellation_seed(&groups)) else {
        return fix;
    };
    let mut fit = fit_code_epoch(&groups, initial);
    fix.rank = fit.spatial_rank;
    fix.condition_number = fit.condition;
    fix.pdop = pdop(&fit);
    let Some(mut point) = fit.position else {
        if fit.spatial_rank == 3 {
            fix.reason = fit.reason;
        }
        return fix;
    };
    if !checked_ecef(point) || fix.pdop.map_or(true, |value| value > MAX_GEOMETRY_DOP) {
        fix.reason = "位置几何条件或近地范围未通过门限";
        return fix;
    }
    if let Some(minimum) = code_policy.and_then(|policy| policy.minimum_elevation_deg) {
        if screen_code_elevation(&mut groups, &mut indices, &mut fix.ranges, point, minimum) {
            fit = fit_code_epoch(&groups, point);
            fix.rank = fit.spatial_rank;
            fix.condition_number = fit.condition;
            fix.pdop = pdop(&fit);
            let Some(screened_point) = fit.position.filter(|&position| {
                checked_ecef(position) && fix.pdop.is_some_and(|value| value <= MAX_GEOMETRY_DOP)
            }) else {
                fix.reason = "最低仰角筛选后缺少可用的三维定位几何";
                fix.missing_inputs = vec![INSUFFICIENT_ELEVATION_GEOMETRY];
                return fix;
            };
            point = screened_point;
        }
    }
    let calibrated = apply_code_weights(
        &mut fix,
        &mut groups,
        &indices,
        &mut fit,
        &mut point,
        code_policy.and_then(|policy| policy.calibration),
    );
    for (group_index, (assessment, model)) in
        [fix.gps_ionosphere.as_mut(), fix.bds_ionosphere.as_mut()]
            .into_iter()
            .zip(ionosphere_models)
            .enumerate()
    {
        let (Some(assessment), Some(Ok(model))) = (assessment, model) else {
            continue;
        };
        let ionosphere_gps_s = fix.reference_epoch.map_or(rx_tag_gps, |time| {
            time.gps_seconds as f64 + time.gps_picoseconds as f64 * 1e-12
        });
        match corrected_ionospheric_fit(model, ionosphere_gps_s, point, &groups) {
            Ok(corrected) => {
                assessment.applied_satellites = corrected.delays_m.len();
                assessment.reason = "已应用广播电离层改正";
                assessment.baseline_reference_error_3d_m =
                    reference.map(|reference| local_enu(reference, point).range_m);
                assessment.corrected_reference_error_3d_m =
                    reference.map(|reference| local_enu(reference, corrected.point).range_m);
                for (&index, delay) in indices[group_index].iter().zip(corrected.delays_m) {
                    fix.ranges[index].ionospheric_delay_m = Some(delay);
                    fix.ranges[index].ionosphere_model = Some(model);
                }
                groups[group_index] = corrected.corrected_ranges;
                fit = corrected.position_fit;
                point = corrected.point;
                fix.condition_number = fit.condition;
                fix.pdop = pdop(&fit);
            }
            Err(reason) => assessment.reason = reason,
        }
    }
    if let (Some(assessment), Some(Ok((weather, mapping)))) =
        (fix.troposphere.as_mut(), meteorology)
    {
        match refit_troposphere(weather, mapping, &mut groups, point) {
            Ok((corrected, updated, delays)) => {
                for (&index, delay) in indices.iter().flatten().zip(delays.into_iter().flatten()) {
                    fix.ranges[index].tropospheric_delay = delay;
                    if let Some(delay) = delay {
                        assessment.hydrostatic_satellites += 1;
                        assessment.wet_satellites += usize::from(delay.wet_m.is_some());
                        assessment.remaining_wet_bounded_satellites +=
                            usize::from(delay.remaining_wet_delay_m.is_some());
                    }
                }
                assessment.reason = if assessment.wet_satellites > 0 {
                    "已应用对流层静力与湿延迟改正"
                } else {
                    "已应用对流层静力延迟改正，缺少湿延迟输入"
                };
                if assessment.remaining_wet_bounded_satellites > 0 {
                    assessment.remaining_wet_reason = None;
                }
                fit = corrected;
                point = updated;
                fix.condition_number = fit.condition;
                fix.pdop = pdop(&fit);
            }
            Err(reason) => assessment.reason = reason,
        }
    }

    let Some(mut residuals) = code_quality::Residuals::evaluate(&groups, point) else {
        fix.reason = "解算点的光行时或伪距残差不可用";
        return fix;
    };
    if fix.code_solution_separation.is_some() {
        let names = indices.each_ref().map(|group| {
            group.iter().map(|&index| fix.ranges[index].id.as_str()).collect::<Vec<_>>()
        });
        fix.code_solution_separation = Some(solution_separation::assess(
            &groups, names.each_ref().map(Vec::as_slice), point,
        ));
    }
    if let Some(assessment) = fix.code_quality.as_mut() {
        assessment.baseline_residual_sigma_m = residuals.sigma_m();
        assessment.baseline_residual_degrees_of_freedom = Some(residuals.degrees_of_freedom);
    }
    if let (Some(assessment), Some(limit)) = (
        fix.code_quality.as_mut(),
        code_policy.and_then(|policy| policy.residual_limit(calibrated)),
    ) {
        assessment.baseline_reference_error_3d_m =
            reference.map(|reference| local_enu(reference, point).range_m);
        let (test, check) = code_quality::check(
            &groups,
            point,
            &residuals,
            limit,
            code_policy.is_some_and(|policy| policy.double_exclusion),
        );
        assessment.residual_test = test;
        match check {
            code_quality::Check::Unchecked => {
                assessment.status = "unchecked";
                assessment.reason = "无冗余伪距，保留解算位置并标注未经残差检验";
            }
            code_quality::Check::Consistent => {
                assessment.status = "consistent";
                assessment.reason = "全星解通过设定的伪距残差门限";
            }
            code_quality::Check::Excluded(exclusion) => {
                assessment.status = "excluded";
                let mut remove = |(group, index): (usize, usize)| {
                    let range = &mut fix.ranges[indices[group].remove(index)];
                    range.reason = Some("本历元经伪距一致性检验剔除");
                    range.doppler_reason = range.reason;
                    range.id.clone()
                };
                if let Some(second) = exclusion.second {
                    let second = remove(second);
                    assessment.excluded_satellites = Some(vec![remove(exclusion.first), second]);
                    assessment.reason = "唯一双星剔除通过保留观测及剔除项的残差检验";
                } else {
                    assessment.excluded_satellite = Some(remove(exclusion.first));
                    assessment.reason = "剔除一颗候选星后，剩余伪距通过残差检验";
                }
                point = exclusion.point;
                fit = exclusion.fit;
                residuals = exclusion.residuals;
                fix.condition_number = fit.condition;
                fix.pdop = pdop(&fit);
            }
            code_quality::Check::Unresolved(failure) => {
                let reason = failure.reason();
                assessment.status = "withheld";
                assessment.reason = reason;
                assessment.isolation_failure = Some(failure);
                fix.status = "unavailable";
                fix.reason = reason;
                fix.missing_inputs = vec!["consistent_redundant_code_observations"];
                return fix;
            }
        }
    }
    if let Some(assessment) = fix
        .code_quality
        .as_mut()
        .filter(|assessment| assessment.status == "no_position")
    {
        assessment.status = "unchecked";
        assessment.reason = "缺少完整标定权重，标准化残差门限未执行";
    }
    let sigma = residuals.sigma_m();
    if calibrated {
        fix.standardized_residual_sigma = residuals.standardized_sigma();
    }
    for (i, (group, group_indices)) in residuals.groups.into_iter().zip(indices).enumerate() {
        let Some(group) = group else { continue };
        let count = group.errors_m.len();
        fix.clock_biases.push(ClockBias {
            system: [rinex::System::Gps, rinex::System::Bds][i],
            bias_m: group.clock_m,
            provenance: "fitted_nuisance",
        });
        for (index, residual) in group_indices.into_iter().zip(group.errors_m) {
            fix.ranges[index].used = true;
            fix.ranges[index].residual_m = Some(residual);
            fix.ranges[index].standardized_residual =
                fix.ranges[index].code_sigma_m.map(|sigma| residual / sigma);
        }
        fix.used_counts[i] = count;
    }
    fix.uncertainty =
        Uncertainty::code_fit(&fit, calibrated, sigma, fix.standardized_residual_sigma);
    fix.code_residual_rms_m = (residuals.degrees_of_freedom > 0)
        .then(|| (residuals.sum_squares / residuals.observations as f64).sqrt());
    fix.residual_degrees_of_freedom = Some(residuals.degrees_of_freedom);
    fix.status = "available";
    fix.provenance = "derived";
    fix.reason = match selection {
        dual_frequency::Selection::IonosphereFree => "双频一阶无电离层码组合与广播星历的位置解",
        dual_frequency::Selection::SmoothedIonosphereFree(_) => {
            "载波平滑双频无电离层码组合与广播星历的位置解"
        }
        _ => "实测单频伪距与广播星历的位置解",
    };
    fix.missing_inputs.clear();
    fix.position_ecef_m = Some(point);
    fix.position_wgs84 = Some(point.into());
    fix.identifiable_2d = true;
    fix.reference_error = reference.map(|reference| {
        let enu = local_enu(reference, point);
        ReferenceError {
            reference_ecef_m: reference,
            horizontal_m: enu.horizontal_m,
            up_m: enu.up_m,
            spatial_m: enu.range_m,
        }
    });
    if matches!(selection, dual_frequency::Selection::Regular) {
        (fix.velocity, fix.doppler_cn0) = velocity::solve(
            &mut fix.ranges,
            &ephemerides,
            point,
            code_policy.map_or_else(velocity::Policy::default, |policy| policy.doppler),
        );
        if let Some(policy) = code_policy.filter(|policy| policy.compare_dual_doppler) {
            fix.dual_doppler = Some(velocity::dual::compare(
                epoch,
                &fix.ranges,
                &ephemerides,
                point,
                policy.doppler.residual_limit_m_s,
            ));
        }
    }
    fix
}

fn code_elevation_deg(range: &RangeObservation, receiver: Vector) -> Option<f64> {
    let (distance, _) = propagation::stationary_range(range.satellite_m, receiver, true)?;
    let satellite = propagation::rotate_to_receive(range.satellite_m, distance / C);
    let elevation = local_enu(receiver, satellite).elevation_deg;
    elevation.is_finite().then_some(elevation)
}

fn screen_code_elevation(
    groups: &mut [Vec<RangeObservation>; 2],
    indices: &mut [Vec<usize>; 2],
    rows: &mut [Range],
    receiver: Vector,
    minimum_elevation_deg: f64,
) -> bool {
    let mut removed = false;
    for (group, indices) in groups.iter_mut().zip(indices) {
        let mut index = indices.iter();
        group.retain(|range| {
            let row = &mut rows[*index.next().expect("matched code range index")];
            row.elevation_at_screen_deg = code_elevation_deg(range, receiver);
            row.reason = match row.elevation_at_screen_deg {
                Some(elevation) if elevation >= minimum_elevation_deg => return true,
                Some(_) => Some("低于设定的最低卫星仰角"),
                None => Some("无法从初解确定卫星仰角"),
            };
            row.doppler_reason = row.reason;
            removed = true;
            false
        });
        indices.retain(|&index| {
            rows[index]
                .elevation_at_screen_deg
                .is_some_and(|elevation| elevation >= minimum_elevation_deg)
        });
        if let [index] = indices.as_slice() {
            rows[*index].reason = Some("该星座仅有一条伪距，无法约束位置");
        }
    }
    removed
}

fn apply_code_weights(
    fix: &mut Fix,
    groups: &mut [Vec<RangeObservation>; 2],
    indices: &[Vec<usize>; 2],
    fit: &mut CodeEpochFit,
    point: &mut Vector,
    calibration: Option<&code_weights::Calibration>,
) -> bool {
    for (group, indices) in groups.iter().zip(indices) {
        for (range, &index) in group.iter().zip(indices) {
            fix.ranges[index].elevation_deg = code_elevation_deg(range, *point);
        }
    }
    let Some(calibration) = calibration else {
        return false;
    };
    let mut weighted = groups.clone();
    for (i, group) in weighted
        .iter_mut()
        .enumerate()
        .filter(|(_, group)| group.len() > 1)
    {
        for (range, &index) in group.iter_mut().zip(&indices[i]) {
            let row = &fix.ranges[index];
            let system = [rinex::System::Gps, rinex::System::Bds][i];
            let Some(sigma) = row.elevation_deg.and_then(|el| {
                calibration.sigma(
                    system,
                    el,
                    row.ionosphere_free_pair,
                    [row.cn0_db_hz, row.secondary_cn0_db_hz],
                )
            }) else {
                fix.code_weight_status = Some("标定表缺少参与星的仰角或载噪比区间，使用等权解");
                return false;
            };
            range.sigma_m = sigma;
        }
    }
    let result = fit_code_epoch(&weighted, *point);
    let Some(position) = result
        .position
        .filter(|&position| checked_ecef(position))
        .filter(|_| pdop(&result).is_some_and(|dop| dop <= MAX_GEOMETRY_DOP))
    else {
        fix.code_weight_status = Some("标定权重解未通过几何门限，使用等权解");
        return false;
    };
    for (group, indices) in weighted
        .iter()
        .zip(indices)
        .filter(|(group, _)| group.len() > 1)
    {
        for (range, &index) in group.iter().zip(indices) {
            fix.ranges[index].code_sigma_m = Some(range.sigma_m);
        }
    }
    fix.code_weight_status = Some("使用覆盖全部参与星的标定权重");
    *groups = weighted;
    *point = position;
    *fit = result;
    fix.condition_number = fit.condition;
    fix.pdop = pdop(fit);
    true
}

pub(super) fn capture_acceptance_inputs(
    input: &Request,
    engine_wasm_sha256: Option<&str>,
) -> Result<serde_json::Value, String> {
    let snapshot = validation::acceptance::InputSnapshot::capture(input, engine_wasm_sha256)?;
    serde_json::to_value(snapshot).map_err(|error| error.to_string())
}

pub(super) fn solve(input: Request, engine_wasm_sha256: Option<&str>) -> Result<Report, String> {
    validate_request(&input)?;
    let prepared = PreparedRinex::read(&input)?;
    let lineage = input
        .original_observation
        .as_deref()
        .map(|original| {
            rinex_origin::Mapping::verify(
                &prepared.source,
                &input.observation,
                original,
                input.bds_dual_secondary,
                input.gps_dual_civil,
            )
        })
        .transpose()?;
    let ionosphere = [input.gps_ionosphere, input.bds_ionosphere];
    let weather = input.troposphere.as_deref();
    let mut report = solve_config(&input, &prepared, ionosphere, weather, SolveMode::Primary);
    if input.compare_atmosphere {
        report.atmosphere_comparison =
            Some(atmosphere_comparison::compare(&input, &prepared, &report));
    }
    if input.compare_code_weights {
        let model = input
            .code_weight_calibration
            .as_ref()
            .ok_or("留出对照需要已生成的测距权重标定表")?;
        let mut holdout = code_weights::Holdout::new(model, &input.observation, &report.epochs);
        if !model.has_single_bins() {
            holdout.status = "unavailable";
            holdout.reason = "标定表缺少单频权重分箱";
        } else if holdout.status == "pending" {
            let equal = solve_config(
                &input,
                &prepared,
                ionosphere,
                weather,
                SolveMode::WeightComparison { calibrated: false },
            );
            let calibrated = solve_config(
                &input,
                &prepared,
                ionosphere,
                weather,
                SolveMode::WeightComparison { calibrated: true },
            );
            holdout.compare(&equal.epochs, &calibrated.epochs);
        }
        report.code_weight_holdout = Some(holdout);
    }
    if let Some(submission) = &input.field_acceptance_plan {
        let snapshot = validation::acceptance::InputSnapshot::capture(&input, engine_wasm_sha256)?;
        report.acceptance = Some(validation::acceptance::Assessment::evaluate(
            submission,
            snapshot,
            report.field_validation.as_ref(),
            &report.epochs,
        ));
    }
    if let Some(lineage) = lineage {
        for epoch in &mut report.epochs {
            lineage.remap(&mut epoch.rinex_observations)?;
            if let Some(handoff) = &mut epoch.velocity_observations {
                handoff.remap(&lineage)?;
            }
            if let Some(smoothed) = &mut epoch.carrier_smoothing {
                lineage.remap(&mut smoothed.rinex_observations)?;
            }
        }
        if let Some(dual) = &mut report.dual_frequency_comparison {
            dual.remap_observations(&lineage)?;
        }
        report.rinex_observation_lineage = Some(lineage.summary());
    }
    Ok(report)
}

enum SolveMode {
    Primary,
    PropagationComparison,
    WeightComparison { calibrated: bool },
}

fn validate_request(input: &Request) -> Result<(), String> {
    if input.navigation.is_empty() {
        return Err("实测伪距解算需要至少一个同历元 RINEX 3／4 广播星历文件".into());
    }
    if input
        .navigation_available_gps_s
        .as_ref()
        .is_some_and(|times| {
            times.len() != input.navigation.len()
                || times
                    .iter()
                    .flatten()
                    .any(|time| !time.is_finite() || *time < 0.0)
        })
    {
        return Err("广播文件可用时刻须按文件顺序给出 GPS 秒，未知填 null".into());
    }
    if let Some(receipts) = &input.navigation_receipts {
        if input.navigation_available_gps_s.is_some() {
            return Err("星历收件清单与独立的文件可用时刻数组只能选择一种".into());
        }
        receipts.validate(&input.navigation)?;
    }
    if [
        input.rtk_reference.is_some(),
        input.position_reference.is_some(),
        input.static_reference.is_some(),
    ]
    .into_iter()
    .filter(|&selected| selected)
    .count()
        > 1
    {
        return Err("请选择一种位置参考".into());
    }
    if input
        .troposphere
        .as_ref()
        .is_some_and(|rows| rows.iter().any(|row| !row.valid()))
    {
        return Err("气象记录需要来源、有效 GPS 时段、正站压及有效的可选湿延迟输入".into());
    }
    if input
        .minimum_elevation_deg
        .is_some_and(|minimum| !(0.0..=90.0).contains(&minimum))
    {
        return Err("最低卫星仰角须在 0° 到 90° 之间".into());
    }
    if input
        .same_toe_orbit_limit_m
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0)
    {
        return Err("同参考时刻星历的位置差门限须为大于 0 的有限米数".into());
    }
    if input
        .pre_toe_orbit_limit_m
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0)
    {
        return Err("参考时刻前星历的位置差门限须为大于 0 的有限米数".into());
    }
    if input
        .code_residual_limit_m
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0)
    {
        return Err("伪距残差门限须为大于 0 的有限米数".into());
    }
    if input
        .doppler_residual_limit_m_s
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0)
    {
        return Err("多普勒残差门限须为大于 0 的有限米每秒数".into());
    }
    if input.fallback_elevation_deg.is_some_and(|fallback| {
        !input
            .minimum_elevation_deg
            .is_some_and(|primary| fallback >= 0.0 && fallback < primary)
            || input.code_residual_limit_m.is_none()
    }) {
        return Err("回退仰角须低于主仰角且不小于 0°，并填写米制伪距残差门限".into());
    }
    if input
        .code_weight_calibration
        .as_ref()
        .is_some_and(|model| !model.valid())
    {
        return Err(
            "伪距权重标定须有来源、有效残差门限、正的测距标准差及互不重叠的仰角和载噪比区间".into(),
        );
    }
    if input.apply_dual_code_weights
        && (!input.compare_dual_frequency
            || !input
                .code_weight_calibration
                .as_ref()
                .is_some_and(code_weights::Calibration::has_dual_bins))
    {
        return Err("加权双频位置需要开启双频对照并提供双频码权重分箱".into());
    }
    if input
        .code_weight_training
        .as_ref()
        .is_some_and(|training| !training.valid())
    {
        return Err(
            "权重训练须有来源、不重叠的区间、至少三个样本和至少两个历元，残差门限如填写须为正数"
                .into(),
        );
    }
    if input.code_residual_standardized_limit.is_some_and(|limit| {
        !limit.is_finite()
            || limit <= 0.0
            || !input
                .code_weight_calibration
                .as_ref()
                .is_some_and(code_weights::Calibration::has_single_bins)
            || input.code_residual_limit_m.is_some()
    }) {
        return Err("标准化残差门限须为正数，须提供单频权重标定并留空米制门限".into());
    }
    if input.code_double_exclusion
        && input.code_residual_limit_m.is_none()
        && input.code_residual_standardized_limit.is_none()
    {
        return Err("双星剔除需要伪距残差门限".into());
    }
    if input
        .tdcp_residual_limit_m
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0)
    {
        return Err("载波相位残差门限须为大于 0 的有限米数".into());
    }
    if input
        .tdcp_doppler_limit_m
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0)
    {
        return Err("相位与多普勒测距差门限须为大于 0 的有限米数".into());
    }
    if input
        .dual_phase_doppler_limit_m
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0 || !input.compare_dual_frequency)
    {
        return Err("双频相位多普勒门限须为大于 0 的有限米数，并启用双频对照".into());
    }
    if input.dual_phase_doppler_common_mode && input.dual_phase_doppler_limit_m.is_none() {
        return Err("多星共模复核需要填写双频相位多普勒门限".into());
    }
    if input.dual_carrier_smoothing_window_s.is_some_and(|window| {
        !window.is_finite() || window <= 0.0 || input.dual_phase_doppler_limit_m.is_none()
    }) {
        return Err("双频载波平滑需要正的窗口秒数和双频相位多普勒门限".into());
    }
    if input.dual_smoothing_startup_limit_m.is_some_and(|limit| {
        !limit.is_finite() || limit <= 0.0 || input.dual_carrier_smoothing_window_s.is_none()
    }) {
        return Err("平滑启动检验需要正的码与载波差值门限和双频平滑窗口".into());
    }
    if input.dual_smoothing_code_limit_m.is_some_and(|limit| {
        !limit.is_finite() || limit <= 0.0 || input.dual_carrier_smoothing_window_s.is_none()
    }) {
        return Err("平滑码突变筛查需要正的米制门限和双频平滑窗口".into());
    }
    if input.tdcp_residual_limit_m.is_none() && input.tdcp_doppler_limit_m.is_some() {
        return Err("使用多普勒检查时需同时填写相位差分残差门限".into());
    }
    if input.tdcp_ephemeris_overlap_limit_m.is_some_and(|limit| {
        !limit.is_finite() || limit <= 0.0 || input.tdcp_residual_limit_m.is_none()
    }) {
        return Err("星历重叠复核需要正的轨道与钟差门限，并启用相位差分".into());
    }
    if input.tdcp_single_fault_exclusion && input.tdcp_residual_limit_m.is_none() {
        return Err("相位差分单星剔除需要填写相位差分残差门限".into());
    }
    if let Some(window_s) = input.carrier_smoothing_window_s {
        if !window_s.is_finite() || window_s <= 0.0 {
            return Err("载波相位平滑窗口须为大于 0 的有限秒数".into());
        }
        if input.tdcp_doppler_limit_m.is_none() {
            return Err("载波相位平滑需要启用相位差分和多普勒复核".into());
        }
    }
    Ok(())
}

struct PreparedRinex {
    source: observations::ObservationFile,
    nav: NavIndex,
    ionospheric_models: Vec<(rinex::BroadcastIonosphere, Option<f64>)>,
    reference: Option<Vector>,
    track: Option<rtk_reference::Track>,
    position_track: Option<validation::position_reference::Track>,
    reference_binding: Option<validation::reference_budget::Binding>,
    trajectory_pairing: Option<validation::trajectory_pairing::Pairing>,
}

impl PreparedRinex {
    fn read(input: &Request) -> Result<Self, String> {
        let mut source = observations::read_with_dual_selection(
            &input.observation,
            input.bds_dual_secondary,
            input.gps_dual_civil,
        )?;
        if let Some(name) = input.observation_archive_name.as_deref().filter(|_| {
            input.compare_dual_frequency
                || input.correct_doppler_atmosphere
                || input.tdcp_residual_limit_m.is_some()
        }) {
            source.verify_archive_cadence(name);
        }
        let mut nav = NavIndex {
            same_toe_orbit_limit_m: input.same_toe_orbit_limit_m,
            pre_toe_orbit_limit_m: input.pre_toe_orbit_limit_m,
            receipts_required: input.navigation_receipts.is_some(),
            ..NavIndex::default()
        };
        let mut ionospheric_models = Vec::new();
        for (index, file) in input.navigation.iter().enumerate() {
            let available = if let Some(receipts) = &input.navigation_receipts {
                let Some(time) = receipts.available(index) else {
                    continue;
                };
                Some(time)
            } else {
                input
                    .navigation_available_gps_s
                    .as_ref()
                    .and_then(|times| times[index])
            };
            let product = rinex::read_product(file)?;
            ionospheric_models.extend(
                product
                    .ionosphere
                    .into_iter()
                    .map(|model| (model, available)),
            );
            for mut record in product.ephemerides {
                record.available_gps_s = available;
                nav.orbits.entry(record.id()).or_default().push(record);
            }
            for mut notice in product.unhealthy {
                notice.file_available_gps_s = available;
                nav.unhealthy.entry(notice.id()).or_default().push(notice);
            }
            for mut record in product.gps_cnav_ephemerides {
                record.available_gps_s = available;
                nav.gps_cnav_orbits
                    .entry(record.id())
                    .or_default()
                    .push(record);
            }
            for mut notice in product.gps_cnav_unhealthy {
                notice.file_available_gps_s = available;
                nav.gps_cnav_unhealthy
                    .entry(notice.id())
                    .or_default()
                    .push(notice);
            }
        }
        for records in nav
            .orbits
            .values_mut()
            .chain(nav.gps_cnav_orbits.values_mut())
        {
            records.sort_by(|a, b| a.recency().total_cmp(&b.recency()));
        }
        let reference = input
            .static_reference
            .map(|reference| {
                let point = geodetic_to_ecef(Geodetic {
                    latitude_deg: reference.latitude_deg,
                    longitude_deg: reference.longitude_deg,
                    height_m: reference.ellipsoid_height_m,
                });
                if !(-90.0..=90.0).contains(&reference.latitude_deg)
                    || !(-180.0..=180.0).contains(&reference.longitude_deg)
                    || !checked_ecef(point)
                {
                    return Err("静止参考点的经纬度或椭球高无效".to_owned());
                }
                Ok(point)
            })
            .transpose()?;
        let track = input
            .rtk_reference
            .as_deref()
            .map(rtk_reference::read)
            .transpose()?;
        let position_track = input
            .position_reference
            .as_deref()
            .map(validation::position_reference::Track::read)
            .transpose()?;
        let reference_binding = input.position_reference.as_deref().map_or_else(
            || {
                validation::reference_budget::Binding::for_input(
                    input.static_reference,
                    input.rtk_reference.as_deref(),
                )
            },
            validation::reference_budget::Binding::independent_trajectory,
        );
        let matching_bounds = input
            .reference_error_budget
            .as_ref()
            .map(|budget| budget.pairing_bounds(reference_binding.as_ref()))
            .transpose()?
            .flatten();
        let trajectory_pairing = matching_bounds.map(|(tolerance, uncertainty)| {
            let observations = source.epochs.iter().map(|epoch| {
                source
                    .reference_epoch(epoch)
                    .map(|time| (time.gps_seconds, time.gps_picoseconds))
            });
            let references = track
                .iter()
                .flat_map(|track| track.samples().map(|(epoch, point)| (epoch, point.is_some())))
                .chain(
                    position_track
                        .iter()
                        .flat_map(|track| track.pairing_epochs()),
                );
            validation::trajectory_pairing::Pairing::new(
                observations,
                references,
                tolerance,
                uncertainty,
            )
        });
        Ok(Self {
            source,
            nav,
            ionospheric_models,
            reference,
            track,
            position_track,
            reference_binding,
            trajectory_pairing,
        })
    }
}

fn solve_config(
    input: &Request,
    prepared: &PreparedRinex,
    use_ionosphere: [bool; 2],
    troposphere: Option<&[Weather]>,
    mode: SolveMode,
) -> Report {
    let PreparedRinex {
        source,
        nav,
        ionospheric_models,
        reference,
        track,
        position_track,
        reference_binding,
        trajectory_pairing,
    } = prepared;
    let code_policy = match mode {
        SolveMode::WeightComparison { calibrated } => CodePolicy {
            minimum_elevation_deg: input.minimum_elevation_deg,
            fallback_elevation_deg: None,
            metric_limit: None,
            standardized_limit: None,
            double_exclusion: false,
            compare_solution_separation: false,
            compare_dual_doppler: false,
            doppler: velocity::Policy::default(),
            calibration: if calibrated {
                input.code_weight_calibration.as_ref()
            } else {
                None
            },
        },
        _ => CodePolicy {
            minimum_elevation_deg: input.minimum_elevation_deg,
            fallback_elevation_deg: input.fallback_elevation_deg,
            metric_limit: input.code_residual_limit_m,
            standardized_limit: input.code_residual_standardized_limit,
            double_exclusion: input.code_double_exclusion,
            compare_solution_separation: input.compare_code_solution_separation && matches!(mode, SolveMode::Primary),
            compare_dual_doppler: input.compare_dual_doppler && matches!(mode, SolveMode::Primary),
            doppler: velocity::Policy {
                residual_limit_m_s: input.doppler_residual_limit_m_s,
                compare_cn0: input.compare_doppler_cn0 && matches!(mode, SolveMode::Primary),
                apply_cn0: input.apply_doppler_cn0 && matches!(mode, SolveMode::Primary),
            },
            calibration: input
                .code_weight_calibration
                .as_ref()
                .filter(|model| model.has_single_bins()),
        },
    };
    let mut trainer = if matches!(mode, SolveMode::Primary) {
        input
            .code_weight_training
            .as_ref()
            .map(|training| code_weights::Trainer::new(training, input.minimum_elevation_deg))
    } else {
        None
    };
    let tdcp_limits = input.tdcp_residual_limit_m.map(|residual_m| tdcp::Limits {
        residual_m,
        doppler_difference_m: input.tdcp_doppler_limit_m,
        ephemeris_overlap_m: input.tdcp_ephemeris_overlap_limit_m,
        exclude_single_fault: input.tdcp_single_fault_exclusion,
    });
    let mut smoother = input
        .carrier_smoothing_window_s
        .map(carrier_smoothing::Smoother::new);
    let observation_sha256 = matches!(mode, SolveMode::Primary)
        .then(|| crate::bits::sha256_hex(input.observation.as_bytes()))
        .flatten();
    let marker_seed = source
        .approximate_marker_m
        .filter(|&point| checked_ecef(point));
    let mut seed = marker_seed;
    let obs_span = source
        .epochs
        .first()
        .zip(source.epochs.last())
        .map(|(first, last)| [first.gps_seconds, last.gps_seconds]);
    let train_dual = matches!(mode, SolveMode::Primary)
        && input
            .code_weight_training
            .as_ref()
            .is_some_and(code_weights::Training::has_dual_bins);
    let mut paired = ((input.compare_dual_frequency || train_dual)
        && matches!(mode, SolveMode::Primary))
    .then(|| {
        dual_frequency::Accumulator::new(
            input.compare_dual_frequency,
            input.dual_phase_doppler_limit_m,
            input.dual_phase_doppler_common_mode,
            observation_sha256.as_deref(),
            input.minimum_elevation_deg,
            input.fallback_elevation_deg,
            input.code_residual_limit_m,
            input.code_double_exclusion,
        )
    });
    if let Some((paired, window)) = paired.as_mut().zip(input.dual_carrier_smoothing_window_s) {
        paired.enable_smoothing(
            window,
            input.dual_smoothing_startup_limit_m,
            input.dual_smoothing_code_limit_m,
        );
    }
    if input.compare_dual_frequency && input.compare_code_weights {
        if let Some((paired, model)) = paired.as_mut().zip(input.code_weight_calibration.as_ref()) {
            paired.use_holdout(
                model,
                code_weights::Holdout::for_span(
                    model,
                    &input.observation,
                    source.epochs.len(),
                    obs_span,
                ),
            );
        }
    }
    if input.apply_dual_code_weights {
        if let Some((paired, model)) = paired.as_mut().zip(input.code_weight_calibration.as_ref()) {
            paired.apply_weights(
                model,
                code_weights::Holdout::for_span(
                    model,
                    &input.observation,
                    source.epochs.len(),
                    obs_span,
                ),
            );
        }
    }
    let mut available_epochs = 0;
    let mut velocity_epochs = 0;
    let mut matched_reference_epochs = 0;
    let mut epochs_without_clock_reference = 0;
    let mut velocity_reference = input
        .velocity_reference
        .as_deref()
        .filter(|_| matches!(mode, SolveMode::Primary))
        .map(|text| {
            let observations = source.epochs.iter().map(|epoch| {
                source
                    .reference_epoch(epoch)
                    .map(|time| (time.gps_seconds, time.gps_picoseconds))
            });
            validation::velocity_reference::Evaluation::new(
                text,
                input.correct_doppler_atmosphere,
                observations,
            )
        });
    let mut dual_doppler = code_policy
        .compare_dual_doppler
        .then(velocity::dual::Accumulator::default);
    let mut doppler_cn0 = (code_policy.doppler.compare_cn0 || code_policy.doppler.apply_cn0)
        .then(velocity::cn0::Accumulator::default);
    let speed_reference_source = if input.velocity_reference.is_some() {
        "independent_instantaneous_velocity"
    } else if input.static_reference.is_some() {
        "surveyed_static"
    } else {
        "unavailable"
    };
    let mut epochs = Vec::with_capacity(source.epochs.len());
    for (index, epoch) in source.epochs.iter().enumerate() {
        let reference_epoch = source.reference_epoch(epoch);
        epochs_without_clock_reference += usize::from(reference_epoch.is_none());
        let pair = trajectory_pairing
            .as_ref()
            .and_then(|pairing| pairing.at(index));
        let matched_time = if trajectory_pairing.is_some() {
            pair.map(validation::trajectory_pairing::Timing::epoch)
        } else {
            reference_epoch.map(|epoch| (epoch.gps_seconds, epoch.gps_picoseconds))
        };
        let reference = reference.or_else(|| {
            let time = matched_time?;
            track
                .as_ref()
                .and_then(|track| track.at(time.0, time.1))
                .or_else(|| position_track.as_ref()?.at(time))
        });
        let exact_reference = reference
            .filter(|_| pair.map_or(true, validation::trajectory_pairing::Timing::is_exact));
        matched_reference_epochs += usize::from(reference.is_some());
        let iono_models = std::array::from_fn(|i| {
            use_ionosphere[i].then(|| {
                let time = if nav.receipts_required {
                    reference_epoch
                        .ok_or(MISSING_NAVIGATION_RECEPTION_EPOCH)?
                        .gps_receipt_cutoff()
                } else {
                    reference_epoch.map_or_else(
                        || epoch.gps_seconds as f64 + epoch.gps_picoseconds as f64 * 1e-12,
                        |epoch| epoch.gps_seconds as f64 + epoch.gps_picoseconds as f64 * 1e-12,
                    )
                };
                ionosphere::at_epoch(
                    ionospheric_models,
                    [rinex::System::Gps, rinex::System::Bds][i],
                    time,
                )
            })
        });
        let meteorology = troposphere.map(|records| {
            let time = reference_epoch.ok_or("缺少可与气象资料对齐的 RINEX 接收时标")?;
            Weather::at_epoch_parts(records, time.gps_seconds, time.gps_picoseconds)
                .map(|record| (record, input.troposphere_mapping.unwrap_or_default()))
        });
        if let Some(paired) = &mut paired {
            let training = trainer
                .as_mut()
                .filter(|_| train_dual && exact_reference.is_some());
            paired.add_epoch(
                index,
                source,
                nav,
                marker_seed,
                reference,
                iono_models,
                meteorology,
                training,
            );
        }
        let mut fix = solve_epoch(
            epoch,
            source,
            nav,
            seed,
            reference,
            iono_models,
            meteorology,
            Some(code_policy),
        );
        fix.reference_position_epoch = pair;
        if let (Some(trainer), Some(reference)) = (&mut trainer, exact_reference) {
            trainer.add_epoch(index, &fix, reference, iono_models, meteorology);
        }
        if let Some(point) = fix.position_ecef_m {
            available_epochs += 1;
            seed = Some(point);
            fix.rinex_observations = carrier_smoothing::retained_observations(
                observation_sha256.as_deref(),
                index,
                fix.ranges
                    .iter()
                    .filter(|range| range.used)
                    .map(|range| (range.id.as_str(), None)),
            );
        }
        let matched_velocity = velocity_reference
            .as_mut()
            .and_then(|evaluation| evaluation.before(index, &fix));
        if input.correct_doppler_atmosphere {
            fix.doppler_atmosphere = Some(doppler_atmosphere::correct(
                &mut fix,
                epochs.last(),
                epoch.phase_break_before,
                source.continuity_interval_s(),
                nav,
                use_ionosphere.contains(&true) || troposphere.is_some(),
                code_policy.doppler,
            ));
        }
        if let Some((evaluation, matched)) = velocity_reference.as_mut().zip(matched_velocity) {
            fix.doppler_reference = evaluation.observe(matched, &fix);
        }
        if doppler_cn0.is_some() || dual_doppler.is_some() {
            let speed_reference = if input.velocity_reference.is_some() {
                fix.doppler_reference
                    .as_ref()
                    .map(validation::velocity_reference::EpochScore::reference_velocity)
            } else {
                input.static_reference.map(|_| [0.0; 3])
            };
            if let Some((comparison, epoch)) = dual_doppler.as_mut().zip(fix.dual_doppler.as_ref()) {
                comparison.observe(epoch, speed_reference);
            }
            if let Some(comparison) = doppler_cn0.as_mut() {
                comparison.observe(fix.doppler_cn0.as_ref(), speed_reference, code_policy.doppler.apply_cn0);
            }
        }
        velocity_epochs += usize::from(fix.velocity.ecef_m_s.is_some());
        if let Some(limits) = tdcp_limits {
            let previous = epochs
                .last()
                .zip(index.checked_sub(1).map(|i| &source.epochs[i]));
            fix.tdcp = Some(tdcp::solve(
                &mut fix,
                epoch,
                previous,
                source.continuity_interval_s(),
                limits,
                nav,
            ));
        }
        if let Some(smoother) = &mut smoother {
            let calibrated = fix
                .ranges
                .iter()
                .any(|range| range.used && range.code_sigma_m.is_some());
            fix.carrier_smoothing = Some(smoother.process(
                &mut fix,
                code_policy.residual_limit(calibrated),
                (observation_sha256.as_deref(), index),
            ));
        }
        if input.export_velocity_observations && matches!(mode, SolveMode::Primary) {
            fix.velocity_observations = Some(velocity_handoff::Handoff::from_fix(
                &fix, epochs.last(), index, observation_sha256.as_deref(),
            ));
        }
        epochs.push(fix);
    }
    let position_errors =
        validation::PositionErrors::from_samples(epochs.iter().filter_map(|row| {
            row.reference_error
                .as_ref()
                .map(validation::error_components)
        }));
    let compared_epochs = position_errors.epochs;
    let reference_rmse_m = position_errors.rmse_m;
    let reference_p95_3d_m = position_errors.p95_m.map(|value| value[2]);
    let reference_p99_3d_m = position_errors.p99_m.map(|value| value[2]);
    let reference_source = if track.is_some() {
        "rtk_fixed_gpst_ecef"
    } else if position_track.is_some() {
        "independent_trajectory_gpst_ecef"
    } else if reference.is_some() {
        "surveyed_static"
    } else {
        "unavailable"
    };
    let field_validation = matches!(mode, SolveMode::Primary).then(|| {
        let mut validation = validation::Validation::summarize(
            &epochs,
            source.declared_interval_s,
            reference_source,
            position_errors,
            reference_binding.clone(),
            input.reference_error_budget.as_ref(),
            trajectory_pairing
                .as_ref()
                .map_or(0, |pairs| pairs.maximum_separation_picoseconds()),
        );
        validation.doppler_dynamic_reference =
            velocity_reference.map(validation::velocity_reference::Evaluation::report);
        validation
    });
    Report {
        source: "rinex_receiver_code",
        rinex_observation_lineage: None,
        rinex_archive_cadence: source.archive_cadence.clone(),
        navigation_availability: if nav.receipts_required {
            "receipt_manifest_file_availability"
        } else if input
            .navigation_available_gps_s
            .as_ref()
            .is_some_and(|times| times.iter().all(Option::is_some))
        {
            "recorded_file_availability"
        } else {
            "archive_reconstruction"
        },
        navigation_receipts: input
            .navigation_receipts
            .as_ref()
            .map(|receipts| receipts.coverage(epochs_without_clock_reference)),
        static_reference: input.static_reference,
        rtk_coverage: track.as_ref().map(|track| ReferenceCoverage {
            fixed_epochs: track.fixed_count(),
            nonfixed_rows: track.nonfixed_rows,
            conflicting_quality_epochs: track.conflicting_quality_epochs,
            matched_observation_epochs: matched_reference_epochs,
            epochs_without_clock_reference,
        }),
        position_reference_coverage: position_track
            .as_ref()
            .map(|track| track.report(matched_reference_epochs, epochs_without_clock_reference)),
        reference_trajectory_pairing: trajectory_pairing
            .as_ref()
            .map(|pairs| pairs.coverage.clone()),
        available_epochs,
        velocity_epochs,
        compared_epochs,
        reference_rmse_m,
        reference_p95_3d_m,
        reference_p99_3d_m,
        field_validation,
        acceptance: None,
        gps_ionosphere: use_ionosphere[0].then(|| {
            summarize_ionosphere(
                epochs
                    .iter()
                    .filter_map(|epoch| epoch.gps_ionosphere.as_ref()),
            )
        }),
        bds_ionosphere: use_ionosphere[1].then(|| {
            summarize_ionosphere(
                epochs
                    .iter()
                    .filter_map(|epoch| epoch.bds_ionosphere.as_ref()),
            )
        }),
        troposphere: troposphere.map(|records| TroposphereCoverage {
            model: input.troposphere_mapping.unwrap_or_default().model(),
            records_expired_at_arrival: records
                .iter()
                .filter(|row| row.available_gps_s >= row.valid_until_gps_s)
                .count(),
            hydrostatic_epochs: epochs
                .iter()
                .filter(|epoch| {
                    epoch
                        .troposphere
                        .as_ref()
                        .is_some_and(|row| row.hydrostatic_satellites > 0)
                })
                .count(),
            wet_epochs: epochs
                .iter()
                .filter(|epoch| {
                    epoch
                        .troposphere
                        .as_ref()
                        .is_some_and(|row| row.wet_satellites > 0)
                })
                .count(),
            remaining_wet_bounded_epochs: epochs
                .iter()
                .filter_map(|epoch| epoch.troposphere.as_ref())
                .filter(|row| row.remaining_wet_bounded_satellites > 0)
                .count(),
            weather_selection_rejections: epochs
                .iter()
                .filter_map(|epoch| epoch.troposphere.as_ref()?.weather_selection_rejection)
                .fold(BTreeMap::new(), |mut counts, reason| {
                    *counts.entry(reason).or_default() += 1;
                    counts
                }),
        }),
        atmosphere_comparison: None,
        dual_frequency_comparison: paired
            .filter(|_| input.compare_dual_frequency)
            .map(dual_frequency::Accumulator::finish),
        code_quality: (code_policy.metric_limit.is_some()
            || code_policy.standardized_limit.is_some())
        .then(|| code_quality_comparison(code_policy, &epochs)),
        code_solution_separation: code_policy.compare_solution_separation.then(|| {
            solution_separation::summarize(epochs.iter().filter_map(|epoch| epoch.code_solution_separation.as_ref()))
        }),
        code_weight_source: code_policy.calibration.map(|model| model.source.clone()),
        code_weight_training: trainer.map(|trainer| trainer.finish(&input.observation, obs_span)),
        code_weight_holdout: None,
        doppler_atmosphere: input.correct_doppler_atmosphere.then(|| {
            doppler_atmosphere::summarize(
                &epochs,
                reference_source == "surveyed_static" && input.velocity_reference.is_none(),
            )
        }),
        dual_doppler_comparison: dual_doppler.map(|comparison| comparison.finish(epochs.len(), speed_reference_source)),
        doppler_cn0_comparison: doppler_cn0.map(|comparison| comparison.finish(speed_reference_source)),
        doppler_residual_screen: code_policy.doppler.residual_limit_m_s.map(|limit_m_s| {
            let mut epoch_status_counts = BTreeMap::new();
            for epoch in &epochs {
                *epoch_status_counts
                    .entry(epoch.velocity.residual_check_status())
                    .or_insert(0) += 1;
            }
            DopplerScreenSummary {
                limit_m_s,
                epoch_status_counts,
            }
        }),
        tdcp: tdcp_limits.map(|limits| tdcp::summarize(limits, &epochs)),
        carrier_smoothing: input
            .carrier_smoothing_window_s
            .map(|window| carrier_smoothing::summarize(window, &epochs)),
        epochs,
    }
}

#[derive(Serialize)]
struct DopplerScreenSummary {
    limit_m_s: f64,
    epoch_status_counts: BTreeMap<&'static str, usize>,
}

fn summarize_ionosphere<'a>(
    rows: impl Iterator<Item = &'a IonosphereEpoch>,
) -> IonosphereComparison {
    let mut applied_epochs = 0;
    let mut paired_reference_epochs = 0;
    let mut sum_square = [0.0, 0.0];
    for row in rows {
        applied_epochs += usize::from(row.applied_satellites > 0);
        if let (Some(base), Some(corrected)) = (
            row.baseline_reference_error_3d_m,
            row.corrected_reference_error_3d_m,
        ) {
            paired_reference_epochs += 1;
            sum_square[0] += base.powi(2);
            sum_square[1] += corrected.powi(2);
        }
    }
    let rmse = |axis: usize| {
        (paired_reference_epochs > 0)
            .then(|| (sum_square[axis] / paired_reference_epochs as f64).sqrt())
    };
    IonosphereComparison {
        applied_epochs,
        paired_reference_epochs,
        baseline_rmse_3d_m: rmse(0),
        corrected_rmse_3d_m: rmse(1),
    }
}

fn code_quality_comparison(policy: CodePolicy<'_>, epochs: &[Fix]) -> CodeQualityComparison {
    let mut result = CodeQualityComparison {
        provenance: "derived",
        residual_limit_m: policy.metric_limit,
        standardized_residual_limit: policy.standardized_limit,
        available_position_epochs: 0,
        no_baseline_position_epochs: 0,
        unchecked_epochs: 0,
        tested_epochs: 0,
        detected_anomaly_epochs: 0,
        consistent_epochs: 0,
        excluded_epochs: 0,
        double_excluded_epochs: policy.double_exclusion.then_some(0),
        withheld_epochs: 0,
        isolation_failures: IsolationFailures::default(),
        paired_reference_epochs: 0,
        baseline_rmse_3d_m: None,
        filtered_rmse_3d_m: None,
        baseline_p95_3d_m: None,
        filtered_p95_3d_m: None,
    };
    let mut baseline_errors = Vec::new();
    let mut filtered_errors = Vec::new();
    for epoch in epochs {
        let Some(assessment) = &epoch.code_quality else {
            continue;
        };
        result.available_position_epochs += usize::from(epoch.position_ecef_m.is_some());
        if let Some(test) = &assessment.residual_test {
            result.tested_epochs += 1;
            result.detected_anomaly_epochs += usize::from(test.anomaly_detected);
        }
        match assessment.status {
            "no_position" => result.no_baseline_position_epochs += 1,
            "unchecked" => result.unchecked_epochs += 1,
            "consistent" => result.consistent_epochs += 1,
            "excluded" => {
                result.excluded_epochs += 1;
                if let Some(total) = &mut result.double_excluded_epochs {
                    *total += usize::from(assessment.excluded_satellites.is_some());
                }
            }
            "withheld" => result.withheld_epochs += 1,
            _ => {}
        }
        use code_quality::IsolationFailure;
        match assessment.isolation_failure {
            Some(
                IsolationFailure::InsufficientRedundancy
                | IsolationFailure::InsufficientRedundancyForPair,
            ) => {
                result.isolation_failures.insufficient_redundancy += 1;
            }
            Some(IsolationFailure::AmbiguousCandidates) => {
                result.isolation_failures.ambiguous_candidates += 1;
            }
            Some(IsolationFailure::NoPassingCandidate | IsolationFailure::NoPassingPair) => {
                result.isolation_failures.no_passing_candidate += 1;
            }
            None => {}
        }
        if let (Some(baseline), Some(filtered)) = (
            assessment.baseline_reference_error_3d_m,
            &epoch.reference_error,
        ) {
            baseline_errors.push(baseline);
            filtered_errors.push(filtered.spatial_m);
        }
    }
    result.paired_reference_epochs = baseline_errors.len();
    let metrics = |errors: &mut Vec<f64>| {
        let count = errors.len();
        if count == 0 {
            return (None, None);
        }
        errors.sort_unstable_by(f64::total_cmp);
        let rmse = (errors.iter().map(|error| error.powi(2)).sum::<f64>() / count as f64).sqrt();
        (Some(rmse), Some(errors[(95 * count).div_ceil(100) - 1]))
    };
    (result.baseline_rmse_3d_m, result.baseline_p95_3d_m) = metrics(&mut baseline_errors);
    (result.filtered_rmse_3d_m, result.filtered_p95_3d_m) = metrics(&mut filtered_errors);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // Simulation fixture. Generate code times on circular GPS and BeiDou
    // trajectories with independent per-constellation receiver offsets.
    fn record(system: rinex::System, prn: u8, gps: f64, node: f64, phase: f64) -> rinex::Ephemeris {
        let local = gps - system.epoch_in_gps();
        let toe = local.div_euclid(16.0) * 16.0;
        rinex::Ephemeris {
            system,
            prn,
            toe,
            toc: toe,
            transmission: Some(toe - 600.0),
            product_epoch: None,
            available_gps_s: None,
            fit_half_s: 7200.0,
            clock: [0.000_031, 4.0e-12, 0.0],
            tgd: -3.7e-9,
            bds_tgd2_s: None,
            gps_cnav: None,
            m0: phase,
            dn: 0.0,
            ecc: 0.0,
            sqrt_a: 26_560_000.0_f64.sqrt(),
            omega0: node + crate::geodesy::EARTH_ROTATION_RAD_S * toe.rem_euclid(604_800.0),
            i0: 0.93,
            argument: 0.0,
            omega_dot: -8.0e-9,
            idot: 0.0,
            crs: 0.0,
            crc: 0.0,
            cuc: 0.0,
            cus: 0.0,
            cic: 0.0,
            cis: 0.0,
        }
    }

    pub(super) fn fixture(velocity: Option<Vector>) -> (observations::ObservationFile, NavIndex, Vector) {
        let header = |label: &str, value: &str| format!("{value:60}{label}\n");
        let mut text = header(
            "RINEX VERSION / TYPE",
            "     3.05           O: OBSERVATION DATA M",
        );
        text += &header("SYS / # / OBS TYPES", "G    2 C1C D1C");
        text += &header("SYS / # / OBS TYPES", "C    2 C2I D2I");
        text += &header("TIME OF FIRST OBS", " 2024 1 1 0 0 0.0000000 GPS");
        text += &header("END OF HEADER", "");
        let time_line = "> 2024 01 01 00 00  0.0000000  0";
        let epoch_line = format!("{time_line}  0\n");
        let epoch = observations::read(&(text.clone() + &epoch_line)).unwrap();
        let gps = epoch.epochs[0].gps_seconds as f64;
        let receiver = geodetic_to_ecef(Geodetic {
            longitude_deg: 0.0,
            latitude_deg: 0.0,
            height_m: 140.0,
        });
        let mut nav = NavIndex::default();
        text += &format!("{time_line}  5\n");
        for (sys, prn, node, phase, bias) in [
            (rinex::System::Gps, 3, 0.2, 0.2, 80.0),
            (rinex::System::Gps, 7, -0.85, -0.25, 80.0),
            (rinex::System::Gps, 11, 0.7, -0.75, 80.0),
            (rinex::System::Bds, 11, -0.05, -0.95, -470.0),
            (rinex::System::Bds, 12, 0.52, 0.85, -470.0),
        ] {
            let eph = record(sys, prn, gps, node, phase);
            let (state, _, travel) = super::super::light_path(eph, gps, receiver);
            let measured = C * travel + bias - C * (state.clock_s - eph.tgd);
            text += &format!("{}{:14.3}  ", eph.id(), measured);
            if let Some(velocity) = velocity {
                let pseudorange = |dt: f64| {
                    let point = std::array::from_fn(|i| receiver[i] + dt * velocity[i]);
                    let (satellite, _, transit) = super::super::light_path(eph, gps + dt, point);
                    C * (transit - satellite.clock_s)
                };
                let drift = if sys == rinex::System::Gps {
                    0.37
                } else {
                    -1.2
                };
                let rate = (pseudorange(0.1) - pseudorange(-0.1)) / 0.2 + drift;
                let doppler_hz = -rate * super::super::carrier(sys) as f64 / C;
                text += &format!("{doppler_hz:14.3}  ");
            }
            text.push('\n');
            nav.orbits.insert(eph.id(), vec![eph]);
        }
        (observations::read(&text).unwrap(), nav, receiver)
    }

    #[test]
    fn elevation_screen_withholds_position_when_remaining_code_geometry_is_insufficient() {
        let (file, nav, receiver) = fixture(None);
        let run = |minimum_elevation_deg| {
            solve_epoch(
                &file.epochs[0],
                &file,
                &nav,
                Some(receiver),
                None,
                [None; 2],
                None,
                Some(CodePolicy {
                    minimum_elevation_deg,
                    ..CodePolicy::default()
                }),
            )
        };
        let baseline = run(None);
        assert_eq!(baseline.status, "available");
        assert!(baseline
            .ranges
            .iter()
            .all(|row| row.elevation_at_screen_deg.is_none()));
        let screened = run(Some(90.0));
        assert_eq!(screened.status, "underdetermined");
        assert_eq!(screened.rank, 0);
        assert!(screened.position_ecef_m.is_none());
        assert!(screened.ranges.iter().all(|row| {
            !row.used
                && row
                    .elevation_at_screen_deg
                    .is_some_and(|angle| angle < 90.0)
                && row.reason == Some("低于设定的最低卫星仰角")
        }));
    }

    #[test]
    fn elevation_fallback_requires_a_residual_test_after_recovering_geometry() {
        let (mut file, mut nav, receiver) = fixture(None);
        let fallback_policy = Some(CodePolicy {
            minimum_elevation_deg: Some(90.0),
            fallback_elevation_deg: Some(0.0),
            metric_limit: Some(20.0),
            ..CodePolicy::default()
        });
        let run = |file: &observations::ObservationFile, nav: &NavIndex| {
            solve_epoch(
                &file.epochs[0],
                file,
                nav,
                Some(receiver),
                Some(receiver),
                [None; 2],
                None,
                fallback_policy,
            )
        };
        let no_redundancy = run(&file, &nav);
        assert!(no_redundancy.position_ecef_m.is_none());
        assert!(!no_redundancy.elevation_fallback.unwrap().recovered);

        let epoch = &mut file.epochs[0];
        let gps = epoch.gps_seconds as f64;
        let extra = record(rinex::System::Gps, 28, gps, -0.15, 0.61);
        let (satellite, _, travel) = super::super::light_path(extra, gps, receiver);
        let mut observation = epoch.observations[0].clone();
        observation.id = extra.id();
        observation.pseudorange_m = Some(C * travel + 80.0 - C * (satellite.clock_s - extra.tgd));
        nav.orbits.insert(extra.id(), vec![extra]);
        epoch.observations.push(observation);
        let recovered = run(&file, &nav);
        assert!(recovered.reference_error.as_ref().unwrap().spatial_m < 0.01);
        assert_eq!(recovered.rank, 3);
        assert_eq!(recovered.residual_degrees_of_freedom, Some(1));
        assert_eq!(recovered.code_quality.unwrap().status, "consistent");
        assert!(recovered.elevation_fallback.unwrap().recovered);
    }

    #[test]
    fn paired_code_positioning_removes_synthetic_dispersion_with_the_broadcast_clock_datum() {
        check_paired_code_positioning(observations::DualSignal::BdsI, 1268.520);
        check_paired_code_positioning(observations::DualSignal::BdsB2i, 1207.140);
    }

    #[test]
    fn civilian_gps_pair_uses_cnav_only_and_needs_the_two_inter_signal_corrections() {
        let (file, mut nav, receiver) = fixture(None);
        let time = file.epochs[0].gps_seconds as f64;
        let observation = &file.epochs[0].observations[0];
        let id = &observation.id;
        let mut ephemeris = nav.orbits[id][0];
        let missing_record = code_observation(
            &nav,
            time,
            time,
            id,
            observation.pseudorange_m.unwrap(),
            GroupDelay::GpsCnav { l2c_weight: 0.0 },
        );
        assert!(matches!(
            missing_record,
            Err(CodeUnavailable::Other("缺少该卫星的 GPS CNAV 星历"))
        ));

        ephemeris.tgd = 8e-9;
        ephemeris.gps_cnav = Some(rinex::GpsCnav {
            semimajor_axis_rate_m_s: 0.018,
            delta_mean_motion_rate_rad_s2: -2e-13,
            l1ca_isc_s: Some(3e-9),
            l2c_isc_s: Some(-6e-9),
        });
        nav.gps_cnav_orbits.insert(id.clone(), vec![ephemeris]);

        let gamma = (77.0_f64 / 60.0).powi(2);
        let primary_delay = ephemeris.tgd - 3e-9;
        let secondary_delay = ephemeris.tgd + 6e-9;
        let expected_if_delay = (gamma * primary_delay - secondary_delay) / (gamma - 1.0);
        let (satellite, _, travel) = super::super::light_path(ephemeris, time, receiver);
        let common = C * (travel - satellite.clock_s) + 80.0;
        let p1 = common + C * primary_delay + 12.0;
        let p2 = common + C * secondary_delay + gamma * 12.0;
        let combined = (gamma * p1 - p2) / (gamma - 1.0);
        let if_policy = GroupDelay::GpsCnav {
            l2c_weight: -1.0 / (gamma - 1.0),
        };
        let mono = code_observation(
            &nav,
            time,
            time,
            id,
            p1,
            GroupDelay::GpsCnav { l2c_weight: 0.0 },
        )
        .unwrap();
        let dual = code_observation(&nav, time, time, id, combined, if_policy).unwrap();
        assert!((mono.code_group_delay_s - primary_delay).abs() < 1e-20);
        assert!((dual.code_group_delay_s - expected_if_delay).abs() < 1e-20);
        assert!((dual.range.pseudorange_m - (C * travel + 80.0)).abs() < 1e-4);

        nav.gps_cnav_orbits.get_mut(id).unwrap()[0]
            .gps_cnav
            .as_mut()
            .unwrap()
            .l2c_isc_s = None;
        let missing_isc = code_observation(&nav, time, time, id, combined, if_policy);
        assert!(matches!(
            missing_isc,
            Err(CodeUnavailable::Other("GPS CNAV 缺少 L2C 码偏差"))
        ));
    }

    fn check_paired_code_positioning(bds_signal: observations::DualSignal, bds_secondary_mhz: f64) {
        let (mut file, mut nav, receiver) = fixture(None);
        let epoch = &mut file.epochs[0];
        let gps = epoch.gps_seconds as f64;
        let mut expected_bds_group_delays = BTreeMap::new();
        for (i, observation) in epoch.observations.iter_mut().enumerate() {
            let eph = &mut nav.orbits.get_mut(&observation.id).unwrap()[0];
            eph.tgd = (2.1 * i as f64 - 3.7) * 1e-9;
            let (satellite, _, travel) = super::super::light_path(*eph, gps, receiver);
            let (signal, gamma, second_group_delay, bias) = match observation.system {
                rinex::System::Gps => {
                    let gamma = (77.0_f64 / 60.0).powi(2);
                    (observations::DualSignal::GpsW, gamma, gamma * eph.tgd, 80.0)
                }
                rinex::System::Bds => {
                    let gamma = (1561.098_f64 / bds_secondary_mhz).powi(2);
                    let tgd2 = if bds_signal == observations::DualSignal::BdsB2i {
                        let delay = (1.8 * i as f64 - 3.1) * 1e-9;
                        eph.bds_tgd2_s = Some(delay);
                        delay
                    } else {
                        0.0
                    };
                    expected_bds_group_delays.insert(
                        observation.id.clone(),
                        (gamma * eph.tgd - tgd2) / (gamma - 1.0),
                    );
                    (bds_signal, gamma, tgd2, -470.0)
                }
                _ => unreachable!(),
            };
            let nondispersive_m = C * (travel - satellite.clock_s) + bias;
            let primary_ionosphere_m = [4.0, 17.0, 8.0, 13.0, 25.0][i];
            observation.dual_code = Some(observations::DualCode {
                signal,
                cn0_db_hz: [None; 2],
                carrier_phase: [None; 2],
                doppler_hz: [None; 2],
                pseudoranges_m: [
                    nondispersive_m + C * eph.tgd + primary_ionosphere_m,
                    nondispersive_m + C * second_group_delay + gamma * primary_ionosphere_m,
                ],
            });
        }
        let comparison = |file: &observations::ObservationFile,
                          nav: &NavIndex,
                          reference: Option<Vector>| {
            let mut report =
                dual_frequency::Accumulator::new(true, None, false, None, None, None, None, false);
            report.add_epoch(0, file, nav, None, reference, [None; 2], None, None);
            serde_json::to_value(report.finish()).unwrap()
        };
        let result = comparison(&file, &nav, Some(receiver));
        assert_eq!(result["common_reference_epochs"], 1, "{result}");
        assert!(result["mono_reference_p95_m"][2].as_f64().unwrap() > 1.0);
        assert!(
            result["ionosphere_free_reference_p95_m"][2]
                .as_f64()
                .unwrap()
                < 0.02
        );
        for pair in result["rows"][0]["pairs"].as_array().unwrap() {
            let id = pair["satellite"].as_str().unwrap();
            let actual = pair["ionosphere_free_group_delay_s"].as_f64().unwrap();
            let expected = expected_bds_group_delays.get(id).copied().unwrap_or(0.0);
            assert!(
                (actual - expected).abs() < 1e-20,
                "{id}: {actual} vs {expected}"
            );
        }
        let no_reference = comparison(&file, &nav, None);
        assert_eq!(no_reference["same_geometry_epochs"], 1);
        assert!(no_reference["ionosphere_free_reference_p95_m"].is_null());
        file.applied_code_biases.insert(b'C');
        let applied_bias = comparison(&file, &nav, Some(receiver));
        assert_eq!(applied_bias["common_reference_epochs"], 0);
        assert!(applied_bias["rows"][0]["pairs"][3]["ionosphere_free_group_delay_s"].is_null());

        if bds_signal == observations::DualSignal::BdsB2i {
            file.applied_code_biases.clear();
            let id = &file.epochs[0].observations[3].id;
            nav.orbits.get_mut(id).unwrap()[0].bds_tgd2_s = None;
            let missing = comparison(&file, &nav, Some(receiver));
            let pair = &missing["rows"][0]["pairs"][3];
            assert!(pair["ionosphere_free_group_delay_s"].is_null());
            assert_eq!(
                pair["ionosphere_free_reason"],
                "北斗 B1I/B2I 组合缺少广播 TGD2"
            );
            assert_eq!(missing["common_reference_epochs"], 0);
        }
    }

    #[test]
    fn jointly_fits_five_codes_with_separate_clock_biases_and_no_reference() {
        let (file, nav, receiver) = fixture(None);
        let fix = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            None,
            [None; 2],
            None,
            None,
        );
        assert_eq!(fix.status, "available", "{} {:?}", fix.reason, fix.pdop);
        assert_eq!(fix.used_counts, [3, 2]);
        assert_eq!(fix.rank, 3);
        let delta = local_enu(receiver, fix.position_ecef_m.unwrap());
        assert!(delta.range_m < 0.08, "{}", delta.range_m);
        assert!((fix.clock_biases[0].bias_m - 80.0).abs() < 0.08);
        assert!((fix.clock_biases[1].bias_m + 470.0).abs() < 0.08);
        assert!(fix.reference_error.is_none());
        assert!(fix.uncertainty.axes.is_empty());
        assert!(fix.uncertainty.formal_position_covariance_ecef_m2.is_none());
        assert_eq!(fix.residual_degrees_of_freedom, Some(0));
        assert!(fix.velocity.ecef_m_s.is_none());
    }

    #[test]
    fn withholds_a_point_when_navigation_or_clock_geometry_is_missing() {
        let (file, mut nav, receiver) = fixture(None);
        nav.orbits.remove("C12");
        let partial = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            Some(receiver),
            Some(receiver),
            [None; 2],
            None,
            None,
        );
        assert_eq!(partial.status, "underdetermined");
        assert!(partial.rank < 3);
        assert!(partial.position_ecef_m.is_none());
        assert!(partial.reference_error.is_none());
        assert!(partial
            .ranges
            .iter()
            .any(|range| range.id == "C12" && range.reason.is_some()));
        let empty = solve_epoch(
            &file.epochs[0],
            &file,
            &NavIndex::default(),
            None,
            None,
            [None; 2],
            None,
            None,
        );
        assert_eq!(empty.status, "unavailable");
        assert_eq!(empty.rank, 0);
        assert!(empty.position_ecef_m.is_none());
    }

    #[test]
    fn checks_broadcast_health_in_receive_order_and_requires_a_new_healthy_ephemeris() {
        let (file, mut nav, receiver) = fixture(None);
        let observed = file.epochs[0].gps_seconds as f64;
        let id = "C12";
        let healthy = nav.orbits[id][0];
        let notice = rinex::UnhealthyBroadcast {
            system: rinex::System::Bds,
            prn: 12,
            health_code: 1,
            gps_cnav_alert: false,
            transmission_gps_s: observed - 40.0,
            file_available_gps_s: Some(observed + 1.0),
        };
        let solve = |nav: &NavIndex| {
            solve_epoch(
                &file.epochs[0],
                &file,
                nav,
                None,
                Some(receiver),
                [None; 2],
                None,
                None,
            )
        };
        nav.unhealthy.insert(id.into(), vec![notice]);
        assert_eq!(solve(&nav).status, "available");

        nav.unhealthy.get_mut(id).unwrap()[0].file_available_gps_s = Some(observed - 1.0);
        let blocked = solve(&nav);
        assert!(blocked.position_ecef_m.is_none());
        let range = blocked.ranges.iter().find(|range| range.id == id).unwrap();
        assert!(!range.used);
        assert_eq!(range.broadcast_health_exclusion.unwrap().health_code, 1);

        let system_offset = rinex::System::Bds.epoch_in_gps();
        let mut renewed = healthy;
        renewed.transmission = Some(notice.transmission_gps_s - system_offset);
        nav.orbits.get_mut(id).unwrap().push(renewed);
        assert!(solve(&nav).position_ecef_m.is_none());

        renewed.transmission = Some(observed - 2.0 - system_offset);
        nav.orbits.get_mut(id).unwrap().push(renewed);
        let restored = solve(&nav);
        let range = restored.ranges.iter().find(|range| range.id == id).unwrap();
        assert_eq!(restored.status, "available");
        assert!(range.used && range.broadcast_health_exclusion.is_none());
    }

    #[test]
    fn rejects_conflicting_broadcast_copies_with_the_same_timestamp() {
        let (file, mut nav, _) = fixture(None);
        let copies = nav.orbits.get_mut("C12").unwrap();
        let mut conflicting = copies[0];
        conflicting.tgd += 1e-7;
        copies.push(conflicting);
        let fix = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            None,
            [None; 2],
            None,
            None,
        );
        assert!(fix.position_ecef_m.is_none());
        assert!(
            fix.ranges
                .iter()
                .any(|range| range.id == "C12"
                    && range.reason == Some("同发射历元的广播星历参数冲突"))
        );
    }

    #[test]
    fn checks_repeated_same_toe_orbits_against_an_available_earlier_transmission() {
        let (file, mut nav, receiver) = fixture(None);
        let epoch = &file.epochs[0];
        let at = epoch.gps_seconds as f64;
        let id = "C12";
        let original = nav.orbits[id][0];
        let first = original.transmission.unwrap();
        let wrong = rinex::Ephemeris {
            transmission: Some(first + 30.0),
            omega0: original.omega0 + 0.1,
            ..original
        };
        nav.orbits.get_mut(id).unwrap().extend([
            wrong,
            rinex::Ephemeris {
                transmission: Some(first + 60.0),
                ..wrong
            },
        ]);
        nav.same_toe_orbit_limit_m = Some(1_000.0);
        let solve = |nav: &NavIndex| {
            solve_epoch(
                epoch,
                &file,
                nav,
                None,
                Some(receiver),
                [None; 2],
                None,
                None,
            )
        };
        let screened = solve(&nav);
        let range = screened.ranges.iter().find(|range| range.id == id).unwrap();
        let evidence = range.broadcast_orbit_exclusion.unwrap();
        assert!(evidence.separation_m > 1_000_000.0);
        assert_eq!(
            evidence.earlier_transmission_gps_s,
            original.transmitted_gps_s().unwrap()
        );
        assert_eq!(
            evidence.selected_transmission_gps_s,
            wrong.transmitted_gps_s().unwrap() + 30.0
        );
        assert!(!range.used && range.corrected_pseudorange_m.is_none());
        assert!(screened.position_ecef_m.is_none());

        nav.orbits.get_mut(id).unwrap()[0].available_gps_s = Some(at + 1.0);
        assert!(solve(&nav)
            .ranges
            .iter()
            .find(|range| range.id == id)
            .unwrap()
            .broadcast_orbit_exclusion
            .is_none());

        let records = nav.orbits.get_mut(id).unwrap();
        records[0].available_gps_s = None;
        records.push(rinex::Ephemeris {
            transmission: Some(first + 90.0),
            ..original
        });
        let recovered = solve(&nav);
        assert_eq!(recovered.status, "available");
        assert!(recovered.ranges.iter().any(|range| range.id == id
            && range.used
            && range.broadcast_orbit_exclusion.is_none()));
    }

    #[test]
    fn checks_early_orbit_against_a_prior_broadcast_after_its_reference_time() {
        let (file, mut nav, _) = fixture(None);
        let epoch = &file.epochs[0];
        let sample = epoch
            .observations
            .iter()
            .find(|obs| obs.id == "C12")
            .unwrap();
        let gps = epoch.gps_seconds as f64;
        let original = nav.orbits[&sample.id][0];
        let offset = original.system.epoch_in_gps();
        let past = rinex::Ephemeris {
            transmission: Some(original.toe),
            ..original
        };
        let early = rinex::Ephemeris {
            toe: original.toe + 32.0,
            transmission: Some(gps - offset - 1.0),
            omega0: original.omega0 + 0.1,
            ..original
        };
        nav.orbits.insert(sample.id.clone(), vec![past, early]);
        nav.pre_toe_orbit_limit_m = Some(1_000.0);
        let check = |nav: &NavIndex, t| {
            code_observation(
                nav,
                t,
                t,
                &sample.id,
                sample.pseudorange_m.unwrap(),
                GroupDelay::Legacy([1.0, 0.0]),
            )
        };
        let Err(CodeUnavailable::OrbitDisagreement(evidence)) = check(&nav, gps) else {
            panic!("expected the early broadcast to disagree");
        };
        assert!(evidence.separation_m > 1_000_000.0);
        assert!(evidence.emission_gps_s < evidence.toe_gps_s);
        assert_eq!(evidence.earlier_toe_gps_s, Some(past.toe + offset));
        assert!(check(&nav, early.toe + offset + 1.0).is_ok());

        nav.orbits.get_mut(&sample.id).unwrap()[0] = original;
        assert!(
            check(&nav, gps).is_ok(),
            "a prior early upload is not a settled comparison"
        );
        nav.orbits.get_mut(&sample.id).unwrap()[0] = rinex::Ephemeris {
            available_gps_s: Some(gps + 1.0),
            ..past
        };
        assert!(check(&nav, gps).is_ok(), "the prior file was not available");
    }

    #[test]
    fn resolves_doppler_velocity_and_rejects_rank_loss_without_losing_a_code_fix() {
        let truth = [2.0, -18.0, 27.0];
        let (mut file, nav, _) = fixture(Some(truth));
        let result = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            None,
            [None; 2],
            None,
            None,
        );
        let speed = result.velocity.ecef_m_s.unwrap();
        let error = norm(std::array::from_fn(|i| speed[i] - truth[i]));
        assert!(error < 0.02, "{speed:?}, error {error}");
        assert!(result.ranges.iter().all(|row| row.doppler_used));
        let absent = file.epochs[0]
            .observations
            .iter_mut()
            .find(|row| row.id == "C12")
            .unwrap();
        absent.doppler_hz = None;
        let incomplete = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            None,
            [None; 2],
            None,
            None,
        );
        assert!(incomplete.position_ecef_m.is_some());
        assert!(incomplete.velocity.ecef_m_s.is_none());
    }

    #[test]
    fn corrects_gps_slant_delay_and_does_not_substitute_missing_coefficients() {
        let (mut file, nav, receiver) = fixture(None);
        let gpst = file.epochs[0].gps_seconds as f64;
        let model = rinex::BroadcastIonosphere {
            system: rinex::System::Gps,
            alpha: [0.0; 4],
            beta: [90_000.0, 0.0, 0.0, 0.0],
            transmitted_gps_s: Some(gpst - 2400.0),
            file_generated_gps_s: None,
            source_prn: None,
            source_hour_bdt: None,
        };
        for observation in &mut file.epochs[0].observations {
            if observation.system == rinex::System::Gps {
                let eph = nav.orbits[&observation.id][0];
                let (_, received, _) = super::super::light_path(eph, gpst, receiver);
                let angle = local_enu(receiver, received).elevation_deg / 180.0;
                let slant_delay = 5e-9 * C * (1.0 + 16.0 * (0.53 - angle).powi(3));
                observation.pseudorange_m = observation.pseudorange_m.map(|p| p + slant_delay);
            }
        }
        let baseline = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            Some(receiver),
            [None; 2],
            None,
            None,
        );
        let corrected = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            Some(receiver),
            [Some(Ok(model)), None],
            None,
            None,
        );
        let baseline_error = baseline.reference_error.unwrap().spatial_m;
        let corrected_error = corrected.reference_error.unwrap().spatial_m;
        assert_eq!(corrected.gps_ionosphere.unwrap().applied_satellites, 3);
        assert!(
            corrected_error < 0.08 && corrected_error < baseline_error,
            "{baseline_error} to {corrected_error}"
        );
        let missing = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            Some(receiver),
            [Some(Err("缺少电离层系数")), None],
            None,
            None,
        );
        assert_eq!(missing.position_ecef_m, baseline.position_ecef_m);
        assert_eq!(missing.gps_ionosphere.unwrap().applied_satellites, 0);
    }

    #[test]
    fn corrects_injected_neutral_delays_for_both_constellations() {
        let (mut file, nav, receiver) = fixture(None);
        let gpst = file.epochs[0].gps_seconds as f64;
        let weather = Weather {
            source: "synthetic fixture".into(),
            available_gps_s: gpst - 20.0,
            valid_from_gps_s: gpst - 20.0,
            valid_until_gps_s: gpst + 20.0,
            pressure_hpa: 1000.0,
            temperature_k: Some(290.0),
            vapor_pressure_hpa: Some(12.0),
            wet_zenith_delay_budget: None,
        };
        let zenith_m = 2.2768 / (1.0 - 0.00266 - 0.00028 * 0.140) + 0.119613165517;
        for observation in &mut file.epochs[0].observations {
            let (_, satellite, _) =
                super::super::light_path(nav.orbits[&observation.id][0], gpst, receiver);
            let elevation = local_enu(receiver, satellite).elevation_deg;
            if elevation > 5.0 {
                let mapping = 1.001 / (0.002001 + elevation.to_radians().sin().powi(2)).sqrt();
                observation.pseudorange_m = observation
                    .pseudorange_m
                    .map(|value| value + zenith_m * mapping);
            }
        }
        let epoch = &file.epochs[0];
        let baseline = solve_epoch(
            epoch,
            &file,
            &nav,
            None,
            Some(receiver),
            [None; 2],
            None,
            None,
        );
        let corrected = solve_epoch(
            epoch,
            &file,
            &nav,
            None,
            Some(receiver),
            [None; 2],
            Some(Ok((&weather, SlantMapping::BlackEisner))),
            None,
        );
        let missing = solve_epoch(
            epoch,
            &file,
            &nav,
            None,
            Some(receiver),
            [None; 2],
            Some(Err("气象缺测")),
            None,
        );
        let actual = corrected.reference_error.unwrap().spatial_m;
        let prior = baseline.reference_error.unwrap().spatial_m;
        assert!(actual < 0.08 && actual < prior, "{prior} to {actual}");
        for prefix in ['G', 'C'] {
            assert!(corrected
                .ranges
                .iter()
                .any(|range| range.id.starts_with(prefix)
                    && range
                        .tropospheric_delay
                        .is_some_and(|delay| delay.wet_m.is_some())));
        }
        assert_eq!(missing.position_ecef_m, baseline.position_ecef_m);
        assert_eq!(missing.troposphere.unwrap().hydrostatic_satellites, 0);
    }

    #[test]
    fn carrier_atmosphere_uses_opposite_ionosphere_sign_and_refuses_coverage_steps() {
        let (file, _, _) = fixture(None);
        let observation = &file.epochs[0].observations[0];
        let mut old = Range::unavailable(observation);
        let mut new = Range::unavailable(observation);
        assert_eq!(new.phase_atmosphere_delta(&old), Ok(None));
        old.ionospheric_delay_m = Some(2.0);
        new.ionospheric_delay_m = Some(2.6);
        old.tropospheric_delay = Some(SlantDelay {
            hydrostatic_m: 3.0,
            wet_m: Some(0.5),
            remaining_wet_delay_m: None,
        });
        new.tropospheric_delay = Some(SlantDelay {
            hydrostatic_m: 3.1,
            wet_m: Some(0.6),
            remaining_wet_delay_m: None,
        });
        let delta = new.phase_atmosphere_delta(&old).unwrap().unwrap();
        assert!((delta + 0.4).abs() < 1e-12);
        new.tropospheric_delay.as_mut().unwrap().wet_m = None;
        assert!(new.phase_atmosphere_delta(&old).is_err());
    }

    #[test]
    fn fitted_code_weights_and_residual_gate_use_the_same_sigmas() {
        let (mut file, mut nav, receiver) = fixture(None);
        let epoch = &mut file.epochs[0];
        let gps_s = epoch.gps_seconds as f64;
        let mut noisy = epoch.observations[0].clone();
        let eph = record(rinex::System::Gps, 13, gps_s, 0.55, 0.55);
        let (satellite, _, transit) = super::super::light_path(eph, gps_s, receiver);
        noisy.id = eph.id();
        noisy.pseudorange_m = Some(C * transit + 80.0 - C * (satellite.clock_s - eph.tgd) + 15.0);
        noisy.cn0_db_hz = Some(25.0);
        for observation in &mut epoch.observations {
            observation.cn0_db_hz = Some(45.0);
        }
        nav.orbits.insert(noisy.id.clone(), vec![eph]);
        epoch.observations.push(noisy);
        let calibration: code_weights::Calibration = serde_json::from_value(serde_json::json!({
            "source":"synthetic independent weights fixture",
            "training_observation_sha256":crate::bits::sha256_hex(b"synthetic training capture"),
            "training_gps_seconds":[epoch.gps_seconds-100,epoch.gps_seconds-1],
            "bins":[
                {"system":"GPS","elevation_deg":[0,90],"cn0_db_hz":[20,30],"sigma_m":15.0},
                {"system":"GPS","elevation_deg":[0,90],"cn0_db_hz":[30,60],"sigma_m":1.0},
                {"system":"BDS","elevation_deg":[0,90],"cn0_db_hz":[30,60],"sigma_m":1.0},
            ],
        }))
        .unwrap();
        assert!(calibration.valid());
        let epoch = &file.epochs[0];
        let baseline = solve_epoch(
            epoch,
            &file,
            &nav,
            None,
            Some(receiver),
            [None; 2],
            None,
            None,
        );
        let weighted = solve_epoch(
            epoch,
            &file,
            &nav,
            None,
            Some(receiver),
            [None; 2],
            None,
            Some(CodePolicy {
                metric_limit: None,
                standardized_limit: Some(2.0),
                calibration: Some(&calibration),
                ..CodePolicy::default()
            }),
        );
        assert_eq!(
            weighted.code_weight_status,
            Some("使用覆盖全部参与星的标定权重")
        );
        let base_error = baseline.reference_error.as_ref().unwrap().spatial_m;
        let weighted_error = weighted.reference_error.as_ref().unwrap().spatial_m;
        assert!(
            weighted_error < base_error,
            "{base_error} to {weighted_error}"
        );
        assert_eq!(weighted.code_quality.as_ref().unwrap().status, "consistent");
        let quality = serde_json::to_value(&weighted.code_quality).unwrap();
        assert_eq!(quality["residual_test"]["scale"], "standardized");
        assert_eq!(quality["residual_test"]["limit"], 2.0);
        assert_eq!(quality["residual_test"]["anomaly_detected"], false);
        assert!(quality["isolation_failure"].is_null());
        assert!(weighted
            .uncertainty
            .formal_position_covariance_ecef_m2
            .is_some());
        let row = weighted.ranges.iter().find(|row| row.id == "G13").unwrap();
        assert_eq!(row.code_sigma_m, Some(15.0));
        assert!(
            (row.standardized_residual.unwrap() - row.residual_m.unwrap() / 15.0).abs() < 1e-12
        );
        assert!((baseline.pdop.unwrap() - weighted.pdop.unwrap()).abs() < 1e-4);
        let baseline = std::slice::from_ref(&baseline);
        let weighted = std::slice::from_ref(&weighted);
        let mut holdout =
            code_weights::Holdout::new(&calibration, "synthetic other recording", weighted);
        assert_eq!(holdout.status, "pending");
        holdout.compare(baseline, weighted);
        let result = serde_json::to_value(holdout).unwrap();
        assert_eq!(result["status"], "available");
        assert_eq!(result["common_epochs"], 1);
        assert!(
            result["calibrated_p95_m"][2].as_f64().unwrap()
                < result["equal_weight_p95_m"][2].as_f64().unwrap()
        );
        let same_capture =
            code_weights::Holdout::new(&calibration, "synthetic training capture", weighted);
        assert_eq!(same_capture.status, "unavailable");
    }

    #[test]
    fn trains_ranges_at_independent_geometry_and_keeps_unsampled_bins_empty() {
        let (mut file, mut nav, reference) = fixture(None);
        let start = file.epochs[0].gps_seconds;
        let eph = record(rinex::System::Gps, 13, start as f64, 0.55, 0.55);
        let mut extra = file.epochs[0].observations[0].clone();
        extra.id = eph.id();
        nav.orbits.insert(extra.id.clone(), vec![eph]);
        file.epochs[0].observations.push(extra);
        let mut training_config = serde_json::json!({
            "source":"synthetic known reference training", "minimum_samples":3, "minimum_epochs":3,
            "bins":[
                {"system":"GPS","elevation_deg":[0,90],"cn0_db_hz":[20,30]},
                {"system":"BDS","elevation_deg":[0,90],"cn0_db_hz":[30,60]}
            ]
        });
        let config = serde_json::from_value(training_config.clone()).unwrap();
        let mut trainer = code_weights::Trainer::new(&config, None);
        training_config["max_abs_reference_residual_m"] = serde_json::json!(20.0);
        let screened_config = serde_json::from_value(training_config).unwrap();
        let mut screened = code_weights::Trainer::new(&screened_config, None);
        for elapsed in 0..4 {
            let epoch = &mut file.epochs[0];
            epoch.gps_seconds = start + elapsed as i64;
            for observation in &mut epoch.observations {
                let weak = observation.id == "G13";
                observation.cn0_db_hz = Some(if weak { 25.0 } else { 45.0 });
                let eph = nav.orbits[&observation.id][0];
                let (satellite, _, transit) =
                    super::super::light_path(eph, epoch.gps_seconds as f64, reference);
                let noise_m = if weak && elapsed == 3 {
                    1200.0
                } else if weak {
                    12.0 + 3.0 * elapsed as f64
                } else {
                    0.0
                };
                observation.pseudorange_m =
                    Some(C * transit + 80.0 - C * (satellite.clock_s - eph.tgd) + noise_m);
            }
            let fix = solve_epoch(
                &file.epochs[0],
                &file,
                &nav,
                None,
                Some(reference),
                [None; 2],
                None,
                None,
            );
            if elapsed < 3 {
                trainer.add_epoch(elapsed, &fix, reference, [None; 2], None);
            }
            screened.add_epoch(elapsed, &fix, reference, [None; 2], None);
        }
        let result = serde_json::to_value(
            trainer.finish("synthetic training capture", Some([start, start + 2])),
        )
        .unwrap();
        let expected = ((12.0_f64.powi(2) + 15.0_f64.powi(2) + 18.0_f64.powi(2)) / 3.0).sqrt();
        let sigma = result["calibration"]["bins"][0]["sigma_m"]
            .as_f64()
            .unwrap();
        assert!((sigma - expected).abs() < 0.03, "{sigma} / {expected}");
        assert_eq!(result["bins"][0]["epochs"], 3);
        assert!(result["bins"][1]["sigma_m"].is_null());
        assert_eq!(
            result["calibration"]["training_gps_seconds"],
            serde_json::json!([start, start + 2])
        );
        let screened = serde_json::to_value(screened.finish(
            "synthetic training capture with outlier",
            Some([start, start + 3]),
        ))
        .unwrap();
        assert_eq!(screened["rejected_samples"], 1);
        let bin = &screened["bins"][0];
        assert_eq!(bin["epochs"], 3);
        assert_eq!(bin["samples"], 3);
        assert_eq!(bin["rejected_samples"], 1);
        assert_eq!(bin["sigma_m"], sigma);
        assert_eq!(bin["largest_rejected_residual"]["satellite"], "G13");
        assert_eq!(
            bin["largest_rejected_residual"]["observation_gps_seconds"],
            start + 3
        );
        assert_eq!(
            screened["calibration"]["max_abs_reference_residual_m"],
            20.0
        );
    }

    #[test]
    fn checks_no_residual_when_all_five_codes_are_needed() {
        let (file, nav, receiver) = fixture(None);
        let fix = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            Some(receiver),
            None,
            [None; 2],
            None,
            Some(CodePolicy {
                metric_limit: Some(2.0),
                ..CodePolicy::default()
            }),
        );
        let check = fix.code_quality.unwrap();
        assert_eq!(check.status, "unchecked");
        assert!(check.baseline_residual_sigma_m.is_none());
        assert_eq!(check.baseline_residual_degrees_of_freedom, Some(0));
        assert!(check.residual_test.is_none());
        assert!(check.isolation_failure.is_none());
        assert!(fix.position_ecef_m.is_some());
    }
}
