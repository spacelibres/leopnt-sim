//! Single-epoch code positioning with receiver-clock parameters per constellation.
mod rtk_reference;
mod velocity;

use super::{checked_ecef, observations, orbit, propagation, rinex, scale, Vector, C};
use crate::{
    geodesy::{ecef_to_geodetic, geodetic_to_ecef, local_enu, Geodetic, WGS84_MEAN_RADIUS_M},
    navigation::{stationary::fit_code_epoch, RangeObservation},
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
    velocity: velocity::Velocity,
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
struct Range {
    id: String,
    code: &'static str,
    observed_pseudorange_m: Option<f64>,
    observed_doppler_hz: Option<f64>,
    corrected_pseudorange_m: Option<f64>,
    satellite_ecef_at_emission_m: Option<Vector>,
    emission_gps_s: Option<f64>,
    ephemeris_toe_gps_s: Option<f64>,
    residual_m: Option<f64>,
    used: bool,
    reason: Option<&'static str>,
    doppler_used: bool,
    range_rate_residual_m_s: Option<f64>,
    doppler_reason: Option<&'static str>,
}

impl Range {
    fn unavailable(observation: &observations::RecordedObservation) -> Self {
        Self {
            id: observation.id.clone(),
            code: observation.code,
            observed_pseudorange_m: observation.pseudorange_m,
            observed_doppler_hz: observation.doppler_hz,
            corrected_pseudorange_m: None,
            satellite_ecef_at_emission_m: None,
            emission_gps_s: None,
            ephemeris_toe_gps_s: None,
            residual_m: None,
            used: false,
            reason: None,
            doppler_used: false,
            range_rate_residual_m_s: None,
            doppler_reason: None,
        }
    }
}

type NavIndex = BTreeMap<String, Vec<rinex::Ephemeris>>;

struct MatchedCode {
    range: RangeObservation,
    eph: rinex::Ephemeris,
    emission_gps_s: f64,
    ephemeris_toe_gps_s: f64,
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
        .rev()
        .filter(|e| e.available(apparent_tx, apparent_tx));
    let eph = candidates.next().ok_or("缺少覆盖发射历元的健康广播星历")?;
    let orbit_parameters = |e: rinex::Ephemeris| rinex::Ephemeris {
        product_epoch: None,
        transmission: None,
        fit_half_s: 0.0,
        ..e
    };
    if candidates
        .take_while(|other| other.recency() == eph.recency())
        .any(|other| orbit_parameters(*other) != orbit_parameters(*eph))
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

fn solve_epoch(
    epoch: &observations::RecordedEpoch,
    source: &observations::ObservationFile,
    nav: &NavIndex,
    seed: Option<Vector>,
    reference: Option<Vector>,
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
        velocity: velocity::Velocity::awaiting_position(),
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
    let fit = fit_code_epoch(&groups, initial);
    fix.rank = fit.spatial_rank;
    fix.condition_number = fit.condition;
    if fit.unit_axes.len() == 3 && fit.spatial_rank == 3 {
        fix.pdop = Some(norm([fit.unit_axes[0], fit.unit_axes[1], fit.unit_axes[2]]));
    }
    let Some(point) = fit.position else {
        if fit.spatial_rank == 3 {
            fix.reason = fit.reason;
        }
        return fix;
    };
    if !checked_ecef(point) || fix.pdop.map_or(true, |value| value > MAX_GEOMETRY_DOP) {
        fix.reason = "位置几何条件或近地范围未通过门限";
        return fix;
    }

    let mut ss = 0.0;
    for (i, (group, group_indices)) in groups.iter().zip(indices).enumerate() {
        if group.len() < 2 {
            continue;
        }
        let Some(differences) = group
            .iter()
            .map(|range| {
                propagation::stationary_range(range.satellite_m, point, true)
                    .map(|geometry| range.pseudorange_m - geometry.0)
            })
            .collect::<Option<Vec<_>>>()
        else {
            fix.reason = "解算点的光行时不可用";
            return fix;
        };
        let count = differences.len();
        let bias = differences.iter().sum::<f64>() / count as f64;
        fix.clock_biases.push(ClockBias {
            system: [rinex::System::Gps, rinex::System::Bds][i],
            bias_m: bias,
            provenance: "fitted_nuisance",
        });
        for (index, value) in group_indices.into_iter().zip(differences) {
            let residual = value - bias;
            fix.ranges[index].used = true;
            fix.ranges[index].residual_m = Some(residual);
            ss += residual * residual;
        }
        fix.used_counts[i] = count;
    }
    let used = fix.used_counts.iter().sum::<usize>();
    let dof = used - 3 - fix.clock_biases.len();
    let sigma = (dof > 0).then(|| (ss / dof as f64).sqrt());
    if let Some(sigma) = sigma.filter(|sigma| *sigma > 0.0) {
        fix.uncertainty.axes = fit.unit_axes.iter().map(|axis| axis * sigma).collect();
        fix.uncertainty.range_residual_sigma_m = Some(sigma);
    }
    fix.code_residual_rms_m = (dof > 0).then(|| (ss / used as f64).sqrt());
    fix.residual_degrees_of_freedom = Some(dof);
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
        return Err("实测伪距解算需要至少一个同历元 RINEX 3 广播星历文件".into());
    }
    if input.rtk_reference.is_some() && input.static_reference.is_some() {
        return Err("请选择静止参考坐标或 RTK 参考轨迹".into());
    }
    let source = observations::read(&input.observation)?;
    let mut nav = NavIndex::new();
    for file in &input.navigation {
        for record in rinex::read(file)? {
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
    let epochs = source
        .epochs
        .iter()
        .map(|epoch| {
            let reference = track.as_ref().map_or(reference, |track| {
                track.at(epoch.gps_seconds, epoch.gps_picoseconds)
            });
            matched_reference_epochs += usize::from(reference.is_some());
            let fix = solve_epoch(epoch, &source, &nav, seed, reference);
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
            fix
        })
        .collect();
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
        epochs,
    })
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
        let fix = solve_epoch(&file.epochs[0], &file, &nav, None, None);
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
        let partial = solve_epoch(&file.epochs[0], &file, &nav, Some(receiver), Some(receiver));
        assert_eq!(partial.status, "underdetermined");
        assert!(partial.rank < 3);
        assert!(partial.position_ecef_m.is_none());
        assert!(partial.reference_error.is_none());
        assert!(partial
            .ranges
            .iter()
            .any(|range| range.id == "C12" && range.reason.is_some()));
        let empty = solve_epoch(&file.epochs[0], &file, &NavIndex::new(), None, None);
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
        let fix = solve_epoch(&file.epochs[0], &file, &nav, None, None);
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
        let result = solve_epoch(&file.epochs[0], &file, &nav, None, None);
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
        let incomplete = solve_epoch(&file.epochs[0], &file, &nav, None, None);
        assert!(incomplete.position_ecef_m.is_some());
        assert!(incomplete.velocity.ecef_m_s.is_none());
    }
}
