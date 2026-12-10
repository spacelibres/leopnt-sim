//! Single-epoch code positioning with receiver-clock parameters per constellation.
pub(crate) mod carrier_smoothing;
mod code_quality;
mod ionosphere;
mod tdcp;
mod velocity;

use super::{checked_ecef, observations, orbit, propagation, rinex, rtk_reference, scale, Vector, C};
use crate::{
    geodesy::{ecef_to_geodetic, geodetic_to_ecef, local_enu, Geodetic, WGS84_MEAN_RADIUS_M},
    navigation::{
        stationary::{fit_code_epoch, CodeEpochFit},
        RangeObservation,
    },
    simulation::numerics::norm,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// Publication policy for this unweighted single-frequency baseline.
const MAX_GEOMETRY_DOP: f64 = 20.0;

#[derive(Deserialize)]
pub(in crate::simulation) struct Request {
    observation: String,
    navigation: Vec<String>,
    static_reference: Option<Coordinates>,
    rtk_reference: Option<String>,
    #[serde(default)]
    gps_ionosphere: bool,
    code_residual_limit_m: Option<f64>,
    tdcp_residual_limit_m: Option<f64>,
    tdcp_doppler_limit_m: Option<f64>,
    carrier_smoothing_window_s: Option<f64>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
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
    static_reference: Option<Coordinates>,
    rtk_coverage: Option<ReferenceCoverage>,
    available_epochs: usize,
    velocity_epochs: usize,
    compared_epochs: usize,
    reference_rmse_m: Option<[f64; 3]>,
    reference_p95_3d_m: Option<f64>,
    reference_p99_3d_m: Option<f64>,
    gps_ionosphere: Option<IonosphereComparison>,
    code_quality: Option<CodeQualityComparison>,
    tdcp: Option<tdcp::Summary>,
    carrier_smoothing: Option<carrier_smoothing::Summary>,
    epochs: Vec<Fix>,
}

#[derive(Serialize)]
struct Fix {
    original_time: String,
    gps_seconds: i64,
    gps_picoseconds: u64,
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
    clock_biases: Vec<ClockBias>,
    used_counts: [usize; 2],
    residual_degrees_of_freedom: Option<usize>,
    code_residual_rms_m: Option<f64>,
    reference_epoch_matched: bool,
    reference_error: Option<ReferenceError>,
    gps_ionosphere: Option<IonosphereEpoch>,
    code_quality: Option<CodeQualityEpoch>,
    velocity: velocity::Velocity,
    tdcp: Option<tdcp::Solution>,
    carrier_smoothing: Option<carrier_smoothing::Solution>,
    ranges: Vec<Range>,
}

#[derive(Default, Serialize)]
struct Uncertainty {
    axes: Vec<f64>,
    range_residual_sigma_m: Option<f64>,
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
    matched_observation_epochs: usize,
}

#[derive(Serialize)]
struct IonosphereEpoch {
    model_product_gps_s: Option<f64>,
    applied_satellites: usize,
    reason: &'static str,
    baseline_reference_error_3d_m: Option<f64>,
    corrected_reference_error_3d_m: Option<f64>,
}

#[derive(Serialize)]
struct IonosphereComparison {
    applied_epochs: usize,
    paired_reference_epochs: usize,
    baseline_rmse_3d_m: Option<f64>,
    corrected_rmse_3d_m: Option<f64>,
}

#[derive(Serialize)]
struct CodeQualityEpoch {
    status: &'static str,
    reason: &'static str,
    baseline_residual_sigma_m: Option<f64>,
    baseline_residual_degrees_of_freedom: Option<usize>,
    baseline_reference_error_3d_m: Option<f64>,
    excluded_satellite: Option<String>,
}

#[derive(Serialize)]
struct CodeQualityComparison {
    residual_limit_m: f64,
    unchecked_epochs: usize,
    consistent_epochs: usize,
    excluded_epochs: usize,
    withheld_epochs: usize,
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
    corrected_pseudorange_m: Option<f64>,
    ionospheric_delay_m: Option<f64>,
    satellite_ecef_at_emission_m: Option<Vector>,
    emission_gps_s: Option<f64>,
    ephemeris_toe_gps_s: Option<f64>,
    residual_m: Option<f64>,
    used: bool,
    reason: Option<&'static str>,
    doppler_used: bool,
    range_rate_residual_m_s: Option<f64>,
    doppler_reason: Option<&'static str>,
    tdcp_residual_m: Option<f64>,
    tdcp_doppler_difference_m: Option<f64>,
    tdcp_reason: Option<&'static str>,
    carrier_smoothing: Option<carrier_smoothing::SmoothedRange>,
    #[serde(skip)]
    nav_record_index: Option<usize>,
    #[serde(skip)]
    satellite_clock_s: Option<f64>,
}

impl Range {
    fn unavailable(observation: &observations::RecordedObservation) -> Self {
        Self {
            id: observation.id.clone(),
            code: observation.code,
            observed_pseudorange_m: observation.pseudorange_m,
            observed_doppler_hz: observation.doppler_hz,
            observed_carrier_phase: observation.carrier_phase,
            corrected_pseudorange_m: None,
            ionospheric_delay_m: None,
            satellite_ecef_at_emission_m: None,
            emission_gps_s: None,
            ephemeris_toe_gps_s: None,
            residual_m: None,
            used: false,
            reason: None,
            doppler_used: false,
            range_rate_residual_m_s: None,
            doppler_reason: None,
            tdcp_residual_m: None,
            tdcp_doppler_difference_m: None,
            tdcp_reason: None,
            carrier_smoothing: None,
            nav_record_index: None,
            satellite_clock_s: None,
        }
    }
}

type NavIndex = BTreeMap<String, Vec<rinex::Ephemeris>>;

struct MatchedCode {
    range: RangeObservation,
    eph: rinex::Ephemeris,
    emission_gps_s: f64,
    ephemeris_toe_gps_s: f64,
    nav_record_index: usize,
    satellite_clock_s: f64,
}

fn code_observation(
    nav: &NavIndex,
    rx_tag_gps: f64,
    id: &str,
    observed_range_m: f64,
) -> Result<MatchedCode, &'static str> {
    let apparent_tx = rx_tag_gps - observed_range_m / C;
    let records = nav.get(id).ok_or("缺少该卫星的健康广播星历")?;
    let mut candidates = records
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| e.available(apparent_tx, apparent_tx));
    let (nav_record_index, eph) = candidates.next().ok_or("缺少覆盖发射历元的健康广播星历")?;
    let orbit_parameters = |e: rinex::Ephemeris| rinex::Ephemeris {
        product_epoch: None,
        transmission: None,
        fit_half_s: 0.0,
        ..e
    };
    if candidates
        .take_while(|(_, other)| other.recency() == eph.recency())
        .any(|(_, other)| orbit_parameters(*other) != orbit_parameters(*eph))
    {
        return Err("同发射历元的广播星历参数冲突");
    }

    // An observed code range connects receiver-clock reception time to
    // satellite-code-clock transmission time. Solve for system transmit time.
    let mut tx = apparent_tx;
    for _ in 0..3 {
        tx = apparent_tx - (orbit(*eph, tx).clock_s - eph.tgd);
    }
    if !eph.available(tx, tx) {
        return Err("钟差修正后的发射时刻超出星历适用范围");
    }
    let state = orbit(*eph, tx);
    let pseudorange_m = observed_range_m + C * (state.clock_s - eph.tgd);
    if !pseudorange_m.is_finite()
        || pseudorange_m <= 0.0
        || !state.position.iter().all(|x| x.is_finite())
    {
        return Err("广播星历或修正后的伪距无效");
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
    })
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
    corrected_gps: Vec<RangeObservation>,
    delays_m: Vec<f64>,
}

fn corrected_ionospheric_fit(
    model: rinex::GpsIonosphere,
    gps_s: f64,
    mut point: Vector,
    groups: &[Vec<RangeObservation>; 2],
) -> Result<IonosphericFit, &'static str> {
    let gps_ranges = &groups[0];
    if gps_ranges.len() < 2 {
        return Err("缺少可约束位置的 GPS L1 C/A 伪距");
    }
    let mut corrected = (*groups).clone();
    for _ in 0..4 {
        let delays_m = ionosphere::gps_delays(model, gps_s, point, gps_ranges)
            .ok_or("有 GPS 信号缺少有效电离层视线")?;
        corrected[0]
            .iter_mut()
            .zip(gps_ranges)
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
            let [corrected_gps, _] = corrected;
            return Ok(IonosphericFit {
                position_fit: fit,
                point,
                corrected_gps,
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
    ionosphere_model: Option<Result<rinex::GpsIonosphere, &'static str>>,
    code_residual_limit_m: Option<f64>,
) -> Fix {
    let rx_tag_gps = epoch.gps_seconds as f64 + epoch.gps_picoseconds as f64 * 1e-12;
    let mut groups = [Vec::new(), Vec::new()];
    let mut indices = [Vec::new(), Vec::new()];
    let mut ranges = Vec::with_capacity(epoch.observations.len());
    let mut ephemerides = Vec::with_capacity(epoch.observations.len());
    for observation in &epoch.observations {
        let mut range = Range::unavailable(observation);
        let code_bias_applied = source
            .applied_code_biases
            .contains(&observation.id.as_bytes()[0]);
        let corrected = match (observation.pseudorange_m, code_bias_applied) {
            (None, _) => Err("缺少该信号的码伪距"),
            (Some(_), true) => Err("观测已应用码偏差修正，无法核对与广播群时延的基准"),
            (Some(value), false) => code_observation(nav, rx_tag_gps, &observation.id, value),
        };
        match corrected {
            Ok(value) => {
                range.corrected_pseudorange_m = Some(value.range.pseudorange_m);
                range.satellite_ecef_at_emission_m = Some(value.range.satellite_m);
                range.emission_gps_s = Some(value.emission_gps_s);
                range.ephemeris_toe_gps_s = Some(value.ephemeris_toe_gps_s);
                range.nav_record_index = Some(value.nav_record_index);
                range.satellite_clock_s = Some(value.satellite_clock_s);
                let group = usize::from(observation.system == rinex::System::Bds);
                groups[group].push(value.range);
                indices[group].push(ranges.len());
                ephemerides.push(Some(value.eph));
            }
            Err(reason) => {
                range.reason = Some(reason);
                ephemerides.push(None);
            }
        }
        ranges.push(range);
    }
    let mut fix = Fix {
        original_time: epoch.original_time.clone(),
        gps_seconds: epoch.gps_seconds,
        gps_picoseconds: epoch.gps_picoseconds,
        status: "unavailable",
        reason: "缺少同历元实测伪距或匹配的广播星历",
        provenance: "unavailable",
        rank: 0,
        identifiable_2d: false,
        condition_number: None,
        pdop: None,
        uncertainty: Uncertainty::default(),
        missing_inputs: vec!["matched_code_and_broadcast_ephemeris"],
        position_ecef_m: None,
        position_wgs84: None,
        clock_biases: Vec::new(),
        used_counts: [0; 2],
        residual_degrees_of_freedom: None,
        code_residual_rms_m: None,
        reference_epoch_matched: reference.is_some(),
        reference_error: None,
        gps_ionosphere: ionosphere_model.map(|model| IonosphereEpoch {
            model_product_gps_s: model.ok().map(|value| value.product_epoch_gps_s),
            applied_satellites: 0,
            reason: model.err().unwrap_or("缺少有效位置用于确定电离层视线"),
            baseline_reference_error_3d_m: None,
            corrected_reference_error_3d_m: None,
        }),
        code_quality: code_residual_limit_m.map(|_| CodeQualityEpoch {
            status: "no_position",
            reason: "缺少可检验的基线位置",
            baseline_residual_sigma_m: None,
            baseline_residual_degrees_of_freedom: None,
            baseline_reference_error_3d_m: None,
            excluded_satellite: None,
        }),
        velocity: velocity::Velocity::awaiting_position(),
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
    if let (Some(assessment), Some(Ok(model))) = (fix.gps_ionosphere.as_mut(), ionosphere_model) {
        match corrected_ionospheric_fit(model, rx_tag_gps, point, &groups) {
            Ok(corrected) => {
                assessment.applied_satellites = corrected.delays_m.len();
                assessment.reason = "已应用 GPS L1 广播电离层改正";
                assessment.baseline_reference_error_3d_m =
                    reference.map(|reference| local_enu(reference, point).range_m);
                assessment.corrected_reference_error_3d_m =
                    reference.map(|reference| local_enu(reference, corrected.point).range_m);
                for (&index, delay) in indices[0].iter().zip(corrected.delays_m) {
                    fix.ranges[index].ionospheric_delay_m = Some(delay);
                }
                groups[0] = corrected.corrected_gps;
                fit = corrected.position_fit;
                point = corrected.point;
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
    if let (Some(assessment), Some(limit_m)) = (fix.code_quality.as_mut(), code_residual_limit_m) {
        assessment.baseline_residual_sigma_m = residuals.sigma_m();
        assessment.baseline_residual_degrees_of_freedom = Some(residuals.degrees_of_freedom);
        assessment.baseline_reference_error_3d_m =
            reference.map(|reference| local_enu(reference, point).range_m);
        match code_quality::check(&groups, point, &residuals, limit_m) {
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
                assessment.reason = "剔除一颗候选星后，剩余伪距通过残差检验";
                let range = &mut fix.ranges[indices[exclusion.group].remove(exclusion.index)];
                assessment.excluded_satellite = Some(range.id.clone());
                range.reason = Some("本历元经伪距一致性检验剔除");
                range.doppler_reason = range.reason;
                point = exclusion.point;
                fit = exclusion.fit;
                residuals = exclusion.residuals;
                fix.condition_number = fit.condition;
                fix.pdop = pdop(&fit);
            }
            code_quality::Check::Unresolved(reason) => {
                assessment.status = "withheld";
                assessment.reason = reason;
                fix.status = "unavailable";
                fix.reason = reason;
                fix.missing_inputs = vec!["consistent_redundant_code_observations"];
                return fix;
            }
        }
    }
    let sigma = residuals.sigma_m();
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
        }
        fix.used_counts[i] = count;
    }
    if let Some(sigma) = sigma.filter(|sigma| *sigma > 0.0) {
        fix.uncertainty.axes = fit.unit_axes.iter().map(|axis| axis * sigma).collect();
        fix.uncertainty.range_residual_sigma_m = Some(sigma);
    }
    fix.code_residual_rms_m = (residuals.degrees_of_freedom > 0)
        .then(|| (residuals.sum_squares / residuals.observations as f64).sqrt());
    fix.residual_degrees_of_freedom = Some(residuals.degrees_of_freedom);
    fix.status = "available";
    fix.provenance = "derived";
    fix.reason = "实测单频伪距与广播星历的位置解";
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
    fix.velocity = velocity::solve(&mut fix.ranges, &ephemerides, point);
    fix
}

pub(super) fn solve(input: Request) -> Result<Report, String> {
    if input.navigation.is_empty() {
        return Err("实测伪距解算需要至少一个同历元 RINEX 3／4 广播星历文件".into());
    }
    if input.rtk_reference.is_some() && input.static_reference.is_some() {
        return Err("请选择静止参考坐标或 RTK 参考轨迹".into());
    }
    if input
        .code_residual_limit_m
        .is_some_and(|limit| !limit.is_finite() || limit <= 0.0)
    {
        return Err("伪距残差门限须为大于 0 的有限米数".into());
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
    let tdcp_limits = input.tdcp_residual_limit_m.map(|residual_m| tdcp::Limits {
        residual_m,
        doppler_difference_m: input.tdcp_doppler_limit_m,
    });
    if tdcp_limits.is_none() && input.tdcp_doppler_limit_m.is_some() {
        return Err("使用多普勒检查时需同时填写相位差分残差门限".into());
    }
    if let Some(window_s) = input.carrier_smoothing_window_s {
        if !window_s.is_finite() || window_s <= 0.0 {
            return Err("载波相位平滑窗口须为大于 0 的有限秒数".into());
        }
        if input.tdcp_doppler_limit_m.is_none() {
            return Err("载波相位平滑需要启用相位差分和多普勒复核".into());
        }
    }
    let mut smoother = input
        .carrier_smoothing_window_s
        .map(carrier_smoothing::Smoother::new);
    let source = observations::read(&input.observation)?;
    let mut nav = NavIndex::new();
    let mut ionospheric_models = Vec::new();
    for file in &input.navigation {
        let product = rinex::read_product(file)?;
        ionospheric_models.extend(product.gps_ionosphere);
        for record in product.ephemerides {
            nav.entry(record.id()).or_default().push(record);
        }
    }
    for records in nav.values_mut() {
        records.sort_by(|a, b| a.recency().total_cmp(&b.recency()));
    }
    let reference = if let Some(reference) = input.static_reference {
        let point = geodetic_to_ecef(Geodetic {
            latitude_deg: reference.latitude_deg,
            longitude_deg: reference.longitude_deg,
            height_m: reference.ellipsoid_height_m,
        });
        if !(-90.0..=90.0).contains(&reference.latitude_deg)
            || !(-180.0..=180.0).contains(&reference.longitude_deg)
            || !checked_ecef(point)
        {
            return Err("静止参考点的经纬度或椭球高无效".into());
        }
        Some(point)
    } else {
        None
    };
    let track = input
        .rtk_reference
        .as_deref()
        .map(rtk_reference::read)
        .transpose()?;
    let mut seed = source
        .approximate_marker_m
        .filter(|&point| checked_ecef(point));
    let mut available_epochs = 0;
    let mut velocity_epochs = 0;
    let mut matched_reference_epochs = 0;
    let mut spatial_errors = Vec::new();
    let mut ss = [0.0; 3];
    let mut iono_applied_epochs = 0;
    let mut iono_comparisons = 0;
    let mut iono_ss = [0.0; 2];
    let mut epochs = Vec::with_capacity(source.epochs.len());
    for (index, epoch) in source.epochs.iter().enumerate() {
        let reference = track.as_ref().map_or(reference, |track| {
            track.at(epoch.gps_seconds, epoch.gps_picoseconds)
        });
        matched_reference_epochs += usize::from(reference.is_some());
        let gps_model = input.gps_ionosphere.then(|| {
            let time = epoch.gps_seconds as f64 + epoch.gps_picoseconds as f64 * 1e-12;
            ionosphere::at_epoch(&ionospheric_models, time)
        });
        let mut fix = solve_epoch(
            epoch,
            &source,
            &nav,
            seed,
            reference,
            gps_model,
            input.code_residual_limit_m,
        );
        if let Some(point) = fix.position_ecef_m {
            available_epochs += 1;
            seed = Some(point);
        }
        velocity_epochs += usize::from(fix.velocity.ecef_m_s.is_some());
        if let Some(error) = &fix.reference_error {
            spatial_errors.push(error.spatial_m);
            ss[0] += error.horizontal_m * error.horizontal_m;
            ss[1] += error.up_m * error.up_m;
            ss[2] += error.spatial_m * error.spatial_m;
        }
        if let Some(assessment) = &fix.gps_ionosphere {
            iono_applied_epochs += usize::from(assessment.applied_satellites > 0);
            if let (Some(baseline), Some(corrected)) = (
                assessment.baseline_reference_error_3d_m,
                assessment.corrected_reference_error_3d_m,
            ) {
                iono_comparisons += 1;
                iono_ss[0] += baseline.powi(2);
                iono_ss[1] += corrected.powi(2);
            }
        }
        if let Some(limits) = tdcp_limits {
            let previous = epochs
                .last()
                .zip(index.checked_sub(1).map(|i| &source.epochs[i]));
            fix.tdcp = Some(tdcp::solve(
                &mut fix,
                epoch,
                previous,
                source.declared_interval_s,
                limits,
            ));
        }
        if let Some(smoother) = &mut smoother {
            fix.carrier_smoothing = Some(smoother.process(&mut fix, input.code_residual_limit_m));
        }
        epochs.push(fix);
    }
    spatial_errors.sort_unstable_by(f64::total_cmp);
    let compared_epochs = spatial_errors.len();
    let percentile = |percent: usize| {
        (compared_epochs > 0).then(|| spatial_errors[(percent * compared_epochs).div_ceil(100) - 1])
    };
    Ok(Report {
        source: "rinex_receiver_code",
        static_reference: input.static_reference,
        rtk_coverage: track.map(|track| ReferenceCoverage {
            fixed_epochs: track.fixed_count(),
            nonfixed_rows: track.nonfixed_rows,
            matched_observation_epochs: matched_reference_epochs,
        }),
        available_epochs,
        velocity_epochs,
        compared_epochs,
        reference_rmse_m: (compared_epochs > 0)
            .then(|| ss.map(|value| (value / compared_epochs as f64).sqrt())),
        reference_p95_3d_m: percentile(95),
        reference_p99_3d_m: percentile(99),
        gps_ionosphere: input.gps_ionosphere.then(|| IonosphereComparison {
            applied_epochs: iono_applied_epochs,
            paired_reference_epochs: iono_comparisons,
            baseline_rmse_3d_m: (iono_comparisons > 0)
                .then(|| (iono_ss[0] / iono_comparisons as f64).sqrt()),
            corrected_rmse_3d_m: (iono_comparisons > 0)
                .then(|| (iono_ss[1] / iono_comparisons as f64).sqrt()),
        }),
        code_quality: input
            .code_residual_limit_m
            .map(|limit| code_quality_comparison(limit, &epochs)),
        tdcp: tdcp_limits.map(|limits| tdcp::summarize(limits, &epochs)),
        carrier_smoothing: input
            .carrier_smoothing_window_s
            .map(|window| carrier_smoothing::summarize(window, &epochs)),
        epochs,
    })
}

fn code_quality_comparison(limit_m: f64, epochs: &[Fix]) -> CodeQualityComparison {
    let mut result = CodeQualityComparison {
        residual_limit_m: limit_m,
        unchecked_epochs: 0,
        consistent_epochs: 0,
        excluded_epochs: 0,
        withheld_epochs: 0,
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
        match assessment.status {
            "unchecked" => result.unchecked_epochs += 1,
            "consistent" => result.consistent_epochs += 1,
            "excluded" => result.excluded_epochs += 1,
            "withheld" => result.withheld_epochs += 1,
            _ => {}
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
            fit_half_s: 7200.0,
            clock: [0.000_031, 4.0e-12, 0.0],
            tgd: -3.7e-9,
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

    fn fixture(velocity: Option<Vector>) -> (observations::ObservationFile, NavIndex, Vector) {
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
        let mut nav = NavIndex::new();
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
            nav.insert(eph.id(), vec![eph]);
        }
        (observations::read(&text).unwrap(), nav, receiver)
    }

    #[test]
    fn jointly_fits_five_codes_with_separate_clock_biases_and_no_reference() {
        let (file, nav, receiver) = fixture(None);
        let fix = solve_epoch(&file.epochs[0], &file, &nav, None, None, None, None);
        assert_eq!(fix.status, "available", "{} {:?}", fix.reason, fix.pdop);
        assert_eq!(fix.used_counts, [3, 2]);
        assert_eq!(fix.rank, 3);
        let delta = local_enu(receiver, fix.position_ecef_m.unwrap());
        assert!(delta.range_m < 0.08, "{}", delta.range_m);
        assert!((fix.clock_biases[0].bias_m - 80.0).abs() < 0.08);
        assert!((fix.clock_biases[1].bias_m + 470.0).abs() < 0.08);
        assert!(fix.reference_error.is_none());
        assert!(fix.uncertainty.axes.is_empty());
        assert_eq!(fix.residual_degrees_of_freedom, Some(0));
        assert!(fix.velocity.ecef_m_s.is_none());
    }

    #[test]
    fn withholds_a_point_when_navigation_or_clock_geometry_is_missing() {
        let (file, mut nav, receiver) = fixture(None);
        nav.remove("C12");
        let partial = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            Some(receiver),
            Some(receiver),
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
            &NavIndex::new(),
            None,
            None,
            None,
            None,
        );
        assert_eq!(empty.status, "unavailable");
        assert_eq!(empty.rank, 0);
        assert!(empty.position_ecef_m.is_none());
    }

    #[test]
    fn rejects_conflicting_broadcast_copies_with_the_same_timestamp() {
        let (file, mut nav, _) = fixture(None);
        let copies = nav.get_mut("C12").unwrap();
        let mut conflicting = copies[0];
        conflicting.tgd += 1e-7;
        copies.push(conflicting);
        let fix = solve_epoch(&file.epochs[0], &file, &nav, None, None, None, None);
        assert!(fix.position_ecef_m.is_none());
        assert!(
            fix.ranges
                .iter()
                .any(|range| range.id == "C12"
                    && range.reason == Some("同发射历元的广播星历参数冲突"))
        );
    }

    #[test]
    fn resolves_doppler_velocity_and_rejects_rank_loss_without_losing_a_code_fix() {
        let truth = [2.0, -18.0, 27.0];
        let (mut file, nav, _) = fixture(Some(truth));
        let result = solve_epoch(&file.epochs[0], &file, &nav, None, None, None, None);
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
        let incomplete = solve_epoch(&file.epochs[0], &file, &nav, None, None, None, None);
        assert!(incomplete.position_ecef_m.is_some());
        assert!(incomplete.velocity.ecef_m_s.is_none());
    }

    #[test]
    fn corrects_gps_slant_delay_and_does_not_substitute_missing_coefficients() {
        let (mut file, nav, receiver) = fixture(None);
        let gpst = file.epochs[0].gps_seconds as f64;
        let model = rinex::GpsIonosphere {
            alpha: [0.0; 4],
            beta: [90_000.0, 0.0, 0.0, 0.0],
            product_epoch_gps_s: gpst - 2400.0,
        };
        for observation in &mut file.epochs[0].observations {
            if observation.system == rinex::System::Gps {
                let eph = nav[&observation.id][0];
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
            None,
            None,
        );
        let corrected = solve_epoch(
            &file.epochs[0],
            &file,
            &nav,
            None,
            Some(receiver),
            Some(Ok(model)),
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
            Some(Err("缺少电离层系数")),
            None,
        );
        assert_eq!(missing.position_ecef_m, baseline.position_ecef_m);
        assert_eq!(missing.gps_ionosphere.unwrap().applied_satellites, 0);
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
            None,
            Some(2.0),
        );
        let check = fix.code_quality.unwrap();
        assert_eq!(check.status, "unchecked");
        assert!(check.baseline_residual_sigma_m.is_none());
        assert_eq!(check.baseline_residual_degrees_of_freedom, Some(0));
        assert!(fix.position_ecef_m.is_some());
    }
}
