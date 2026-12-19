//! Validate optional hardware timing and independent position evidence.
mod dynamic_comparison;
mod fusion_delivery;
mod imu_clock;
mod inertial_replay;
#[cfg(not(target_arch = "wasm32"))]
mod paced_fusion;
mod position_tracks;
mod publication;
mod satellite_replay;

use super::{gps_ns, invalid, json, utc_at, Deserialize, Result, Value};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReferenceInput {
    pps: Option<PpsInput>,
    independent_position: Option<PositionInput>,
    raw_imu: Option<ImuInput>,
    imu_preparation: Option<Value>,
    inertial_replay: Option<inertial_replay::Input>,
    satellite_replay: Option<satellite_replay::Input>,
    hardware_publication: Option<publication::Input>,
    query_utc: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn paced_fusion(manifest: &str, manifest_sha256: String, process: bool) -> Result<Value> {
    let (input, context_sha256) = read_manifest(manifest)?;
    let context_sha256 = context_sha256.ok_or_else(|| invalid("fusion replay requires a bound input context"))?;
    paced_fusion::run(input, manifest_sha256, context_sha256, process)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn receive_fusion_pipe() -> Result<()> {
    Ok(paced_fusion::process_consumer::receive()?)
}

fn fusion_context_sha256(manifest_json: &str) -> Result<String> {
    // The browser can re-encode a decimal whole number as an integer. Preserve
    // larger integer clock/count fields exactly, outside the JSON safe range.
    fn normalize_numbers(value: &mut Value) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(normalize_numbers),
            Value::Object(fields) => fields.values_mut().for_each(normalize_numbers),
            Value::Number(number) if number.is_f64() => {
                if let Some(integer) = number.as_f64().filter(|number| {
                    number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0
                }) {
                    *number = (integer as i64).into();
                }
            }
            _ => {}
        }
    }
    let mut manifest: Value =
        serde_json::from_str(manifest_json).map_err(|error| invalid(error.to_string()))?;
    if let Some(comparison) = manifest
        .pointer_mut("/satellite_replay/inertial_comparison")
        .and_then(Value::as_object_mut)
    {
        comparison.remove("delivery_trace");
    }
    let object = manifest.as_object_mut().ok_or_else(|| invalid("invalid fusion manifest"))?;
    let inputs: serde_json::Map<String, Value> = [
        "satellite_replay", "inertial_replay", "raw_imu", "imu_preparation",
    ]
    .into_iter()
    .filter_map(|key| object.remove(key).map(|value| (key.to_owned(), value)))
    .collect();
    let mut context = json!({"schema":"leopnt.fusion-replay-context/v1","inputs":inputs});
    normalize_numbers(&mut context);
    let bytes = serde_json::to_vec(&context).map_err(|error| invalid(error.to_string()))?;
    crate::bits::sha256_hex(&bytes).ok_or_else(|| invalid("could not hash the fusion input context"))
}

pub(super) fn read_manifest(manifest_json: &str) -> Result<(ReferenceInput, Option<String>)> {
    let json = manifest_json
        .strip_prefix('\u{feff}')
        .unwrap_or(manifest_json);
    let mut input: ReferenceInput = serde_json::from_str(json).map_err(|e| invalid(e.to_string()))?;
    let digest = input.satellite_replay.as_mut()
        .and_then(|satellite| satellite.inertial_comparison.as_mut())
        .map(|comparison| {
            let digest = fusion_context_sha256(json)?;
            if let Some(trace) = &mut comparison.delivery_trace {
                trace.bind_replay_context(digest.clone());
            }
            Ok::<_, crate::Error>(digest)
        }).transpose()?;
    Ok((input, digest))
}

pub(super) fn satellite_report(manifest_json: &str) -> Result<Value> {
    let (input, _) = read_manifest(manifest_json)?;
    position(input.independent_position.as_ref(), None)?;
    let satellite = input
        .satellite_replay
        .ok_or_else(|| invalid("reference manifest requires a satellite_replay section"))?;
    let compare = satellite.inertial_comparison.is_some();
    let prepared_imu = input
        .raw_imu
        .as_ref()
        .filter(|imu| compare && (!imu.samples.is_empty() || imu.clock_transfer.is_some()))
        .map(ImuInput::prepare)
        .transpose()?;
    let (_, satellite) = replay_reports(
        Some(satellite),
        input.inertial_replay.filter(|_| compare),
        prepared_imu.as_ref().and_then(|(timed, _)| timed.as_ref()),
        input.independent_position.as_ref(),
        false,
    )?;
    let mut report = satellite.unwrap();
    if let Some((_, Some(clock))) = prepared_imu {
        report["imu_clock_transfer"] = clock;
    }
    if let Some(preparation) = input.imu_preparation {
        report["imu_preparation"] = preparation;
    }
    Ok(report)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PpsInput {
    source: String,
    nominal_sample_rate_hz: Option<u64>,
    edges: Vec<PpsEdge>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PpsEdge {
    utc: String,
    absolute_sample_index: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PositionInput {
    source: String,
    reference_point: Option<String>,
    covariance_audit: Option<inertial_replay::CovarianceAuditInput>,
    samples: Vec<PositionSample>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PositionSample {
    utc: String,
    position_ecef_m: [f64; 3],
    sigma_m: Option<f64>,
    covariance_ecef_m2: Option<[[f64; 3]; 3]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImuInput {
    source: String,
    sensor_calibration_source: String,
    time_sync_source: String,
    body_frame: String,
    reference_point: Option<String>,
    relative_clock_bound_ms: f64,
    max_sample_gap_ms: f64,
    clock_transfer: Option<imu_clock::Input>,
    samples: Vec<ImuSample>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImuSample {
    source_byte_offset: Option<u64>,
    capture_segment: Option<usize>,
    utc: Option<String>,
    available_utc: Option<String>,
    acquisition_tick: Option<String>,
    available_tick: Option<String>,
    gyro_rad_s: Option<[f64; 3]>,
    specific_force_m_s2: Option<[f64; 3]>,
}

struct TimedImu<'a> {
    epoch: u64,
    available: Option<u64>,
    clock_segment: Option<usize>,
    sample: &'a ImuSample,
}

struct PreparedImu<'a> {
    input: &'a ImuInput,
    samples: Vec<TimedImu<'a>>,
    clock_bound_ms: f64,
}

pub(super) fn inspect_imu_replay_input(value: Value) -> Result<Value> {
    let input: ImuInput = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
    let (prepared, clock) = input.prepare()?;
    let sample_count = prepared.as_ref().map_or(0, |input| input.samples.len());
    let complete = prepared.as_ref().map_or(0, |input| input.samples.iter().filter(|row| {
        row.sample.gyro_rad_s.is_some() && row.sample.specific_force_m_s2.is_some()
    }).count());
    let supported = prepared.as_ref().map_or(0, |input| input.samples.windows(2).filter(|pair| {
        inertial_replay::ImuInterval::from_samples(input.input, input.clock_bound_ms, &pair[0], &pair[1]).is_ok()
    }).count());
    let mut report = json!({"status":if supported > 0 {"available"} else {"unavailable"},
        "mapped_samples":sample_count,"complete_timed_samples":complete,"supported_intervals":supported,"clock":clock});
    if let Some(input) = prepared.as_ref().filter(|input| input.samples[0].sample.capture_segment.is_some()) {
        let breaks = input.samples.windows(2).filter(|pair| {
            pair[0].sample.capture_segment != pair[1].sample.capture_segment
        }).count();
        report["capture_segment_boundaries"] = json!(breaks);
    }
    Ok(report)
}

impl ImuInput {
    fn prepare(&self) -> Result<(Option<PreparedImu<'_>>, Option<Value>)> {
        if [
            &self.source,
            &self.sensor_calibration_source,
            &self.time_sync_source,
            &self.body_frame,
        ]
        .into_iter()
        .any(|value| value.trim().is_empty())
            || !self.relative_clock_bound_ms.is_finite()
            || self.relative_clock_bound_ms < 0.0
            || !self.max_sample_gap_ms.is_finite()
            || self.max_sample_gap_ms <= 0.0
        {
            return Err(invalid("raw IMU requires sensor calibration, body axes, time synchronization and a declared gap limit"));
        }
        if self.samples.iter().any(|sample| sample.capture_segment.is_some()) && (
            self.samples.iter().any(|sample| sample.capture_segment.is_none() || sample.source_byte_offset.is_none())
            || self.samples.windows(2).any(|pair| pair[0].source_byte_offset >= pair[1].source_byte_offset
                || pair[0].capture_segment > pair[1].capture_segment)
        ) {
            return Err(invalid("IMU capture segments require increasing byte offsets and nondecreasing segment IDs on every sample"));
        }
        let (transfer, mut clock_report) = match &self.clock_transfer {
            Some(clock) => {
                let (transfer, report) = clock.check();
                let Some(transfer) = transfer else { return Ok((None, Some(report))) };
                (Some(transfer), Some(report))
            }
            None => (None, None),
        };
        let clock_bound_ms = self.relative_clock_bound_ms
            + transfer.as_ref().map_or(0.0, |(_, bound_ns)| bound_ns * 1e-6);
        if !clock_bound_ms.is_finite() {
            return Err(invalid("combined IMU clock bound exceeds the numeric range"));
        }
        let mut timed: Vec<TimedImu<'_>> = Vec::with_capacity(self.samples.len());
        let (mut previous_tick, mut outside, mut availability_outside) = (None, 0, 0);
        for sample in &self.samples {
            let parse_tick = |tick: &str| tick.parse::<u64>().map_err(|_| invalid("invalid IMU device tick"));
            let (epoch, available, clock_segment) = if let Some((transfer, _)) = &transfer {
                let tick = sample.acquisition_tick.as_deref().ok_or_else(|| invalid("clock transfer requires a sensor acquisition tick"))?;
                let tick = parse_tick(tick)?;
                let available_tick = sample.available_tick.as_deref().map(parse_tick).transpose()?;
                if sample.utc.is_some() || (available_tick.is_some() && sample.available_utc.is_some())
                    || previous_tick.is_some_and(|previous| previous >= tick)
                    || available_tick.is_some_and(|available| available < tick)
                {
                    return Err(invalid("IMU clock transfer requires strictly increasing acquisition ticks, unambiguous availability, and no independent sample UTC"));
                }
                previous_tick = Some(tick);
                let Some((epoch, segment)) = transfer.gps_at(tick) else {
                    outside += 1;
                    continue;
                };
                let available = if let Some(available_tick) = available_tick {
                    let result = transfer.gps_at(available_tick).map(|(gps, _)| gps);
                    availability_outside += usize::from(result.is_none());
                    result
                } else {
                    sample.available_utc.as_deref().map(gps_ns).transpose()?
                };
                (epoch, available, Some(segment))
            } else {
                if sample.acquisition_tick.is_some() || sample.available_tick.is_some() {
                    return Err(invalid("local IMU ticks require a hardware clock transfer"));
                }
                let utc = sample.utc.as_deref().ok_or_else(|| invalid("IMU sample UTC is missing"))?;
                (gps_ns(utc)?, sample.available_utc.as_deref().map(gps_ns).transpose()?, None)
            };
            if timed.last().is_some_and(|prior| prior.epoch >= epoch)
                || available.is_some_and(|available| available < epoch)
                || sample
                    .gyro_rad_s
                    .into_iter()
                    .chain(sample.specific_force_m_s2)
                    .flatten()
                    .any(|value| !value.is_finite())
            {
                return Err(invalid("raw IMU samples must be finite, strictly ordered, and available no earlier than their epoch"));
            }
            timed.push(TimedImu {
                epoch,
                available,
                clock_segment,
                sample,
            });
        }
        if let Some(report) = &mut clock_report {
            report["sample_count"] = json!(self.samples.len());
            report["mapped_acquisition_count"] = json!(timed.len());
            report["acquisition_ticks_outside_bracket"] = json!(outside);
            report["availability_ticks_outside_bracket"] = json!(availability_outside);
            report["effective_relative_clock_bound_ms"] = json!(clock_bound_ms);
        }
        let prepared = (!timed.is_empty()).then_some(PreparedImu {
            input: self,
            samples: timed,
            clock_bound_ms,
        });
        Ok((prepared, clock_report))
    }
}

fn replay_reports(
    satellite: Option<satellite_replay::Input>,
    inertial: Option<inertial_replay::Input>,
    imu: Option<&PreparedImu<'_>>,
    independent: Option<&PositionInput>,
    detailed_inertial_report: bool,
) -> Result<(Option<Value>, Option<Value>)> {
    let compare = satellite
        .as_ref()
        .is_some_and(|input| input.inertial_comparison.is_some());
    let shared = match (&satellite, &inertial) {
        (Some(satellite), Some(inertial)) if compare => {
            satellite.shared_tracks()?.and_then(|tracks| {
                inertial.supports_shared_tracks(tracks)?;
                Ok(tracks)
            })
        }
        _ => Err("inertial_replay_configuration_missing"),
    };
    let replay = inertial
        .map(|mut input| {
            if compare && shared.is_err() {
                input.discard_unbound_aiding();
            }
            inertial_replay::assess(
                input,
                imu,
                independent,
                shared.ok(),
                detailed_inertial_report,
                None,
            )
        })
        .transpose()?;
    let comparison = shared.and_then(|_| {
        let replay = replay
            .as_ref()
            .ok_or("inertial_replay_configuration_missing")?;
        match replay.reason {
            Some(reason) => Err(reason),
            None => Ok(replay),
        }
    });
    let satellite = satellite
        .map(|input| satellite_replay::assess(input, independent, comparison))
        .transpose()?;
    Ok((replay.map(|replay| replay.report), satellite))
}

pub(super) fn assess(input: ReferenceInput, capture: Option<&Path>) -> Result<Value> {
    let query = input.query_utc.as_deref().map(gps_ns).transpose()?;
    let independent_position = position(input.independent_position.as_ref(), query)?;
    let prepared_imu = input.raw_imu.as_ref().filter(|imu| !imu.samples.is_empty() || imu.clock_transfer.is_some())
        .map(ImuInput::prepare)
        .transpose()?;
    let (timed_imu, clock_report) = prepared_imu.unwrap_or_default();
    let (replay, satellite) = replay_reports(
        input.satellite_replay,
        input.inertial_replay,
        timed_imu.as_ref(),
        input.independent_position.as_ref(),
        true,
    )?;
    Ok(json!({
        "query_utc":input.query_utc,
        "adc_timing":timing(input.pps)?,
        "independent_position":independent_position,
        "raw_imu":imu_support(timed_imu.as_ref(), query),
        "imu_preparation":input.imu_preparation,
        "imu_clock_transfer":clock_report,
        "hardware_publication":publication::assess(input.hardware_publication, capture)?,
        "inertial_replay":replay,
        "satellite_replay":satellite,
    }))
}

fn imu_support(input: Option<&PreparedImu<'_>>, query: Option<u64>) -> Value {
    let unavailable =
        |reason| json!({"status":"unavailable","reason":reason,"bracketing_gap_ms":null});
    let Some(PreparedImu { input, samples, clock_bound_ms }) = input else {
        return unavailable("no synchronized raw gyro and specific-force records");
    };
    let (mut before, mut after) = (None, None);
    let mut complete_samples = 0;
    for TimedImu {
        epoch: stamp,
        clock_segment,
        sample,
        ..
    } in samples
    {
        let complete = sample.gyro_rad_s.is_some() && sample.specific_force_m_s2.is_some();
        complete_samples += usize::from(complete);
        if let Some(query) = query {
            if *stamp <= query {
                before = Some((*stamp, complete, *clock_segment, sample.capture_segment));
            } else if after.is_none() {
                after = Some((*stamp, complete, *clock_segment, sample.capture_segment));
            }
        }
    }
    let brackets = before.zip(after);
    let capture_break = brackets.is_some_and(|((_, _, _, a), (_, _, _, b))| a != b);
    let gap = brackets.and_then(|((before, f1, segment1, _), (after, f2, segment2, _))| {
        (f1 && f2 && segment1 == segment2 && !capture_break).then_some((after - before) as f64 * 1e-6)
    });
    let available =
        gap.is_some_and(|gap| gap + 2.0 * clock_bound_ms <= input.max_sample_gap_ms);
    json!({"status":if available {"available"} else {"unavailable"},
        "reason":if capture_break {Some("imu_capture_segment_discontinuity")}
            else {(!available).then_some("no complete synchronized IMU interval within the stated gap and clock bounds")},
        "source":input.source,"sensor_calibration_source":input.sensor_calibration_source,"time_sync_source":input.time_sync_source,
        "body_frame":input.body_frame,"relative_clock_bound_ms":clock_bound_ms,
        "sample_count":input.samples.len(),"complete_samples":complete_samples,"bracketing_gap_ms":gap})
}

fn timing(input: Option<PpsInput>) -> Result<Value> {
    let Some(input) = input.filter(|input| !input.edges.is_empty()) else {
        return Ok(
            json!({"status":"unavailable","reason":"no hardware PPS/ADC anchors",
            "anchor":null,"observed_mean_sample_rate_hz":null,"relative_rate_error_ppb":null}),
        );
    };
    if input.source.trim().is_empty() || input.nominal_sample_rate_hz == Some(0) {
        return Err(invalid("invalid PPS source or nominal ADC sample rate"));
    }
    let mut edges = input.edges.iter().map(|edge| {
        let gps = gps_ns(&edge.utc)?;
        if gps % 1_000_000_000 != 0 {
            return Err(invalid("PPS edge UTC must identify a whole second"));
        }
        Ok((gps, edge.absolute_sample_index))
    });
    let first = edges.next().transpose()?.expect("nonempty edges");
    let mut last = first;
    for edge in edges {
        let edge = edge?;
        if edge.0 <= last.0 || edge.1 <= last.1 {
            return Err(invalid(
                "PPS UTC and absolute ADC indices must strictly increase",
            ));
        }
        last = edge;
    }
    let observed =
        (last != first).then(|| (last.1 - first.1) as f64 * 1e9 / (last.0 - first.0) as f64);
    let drift = observed
        .zip(input.nominal_sample_rate_hz)
        .map(|(observed, nominal)| 1e9 * (observed - nominal as f64) / nominal as f64);
    Ok(json!({
        "status":"available","provenance":"hardware_edge_input","source":input.source,
        "anchor":{"utc":input.edges[0].utc,"gps_ns":first.0.to_string(),
                  "absolute_sample_index":first.1.to_string()},
        "edge_count":input.edges.len(),"observed_mean_sample_rate_hz":observed,
        "relative_rate_error_ppb":drift,"rate_provenance":"derived",
        "rate_reason":if observed.is_none() {Some("one PPS edge provides an anchor only")} else {None},
    }))
}

fn position(input: Option<&PositionInput>, query: Option<u64>) -> Result<Value> {
    let Some(input) = input.filter(|input| !input.samples.is_empty()) else {
        return Ok(
            json!({"status":"unavailable","reason":"no independent reference position",
            "position_ecef_m":null,"sigma_m":null}),
        );
    };
    if input.source.trim().is_empty() {
        return Err(invalid("an independent position source is required"));
    }
    let mut previous = None;
    let mut matched = None;
    for sample in &input.samples {
        let gps = gps_ns(&sample.utc)?;
        if previous.is_some_and(|previous| previous >= gps)
            || !super::gnss_broadcast::checked_ecef(sample.position_ecef_m)
            || sample
                .sigma_m
                .is_some_and(|sigma| !sigma.is_finite() || sigma <= 0.0)
        {
            return Err(invalid(
                "invalid reference position, uncertainty, or UTC ordering",
            ));
        }
        if Some(gps) == query {
            matched = Some(sample);
        }
        previous = Some(gps);
    }
    Ok(json!({
        "status":if matched.is_some() { "available" } else { "unavailable" },
        "provenance":"independent_position_input","source":input.source,
        "sample_count":input.samples.len(),
        "position_ecef_m":matched.map(|sample| sample.position_ecef_m),
        "sigma_m":matched.and_then(|sample| sample.sigma_m),
        "reason":if query.is_none() {Some("provide the comparison UTC")}
                 else if matched.is_none() {Some("no reference position at the exact UTC")}
                 else {None},
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fusion_context_hash_covers_ordered_input_data_and_ignores_attached_receipts() {
        let original = r#"{"raw_imu":{"samples":[3,4],"counter":9007199254740993},"satellite_replay":{"inertial_comparison":{},"schedule":{"period_count":2}}}"#;
        let reordered = r#"{"satellite_replay":{"schedule":{"period_count":2.0},"inertial_comparison":{"delivery_trace":{"rows":[]}}},"raw_imu":{"counter":9007199254740993,"samples":[3.0,4.0]}}"#;
        let digest = fusion_context_sha256(original).unwrap();
        assert_eq!(fusion_context_sha256(reordered).unwrap(), digest);
        let samples_changed = original.replace("[3,4]", "[4,3]");
        assert_ne!(fusion_context_sha256(&samples_changed).unwrap(), digest);
        let counter_changed = original.replace("9007199254740993", "9007199254740992");
        assert_ne!(fusion_context_sha256(&counter_changed).unwrap(), digest);
    }

    #[test]
    fn inertial_replay_withholds_late_endpoints_and_stops_across_missing_samples() {
        // Diagnostic clock and motion fixture, not a hardware sensor record.
        let t = |millis| format!("2026-12-05T08:08:31.{millis:03}Z");
        let origin = [6_378_137.0, 0.0, 0.0];
        let samples = [(0, 1), (10, 24), (20, 22), (30, 32), (90, 91), (100, 101)].map(
            |(epoch, available)| {
                json!({
                    "utc":t(epoch),"available_utc":t(available),
                    "gyro_rad_s":[0.0,0.0,crate::geodesy::EARTH_ROTATION_RAD_S],
                    "specific_force_m_s2":[0.0,0.0,0.0],
                })
            },
        );
        let reference = [0, 10, 20, 30, 90, 100].map(|epoch| {
            json!({
                "utc":t(epoch),"position_ecef_m":origin
            })
        });
        let mut input = json!({
            "raw_imu":{
                "source":"synthetic IMU fixture","sensor_calibration_source":"test axes and scale",
                "time_sync_source":"test clock","body_frame":"FRD","reference_point":"IMU centre",
                "relative_clock_bound_ms":1.0,"max_sample_gap_ms":30.0,"samples":samples
            },
            "inertial_replay":{
                "initialization_source":"test seed","reference_point":"IMU centre",
                "max_arc_ms":120.0,"max_output_latency_ms":10.0,
                "initial":{
                    "utc":t(0),"available_utc":t(2),"position_ecef_m":origin,
                    "velocity_ecef_m_s":[0.0,0.0,0.0],"body_to_ecef_wxyz":[1.0,0.0,0.0,0.0]
                }
            },
            "independent_position":{
                "source":"synthetic fixed position reference","reference_point":"IMU centre",
                "samples":reference
            }
        });
        let replay = |input: Value| {
            assess(serde_json::from_value(input).unwrap(), None).unwrap()["inertial_replay"].clone()
        };
        let result = replay(input.clone());
        assert_eq!(result["available_endpoints"], 2);
        assert_eq!(result["scored_endpoints"], 2);
        let p95 = result["reference_displacement_p95_m"].as_f64().unwrap();
        assert!((0.0043..0.0045).contains(&p95));
        let rows = result["rows"].as_array().unwrap();
        assert_eq!(rows[0]["reason"], "input_arrived_after_deadline");
        assert!(rows[0]["displacement_ecef_m"].is_null());
        assert_eq!(rows[1]["status"], "available");
        assert_eq!(rows[1]["input_latency_upper_bound_ms"], 5.0);
        assert!(rows[1]["displacement_ecef_m"][0].as_f64().unwrap() < -0.0019);
        assert_eq!(rows[3]["reason"], "imu_sample_gap_exceeds_bound");
        assert_eq!(
            rows[4]["reason"],
            "requires_new_initial_state_after_discontinuity"
        );
        assert!(rows[4]["displacement_ecef_m"].is_null());
        assert!(result["modeled_state_uncertainty"].is_null());

        let mut other_point = input.clone();
        other_point["independent_position"]["reference_point"] = json!("different antenna");
        let result = replay(other_point.clone());
        assert_eq!(result["available_endpoints"], 2);
        assert!(result["reference_displacement_p95_m"].is_null());
        other_point["inertial_replay"]["reference_lever_arm"] = json!({
            "source":"test lever arm","target_reference_point":"different antenna",
            "imu_to_reference_frd_m":[0.2,0.0,-0.3]
        });
        let result = replay(other_point);
        assert_eq!(result["reference_lever_arm_source"], "test lever arm");
        assert_eq!(result["reference_comparison_point"], "different antenna");
        assert_eq!(result["reference_point"], "IMU centre");
        assert_eq!(result["scored_endpoints"], 2);
        assert_eq!(result["reference_displacement_p95_m"], p95);
        input["raw_imu"]["samples"][2]["available_utc"] = Value::Null;
        let result = replay(input);
        assert_eq!(result["rows"][1]["reason"], "imu_availability_time_missing");
        assert_eq!(result["available_endpoints"], 0);
        assert!(result["reference_displacement_p95_m"].is_null());
    }

    #[test]
    fn field_preflight_separates_synchronized_imu_support_and_publication_age() {
        let body = json!({
            "query_utc":"2026-12-05T08:08:31.010Z",
            "raw_imu":{"source":"synthetic IMU fixture", "sensor_calibration_source":"fixture calibration",
                "time_sync_source":"fixture PPS", "body_frame":"FRD", "relative_clock_bound_ms":1.0,
                "max_sample_gap_ms":25.0, "samples":[
                    {"utc":"2026-12-05T08:08:31.000Z","gyro_rad_s":[0,0,0],"specific_force_m_s2":[0,0,-9.8]},
                    {"utc":"2026-12-05T08:08:31.020Z","gyro_rad_s":[0,0,0],"specific_force_m_s2":[0,0,-9.8]}]},
            "hardware_publication":{"source":"synthetic logger fixture","clock_source":"fixture clock",
                "capture_sha512":"f".repeat(128),"relative_clock_bound_ms":2.0,"max_publish_age_ms":100.0,
                "period_count":3,"windows":[
                    {"period":0,"observation_ms":190.0,"publish_ms":280.0},
                    {"period":1,"observation_ms":390.0,"publish_ms":490.0},
                    {"period":2,"observation_ms":null,"publish_ms":null}]},
        });
        let result = assess(serde_json::from_value(body.clone()).unwrap(), None).unwrap();
        assert_eq!(result["raw_imu"]["status"], "available");
        assert_eq!(result["raw_imu"]["bracketing_gap_ms"], 20.0);
        assert_eq!(result["hardware_publication"]["certain_on_time"], 1);
        assert_eq!(result["hardware_publication"]["uncertain_on_time"], 1);
        assert_eq!(result["hardware_publication"]["p95_publish_age_ms"], 100.0);
        assert_eq!(
            result["hardware_publication"]["longest_gap_without_on_time_fix_ms"],
            400.0
        );
        let mut missing_imu = body.clone();
        missing_imu["raw_imu"]["samples"][1]["specific_force_m_s2"] = Value::Null;
        let result = assess(serde_json::from_value(missing_imu).unwrap(), None).unwrap();
        assert_eq!(result["raw_imu"]["status"], "unavailable");
        let mut split_imu = body.clone();
        for index in 0..2 {
            split_imu["raw_imu"]["samples"][index]["capture_segment"] = json!(index);
            split_imu["raw_imu"]["samples"][index]["source_byte_offset"] = json!(index * 44);
        }
        let result = assess(serde_json::from_value(split_imu.clone()).unwrap(), None).unwrap();
        assert_eq!(result["raw_imu"]["reason"], "imu_capture_segment_discontinuity");
        assert!(result["raw_imu"]["bracketing_gap_ms"].is_null());
        split_imu["raw_imu"]["samples"][1]["source_byte_offset"] = json!(0);
        assert!(assess(serde_json::from_value(split_imu).unwrap(), None).is_err());
        let mut missing_period = body;
        missing_period["hardware_publication"]["windows"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert!(assess(serde_json::from_value(missing_period).unwrap(), None).is_err());
    }

    #[test]
    fn hardware_imu_clock_bounds_gate_inertial_endpoints_and_never_extrapolate() {
        let start = "2026-12-05T08:08:31Z";
        let gps = gps_ns(start).unwrap();
        let sample = |tick: u64, available: u64| json!({
            "acquisition_tick":tick.to_string(),"available_tick":available.to_string(),
            "gyro_rad_s":[0.0,0.0,0.0],"specific_force_m_s2":[0.0,0.0,-9.8],
        });
        let mut input = json!({
            "query_utc":"2026-12-05T08:08:31.005Z",
            "raw_imu":{
                "source":"synthetic calibrated sample ticks", "sensor_calibration_source":"fixture scale and axes",
                "time_sync_source":"synthetic common PPS pairs", "body_frame":"FRD", "reference_point":"IMU centre",
                "relative_clock_bound_ms":0.1, "max_sample_gap_ms":30.0,
                "clock_transfer":{
                    "clock_id":"fixture device clock", "latch_scope":"hardware_common_edge",
                    "pps_evidence_source":"synthetic simultaneous latches", "interpolation_bound_source":"fixture bound",
                    "nominal_tick_rate_hz":1_000_000,"rate_limit_ppm":10.0,"holdout_limit_ns":3000.0,
                    "edge_uncertainty_ns":50_000.0,"interpolation_error_bound_ns":250_000.0,"diagnostic":true,
                    "edges":[
                        {"tick":"1000","gps_ns":gps.to_string()},
                        {"tick":"1001002","gps_ns":(gps+1_000_000_000).to_string()},
                        {"tick":"2001000","gps_ns":(gps+2_000_000_000).to_string()}
                    ]
                },
                "samples":[sample(900,950),sample(1000,2000),sample(11000,14000),
                    sample(21000,24000),sample(2_001_000,2_002_000),sample(2_003_000,2_004_000)]
            },
            "inertial_replay":{
                "initialization_source":"fixture seed", "reference_point":"IMU centre",
                "max_arc_ms":3000.0,"max_output_latency_ms":3.4,
                "initial":{"utc":start,"available_utc":start,"position_ecef_m":[6378137.0,0.0,0.0],
                    "velocity_ecef_m_s":[0.0,0.0,0.0],"body_to_ecef_wxyz":[1.0,0.0,0.0,0.0]}
            }
        });
        let run = |input| assess(serde_json::from_value(input).unwrap(), None).unwrap();
        let result = run(input.clone());
        let clock = &result["imu_clock_transfer"];
        assert_eq!(clock["rank"], 2);
        assert_eq!(clock["fit"]["holdout_count"], 1);
        assert_eq!(clock["fit"]["maximum_absolute_holdout_residual_ns"], 2000.0);
        assert_eq!(clock["transfer_bound_ns"], 352_000.5);
        assert_eq!(clock["acquisition_ticks_outside_bracket"], 2);
        assert_eq!(clock["availability_ticks_outside_bracket"], 1);
        assert_eq!(clock["mapped_acquisition_count"], 4);
        assert_eq!(result["raw_imu"]["status"], "available");
        let row = &result["inertial_replay"]["rows"][0];
        assert_eq!(row["epoch_gps_ns"], (gps + 10_000_000).to_string());
        assert_eq!(row["reason"], "input_arrived_after_deadline");
        assert!((row["input_latency_upper_bound_ms"].as_f64().unwrap() - 3.452_000_5).abs() < 1e-12);

        input["inertial_replay"]["max_output_latency_ms"] = json!(3.5);
        assert_eq!(run(input.clone())["inertial_replay"]["available_endpoints"], 2);
        input["raw_imu"]["clock_transfer"]["holdout_limit_ns"] = json!(1000.0);
        let rejected = run(input.clone());
        assert_eq!(rejected["imu_clock_transfer"]["reason"], "pps_holdout_failed");
        assert!(rejected["imu_clock_transfer"]["transfer_bound_ns"].is_null());
        assert_eq!(rejected["raw_imu"]["status"], "unavailable");
        assert_eq!(rejected["inertial_replay"]["status"], "unavailable");

        input["raw_imu"]["clock_transfer"]["latch_scope"] = json!("host_serial_read_completion");
        let rejected = run(input);
        assert_eq!(rejected["imu_clock_transfer"]["reason"], "imu_clock_requires_hardware_common_edge_latches");
        assert!(rejected["imu_clock_transfer"]["fit"].is_null());
    }

    #[test]
    fn imu_pps_gaps_keep_verified_segments_without_bridging_missing_time() {
        let start = "2026-12-05T08:08:31Z";
        let gps = gps_ns(start).unwrap();
        let edge = |second: u64| json!({
            "tick":(1000 + second * 1_000_000).to_string(),
            "gps_ns":(gps + second * 1_000_000_000).to_string(),
        });
        let edges: Vec<_> = [0, 1, 2, 4, 5, 7, 8, 9].into_iter().map(edge).collect();
        let sample = |tick: u64| json!({
            "acquisition_tick":tick.to_string(), "available_tick":(tick + 1000).to_string(),
            "gyro_rad_s":[0.0, 0.0, 0.0], "specific_force_m_s2":[0.0, 0.0, -9.8],
        });
        let mut input = json!({
            "query_utc":"2026-12-05T08:08:34Z",
            "raw_imu":{
                "source":"synthetic sample ticks", "sensor_calibration_source":"fixture scale and axes",
                "time_sync_source":"fixture PPS", "body_frame":"FRD", "reference_point":"IMU centre",
                "relative_clock_bound_ms":0.1, "max_sample_gap_ms":10_000.0,
                "clock_transfer":{
                    "clock_id":"fixture monotonic clock", "latch_scope":"hardware_common_edge",
                    "pps_evidence_source":"synthetic simultaneous latches", "interpolation_bound_source":"fixture bound",
                    "nominal_tick_rate_hz":1_000_000, "rate_limit_ppm":10.0, "holdout_limit_ns":3000.0,
                    "edge_uncertainty_ns":50_000.0, "interpolation_error_bound_ns":250_000.0,
                    "diagnostic":true, "edges":edges
                },
                "samples":[sample(1000), sample(11000), sample(3_001_000), sample(4_011_000),
                    sample(7_001_000), sample(7_011_000)]
            },
            "inertial_replay":{
                "initialization_source":"fixture seed", "reference_point":"IMU centre",
                "max_arc_ms":10_000.0, "max_output_latency_ms":5.0,
                "initial":{"utc":start,"available_utc":start,"position_ecef_m":[6378137.0,0.0,0.0],
                    "velocity_ecef_m_s":[0.0,0.0,0.0],"body_to_ecef_wxyz":[1.0,0.0,0.0,0.0]}
            }
        });
        let run = |input| assess(serde_json::from_value(input).unwrap(), None).unwrap();
        let result = run(input.clone());
        let clock = &result["imu_clock_transfer"];
        assert_eq!(clock["status"], "available");
        assert_eq!(clock["supported_segments"], 2);
        assert_eq!(clock["segments"][1]["reason"], "requires_two_anchors_and_one_holdout");
        assert_eq!(clock["mapped_acquisition_count"], 4);
        assert_eq!(clock["acquisition_ticks_outside_bracket"], 2);
        assert_eq!(result["raw_imu"]["status"], "unavailable");
        assert!(result["raw_imu"]["bracketing_gap_ms"].is_null());
        let replay = &result["inertial_replay"];
        assert_eq!(replay["available_endpoints"], 1);
        assert_eq!(replay["rows"][1]["reason"], "imu_clock_segment_discontinuity");
        assert_eq!(replay["rows"][2]["reason"], "requires_new_initial_state_after_discontinuity");

        let edges = &mut input["raw_imu"]["clock_transfer"]["edges"];
        edges[6]["tick"] = json!("8001010");
        let result = run(input.clone());
        assert_eq!(result["imu_clock_transfer"]["supported_segments"], 1);
        assert_eq!(result["imu_clock_transfer"]["segments"][2]["reason"], "pps_holdout_failed");
        assert_eq!(result["imu_clock_transfer"]["mapped_acquisition_count"], 2);

        input["raw_imu"]["clock_transfer"]["edges"][5]["tick"] = json!("1000");
        let result = run(input);
        assert_eq!(result["imu_clock_transfer"]["reason"], "pps_edges_not_consecutive_and_monotonic");
        assert!(result["imu_clock_transfer"]["transfer_bound_ns"].is_null());
    }

    #[test]
    fn missing_and_noncoincident_evidence_stays_unavailable() {
        let empty: ReferenceInput = serde_json::from_value(json!({})).unwrap();
        let out = assess(empty, None).unwrap();
        assert!(out["adc_timing"]["anchor"].is_null());
        assert!(out["independent_position"]["position_ecef_m"].is_null());

        let mut input = json!({
            "query_utc":"2026-12-05T08:08:31.500Z",
            "pps":{"source":"synthetic unit fixture","nominal_sample_rate_hz":250000000,"edges":[
                {"utc":"2026-12-05T08:08:31Z","absolute_sample_index":1000},
                {"utc":"2026-12-05T08:08:32Z","absolute_sample_index":250001001}]},
            "independent_position":{"source":"synthetic unit fixture","samples":[
                {"utc":"2026-12-05T08:08:31Z","position_ecef_m":[6378137,0,0],"sigma_m":0.01}]}
        });
        let out = assess(serde_json::from_value(input.clone()).unwrap(), None).unwrap();
        assert_eq!(
            out["adc_timing"]["observed_mean_sample_rate_hz"],
            250000001.0
        );
        assert_eq!(out["adc_timing"]["relative_rate_error_ppb"], 4.0);
        assert_eq!(out["independent_position"]["status"], "unavailable");
        assert!(out["independent_position"]["position_ecef_m"].is_null());

        input["query_utc"] = json!("2026-12-05T08:08:31Z");
        let out = assess(serde_json::from_value(input.clone()).unwrap(), None).unwrap();
        assert_eq!(
            out["independent_position"]["position_ecef_m"],
            json!([6378137.0, 0.0, 0.0])
        );

        input["pps"]["edges"][1]["absolute_sample_index"] = json!(1000);
        assert!(assess(serde_json::from_value(input).unwrap(), None).is_err());
    }
}
