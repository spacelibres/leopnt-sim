//! Controlled dual-receiver test using archived orbital snapshots. This
//! generates arrival observations, not ADC voltage or hardware measurements.

use super::{
    numerics::{add, dot, norm, scale, sub, Vector},
    orbit_display, propagation,
};
use crate::{
    doppler::SPEED_OF_LIGHT_M_S as C,
    ephemeris::ocm::Epoch,
    geodesy::ecef_to_geodetic,
    navigation::{
        endpoint::{self, Range},
        paced,
    },
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const START_S: f64 = 18.0;
const GROUPS: usize = 75;
const HZ: usize = 5;
const SIGMA_NS: f64 = 3.0;
const MAX_AXIS_M: f64 = 100.0;
const COARSE_RADIUS_M: f64 = 5000.0;
const MAX_RESIDUAL_SIGMA: f64 = 4.0;

#[derive(Deserialize)]
struct Case {
    diagnostic: bool,
    frame: String,
    anchor_ecef_m: Vector,
    epochs: Vec<Anchor>,
}

#[derive(Deserialize)]
struct Anchor {
    utc: String,
    positions_ecef_m: BTreeMap<String, Vector>,
    velocities_ecef_m_s: BTreeMap<String, Vector>,
}

struct Orbit {
    knots: Vec<f64>,
    order: usize,
}

#[derive(Clone, Copy)]
struct Flight {
    anchor: Vector,
    east: Vector,
    north: Vector,
    up: Vector,
}

impl Flight {
    fn at(&self, t: f64) -> Vector {
        let dt = t - START_S;
        let angle = 0.15 * dt;
        add(
            add(self.anchor, scale(self.east, 160.0 * angle.sin())),
            add(
                scale(self.north, 160.0 * (1.0 - angle.cos())),
                scale(self.up, 75.0 + 14.0 * (0.55 * dt).sin()),
            ),
        )
    }

    fn base(&self) -> Vector {
        sub(self.anchor, scale(self.east, 5550.0))
    }

    fn initial(&self) -> Vector {
        add(
            self.anchor,
            add(scale(self.east, 260.0), scale(self.north, -190.0)),
        )
    }
}

#[derive(Clone, Copy)]
struct Pair {
    reference_time_s: f64,
    time_s: f64,
    actual_receive_s: f64,
    satellite: Vector,
    single_m: f64,
    single_clean_m: f64,
    differential_m: f64,
}

fn receiver_path(sat: Vector, transmit_s: f64, flight: Flight) -> Option<f64> {
    let mut light_s = norm(sub(sat, flight.at(transmit_s))) / C;
    for _ in 0..12 {
        let geometry = propagation::light_step(sat, flight.at(transmit_s + light_s), light_s);
        let next = geometry[3] / C;
        if (next - light_s).abs() < 1e-15 {
            return Some(next);
        }
        light_s = next;
    }
    None
}

struct Noise(u64);
impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((self.0 >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }

    fn time_s(&mut self) -> f64 {
        SIGMA_NS
            * 1e-9
            * (-2.0 * self.uniform().ln()).sqrt()
            * (std::f64::consts::TAU * self.uniform()).sin()
    }
}

fn model_clock_ns(t: f64) -> f64 {
    25.0 + 8.0 * (t - START_S)
}

fn sample_pair(sat: Vector, orbit: usize, t: f64, flight: Flight, rng: &mut Noise) -> Option<Pair> {
    let path_r = receiver_path(sat, t, flight)?;
    let path_b = propagation::stationary_range(sat, flight.base(), true)?.0 / C;
    let receive_r = t + path_r;
    let receive_b = t + path_b;
    let adc_r = receive_r + model_clock_ns(receive_r) * 1e-9 + rng.time_s();
    let adc_b = receive_b + 12.0e-9 + rng.time_s();
    // The disclosed code clock error and orbit offset are shared by the two receivers.
    let n = orbit as f64;
    let stamp_error_s = (260.0 * (0.9 * t + 2.1 * n).sin() + 35.0 * (n - 2.0)) * 1e-6;
    let broadcast = add(sat, [15.0 + n, -7.0 + 3.0 * n, 18.0 - 2.0 * n]);
    let predicted_base = propagation::stationary_range(broadcast, flight.base(), true)?.0;
    Some(Pair {
        reference_time_s: adc_b,
        time_s: adc_r,
        actual_receive_s: receive_r,
        satellite: broadcast,
        single_m: C * (adc_r - t - stamp_error_s),
        single_clean_m: C * (adc_r - t),
        differential_m: predicted_base + C * (adc_r - adc_b),
    })
}

fn positions(first: &Anchor, last: &Anchor, id: &str) -> Option<[f64; 12]> {
    let raw = [
        *first.positions_ecef_m.get(id)?,
        *first.velocities_ecef_m_s.get(id)?,
        *last.positions_ecef_m.get(id)?,
        *last.velocities_ecef_m_s.get(id)?,
    ];
    Some(std::array::from_fn(|i| raw[i / 3][i % 3]))
}

fn tracks(first: &Anchor, last: &Anchor, dt: f64, flight: Flight) -> Vec<Orbit> {
    let center_time = START_S + (GROUPS as f64 - 1.0) / HZ as f64 / 2.0;
    let mut sorted = Vec::new();
    let mut samples = Vec::new();
    for id in first.positions_ecef_m.keys() {
        let Some(knots) = positions(first, last, id)
            .and_then(|state| orbit_display::build_track(&state, dt, true))
        else {
            continue;
        };
        // Require common geometric visibility across this short diagnostic flight.
        let common = [START_S, center_time, START_S + GROUPS as f64 / HZ as f64]
            .into_iter()
            .map(|t| {
                if !orbit_display::positions_at(&knots, dt, t, &mut samples) {
                    return None;
                }
                let sat: Vector = samples.as_slice().try_into().ok()?;
                let height = |receiver| {
                    let ray = sub(sat, receiver);
                    dot(ray, flight.up) / norm(ray)
                };
                Some(height(flight.base()).min(height(flight.at(t))))
            })
            .collect::<Option<Vec<_>>>();
        if let Some(elevation) =
            common.filter(|els| els.iter().all(|e| *e > 15.0f64.to_radians().sin()))
        {
            sorted.push((elevation[1], id, knots));
        }
    }
    sorted.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    sorted
        .into_iter()
        .enumerate()
        .take(4)
        .map(|(order, (_, _, knots))| Orbit { knots, order })
        .collect()
}

fn observations(
    orbits: &[Orbit],
    dt: f64,
    flight: Flight,
    rng: &mut Noise,
) -> Option<Vec<Vec<Pair>>> {
    let mut samples = Vec::new();
    (0..GROUPS)
        .map(|g| {
            orbits
                .iter()
                .map(|orbit| {
                    // This 5 Hz logging interval contains distinct transmit epochs.
                    let t = START_S + g as f64 / HZ as f64 + 0.018 * orbit.order as f64;
                    if !orbit_display::positions_at(&orbit.knots, dt, t, &mut samples) {
                        return None;
                    }
                    sample_pair(
                        samples.as_slice().try_into().ok()?,
                        orbit.order,
                        t,
                        flight,
                        rng,
                    )
                })
                .collect()
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Mode {
    Single,
    CleanSingle,
    DifferentialVelocity,
    DifferentialAcceleration,
    DifferentialVelocityClock,
    DifferentialAccelerationClock,
}

impl Mode {
    const ALL: [Self; 6] = [
        Self::Single,
        Self::CleanSingle,
        Self::DifferentialVelocity,
        Self::DifferentialAcceleration,
        Self::DifferentialVelocityClock,
        Self::DifferentialAccelerationClock,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Single => "single_with_transmit_error",
            Self::CleanSingle => "single_without_transmit_error",
            Self::DifferentialVelocity => "differential_constant_velocity",
            Self::DifferentialAcceleration => "differential_constant_acceleration",
            Self::DifferentialVelocityClock => "differential_velocity_with_clock",
            Self::DifferentialAccelerationClock => "differential_acceleration_with_clock",
        }
    }

    fn measure(self, pair: Pair, age_s: f64) -> Range {
        let (range, sigma) = match self {
            Self::Single => (pair.single_m, SIGMA_NS),
            Self::CleanSingle => (pair.single_clean_m, SIGMA_NS),
            Self::DifferentialVelocity
            | Self::DifferentialAcceleration
            | Self::DifferentialVelocityClock
            | Self::DifferentialAccelerationClock => {
                (pair.differential_m, 2.0_f64.sqrt() * SIGMA_NS)
            }
        };
        Range {
            time_from_endpoint_s: age_s,
            satellite_ecef_m: pair.satellite,
            range_m: range,
            sigma_m: sigma * 1e-9 * C,
        }
    }
}

#[derive(Default)]
struct Metrics {
    statuses: BTreeMap<&'static str, usize>,
    ranks: BTreeMap<usize, usize>,
    errors: Vec<f64>,
    clock_errors_m: Vec<f64>,
    positions_axes_m: Vec<f64>,
    conditions: Vec<f64>,
    normalized_residuals: Vec<f64>,
}

fn rms(values: &[f64]) -> Option<f64> {
    (!values.is_empty())
        .then(|| (values.iter().map(|e| e * e).sum::<f64>() / values.len() as f64).sqrt())
}

fn percentile(values: &mut [f64], fraction: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    let index = ((values.len() - 1) as f64 * fraction).ceil() as usize;
    Some(values[index])
}

fn score(groups: &[Vec<Pair>], flight: Flight, acc: &mut BTreeMap<(usize, u32, usize), Metrics>) {
    for satellite_count in 1..=groups[0].len() {
        for seconds in [1u32, 3, 5] {
            let width = seconds as usize * HZ;
            for end in width..groups.len() {
                let latest = groups[end][satellite_count - 1];
                for (mode_index, mode) in Mode::ALL.into_iter().enumerate() {
                    let selected: Vec<_> = groups[end - width..=end]
                        .iter()
                        .flat_map(|group| {
                            group[..satellite_count].iter().filter_map(|&pair| {
                                let age = pair.time_s - latest.time_s;
                                (age >= -f64::from(seconds) && age <= 0.0)
                                    .then(|| mode.measure(pair, age))
                            })
                        })
                        .collect();
                    let clock_aided = matches!(
                        mode,
                        Mode::DifferentialVelocityClock | Mode::DifferentialAccelerationClock
                    );
                    let fit_options = endpoint::Options {
                        acceleration: matches!(
                            mode,
                            Mode::DifferentialAcceleration | Mode::DifferentialAccelerationClock
                        ),
                        max_axis_m: MAX_AXIS_M,
                        radius_m: COARSE_RADIUS_M,
                        max_residual_sigma: MAX_RESIDUAL_SIGMA,
                        clock: clock_aided.then(|| {
                            let t = latest.time_s;
                            // Simulated independent timing comparison; the orbit and ranges are not used to obtain it.
                            endpoint::ClockPrior {
                                time_from_endpoint_s: 0.0,
                                offset_m: (model_clock_ns(t) - 12.0 + (3.3 * t).sin()) * 1e-9 * C,
                                drift_m_s: (8.0 + 0.5 * (2.7 * t).cos()) * 1e-9 * C,
                                offset_sigma_m: 1e-9 * C,
                                drift_sigma_m_s: 0.5e-9 * C,
                            }
                        }),
                    };
                    let estimate = endpoint::fit(&selected, flight.initial(), fit_options);
                    let row = acc
                        .entry((satellite_count, seconds, mode_index))
                        .or_default();
                    *row.statuses.entry(estimate.status).or_default() += 1;
                    *row.ranks.entry(estimate.rank).or_default() += 1;
                    row.positions_axes_m.extend(estimate.longest_axis_m);
                    row.conditions.extend(estimate.condition);
                    row.normalized_residuals.extend(estimate.residual_sigma);
                    if let Some(point) = estimate.position_ecef_m {
                        row.errors
                            .push(norm(sub(point, flight.at(latest.actual_receive_s))));
                        let target = model_clock_ns(latest.actual_receive_s)
                            - if mode_index >= 2 { 12.0 } else { 0.0 };
                        row.clock_errors_m
                            .extend(estimate.clock_at_end_m.map(|b| b - target * 1e-9 * C));
                    }
                }
            }
        }
    }
}

fn prepare(case_json: &str) -> Result<(Case, Flight), String> {
    let case: Case = serde_json::from_str(case_json).map_err(|e| e.to_string())?;
    if !case.diagnostic
        || case.frame != "ITRF2000"
        || case.epochs.len() < 2
        || !case.anchor_ecef_m.iter().all(|x| x.is_finite())
    {
        return Err("需要项目的 ITRF2000 诊断轨道档案".into());
    }
    let geo = ecef_to_geodetic(case.anchor_ecef_m);
    let (sin_lon, cos_lon) = geo.longitude_deg.to_radians().sin_cos();
    let (sin_lat, cos_lat) = geo.latitude_deg.to_radians().sin_cos();
    let flight = Flight {
        anchor: case.anchor_ecef_m,
        east: [-sin_lon, cos_lon, 0.0],
        north: [-sin_lat * cos_lon, -sin_lat * sin_lon, cos_lat],
        up: [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat],
    };
    Ok((case, flight))
}

pub(super) fn run(case_json: &str) -> Result<Value, String> {
    let (case, flight) = prepare(case_json)?;
    let mut rng = Noise(71);
    let mut acc = BTreeMap::new();
    let mut valid_arcs = 0;
    for anchors in case.epochs.windows(2) {
        let Some(dt) = arc_span(anchors) else {
            continue;
        };
        let orbits = tracks(&anchors[0], &anchors[1], dt, flight);
        if orbits.is_empty() {
            continue;
        }
        let Some(groups) = observations(&orbits, dt, flight, &mut rng) else {
            continue;
        };
        score(&groups, flight, &mut acc);
        valid_arcs += 1;
    }
    if acc.is_empty() {
        return Err("档案中缺少符合两个接收端可见条件的诊断轨道弧".into());
    }
    let results: Vec<_> = acc
        .into_iter()
        .map(|((n, secs, m), mut row)| {
            json!({"satellites":n, "window_seconds":secs, "mode":Mode::ALL[m].name(),
            "position_rmse_m":rms(&row.errors), "position_p95_m":percentile(&mut row.errors,0.95),
            "clock_error_rmse_m":rms(&row.clock_errors_m),
            "position_axis_median_m":percentile(&mut row.positions_axes_m,0.5),
            "condition_median":percentile(&mut row.conditions,0.5),
            "normalized_residual_median":percentile(&mut row.normalized_residuals,0.5),
            "fixes":row.errors.len(), "attempts":row.statuses.values().sum::<usize>(),
            "status_counts":row.statuses,"rank_counts":row.ranks})
        })
        .collect();
    Ok(json!({
        "diagnostic":true, "case_geometry":"archive ITRF2000 with 6x6 model interpolation",
        "archive_sha256":crate::bits::sha256_hex(case_json.as_bytes()),
        "arc_count":valid_arcs, "sample_hz":HZ, "reference_baseline_at_launch_m":5550.0,
        "per_receiver_assumed_timing_noise_ns":SIGMA_NS, "max_position_axis_m":MAX_AXIS_M,
        "coarse_search_radius_m":COARSE_RADIUS_M, "max_residual_sigma":MAX_RESIDUAL_SIGMA,
        "clock_aiding_prior":{"offset_sigma_ns":1.0, "drift_sigma_ns_s":0.5, "diagnostic":true},
        "flight":"turn with varying climb rate; each frame uses its own modeled receive instant",
        "provenance":{
            "decoded":null, "measured":null,
            "derived":"simulated arrivals, causal fits, trajectory error against the synthetic truth",
            "fitted_nuisance":"per-window relative or absolute receiver clock bias and drift",
            "unavailable":"hardware pseudorange, real flight accuracy, actual recording and atmospheric error"
        },
        "results":results,
    }))
}

pub(super) fn paced_case(case_json: &str, satellites: usize) -> Result<Value, String> {
    if !(1..=4).contains(&satellites) {
        return Err("差分节拍回放可选 1 至 4 颗卫星".into());
    }
    let (case, flight) = prepare(case_json)?;
    let mut rng = Noise(71);
    for anchors in case.epochs.windows(2) {
        let Some(dt) = arc_span(anchors) else {
            continue;
        };
        let orbits = tracks(&anchors[0], &anchors[1], dt, flight);
        if orbits.len() < satellites {
            continue;
        }
        let Some(groups) = observations(&orbits[..satellites], dt, flight, &mut rng) else {
            continue;
        };
        let plan = paced::Plan {
            source: "orbit_simulation_pairs",
            source_digest: crate::bits::sha256_hex(case_json.as_bytes()),
            diagnostic: true,
            model: paced::Model {
                seed_ecef_m: flight.initial(),
                radius_m: COARSE_RADIUS_M,
                sigma_m: SIGMA_NS * 1e-9 * C * 2.0_f64.sqrt(),
                window_ms: 1000.0,
                acceleration: false,
                clock: None,
            },
            tracks: vec![paced::Track {
                origin_gps_ns: None,
                segments: None,
                clock: Some(paced::PaceClock {
                    sample_ms: 0.0,
                    valid_through_ms: GROUPS as f64 * 1000.0 / HZ as f64,
                    offset_m: (model_clock_ns(START_S) - 12.0) * 1e-9 * C,
                    drift_m_s: 8.0e-9 * C,
                    offset_sigma_m: 1e-9 * C,
                    drift_sigma_m_s: 0.5e-9 * C,
                }),
                samples: groups
                    .iter()
                    .flat_map(|group| {
                        group.iter().enumerate().map(|(i, p)| paced::Observation {
                            replay_delay_ms: None,
                            rover_ms: (p.time_s - START_S) * 1000.0,
                            reference_ms: (p.reference_time_s - START_S) * 1000.0,
                            fleet: i as u64,
                            satellite_ecef_m: p.satellite,
                            range_m: p.differential_m,
                        })
                    })
                    .collect(),
            }],
        };
        return Ok(json!(plan));
    }
    Err("该算例没有同时可见所选星数的诊断轨道段".into())
}

fn arc_span(anchors: &[Anchor]) -> Option<f64> {
    let timestamp = |a: &Anchor| -> Option<i128> { Epoch::parse_utc(&a.utc).ok()?.unix_ns };
    let dt = (timestamp(&anchors[1])? - timestamp(&anchors[0])?) as f64 / 1e9;
    (dt >= START_S + GROUPS as f64 / HZ as f64 && dt <= orbit_display::MAX_ARC_SECONDS)
        .then_some(dt)
}
