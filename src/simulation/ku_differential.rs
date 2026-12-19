//! Controlled dual-receiver test using archived orbital snapshots. This
//! generates arrival observations, not ADC voltage or hardware measurements.

use super::{
    numerics::{add, cross, dot, norm, scale, sub, Vector},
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
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

mod quality;

const START_S: f64 = 18.0;
const GROUPS: usize = 75;
const HZ: usize = 5;
const SIGMA_NS: f64 = 3.0;
const MAX_AXIS_M: f64 = 100.0;
const COARSE_RADIUS_M: f64 = 5000.0;
const MAX_RESIDUAL_SIGMA: f64 = 4.0;
const TRACKED_PDOP_RATIO: f64 = 1.15;
const DIAGNOSTIC_RF_BIAS_M_S: f64 = 0.35;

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
    fn from_anchor(anchor: Vector) -> Self {
        let geo = ecef_to_geodetic(anchor);
        let (sin_lon, cos_lon) = geo.longitude_deg.to_radians().sin_cos();
        let (sin_lat, cos_lat) = geo.latitude_deg.to_radians().sin_cos();
        Self {
            anchor,
            east: [-sin_lon, cos_lon, 0.0],
            north: [-sin_lat * cos_lon, -sin_lat * sin_lon, cos_lat],
            up: [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat],
        }
    }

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

    fn velocity(&self, t: f64) -> Vector {
        let dt = t - START_S;
        let (sin, cos) = (0.15 * dt).sin_cos();
        add(
            add(scale(self.east, 24.0 * cos), scale(self.north, 24.0 * sin)),
            scale(self.up, 7.7 * (0.55 * dt).cos()),
        )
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
    common_elevation_sin: Option<f64>,
    simulated_rate: Option<endpoint::Rate>,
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
        self.normal(SIGMA_NS * 1e-9)
    }

    fn normal(&mut self, sigma: f64) -> f64 {
        sigma * (-2.0 * self.uniform().ln()).sqrt() * (std::f64::consts::TAU * self.uniform()).sin()
    }
}

fn model_clock_ns(t: f64) -> f64 {
    25.0 + 8.0 * (t - START_S)
}

fn sample_pair(
    sat: Vector,
    orbit: usize,
    t: f64,
    flight: Flight,
    rng: &mut Noise,
    base_up: Option<Vector>,
) -> Option<Pair> {
    let path_r = receiver_path(sat, t, flight)?;
    let path_b = propagation::stationary_range(sat, flight.base(), true)?.0 / C;
    let receive_r = t + path_r;
    let receive_b = t + path_b;
    let common_elevation_sin = base_up.map(|up| {
        let elevation = |receiver, up, light| {
            let ray = sub(propagation::rotate_to_receive(sat, light), receiver);
            dot(ray, up) / norm(ray)
        };
        let rover = flight.at(receive_r);
        elevation(flight.base(), up, path_b).min(elevation(rover, up_at(rover), path_r))
    });
    if common_elevation_sin.is_some_and(|e| e < 15.0f64.to_radians().sin()) {
        return None;
    }
    let adc_r = receive_r + model_clock_ns(receive_r) * 1e-9 + rng.time_s();
    let adc_b = receive_b + 12.0e-9 + rng.time_s();
    // The disclosed code clock error and orbit offset are shared by the two receivers.
    // Keep the original suite of 11 perturbations bounded for larger archives.
    let n = (orbit % 11) as f64;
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
        common_elevation_sin,
        simulated_rate: None,
    })
}

fn ideal_rate(
    pair: Pair,
    satellite: Vector,
    velocity: Vector,
    emission_s: f64,
    flight: Flight,
    sigma_m_s: f64,
) -> Option<endpoint::Rate> {
    let base = flight.base();
    let predict = |state, receiver, speed, transit: f64| {
        propagation::range_rate(
            propagation::rotate_to_receive(state, transit),
            receiver,
            C * transit,
            transit,
            velocity,
            speed,
        )
    };
    let rover_point = flight.at(pair.actual_receive_s);
    let rover_velocity = flight.velocity(pair.actual_receive_s);
    let rover_rate = predict(
        satellite,
        rover_point,
        rover_velocity,
        pair.actual_receive_s - emission_s,
    )?;
    let base_path = propagation::stationary_range(satellite, base, true)?.0 / C;
    let orbit_base_path = propagation::stationary_range(pair.satellite, base, true)?.0 / C;
    let observed_delta = rover_rate - predict(satellite, base, [0.0; 3], base_path)?;
    Some(endpoint::Rate {
        satellite_velocity_ecef_m_s: velocity,
        value_m_s: predict(pair.satellite, base, [0.0; 3], orbit_base_path)?
            + observed_delta
            + DIAGNOSTIC_RF_BIAS_M_S,
        sigma_m_s,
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
                        None,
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
            rover_atmosphere: None,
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
    let flight = Flight::from_anchor(case.anchor_ecef_m);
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

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Selection {
    #[default]
    Elevation,
    Geometry,
    GeometryHold,
    QualityHold,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub(super) struct MeasurementOptions {
    #[serde(default)]
    bias_amplitude_m: f64,
    #[serde(default)]
    zenith_sigma_m: f64,
    #[serde(default)]
    correlate_link_bias: bool,
    #[serde(default)]
    faulted_links: usize,
    #[serde(default)]
    step_fault_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range_rate_sigma_m_s: Option<f64>,
    #[serde(default)]
    rate_link_bias_amplitude_m_s: f64,
    #[serde(default)]
    rate_step_fault_m_s: f64,
}

struct ModeledRanges {
    rover: Vector,
    reference: Vector,
    rover_up: Vector,
    reference_up: Vector,
    options: MeasurementOptions,
}

impl ModeledRanges {
    fn from_flight(flight: Flight, options: MeasurementOptions) -> Self {
        let rover = flight.initial();
        let reference = flight.base();
        Self {
            rover,
            reference,
            rover_up: up_at(rover),
            reference_up: up_at(reference),
            options,
        }
    }

    fn elevation_sine(satellite: Vector, observer: Vector, up: Vector) -> f64 {
        let ray = sub(satellite, observer);
        (dot(ray, up) / norm(ray)).max(0.25)
    }

    fn elevation_sigma_m(&self, satellite: Vector) -> f64 {
        let lower = Self::elevation_sine(satellite, self.rover, self.rover_up).min(
            Self::elevation_sine(satellite, self.reference, self.reference_up),
        );
        self.options.zenith_sigma_m / lower
    }

    fn sigma_m(&self, satellite: Vector) -> f64 {
        let base = SIGMA_NS * 1e-9 * C * 2.0_f64.sqrt();
        if self.options.zenith_sigma_m == 0.0 {
            return base;
        }
        base.hypot(self.elevation_sigma_m(satellite))
    }

    fn bias_m(&self, satellite: Vector, fleet: usize, rover_ms: f64) -> f64 {
        if self.options.bias_amplitude_m == 0.0 {
            return 0.0;
        }
        let elevation = Self::elevation_sine(satellite, self.rover, self.rover_up);
        self.options.bias_amplitude_m * (rover_ms / 3200.0 + fleet as f64 * 2.39).sin() / elevation
    }
}

pub(super) fn paced_case(
    case_json: &str,
    satellites: usize,
    duration_s: Option<u32>,
    selection: Option<Selection>,
    measurement: MeasurementOptions,
) -> Result<Value, String> {
    if !(1..=quality::MAX_LINKS).contains(&satellites) {
        return Err("差分节拍回放可选 1 至 8 颗卫星".into());
    }
    if ![
        measurement.bias_amplitude_m,
        measurement.zenith_sigma_m,
        measurement.step_fault_m,
    ]
    .into_iter()
    .all(|m| m >= 0.0 && (4.0 * m).is_finite())
    {
        return Err("仿真测距偏差和标准差应为可表示的非负值".into());
    }
    if measurement.faulted_links > 2
        || (measurement.faulted_links > 0 && measurement.step_fault_m == 0.0)
    {
        return Err("阶跃试验需要一至两条故障链路和非零测距偏差".into());
    }
    if measurement
        .range_rate_sigma_m_s
        .is_some_and(|x| !x.is_finite() || x <= 0.0)
        || !measurement.rate_link_bias_amplitude_m_s.is_finite()
        || measurement.rate_link_bias_amplitude_m_s < 0.0
        || !(0.0..=f64::MAX / 4.0).contains(&measurement.rate_step_fault_m_s)
        || (measurement.rate_step_fault_m_s > 0.0 && measurement.range_rate_sigma_m_s.is_none())
    {
        return Err("仿真测距率标准差须为正，偏差振幅须为非负值，阶跃需生成测距率".into());
    }
    let (case, flight) = prepare(case_json)?;
    let duration = duration_s.unwrap_or(15);
    if duration != 15
        || selection.is_some()
        || satellites > 4
        || measurement.bias_amplitude_m > 0.0
        || measurement.zenith_sigma_m > 0.0
        || measurement.faulted_links > 0
        || measurement.range_rate_sigma_m_s.is_some()
    {
        return long_paced_case(
            case_json,
            &case,
            flight,
            satellites,
            duration,
            selection.unwrap_or_default(),
            measurement,
        );
    }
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
                exclude_one_link: false,
                preserve_ranges_on_rate_fault: false,
                use_range_rate: false,
                motion_limits: None,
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
                            rate_acquisition_ms: None,
                            rate_auxiliary_ready_after_rover_ms: None,
                            observation_ids: None,
                            sigma_m: None,
                            rover_atmosphere: None,
                            link_bias_sigma_m: None,
                            rover_ms: (p.time_s - START_S) * 1000.0,
                            reference_ms: (p.reference_time_s - START_S) * 1000.0,
                            fleet: i as u64,
                            satellite_ecef_m: p.satellite,
                            range_m: p.differential_m,
                            rate: None,
                        })
                    })
                    .collect(),
            }],
        };
        let mut plan = json!(plan);
        plan["tracks"][0]["simulated_link_budget"] = json!(satellites);
        return Ok(plan);
    }
    Err("该算例没有同时可见所选星数的诊断轨道段".into())
}

fn up_at(receiver: Vector) -> Vector {
    let geo = ecef_to_geodetic(receiver);
    let (sin_lon, cos_lon) = geo.longitude_deg.to_radians().sin_cos();
    let (sin_lat, cos_lat) = geo.latitude_deg.to_radians().sin_cos();
    [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat]
}

pub(super) fn archive_horizon(anchor: Vector, satellites: &[Vector]) -> Result<Vec<usize>, String> {
    let radius = norm(anchor);
    if !radius.is_finite() || radius == 0.0 {
        return Err("全量 OCM 预选缺少有效接收站坐标".into());
    }
    let flight = Flight::from_anchor(anchor);
    let base = flight.base();
    let base_up = up_at(base);
    Ok(satellites
        .iter()
        .enumerate()
        .filter_map(|(index, &sat)| {
            (dot(sub(sat, anchor), flight.up) >= 0.0 && dot(sub(sat, base), base_up) >= 0.0)
                .then_some(index)
        })
        .collect())
}

fn line_of_sight_jacobian(observer: Vector, satellite: Vector) -> Option<Vector> {
    propagation::stationary_range(satellite, observer, true).map(|(_, gradient)| gradient)
}

// The clock column is constant. Centering the spatial columns eliminates
// it before forming the position covariance for the selected directions.
fn position_dop(directions: &[Vector]) -> Option<f64> {
    if directions.len() < 4 {
        return None;
    }
    let mean = scale(
        directions.iter().copied().fold([0.0; 3], add),
        1.0 / directions.len() as f64,
    );
    let mut covariance = [[0.0; 3]; 3];
    for &direction in directions {
        let x = sub(direction, mean);
        for (i, row) in covariance.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                *value += x[i] * x[j];
            }
        }
    }
    let [a, b, c] = covariance;
    let cofactor = cross(b, c);
    let determinant = dot(a, cofactor);
    if determinant <= f64::EPSILON || !determinant.is_finite() {
        return None;
    }
    let trace = cofactor[0] + cross(c, a)[1] + cross(a, b)[2];
    let dop = (trace / determinant).sqrt();
    dop.is_finite().then_some(dop)
}

fn spread_directions(directions: &mut [Vector], candidate_order: &mut [usize], count: usize) {
    // The leading direction is the highest common elevation. Maximize
    // the line length, triangle area, and tetrahedron volume in turn.
    if count < 2 {
        return;
    }
    let origin = directions[0];
    for selected in 1..count {
        let axis = sub(directions[1], origin);
        let plane = cross(axis, sub(directions[2.min(directions.len() - 1)], origin));
        let score = |direction: Vector| {
            let ray = sub(direction, origin);
            match selected {
                1 => dot(ray, ray),
                2 => {
                    let area = cross(axis, ray);
                    dot(area, area)
                }
                _ => dot(plane, ray).abs(),
            }
        };
        let mut best = selected;
        let mut best_score = score(directions[best]);
        for (index, &direction) in directions.iter().enumerate().skip(selected + 1) {
            let value = score(direction);
            if value > best_score {
                best = index;
                best_score = value;
            }
        }
        directions.swap(selected, best);
        candidate_order.swap(selected, best);
    }
}

fn select_candidates(
    candidates: &mut Vec<(usize, Pair)>,
    limit: usize,
    measurement: &ModeledRanges,
    selection: Selection,
    previous: &[usize],
) -> (Option<f64>, Option<f64>) {
    candidates.sort_by(|a, b| {
        b.1.common_elevation_sin
            .unwrap()
            .total_cmp(&a.1.common_elevation_sin.unwrap())
            .then_with(|| a.0.cmp(&b.0))
    });
    let considered = match selection {
        Selection::Elevation => limit,
        Selection::Geometry | Selection::GeometryHold | Selection::QualityHold => candidates.len(),
    };
    let (mut order, mut directions): (Vec<_>, Vec<_>) = candidates
        .iter()
        .take(considered)
        .enumerate()
        .filter_map(|(index, (_, pair))| {
            Some((
                index,
                line_of_sight_jacobian(measurement.rover, pair.satellite)?,
            ))
        })
        .unzip();
    let count = directions.len().min(limit);
    let quality_based = matches!(selection, Selection::QualityHold);
    let mut selected: Vec<_> = (0..count).collect();
    let mut sigma = None;
    if !matches!(selection, Selection::Elevation) {
        spread_directions(&mut directions, &mut order, count.min(4));
        let weights: Vec<_> = if quality_based {
            order
                .iter()
                .map(|&i| {
                    measurement
                        .sigma_m(candidates[i].1.satellite)
                        .recip()
                        .powi(2)
                })
                .collect()
        } else if count > 4 {
            vec![1.0; order.len()]
        } else {
            Vec::new()
        };
        quality::extend(&directions, &weights, &mut selected);
        if quality_based && count >= 4 {
            sigma = quality::refine(&directions, &weights, &mut selected);
        }
        if matches!(selection, Selection::GeometryHold | Selection::QualityHold)
            && count >= 4
            && previous.len() == count
        {
            if let Some(kept) = tracked_indices(candidates, &order, previous) {
                let metric = |indices: &[usize]| {
                    if quality_based {
                        quality::group_sigma(&directions, &weights, indices)
                    } else {
                        let rays: Vec<_> = indices.iter().map(|&i| directions[i]).collect();
                        position_dop(&rays)
                    }
                };
                if let Some(retained) = metric(&kept) {
                    if metric(&selected).is_none_or(|best| retained <= best * TRACKED_PDOP_RATIO) {
                        selected = kept;
                        sigma = quality_based.then_some(retained);
                    }
                }
            }
        }
    }
    let rays: Vec<_> = selected.iter().map(|&i| directions[i]).collect();
    let dop = position_dop(&rays);
    let picks: Vec<_> = selected.iter().map(|&i| candidates[order[i]]).collect();
    candidates.clear();
    candidates.extend(picks);
    (dop, sigma)
}

fn tracked_indices(
    candidates: &[(usize, Pair)],
    order: &[usize],
    previous: &[usize],
) -> Option<Vec<usize>> {
    previous
        .iter()
        .map(|id| order.iter().position(|&i| candidates[i].0 == *id))
        .collect()
}

fn long_paced_case(
    case_json: &str,
    case: &Case,
    flight: Flight,
    satellites: usize,
    duration_s: u32,
    selection: Selection,
    measurement: MeasurementOptions,
) -> Result<Value, String> {
    let elapsed_ns = |a: &Anchor| -> Result<i128, String> {
        Epoch::parse_utc(&a.utc)
            .map_err(|_| "轨道档案的 UTC 历元无效".to_string())?
            .unix_ns
            .ok_or_else(|| "轨道档案缺少绝对 UTC 历元".to_string())
    };
    let first = elapsed_ns(&case.epochs[0])?;
    let epochs: Vec<i128> = case
        .epochs
        .iter()
        .map(elapsed_ns)
        .collect::<Result<_, _>>()?;
    let span_ns = epochs.last().unwrap() - first;
    if duration_s == 0
        || i128::from(duration_s) * 1_000_000_000 > span_ns
        || epochs.windows(2).any(|s| s[1] <= s[0])
    {
        return Err("轨道档案的正序覆盖时长不足".into());
    }
    let ids: BTreeSet<_> = case
        .epochs
        .iter()
        .flat_map(|epoch| epoch.positions_ecef_m.keys())
        .collect();
    let base_up = up_at(flight.base());
    let periods = duration_s as usize * HZ;
    let mut rng = Noise(71);
    let mut rate_rng = Noise(301);
    let mut observations = Vec::new();
    let mut truth = Vec::new();
    let mut common_by_period = vec![None; periods];
    let mut pdop_by_period = vec![None; periods];
    let mut weighted_sigma_by_period = vec![None; periods];
    let mut new_links_by_period = vec![None; periods];
    let mut faulted_by_period = vec![Vec::new(); periods];
    let mut rate_faulted_by_period = vec![None; periods];
    let measurement = ModeledRanges::from_flight(flight, measurement);
    let mut candidates = Vec::with_capacity(ids.len());
    let mut position = Vec::new();
    let mut previous = Vec::new();
    let mut previous_period = None;
    let mut faulted = Vec::new();
    let mut fault_cycle = None;
    let mut rate_faulted = None;
    for (i, anchors) in case.epochs.windows(2).enumerate() {
        let begin_ns = epochs[i] - first;
        let end_ns = epochs[i + 1] - first;
        let start_s = begin_ns as f64 / 1e9;
        let end_s = end_ns as f64 / 1e9;
        if start_s >= f64::from(duration_s) {
            break;
        }
        let width = (end_ns - begin_ns) as f64 / 1e9;
        if width > orbit_display::MAX_ARC_SECONDS {
            continue;
        }
        let orbits: Vec<_> = ids
            .iter()
            .enumerate()
            .filter_map(|(order, id)| {
                let state = positions(&anchors[0], &anchors[1], id)?;
                let knots = orbit_display::build_track(&state, width, true)?;
                Some(Orbit { knots, order })
            })
            .collect();
        let begin_period = (begin_ns * HZ as i128 + 999_999_999) / 1_000_000_000;
        let end_period = (end_ns * HZ as i128 + 999_999_999) / 1_000_000_000;
        let end_period = periods.min(end_period as usize);
        for (period, count) in common_by_period
            .iter_mut()
            .enumerate()
            .take(end_period)
            .skip(begin_period as usize)
        {
            candidates.clear();
            let mut modeled = false;
            for orbit in &orbits {
                let t = period as f64 / HZ as f64 + 0.12 * orbit.order as f64 / ids.len() as f64;
                if t >= end_s {
                    continue;
                }
                let get_state = if measurement.options.range_rate_sigma_m_s.is_some() {
                    orbit_display::states_at
                } else {
                    orbit_display::positions_at
                };
                if !get_state(&orbit.knots, width, t - start_s, &mut position) {
                    continue;
                }
                let satellite: Vector = position[..3].try_into().unwrap();
                modeled = true;
                if let Some(mut pair) =
                    sample_pair(satellite, orbit.order, t, flight, &mut rng, Some(base_up))
                {
                    if let Some(sigma) = measurement.options.range_rate_sigma_m_s {
                        let velocity = position[3..].try_into().unwrap();
                        pair.simulated_rate =
                            ideal_rate(pair, satellite, velocity, t, flight, sigma);
                    }
                    candidates.push((orbit.order, pair));
                }
            }
            *count = modeled.then_some(candidates.len());
            if previous_period != period.checked_sub(1) {
                previous.clear();
            }
            (pdop_by_period[period], weighted_sigma_by_period[period]) = select_candidates(
                &mut candidates,
                satellites,
                &measurement,
                selection,
                &previous,
            );
            new_links_by_period[period] = modeled.then(|| {
                if period == 0 {
                    0
                } else {
                    candidates
                        .iter()
                        .filter(|(id, _)| !previous.contains(id))
                        .count()
                }
            });
            previous.clear();
            previous.extend(candidates.iter().map(|&(id, _)| id));
            previous_period = Some(period);
            candidates.sort_by(|a, b| a.1.time_s.total_cmp(&b.1.time_s));
            if period % 50 == 20 {
                faulted.clear();
                fault_cycle = Some(period / 50);
                rate_faulted = None;
                if !candidates.is_empty() {
                    let rotate = period / 50;
                    faulted.extend(
                        (0..measurement.options.faulted_links.min(candidates.len()))
                            .map(|i| candidates[(rotate + i) % candidates.len()].0),
                    );
                    if measurement.options.rate_step_fault_m_s > 0.0 {
                        rate_faulted = Some(candidates[rotate % candidates.len()].0);
                    }
                }
            }
            let step_active = (20..25).contains(&(period % 50)) && fault_cycle == Some(period / 50);
            for &(id, pair) in &candidates {
                let rover_ms = pair.time_s * 1000.0;
                let step = if step_active {
                    faulted
                        .iter()
                        .position(|&fleet| fleet == id)
                        .map_or(0.0, |slot| {
                            faulted_by_period[period].push(id);
                            if slot == 0 {
                                measurement.options.step_fault_m
                            } else {
                                -measurement.options.step_fault_m
                            }
                        })
                } else {
                    0.0
                };
                let modeled_bias = (measurement.options.zenith_sigma_m > 0.0
                    && measurement.options.correlate_link_bias)
                    .then(|| measurement.elevation_sigma_m(pair.satellite));
                observations.push(paced::Observation {
                    rover_ms,
                    reference_ms: pair.reference_time_s * 1000.0,
                    fleet: id as u64,
                    satellite_ecef_m: pair.satellite,
                    range_m: pair.differential_m
                        + measurement.bias_m(pair.satellite, id, rover_ms)
                        + step,
                    sigma_m: (measurement.options.zenith_sigma_m > 0.0 && modeled_bias.is_none())
                        .then(|| measurement.sigma_m(pair.satellite)),
                    rover_atmosphere: None,
                    link_bias_sigma_m: modeled_bias,
                    replay_delay_ms: None,
                    rate_acquisition_ms: None,
                    rate_auxiliary_ready_after_rover_ms: None,
                    observation_ids: None,
                    rate: pair.simulated_rate.map(|mut r| {
                        let link = (id as f64 * 2.39).sin();
                        r.value_m_s += rate_rng.normal(r.sigma_m_s)
                            + link * measurement.options.rate_link_bias_amplitude_m_s;
                        if step_active && rate_faulted == Some(id) {
                            rate_faulted_by_period[period] = Some(id);
                            r.value_m_s += measurement.options.rate_step_fault_m_s;
                        }
                        r
                    }),
                });
                truth.push(paced::ScoringPoint {
                    rover_ms,
                    ecef_m: flight.at(pair.actual_receive_s),
                    velocity_ecef_m_s: Some(flight.velocity(pair.actual_receive_s)),
                });
            }
        }
    }
    let mut plan = json!(paced::Plan {
        source: "continuous_archive_simulation_pairs",
        source_digest: crate::bits::sha256_hex(case_json.as_bytes()),
        diagnostic: true,
        model: paced::Model {
            seed_ecef_m: flight.initial(),
            radius_m: COARSE_RADIUS_M,
            sigma_m: SIGMA_NS * 1e-9 * C * 2.0_f64.sqrt(),
            window_ms: 1000.0,
            acceleration: false,
            exclude_one_link: false,
            preserve_ranges_on_rate_fault: false,
            use_range_rate: measurement.options.range_rate_sigma_m_s.is_some(),
            motion_limits: None,
            clock: None,
        },
        tracks: vec![paced::Track {
            origin_gps_ns: None,
            segments: None,
            clock: Some(paced::PaceClock {
                sample_ms: 0.0,
                valid_through_ms: f64::from(duration_s) * 1000.0,
                offset_m: (model_clock_ns(0.0) - 12.0) * 1e-9 * C,
                drift_m_s: 8.0e-9 * C,
                offset_sigma_m: 1e-9 * C,
                drift_sigma_m_s: 0.5e-9 * C,
            }),
            samples: observations,
        }],
    });
    let track = &mut plan["tracks"][0];
    track["period_count"] = json!(periods);
    track["simulated_link_budget"] = json!(satellites);
    track["archive_start_utc"] = json!(case.epochs[0].utc);
    track["common_satellites_by_period"] = json!(common_by_period);
    track["selection"] = json!(selection);
    track["selection_pdop_by_period"] = json!(pdop_by_period);
    track["selection_weighted_position_sigma_m_by_period"] = json!(weighted_sigma_by_period);
    track["diagnostic_measurement"] = json!(measurement.options);
    if measurement.options.faulted_links > 0 {
        track["diagnostic_faulted_fleets_by_period"] = json!(faulted_by_period);
    }
    if measurement.options.rate_step_fault_m_s > 0.0 {
        track["diagnostic_rate_faulted_fleet_by_period"] = json!(rate_faulted_by_period);
    }
    track["selection_new_links_by_period"] = json!(new_links_by_period);
    track["selection_hold_pdop_ratio"] = json!(matches!(
        selection,
        Selection::GeometryHold | Selection::QualityHold
    )
    .then_some(TRACKED_PDOP_RATIO));
    track["satellite_names"] = json!(ids);
    track["scoring_truth"] = json!(truth);
    Ok(plan)
}

fn arc_span(anchors: &[Anchor]) -> Option<f64> {
    let timestamp = |a: &Anchor| -> Option<i128> { Epoch::parse_utc(&a.utc).ok()?.unix_ns };
    let dt = (timestamp(&anchors[1])? - timestamp(&anchors[0])?) as f64 / 1e9;
    (dt >= START_S + GROUPS as f64 / HZ as f64 && dt <= orbit_display::MAX_ARC_SECONDS)
        .then_some(dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_retains_leading_elevation_and_improves_clustered_geometry() {
        let mut directions = [
            [0.0, 0.0, 1.0],
            [0.01, 0.0, (1.0_f64 - 0.0001).sqrt()],
            [0.0, 0.02, (1.0_f64 - 0.0004).sqrt()],
            [-0.03, 0.0, (1.0_f64 - 0.0009).sqrt()],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let mut indices: Vec<_> = (0..directions.len()).collect();
        let old = position_dop(&directions[..4]).unwrap();
        spread_directions(&mut directions, &mut indices, 4);
        assert_eq!(indices[0], 0);
        assert!(indices[1..4].iter().all(|&i| i >= 4));
        assert!(position_dop(&directions[..4]).unwrap() < old / 10.0);
        assert_eq!(position_dop(&[[0.0, 0.0, 1.0]; 4]), None);
    }

    #[test]
    fn selection_uses_the_same_simulated_samples_for_common_packets() {
        let archive = include_str!("../../viewer/web/reports/overlap-flight.json");
        let case = |selection| {
            let plan = paced_case(
                archive,
                3,
                Some(600),
                Some(selection),
                MeasurementOptions::default(),
            )
            .unwrap();
            plan["tracks"][0].clone()
        };
        let elevation = case(Selection::Elevation);
        let geometric = case(Selection::Geometry);
        assert_eq!(
            elevation["common_satellites_by_period"],
            geometric["common_satellites_by_period"]
        );
        let keyed: BTreeMap<_, _> = elevation["samples"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    (
                        p["fleet"].as_u64().unwrap(),
                        p["rover_ms"].as_f64().unwrap().to_bits(),
                    ),
                    p,
                )
            })
            .collect();
        let mut same = 0;
        for p in geometric["samples"].as_array().unwrap() {
            if let Some(old) = keyed.get(&(
                p["fleet"].as_u64().unwrap(),
                p["rover_ms"].as_f64().unwrap().to_bits(),
            )) {
                assert_eq!(*old, p);
                same += 1;
            }
        }
        assert!(same > 0);
    }

    #[test]
    fn simulated_orbit_bias_does_not_grow_with_the_catalogue_index() {
        let archive = include_str!("../../viewer/web/reports/overlap-flight.json");
        let (case, flight) = prepare(archive).unwrap();
        let satellite = *case.epochs[0].positions_ecef_m.values().next().unwrap();
        let first = sample_pair(satellite, 2, 0.1, flight, &mut Noise(71), None).unwrap();
        let expanded = sample_pair(satellite, 1102, 0.1, flight, &mut Noise(71), None).unwrap();
        assert_eq!(first.satellite, expanded.satellite);
        assert_eq!(first.differential_m, expanded.differential_m);
        assert_eq!(first.single_m, expanded.single_m);
    }

    #[test]
    fn long_replay_keeps_each_period_and_does_not_bridge_a_missing_anchor() {
        let archive = include_str!("../../viewer/web/reports/overlap-flight.json");
        let plan = paced_case(archive, 4, Some(600), None, MeasurementOptions::default()).unwrap();
        let track = &plan["tracks"][0];
        assert_eq!(track["period_count"], 3000);
        let common = track["common_satellites_by_period"].as_array().unwrap();
        assert_eq!(common.len(), 3000);
        assert!(common.iter().all(Value::is_number));
        assert!(common.windows(2).any(|pair| pair[0] != pair[1]));
        let samples = track["samples"].as_array().unwrap();
        let truth = track["scoring_truth"].as_array().unwrap();
        assert_eq!(samples.len(), truth.len());
        for (sample, known) in samples.iter().zip(truth) {
            let t = sample["rover_ms"].as_f64().unwrap();
            assert!((0.0..600_000.0).contains(&t));
            assert_eq!(sample["rover_ms"], known["rover_ms"]);
        }
        assert!(paced_case(archive, 4, Some(601), None, MeasurementOptions::default()).is_err());

        let mut broken: Value = serde_json::from_str(archive).unwrap();
        broken["epochs"].as_array_mut().unwrap().remove(1);
        let plan = paced_case(
            &broken.to_string(),
            4,
            Some(180),
            None,
            MeasurementOptions::default(),
        )
        .unwrap();
        let track = &plan["tracks"][0];
        assert_eq!(track["period_count"], 900);
        let common = track["common_satellites_by_period"].as_array().unwrap();
        assert!(common[..600].iter().all(Value::is_null));
        assert!(common[600..].iter().all(Value::is_number));
        assert!(track["samples"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| { p["rover_ms"].as_f64().unwrap() >= 120_000.0 }));
    }
}
