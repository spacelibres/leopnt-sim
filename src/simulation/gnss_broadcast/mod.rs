//! Diagnostic GNSS ranging signals driven by a hardware fix and broadcast orbits.
mod code;
mod interference;
pub(super) mod isolation;
mod observations;
mod positioning;
mod receiver;
mod replay;
mod rinex;
pub(crate) mod rtk_reference;
pub(super) mod thermal;
mod trial_atmosphere;

use super::{
    numerics::{dot, scale, sub, Vector},
    propagation,
};
use crate::doppler::SPEED_OF_LIGHT_M_S as C;
use crate::ephemeris::ocm::Epoch;
use crate::geodesy::local_enu;
use crate::navigation::{
    range_quality as quality,
    stationary::{self, coarse_grid, QualityFit, SHORT_RECOVERY_STEPS},
};
use rinex::{Ephemeris, System};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap};

const SAMPLE_RATE: u32 = 4_092_000;
const SAMPLES: usize = 4092;
const MAX_SKY_RESIDUAL_DEG: f64 = 4.0;

#[derive(Deserialize)]
pub(super) struct Setup {
    utc: String,
    origin_ecef_m: Vector,
    duration_s: f64,
    observed: Vec<Observation>,
    rinex: Vec<String>,
    atmosphere: Option<trial_atmosphere::Settings>,
}

#[derive(Deserialize)]
struct Observation {
    system: System,
    id: u8,
    elevation_deg: Option<f64>,
    azimuth_deg: Option<f64>,
    cn0_db_hz: Option<f64>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Plan {
    pub(super) utc: String,
    pub(super) origin_ecef_m: Vector,
    duration_s: f64,
    gps_seconds: f64,
    subsecond_s: f64,
    tracks: Vec<Track>,
    missing: Vec<Missing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    atmosphere: Option<trial_atmosphere::Settings>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ionosphere_models: Vec<(rinex::BroadcastIonosphere, Option<f64>)>,
}

#[derive(Serialize, Deserialize)]
struct Missing {
    id: String,
    reason: String,
}

#[derive(Serialize, Deserialize)]
struct Track {
    eph: Ephemeris,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unhealthy_from_gps_s: Option<f64>,
    reference_range_m: f64,
    angular_residual_deg: f64,
    observed_cn0_db_hz: f64,
}

impl Track {
    fn available(&self, first_gps_s: f64, last_gps_s: f64) -> bool {
        self.unhealthy_from_gps_s
            .map_or(true, |unhealthy| last_gps_s < unhealthy)
            && self.eph.available(first_gps_s, last_gps_s)
    }
}

#[derive(Deserialize)]
pub(super) struct Burst {
    plan: Plan,
    elapsed_s: f64,
    receiver_ecef_m: Vector,
    receiver_velocity_ecef_m_s: Vector,
    // GPS/BDS IDs currently tracked by the USB receiver. New IDs still need
    // the observed direction and ephemeris checks performed during planning.
    #[serde(default)]
    observed_ids: Option<Vec<String>>,
    #[serde(default)]
    include_corrected_ranges: bool,
    #[serde(default)]
    record_observations: bool,
    #[serde(default)]
    preceding_range_quality: Option<Vec<quality::PreviousEpoch>>,
    #[serde(default)]
    thermal_noise: Option<thermal::ThermalNoise>,
    #[serde(default)]
    diagnostic_integration_ms: Option<u8>,
    #[serde(default)]
    tracking_aid: Option<receiver::TrackingAid>,
}

#[derive(Serialize)]
pub(super) struct Signal {
    elapsed_s: f64,
    links: Vec<Link>,
    bands: Vec<Band>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic_atmosphere_source: Option<String>,
}

#[derive(Serialize)]
struct Band {
    system: System,
    center_hz: u64,
    sample_rate_hz: u32,
    /// Normalized signed 16-bit I/Q interleaved by sample.
    iq: Vec<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thermal_noise: Option<thermal::NoiseLevel>,
}

#[derive(Serialize)]
struct Link {
    id: String,
    system: System,
    position_ecef_m: Vector,
    emission_in_receive_frame_ecef_m: Vector,
    elevation_deg: f64,
    azimuth_deg: Option<f64>,
    propagation_ms: f64,
    broadcast_clock_ns: f64,
    modeled_code_range_m: f64,
    doppler_hz: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic_atmosphere_injection: Option<trial_atmosphere::InjectedEffects>,
}

struct Orbit {
    position: Vector,
    clock_s: f64,
}

fn carrier(system: System) -> u64 {
    match system {
        System::Gps => 1_575_420_000,
        System::Bds => 1_561_098_000,
        System::Other => unreachable!("only supported signals are planned"),
    }
}

fn orbit(e: Ephemeris, gps: f64) -> Orbit {
    let t = gps - e.system.epoch_in_gps();
    let bds = e.system == System::Bds;
    let (mu, earth_rate): (f64, f64) = if bds {
        (3.986004418e14, 7.292115e-5)
    } else {
        (3.986005e14, 7.2921151467e-5)
    };
    let geo = bds && code::bds_geo(e.prn);
    let tk = t - e.toe;
    let a = e.sqrt_a.powi(2);
    let (axis_at_emission, delta_n) = e.gps_cnav.map_or((a, e.dn), |cnav| {
        (
            a + cnav.semimajor_axis_rate_m_s * tk,
            e.dn + 0.5 * cnav.delta_mean_motion_rate_rad_s2 * tk,
        )
    });
    let m = e.m0 + ((mu / a.powi(3)).sqrt() + delta_n) * tk;
    let mut eccentric = m;
    for _ in 0..12 {
        eccentric -= (eccentric - e.ecc * eccentric.sin() - m) / (1.0 - e.ecc * eccentric.cos());
    }
    let (sin_e, cos_e) = eccentric.sin_cos();
    let anomaly = ((1.0 - e.ecc * e.ecc).sqrt() * sin_e).atan2(cos_e - e.ecc);
    let phi = anomaly + e.argument;
    let (s2, c2) = (2.0 * phi).sin_cos();
    let u = phi + e.cus * s2 + e.cuc * c2;
    let r = axis_at_emission * (1.0 - e.ecc * cos_e) + e.crs * s2 + e.crc * c2;
    let i = e.i0 + e.idot * tk + e.cis * s2 + e.cic * c2;
    let rotation = if geo {
        e.omega_dot
    } else {
        e.omega_dot - earth_rate
    };
    let (so, co) = (e.omega0 + rotation * tk - earth_rate * e.toe.rem_euclid(604_800.0)).sin_cos();
    let (x, y) = (r * u.cos(), r * u.sin());
    let yg = y * i.cos();
    let [x, y, z] = [x * co - yg * so, x * so + yg * co, y * i.sin()];
    let position = if geo {
        let (s, c) = (earth_rate * tk).sin_cos();
        let (sr, cr) = (-5.0_f64).to_radians().sin_cos();
        [
            x * c + (y * cr + z * sr) * s,
            -x * s + (y * cr + z * sr) * c,
            -y * sr + z * cr,
        ]
    } else {
        [x, y, z]
    };
    let tc = t - e.toc;
    let relativistic = -2.0 * mu.sqrt() / (C * C) * e.ecc * e.sqrt_a * sin_e;
    Orbit {
        position,
        clock_s: e.clock[0] + tc * (e.clock[1] + tc * e.clock[2]) + relativistic,
    }
}

fn orbit_rates(e: Ephemeris, gps: f64) -> (Vector, f64) {
    let left = orbit(e, gps - 0.25);
    let right = orbit(e, gps + 0.25);
    (
        scale(sub(right.position, left.position), 2.0),
        (right.clock_s - left.clock_s) * 2.0,
    )
}

pub(crate) fn checked_ecef(position: Vector) -> bool {
    position.iter().all(|v| v.is_finite())
        && (6.3e6..6.5e6).contains(&dot(position, position).sqrt())
}

fn light_path(e: Ephemeris, gps_s: f64, rx: Vector) -> (Orbit, Vector, f64) {
    let mut transit = 0.0;
    for _ in 0..5 {
        let state = orbit(e, gps_s - transit);
        transit = propagation::light_step(state.position, rx, transit)[3] / C;
    }
    let state = orbit(e, gps_s - transit);
    let received = propagation::rotate_to_receive(state.position, transit);
    (state, received, transit)
}

fn sky_residual(computed_az: f64, computed_el: f64, az: f64, el: f64) -> f64 {
    let (s, c) = computed_el.to_radians().sin_cos();
    let (obs_s, obs_c) = el.to_radians().sin_cos();
    (s * obs_s + c * obs_c * (computed_az - az).to_radians().cos())
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

pub(super) fn prepare(input: Setup) -> Result<Plan, String> {
    if !checked_ecef(input.origin_ecef_m)
        || !input.duration_s.is_finite()
        || input.duration_s <= 0.0
    {
        return Err("缺少有效的实测定位或模拟航线时长".into());
    }
    if input
        .atmosphere
        .as_ref()
        .is_some_and(|settings| !settings.valid())
    {
        return Err("虚拟传播注入或接收端气象配置无效".into());
    }
    let (epoch, tai) = Epoch::parse_with_tai(&input.utc, 0).map_err(|e| e.to_string())?;
    let tai = tai.ok_or("GNSS UTC 无法换算为 GPS 时标")?;
    let origin = stkcraft_time::convert::gps_to_tai(0.0);
    let subsecond_s = tai.nanos() as f64 * 1e-9;
    let gps_seconds = (tai.sec() - origin.sec()) as f64 + subsecond_s;
    let mut records = Vec::new();
    let mut ionosphere_models = Vec::new();
    let mut unhealthy = std::collections::BTreeMap::<String, Vec<rinex::UnhealthyBroadcast>>::new();
    let use_ionosphere = input
        .atmosphere
        .as_ref()
        .is_some_and(trial_atmosphere::Settings::wants_ionosphere_models);
    for text in &input.rinex {
        let product = rinex::read_product(text)?;
        records.extend(product.ephemerides);
        for notice in product.unhealthy {
            unhealthy.entry(notice.id()).or_default().push(notice);
        }
        if use_ionosphere {
            ionosphere_models.extend(product.ionosphere.into_iter().map(|model| (model, None)));
        }
    }
    if records.is_empty() {
        return Err("RINEX 文件缺少可用 GPS／北斗广播记录".into());
    }
    let mut tracks = Vec::new();
    let mut missing = Vec::new();
    for obs in input
        .observed
        .iter()
        .filter(|o| matches!(o.system, System::Gps | System::Bds))
    {
        let id = format!("{}{:02}", obs.system.code(), obs.id);
        let match_observation = || {
            let (Some(az), Some(el), Some(cn0)) =
                (obs.azimuth_deg, obs.elevation_deg, obs.cn0_db_hz)
            else {
                return Err("缺少有效的实测方位、仰角或载噪比");
            };
            if !(0.0..360.0).contains(&az)
                || !(0.0..=90.0).contains(&el)
                || !(0.0 < cn0 && cn0 <= 99.0)
            {
                return Err("实测天空数据超出范围");
            }
            if !code::supported(obs.system, obs.id) {
                return Err("该 PRN 的测距码尚不支持");
            }
            let aim = gps_seconds - 0.15; // Require the ephemeris at emission as well as reception.
            let notices = unhealthy.get(&id).map_or(&[][..], Vec::as_slice);
            let unhealthy_at_start = rinex::latest_unhealthy(notices, gps_seconds, gps_seconds);
            let eph = records
                .iter()
                .filter(|e| e.system == obs.system && e.prn == obs.id)
                .filter(|e| e.available(aim, gps_seconds))
                .filter(|e| !unhealthy_at_start.is_some_and(|notice| notice.supersedes(**e)))
                .max_by(|a, b| a.recency().total_cmp(&b.recency()))
                .copied()
                .ok_or(if unhealthy_at_start.is_some() {
                    "广播报告该星不健康，缺少之后播发的可用健康星历"
                } else {
                    "缺少同历元健康广播星历"
                })?;
            let unhealthy_from_gps_s = notices
                .iter()
                .filter(|notice| notice.supersedes(eph))
                .map(|notice| notice.transmission_gps_s)
                .min_by(f64::total_cmp);
            let (_, point, transit) = light_path(eph, gps_seconds, input.origin_ecef_m);
            let enu = local_enu(input.origin_ecef_m, point);
            let azimuth = enu
                .azimuth_deg(input.origin_ecef_m)
                .ok_or("星位方位不可核对")?;
            let residual = sky_residual(azimuth, enu.elevation_deg, az, el);
            if residual > MAX_SKY_RESIDUAL_DEG || enu.elevation_deg < 0.0 {
                return Err("广播星位与模块天空方向不吻合");
            }
            Ok(Track {
                eph,
                unhealthy_from_gps_s,
                reference_range_m: C * transit,
                angular_residual_deg: residual,
                observed_cn0_db_hz: cn0,
            })
        };
        match match_observation() {
            Ok(track) => tracks.push(track),
            Err(reason) => missing.push(Missing {
                id,
                reason: reason.into(),
            }),
        }
    }
    if tracks.is_empty() {
        let report = missing
            .iter()
            .take(12)
            .map(|m| format!("{} {}", m.id, m.reason))
            .collect::<Vec<_>>()
            .join("；");
        return Err(format!(
            "当前实测卫星没有可用的广播轨道与测距码匹配。{report}"
        ));
    }
    Ok(Plan {
        utc: epoch.canonical_utc,
        origin_ecef_m: input.origin_ecef_m,
        duration_s: input.duration_s,
        gps_seconds,
        subsecond_s,
        tracks,
        missing,
        atmosphere: input.atmosphere,
        ionosphere_models,
    })
}

pub(super) fn burst(input: Burst) -> Result<Signal, &'static str> {
    synthesize(&input, None)
}

fn synthesize(input: &Burst, aperture: Option<(u32, usize)>) -> Result<Signal, &'static str> {
    let at = input.elapsed_s;
    let rx = input.receiver_ecef_m;
    let rv = input.receiver_velocity_ecef_m_s;
    if !checked_ecef(rx)
        || !rv.iter().all(|v| v.is_finite())
        || !(0.0..=input.plan.duration_s).contains(&at)
    {
        return Err("模拟接收机状态或历元无效");
    }
    if input.thermal_noise.is_some_and(|model| !model.valid()) {
        return Err("虚拟热噪声的附加衰减无效");
    }
    if input
        .plan
        .atmosphere
        .as_ref()
        .is_some_and(|settings| !settings.valid())
    {
        return Err("虚拟传播注入或接收端气象配置无效");
    }
    let gps = input.plan.gps_seconds + at;
    let aperture_rate = aperture.map(|(rate, _)| rate);
    let sample_rate_hz = aperture_rate.unwrap_or(SAMPLE_RATE);
    let samples = aperture.map_or(SAMPLES, |(rate, milliseconds)| {
        (rate / 1000) as usize * milliseconds
    });
    let injection = input
        .plan
        .atmosphere
        .as_ref()
        .and_then(|settings| settings.inject.as_ref());
    let aperture_s = samples as f64 / f64::from(sample_rate_hz);
    let mut links = Vec::new();
    let mut bands = Vec::new();
    for system in [System::Gps, System::Bds] {
        let center = carrier(system);
        let mut iq = vec![[0.0; 2]; samples];
        let mut weight_sum = 0.0;
        let max_cn0 = input
            .plan
            .tracks
            .iter()
            .filter(|t| input.tracks_satellite(t))
            .filter(|t| t.eph.system == system)
            .map(|t| t.observed_cn0_db_hz)
            .fold(f64::NEG_INFINITY, f64::max);
        for track in input
            .plan
            .tracks
            .iter()
            .filter(|t| input.tracks_satellite(t))
            .filter(|t| t.eph.system == system)
        {
            let e = track.eph;
            if !track.available(gps - 0.15, gps) {
                continue;
            }
            let (sat, point, transit) = light_path(e, gps, rx);
            let enu = local_enu(rx, point);
            if enu.elevation_deg < 0.0 {
                continue;
            }
            let tx = gps - transit;
            let (sv, clock_rate) = orbit_rates(e, tx);
            let range_rate = propagation::range_rate(point, rx, C * transit, transit, sv, rv)
                .ok_or("光路距离率无效")?;
            let id = e.id();
            let injected = injection.map(|config| config.at(&id, at, aperture_s));
            let delay = injected.as_ref().and_then(|effects| effects.delay);
            let group_delay = delay.map_or(0.0, |delay| delay.code_delay_m);
            let phase_delay = delay.map_or(0.0, |delay| delay.phase_delay_m);
            let group_rate = injected
                .as_ref()
                .and_then(|effect| effect.code_rate_m_s)
                .unwrap_or(0.0);
            let phase_rate = injected
                .as_ref()
                .and_then(|effect| effect.phase_rate_m_s)
                .unwrap_or(0.0);
            let vacuum_rate = clock_rate - range_rate / C;
            let code_delay = transit - (sat.clock_s - e.tgd) + group_delay / C;
            let vacuum_doppler_hz = center as f64 * vacuum_rate;
            let doppler_hz = center as f64 * (vacuum_rate - phase_rate / C);
            let spread = code::chips(system, e.prn).ok_or("缺少测距码")?;
            let weight = 10.0_f64.powf((track.observed_cn0_db_hz - max_cn0) / 20.0)
                * track.reference_range_m
                / (C * transit);
            let code_time = input.plan.subsecond_s + at - code_delay;
            let phase = -(center as f64) * (transit - sat.clock_s + phase_delay / C);
            code::accumulate(
                &mut iq,
                &spread,
                code_time,
                vacuum_doppler_hz / center as f64 - group_rate / C,
                phase,
                doppler_hz,
                weight,
                system == System::Bds && !code::bds_geo(e.prn),
                aperture_rate,
            );
            weight_sum += weight;
            links.push(Link {
                id,
                system,
                position_ecef_m: sat.position,
                emission_in_receive_frame_ecef_m: point,
                elevation_deg: enu.elevation_deg,
                azimuth_deg: enu.azimuth_deg(rx),
                propagation_ms: transit * 1e3,
                broadcast_clock_ns: sat.clock_s * 1e9,
                modeled_code_range_m: C * code_delay,
                doppler_hz,
                diagnostic_atmosphere_injection: injected,
            });
        }
        if weight_sum > 0.0 {
            let (iq, thermal_noise) = if let Some(model) = input.thermal_noise {
                let (samples, level) =
                    model.quantize(iq, sample_rate_hz, max_cn0, weight_sum, gps, center)?;
                (samples, Some(level))
            } else {
                let samples = iq
                    .into_iter()
                    .flat_map(|pair| pair.map(|v| (v / weight_sum * 32767.0).round() as i16))
                    .collect();
                (samples, None)
            };
            bands.push(Band {
                system,
                center_hz: center,
                sample_rate_hz,
                iq,
                thermal_noise,
            });
        }
    }
    Ok(Signal {
        elapsed_s: at,
        links,
        bands,
        diagnostic_atmosphere_source: injection.map(|config| config.source.clone()),
    })
}

impl Burst {
    fn tracks_satellite(&self, track: &Track) -> bool {
        self.observed_ids
            .as_ref()
            .map_or(true, |ids| ids.contains(&track.eph.id()))
    }
}

#[derive(Serialize)]
pub(super) struct TrialEpoch {
    diagnostic: bool,
    signal: Signal,
    position: receiver::Solution,
    channel_diagnostics: Vec<receiver::ChannelDiagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tracking: Option<receiver::TrackingReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    corrected_ranges: Option<Vec<receiver::CorrectedRange>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observation_replay: Option<replay::Epoch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic_atmosphere_corrections: Option<Vec<trial_atmosphere::AppliedCorrection>>,
    single_fallback_uncertain: bool,
    /// Virtual phase centre used for simulation evaluation.
    reference_ecef_m: Vector,
    error: Option<TrialError>,
}

#[derive(Serialize)]
struct TrialError {
    horizontal_m: f64,
    height_m: f64,
    spatial_m: f64,
}

const DECODE_SMOOTH_WINDOW_S: f64 = 15.0;

#[derive(Default)]
struct DecodeArc {
    smoothing: positioning::carrier_smoothing::Arc,
    products: trial_atmosphere::AppliedProducts,
    last_gps_s: Option<f64>,
}

thread_local! {
    static DECODE_HATCH: RefCell<BTreeMap<String, DecodeArc>> = RefCell::default();
}

/// 对解码出的码伪距做短窗载波平滑，就地修正 `observation.pseudorange_m`。
///
/// 输入 `carrier_phase_m` 已在 `receiver.rs` 解绕成完整相位距离（含整周模糊度），
/// 这里复用 `positioning::carrier_smoothing::Arc` 的 code_minus_phase 滑窗均值。
/// 相位不连续（首见/失锁/无载波）时回退原始码伪距。
fn smooth_decode_ranges(
    gps_s: f64,
    samples: &mut [receiver::RangeSample],
    corrections: &[trial_atmosphere::AppliedCorrection],
) {
    let stamp = (gps_s * 1e12) as i128;
    DECODE_HATCH.with(|cell| {
        let mut arcs = cell.borrow_mut();
        arcs.retain(|id, _| {
            samples
                .iter()
                .any(|sample| &sample.id == id && sample.carrier_phase_m.is_finite())
        });
        for sample in samples {
            if !sample.carrier_phase_m.is_finite() {
                continue;
            }
            let correction = corrections
                .iter()
                .find(|correction| correction.id == sample.id);
            let products = correction
                .map(|correction| correction.products.clone())
                .unwrap_or_default();
            let code_delay = correction
                .and_then(|correction| correction.delay)
                .map_or(0.0, |delay| delay.code_delay_m);
            let code_m = sample.raw_pseudorange_m - code_delay;
            let arc = arcs.entry(sample.id.clone()).or_default();
            let continuous = arc
                .last_gps_s
                .is_some_and(|last| receiver::carrier_arc_continuous(gps_s - last));
            if !continuous || arc.products != products {
                *arc = DecodeArc {
                    products,
                    ..DecodeArc::default()
                };
            }
            arc.last_gps_s = Some(gps_s);
            let smoothed = arc.smoothing.push(
                stamp,
                code_m,
                sample.carrier_phase_m,
                DECODE_SMOOTH_WINDOW_S,
                None,
                None,
            );
            let clock_offset_m = sample.observation.pseudorange_m - code_m;
            let smoothed_raw_m = smoothed.map_or(code_m, |smoothed| smoothed.pseudorange_m);
            sample.observation.pseudorange_m = smoothed_raw_m + clock_offset_m;
        }
    });
}

pub(super) fn trial_epoch(input: Burst) -> Result<TrialEpoch, &'static str> {
    if input.observed_ids.is_none() {
        return Err("缺少本周期模块观测星表");
    }
    let milliseconds = input.diagnostic_integration_ms.unwrap_or(1);
    if !matches!(milliseconds, 1 | 2 | 5) {
        return Err("诊断虚拟 ADC 积分时长只支持 1、2 或 5 毫秒");
    }
    let signal = synthesize(
        &input,
        Some((receiver::ADC_RATE, usize::from(milliseconds))),
    )?;
    let coarse_position = coarse_grid(input.plan.origin_ecef_m);
    let prior_position = receiver::prior_position(coarse_position);
    let gps_s = input.plan.gps_seconds + input.elapsed_s;
    let (mut samples, tracking) = receiver::acquire_ranges(
        input
            .plan
            .tracks
            .iter()
            .filter(|t| input.tracks_satellite(t)),
        &signal.bands,
        gps_s,
        input.plan.subsecond_s + input.elapsed_s,
        prior_position,
        input
            .tracking_aid
            .as_ref()
            .and_then(|aid| aid.at(input.elapsed_s)),
    );
    let corrections = input
        .plan
        .atmosphere
        .as_ref()
        .and_then(|settings| settings.correct.as_ref())
        .map(|correct| {
            samples
                .iter_mut()
                .filter_map(|sample| {
                    let track = input
                        .plan
                        .tracks
                        .iter()
                        .find(|track| track.eph.id() == sample.id)?;
                    Some(correct.for_range(
                        &input.plan.ionosphere_models,
                        track.eph,
                        prior_position,
                        gps_s,
                        sample,
                    ))
                })
                .collect::<Vec<_>>()
        });
    smooth_decode_ranges(
        gps_s,
        &mut samples,
        corrections.as_deref().unwrap_or_default(),
    );
    let position = receiver::solve_ranges(&samples, prior_position);
    receiver::remember_position(position.position_ecef_m);
    let error = position.position_ecef_m.map(|estimate| {
        let delta = local_enu(input.receiver_ecef_m, estimate);
        TrialError {
            horizontal_m: delta.horizontal_m,
            height_m: delta.up_m,
            spatial_m: delta.range_m,
        }
    });
    Ok(TrialEpoch {
        diagnostic: true,
        channel_diagnostics: position.channel_diagnostics(&signal.links),
        tracking,
        signal,
        corrected_ranges: input.include_corrected_ranges.then(|| {
            position.corrected_ranges(
                coarse_position,
                input.elapsed_s,
                input.preceding_range_quality.as_deref(),
            )
        }),
        observation_replay: input.record_observations.then_some(replay::Epoch {
            ranges: samples,
            simulation_reference_ecef_m: Some(input.receiver_ecef_m),
        }),
        diagnostic_atmosphere_corrections: corrections,
        single_fallback_uncertain: position
            .major_sigma_m()
            .is_some_and(|sigma| sigma > crate::navigation::stationary::MAX_AXIS_M),
        position,
        reference_ecef_m: input.receiver_ecef_m,
        error,
    })
}

impl Plan {
    /// Broadcast-derived Earth-fixed state at a requested transmit epoch.
    pub(super) fn transmit_states(&self, elapsed_s: f64) -> Vec<super::gnss_ku::State> {
        if !(0.0..=self.duration_s).contains(&elapsed_s) {
            return Vec::new();
        }
        let gps = self.gps_seconds + elapsed_s;
        self.tracks
            .iter()
            .filter(|track| track.available(gps - 0.25, gps + 0.25))
            .map(|track| super::gnss_ku::State {
                id: track.eph.id(),
                position: orbit(track.eph, gps).position,
                velocity: orbit_rates(track.eph, gps).0,
            })
            .collect()
    }
}

pub(super) use replay::compare as compare_observations;

pub(crate) fn inspect_rinex_observations(text: &str) -> Result<serde_json::Value, &'static str> {
    observations::inspect(text)
}

pub(super) use positioning::Request as CodePositionRequest;

pub(super) fn solve_rinex_observations(
    input: CodePositionRequest,
    runtime_wasm_sha256: Option<&str>,
) -> Result<serde_json::Value, String> {
    let report = positioning::solve(input, runtime_wasm_sha256)?;
    serde_json::to_value(report).map_err(|error| error.to_string())
}

pub(super) fn capture_rinex_acceptance_inputs(
    input: CodePositionRequest,
    runtime_wasm_sha256: Option<&str>,
) -> Result<serde_json::Value, String> {
    positioning::capture_acceptance_inputs(&input, runtime_wasm_sha256)
}

#[derive(Clone, Deserialize)]
pub(super) struct Window {
    step: u32,
    ranges: Vec<receiver::CorrectedRange>,
}

pub(super) fn quality_fit_with_recovery(
    origin: Vector,
    history: &[Window],
    step: u32,
    options: crate::navigation::stationary::WindowOptions,
    recover_short: bool,
) -> Result<QualityFit, &'static str> {
    if !checked_ecef(origin) {
        return Err("缺少有效的公里级位置辅助");
    }
    stationary::fit_weighted_window(
        &timed_ranges(history, false),
        &timed_ranges(history, true),
        step,
        coarse_grid(origin),
        receiver::COARSE_SEARCH_M,
        options,
        recover_short,
    )
}

pub(super) fn quality_fit(
    origin: Vector,
    history: &[Window],
    step: u32,
    options: crate::navigation::stationary::WindowOptions,
) -> Result<QualityFit, &'static str> {
    quality_fit_with_recovery(origin, history, step, options, false)
}

fn timed_ranges(
    history: &[Window],
    weighted: bool,
) -> Vec<crate::navigation::stationary::TimedRanges> {
    history
        .iter()
        .map(|window| crate::navigation::stationary::TimedRanges {
            step: window.step,
            adc_sample: None,
            ranges: window
                .ranges
                .iter()
                .map(|range| {
                    let mut observation = range.observation;
                    if weighted {
                        observation.sigma_m = range.quality_sigma_m.unwrap_or(observation.sigma_m);
                    }
                    observation
                })
                .collect(),
        })
        .collect()
}

pub(super) fn static_fit(
    origin: Vector,
    epochs: &[Vec<crate::navigation::RangeObservation>],
    robust: bool,
) -> Result<crate::navigation::stationary::Solution, &'static str> {
    if !checked_ecef(origin) {
        return Err("缺少有效的公里级位置辅助");
    }
    Ok(crate::navigation::stationary::fit(
        epochs,
        coarse_grid(origin),
        receiver::COARSE_SEARCH_M,
        robust,
    ))
}

pub(super) fn moving_fit(
    origin: Vector,
    epochs: &[crate::navigation::stationary::TimedRanges],
    step: u32,
    options: crate::navigation::stationary::WindowOptions,
) -> Result<crate::navigation::stationary::WindowSolution, &'static str> {
    if !checked_ecef(origin) {
        return Err("缺少有效的公里级位置辅助");
    }
    crate::navigation::stationary::fit_window(
        epochs,
        step,
        coarse_grid(origin),
        receiver::COARSE_SEARCH_M,
        options,
    )
}
