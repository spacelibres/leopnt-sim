//! Payloads for the browser's in-process simulation ABI.

use serde::Deserialize;
use serde_json::{Value, json};

use super::{airframe, antenna, port_mixer, propagation};
use crate::geodesy::{Geodetic, ecef_to_geodetic, geodetic_to_ecef, local_enu};

#[derive(Deserialize)]
struct GgaHeightReference {
    ellipsoid_m: f64,
    msl_m: f64,
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum Request {
    AssembleAirframe {
        params: airframe::Controls,
    },
    AirframeSteps {
        body: airframe::Body,
        gravity: f64,
        state: airframe::State,
        steps: Vec<airframe::Step>,
    },
    AirframeLoads {
        body: airframe::Body,
        gravity: f64,
        time: f64,
        state: airframe::State,
        command: airframe::Command,
    },
    MountModel {
        span: f64,
        rigidity: f64,
        mass: f64,
        width: f64,
        height: f64,
        frequency: f64,
        angles: [f64; 3],
        beam_elements: usize,
        port_elements: usize,
    },
    AntennaPower {
        port: antenna::Port,
        direction: [f64; 3],
        frequency: f64,
    },
    AntennaBounds {
        port: antenna::Port,
        direction: [f64; 2],
        chord: f64,
        frequency: f64,
    },
    MountPose {
        input: antenna::PoseInput,
    },
    UsbAttitude {
        input: super::attitude::Input,
    },
    GnssEcef {
        latitude_deg: f64,
        longitude_deg: f64,
        ellipsoid_m: f64,
    },
    PrepareGnssBroadcast {
        input: super::gnss_broadcast::Setup,
    },
    GnssBroadcastBurst {
        input: super::gnss_broadcast::Burst,
    },
    GnssTrialEpoch {
        input: super::gnss_broadcast::Burst,
    },
    #[serde(alias = "pseudorange_static_fit")]
    GnssStaticFit {
        origin_ecef_m: [f64; 3],
        epochs: Vec<Vec<crate::navigation::RangeObservation>>,
        robust: bool,
    },
    #[serde(alias = "pseudorange_moving_fit")]
    GnssMovingFit {
        origin_ecef_m: [f64; 3],
        epochs: Vec<crate::navigation::stationary::TimedRanges>,
        step: u32,
        #[serde(flatten)]
        options: crate::navigation::stationary::WindowOptions,
    },
    GnssQualityFit {
        origin_ecef_m: [f64; 3],
        epochs: Vec<super::gnss_broadcast::Window>,
        step: u32,
        #[serde(default)]
        recover_short: bool,
        previous_moving: Option<super::gnss_broadcast::isolation::PreviousFix>,
        #[serde(flatten)]
        options: crate::navigation::stationary::WindowOptions,
    },
    KuMovingFit {
        origin_ecef_m: [f64; 3],
        epochs: Vec<super::ku_positioning::Window>,
        step: u32,
        method: super::ku_positioning::Method,
        #[serde(default)]
        fixed_position: bool,
    },
    KuPacedCase {
        case_json: String,
        satellites: usize,
        duration_s: Option<u32>,
        selection: Option<super::ku_differential::Selection>,
        #[serde(default)]
        measurement: super::ku_differential::MeasurementOptions,
    },
    KuArchiveHorizon {
        anchor_ecef_m: [f64; 3],
        satellites_ecef_m: Vec<[f64; 3]>,
    },
    KuPacedAttachDelivery {
        plan: Value,
        reference_log: String,
        rover_log: String,
    },
    KuPacedTick {
        period: u32,
        model: crate::navigation::paced::Model,
        delivery: crate::navigation::paced::Delivery,
        observations: Vec<crate::navigation::paced::Observation>,
        motion_reference: Option<crate::navigation::paced::motion::Reference>,
    },
    KuPacedEvaluate {
        input: crate::navigation::paced::Evaluation,
    },
    KuPacedEvaluateSegments {
        input: crate::navigation::paced::segmented::Input,
    },
    KuPacedReference {
        input: crate::navigation::paced::reference::Request,
    },
    SatellitePositionReplay {
        manifest_json: String,
    },
    KuDifferentialTrial {
        case_json: String,
    },
    CompareGnssObservations {
        jsonl: String,
    },
    InspectGnssRinexObservations {
        text: String,
    },
    SolveGnssRinexObservations {
        input: super::gnss_broadcast::CodePositionRequest,
        runtime_wasm_sha256: Option<String>,
    },
    CaptureGnssRinexAcceptanceInputs {
        input: super::gnss_broadcast::CodePositionRequest,
        runtime_wasm_sha256: Option<String>,
    },
    SkyDirections {
        observer_ecef_m: [f64; 3],
        satellites_ecef_m: Vec<[f64; 3]>,
    },
    ApertureLink {
        input: antenna::LinkInput,
    },
    Harmonics {
        port: antenna::Port,
        direction: [f64; 3],
        range_rate: f64,
        frequency: f64,
        grid: antenna::HarmonicGrid,
        #[serde(default)]
        use_hfss: bool,
    },
    HfssInfo,
    KuFrontendInfo,
    StationaryRange {
        satellite: [f64; 3],
        receiver: [f64; 3],
    },
    FlightPosition {
        truth_ecef_m: Option<[f64; 3]>,
        estimate_ecef_m: Option<[f64; 3]>,
        body_ecef_m: Option<[f64; 3]>,
        gga_height_reference: Option<GgaHeightReference>,
    },
    PassiveCadence {
        anchor_utc: String,
        windows: u32,
    },
    PassiveSchedule {
        anchors_utc: Vec<String>,
    },
    VirtualDelay {
        range: f64,
        bias: f64,
        sigma: f64,
        key: String,
        #[serde(default)]
        fractional: bool,
    },
}

pub fn execute(bytes: &[u8]) -> Result<Value, String> {
    use Request::*;
    let request: Request = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    Ok(match request {
        KuPacedCase { case_json, satellites, duration_s, selection, measurement } =>
            super::ku_differential::paced_case(&case_json, satellites, duration_s, selection, measurement)?,
        KuArchiveHorizon { anchor_ecef_m, satellites_ecef_m } =>
            json!(super::ku_differential::archive_horizon(anchor_ecef_m, &satellites_ecef_m)?),
        KuPacedAttachDelivery { plan, reference_log, rover_log } =>
            crate::iq::station_pair::delivery::prepare(plan, &reference_log, &rover_log)?,
        KuPacedTick { period, model, delivery, observations, motion_reference } =>
            crate::navigation::paced::tick(period, model, delivery, &observations, motion_reference)?,
        KuPacedEvaluate { input } => crate::navigation::paced::evaluate(input)?,
        KuPacedEvaluateSegments { input } => crate::navigation::paced::segmented::compare(input)?,
        KuPacedReference { input } => crate::navigation::paced::reference::compare(input)?,
        SatellitePositionReplay { manifest_json } =>
            super::gnss_ku::satellite_position_replay(&manifest_json).map_err(|e| e.to_string())?,
        KuDifferentialTrial { case_json } => super::ku_differential::run(&case_json)?,
        AssembleAirframe { params } => json!(airframe::assemble(params)),
        AirframeSteps {
            body,
            gravity,
            state,
            steps,
        } => {
            json!(airframe::integrate(&body, gravity, state, &steps)?)
        }
        AirframeLoads {
            body,
            gravity,
            time,
            state,
            command,
        } => json!(airframe::loads(&body, gravity, time, state, command)?),
        MountModel {
            span,
            rigidity,
            mass,
            width,
            height,
            frequency,
            angles,
            beam_elements,
            port_elements,
        } => json!({
            "beam": antenna::beam(span, rigidity, mass, beam_elements)?,
            "port": antenna::port(width, height, frequency, port_elements)?,
            "mountAxes": antenna::installation_axes(angles)
        }),
        AntennaPower {
            port,
            direction,
            frequency,
        } => json!(port.voltage(direction, frequency).powi(2)),
        AntennaBounds {
            port,
            direction,
            chord,
            frequency,
        } => json!(port.front_bounds(direction, chord, frequency)),
        MountPose { input } => json!(antenna::mount_pose(input)?),
        UsbAttitude { input } => json!(super::attitude::pose(input)?),
        GnssEcef {
            latitude_deg,
            longitude_deg,
            ellipsoid_m,
        } => {
            if !(-90.0..=90.0).contains(&latitude_deg)
                || !(-180.0..=180.0).contains(&longitude_deg)
                || !ellipsoid_m.is_finite()
            {
                return Err("GNSS 坐标或椭球高无效".into());
            }
            json!(geodetic_to_ecef(Geodetic {
                latitude_deg,
                longitude_deg,
                height_m: ellipsoid_m
            }))
        }
        PrepareGnssBroadcast { input } => json!(super::gnss_broadcast::prepare(input)?),
        GnssBroadcastBurst { input } => json!(super::gnss_broadcast::burst(input)?),
        GnssTrialEpoch { input } => json!(super::gnss_broadcast::trial_epoch(input)?),
        GnssStaticFit { origin_ecef_m, epochs, robust } =>
            json!(super::gnss_broadcast::static_fit(origin_ecef_m, &epochs, robust)?),
        GnssMovingFit { origin_ecef_m, epochs, step, options } =>
            json!(super::gnss_broadcast::moving_fit(origin_ecef_m, &epochs, step, options)?),
        GnssQualityFit { origin_ecef_m, epochs, step, options, recover_short, previous_moving } =>
            json!(super::gnss_broadcast::isolation::fit(
                origin_ecef_m, &epochs, step, options, recover_short, previous_moving,
            )?),
        KuMovingFit { origin_ecef_m, epochs, step, method, fixed_position } =>
            super::ku_positioning::fit(origin_ecef_m, &epochs, step, method, fixed_position)?,
        CompareGnssObservations { jsonl } => super::compare_gnss_observations(&jsonl)?,
        InspectGnssRinexObservations { text } => super::gnss_broadcast::inspect_rinex_observations(&text)?,
        SolveGnssRinexObservations { input, runtime_wasm_sha256 } =>
            super::gnss_broadcast::solve_rinex_observations(input, runtime_wasm_sha256.as_deref())?,
        CaptureGnssRinexAcceptanceInputs { input, runtime_wasm_sha256 } =>
            super::gnss_broadcast::capture_rinex_acceptance_inputs(input, runtime_wasm_sha256.as_deref())?,
        SkyDirections {
            observer_ecef_m,
            satellites_ecef_m,
        } => {
            let visible: Vec<_> = satellites_ecef_m
                .iter()
                .enumerate()
                .filter_map(|(index, &target)| {
                    let local = local_enu(observer_ecef_m, target);
                    if !(local.elevation_deg >= 0.0 && local.range_m > 0.0) {
                        return None;
                    }
                    let azimuth = local.azimuth_deg(observer_ecef_m);
                    Some((index, azimuth, local.elevation_deg))
                })
                .collect();
            json!(visible)
        }
        ApertureLink { input } => json!(antenna::aperture_link(input)?),
        Harmonics {
            port,
            direction,
            range_rate,
            frequency,
            grid,
            use_hfss,
        } => json!(antenna::harmonics(
            port, direction, range_rate, frequency, grid, use_hfss
        )?),
        HfssInfo => json!(super::hfss::info()?),
        KuFrontendInfo => super::ku_frontend::info()?,
        StationaryRange {
            satellite,
            receiver,
        } => json!(
            propagation::stationary_range(satellite, receiver, true)
                .map(|(range, gradient)| json!({"range":range, "gradient":gradient}))
        ),
        FlightPosition {
            truth_ecef_m,
            estimate_ecef_m,
            body_ecef_m,
            gga_height_reference,
        } => flight_position(truth_ecef_m, estimate_ecef_m, body_ecef_m, gga_height_reference),
        PassiveCadence {
            anchor_utc,
            windows,
        } => passive_cadence(&anchor_utc, windows)?,
        PassiveSchedule { anchors_utc } => passive_schedule(&anchors_utc)?,
        VirtualDelay {
            range,
            bias,
            sigma,
            key,
            fractional,
        } => json!(if fractional {
            port_mixer::continuous_delay_ticks(range, bias, sigma, &key)
        } else {
            port_mixer::virtual_delay_ticks(range, bias, sigma, &key)
        }),
    })
}

fn passive_anchor_gps_ns(anchor_utc: &str) -> Result<u64, String> {
    use crate::ephemeris::ocm::Epoch;
    let (_, tai) = Epoch::parse_with_tai(anchor_utc, 0).map_err(|e| e.to_string())?;
    let tai = tai.ok_or("发射锚点缺少可转换的 UTC")?;
    let anchor_seconds = u64::try_from(tai.sec() - stkcraft_time::convert::gps_to_tai(0.).sec())
        .map_err(|e| e.to_string())?;
    anchor_seconds
        .checked_mul(1_000_000_000)
        .and_then(|ns| ns.checked_add(u64::from(tai.nanos())))
        .ok_or_else(|| "发射锚点超出 ADC 时钟范围".into())
}

fn passive_schedule(anchors_utc: &[String]) -> Result<Value, String> {
    use crate::iq::SAMPLE_RATE_HZ;
    const ARCS: usize = 10;
    const ARC_SECONDS: u64 = 60;
    const WINDOWS_PER_ARC: u64 = 5 * ARC_SECONDS;
    let anchors = anchors_utc
        .get(..=ARCS)
        .ok_or("600 秒试验需要覆盖全程的 11 个 OCM 锚点")?
        .iter()
        .map(|utc| passive_anchor_gps_ns(utc))
        .collect::<Result<Vec<_>, _>>()?;
    if anchors
        .windows(2)
        .any(|pair| pair[1].checked_sub(pair[0]) != Some(ARC_SECONDS * 1_000_000_000))
    {
        return Err("600 秒试验的 OCM 锚点须连续相隔 60 秒".into());
    }
    let rate = u64::from(SAMPLE_RATE_HZ);
    let first_transmit_sample = rate / 50;
    let period_samples = rate / 5;
    let origin = anchors[0]
        .checked_sub(first_transmit_sample * (1_000_000_000 / rate))
        .ok_or("无效 ADC 时钟起点")?;
    let arcs = (0..ARCS as u64)
        .map(|index| {
            let first_window = index * WINDOWS_PER_ARC;
            json!({
                "anchor_index": index,
                "first_window": first_window,
                "sample_offset": first_window * period_samples,
                "windows": WINDOWS_PER_ARC,
            })
        })
        .collect::<Vec<_>>();
    let windows = ARCS as u64 * WINDOWS_PER_ARC;
    Ok(json!({
        "adc_gps_origin_ns": origin.to_string(),
        "sample_rate_hz": rate,
        "period_samples": period_samples,
        "first_transmit_sample": first_transmit_sample,
        "adc_support_samples": rate / 50,
        "end_sample": first_transmit_sample + windows * period_samples,
        "windows": windows,
        "reselect_windows": 50,
        "arcs": arcs,
    }))
}

fn passive_cadence(anchor_utc: &str, windows: u32) -> Result<Value, String> {
    use crate::{gps::calibrate, iq::SAMPLE_RATE_HZ};
    if !(1..=300).contains(&windows) {
        return Err("5 Hz 试验长度须在一个 60 秒传播弧内".into());
    }
    let anchor_ns = passive_anchor_gps_ns(anchor_utc)?;
    let rate = u64::from(SAMPLE_RATE_HZ);
    let period_samples = rate / 5;
    let pre_roll = rate / 50;
    let ns_per_sample = 1_000_000_000 / rate;
    let origin = anchor_ns
        .checked_sub(pre_roll * ns_per_sample)
        .ok_or("无效 ADC 时钟起点")?;
    let emissions = (0..u64::from(windows))
        .map(|i| {
            let tick = pre_roll + i * period_samples;
            let gps = origin + tick * ns_per_sample;
            let seconds = u32::try_from(gps / 1_000_000_000).map_err(|e| e.to_string())?;
            let utc = calibrate(seconds, (gps % 1_000_000_000) as u32)?.utc_string;
            Ok(json!({"utc":utc,"transmit_sample":tick,"offset_s":i as f64 / 5.0}))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(json!({
        "adc_gps_origin_ns": origin.to_string(),
        "sample_rate_hz": rate,
        "period_samples": period_samples,
        "emissions": emissions,
    }))
}

fn flight_position(
    truth: Option<[f64; 3]>,
    estimate: Option<[f64; 3]>,
    body: Option<[f64; 3]>,
    gga_height_reference: Option<GgaHeightReference>,
) -> Value {
    // Stationary comparisons share the starting fix's local GGA datum.
    let undulation_m = gga_height_reference
        .map(|reference| reference.ellipsoid_m - reference.msl_m)
        .filter(|n| n.is_finite());
    let position = |ecef: [f64; 3]| {
        if ecef == [0.0; 3] || ecef.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let point = ecef_to_geodetic(ecef);
        [point.latitude_deg, point.longitude_deg, point.height_m]
            .iter()
            .all(|v| v.is_finite())
            .then_some((ecef, point))
    };
    let truth = truth.and_then(position);
    let estimate = estimate.and_then(position);
    let coords = |(_, position): ([f64; 3], Geodetic)| {
        json!({
            "longitude_deg": position.longitude_deg,
            "latitude_deg": position.latitude_deg,
            "ellipsoid_height_m": position.height_m,
            "gga_msl_height_m": undulation_m.map(|n| position.height_m - n),
        })
    };
    let error = truth
        .zip(estimate)
        .map(|((reference, ground), (target, navigation))| {
            let delta = local_enu(reference, target);
            // Expose the east/north/up components already computed here so the
            // log can decompose the error budget without re-deriving the frame.
            json!({
                "east_m": delta.east_m,
                "north_m": delta.north_m,
                "up_m": delta.up_m,
                "horizontal_m": delta.horizontal_m,
                "height_difference_m": navigation.height_m - ground.height_m,
                "spatial_m": delta.range_m,
            })
        });
    json!({
        "truth": truth.map(coords),
        "estimate": estimate.map(coords),
        "body": body.and_then(position).map(coords),
        "error": error,
        "gga_geoid_undulation_m": undulation_m,
        "provenance": "derived",
        "diagnostic": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geodesy::WGS84_A;

    #[test]
    fn flight_positions_use_the_same_reference_point_and_preserve_missing_outputs() {
        let truth = [WGS84_A, 0.0, 0.0];
        let output = flight_position(
            Some(truth), Some([WGS84_A - 3.0, 4.0, 0.0]), Some([WGS84_A - 0.25, 0.0, 0.0]), None,
        );
        assert_eq!(output["truth"]["ellipsoid_height_m"], 0.0);
        assert_eq!(output["body"]["ellipsoid_height_m"], -0.25);
        assert_eq!(output["error"]["horizontal_m"], 4.0);
        assert_eq!(output["error"]["spatial_m"], 5.0);
        let vertical = output["error"]["height_difference_m"].as_f64().unwrap();
        assert!((vertical + 3.0).abs() < 0.000_01);
        let identical = flight_position(Some(truth), Some(truth), None, None);
        assert_eq!(identical["error"]["spatial_m"], 0.0);
        let missing = flight_position(Some(truth), None, None, None);
        assert!(missing["estimate"].is_null());
        assert!(missing["error"].is_null());
        assert_eq!(missing["truth"]["longitude_deg"], 0.0);
        assert!(missing["truth"]["gga_msl_height_m"].is_null());
        assert!(missing["gga_geoid_undulation_m"].is_null());
    }

    #[test]
    fn gga_height_conversion_preserves_the_sign_and_the_height_difference() {
        let fixed = [WGS84_A + 40.0, 0.0, 0.0];
        let estimate = [WGS84_A + 39.97, 0.0, 0.0];
        let output = flight_position(
            Some(fixed),
            Some(estimate),
            None,
            Some(GgaHeightReference {
                ellipsoid_m: 40.1,
                msl_m: 49.9,
            }),
        );
        let n = output["gga_geoid_undulation_m"].as_f64().unwrap();
        let truth_msl = output["truth"]["gga_msl_height_m"].as_f64().unwrap();
        let estimate_msl = output["estimate"]["gga_msl_height_m"].as_f64().unwrap();
        let error = output["error"]["height_difference_m"].as_f64().unwrap();
        assert!((n + 9.8).abs() < 1e-8);
        assert!((truth_msl - 49.8).abs() < 1e-8);
        assert!((estimate_msl - 49.77).abs() < 1e-8);
        assert!((estimate_msl - truth_msl - error).abs() < 1e-8);
    }
}
