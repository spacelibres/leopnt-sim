//! Structural 250 MS/s signal plan derived from OCM geometry.
//!
//! This binary emits the capture structure, per-frame geometry, and receiver
//! feasibility. Replay emits recorded IQ. The orbit planner cannot claim a demodulation or
//! centimetre-localization result.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::process::ExitCode;

use starlink_downlink::ephemeris::ocm::parse_ocm;
use starlink_downlink::scenario::{evaluate, OcmInput, Receiver, ScenarioOptions};
use starlink_downlink::simulation::{plan_from_scenario, SignalPlan, DOWNLINK_BAND_HZ};
use starlink_downlink::{Error, Result};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    if args.is_empty()
        || args
            .iter()
            .any(|argument| argument == "--help" || argument == "-h")
    {
        print_usage();
        return Ok(());
    }
    if args
        .iter()
        .any(|argument| argument == "--version" || argument == "-V")
    {
        println!("starlink-simulate {}", starlink_downlink::VERSION);
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("replay") {
        #[cfg(not(target_arch = "wasm32"))]
        if args.get(1).map(String::as_str) == Some("--sigmf") {
            let (path, pace) = match args {
                [_, _, path] => (path, false),
                [_, _, path, option] if option == "--pace" => (path, true),
                _ => {
                    return Err(Error::InvalidArgument {
                        message: "replay requires --sigmf FILE [--pace]".into(),
                    })
                }
            };
            let recording =
                starlink_downlink::iq::sigmf::Recording::open(std::path::Path::new(path))?;
            return recording.replay(std::io::stdout().lock(), pace);
        }
        let [_, flag, path] = args else {
            return Err(Error::InvalidArgument {
                message: "replay requires --iq FILE".into(),
            });
        };
        if flag != "--iq" {
            return Err(Error::InvalidArgument {
                message: "replay requires --iq FILE".into(),
            });
        }
        let bytes = starlink_downlink::iq::read_window_bytes(fs::File::open(path)?)?;
        use std::io::Write;
        let mut output = std::io::stdout().lock();
        output.write_all(&bytes)?;
        output.flush()?;
        return Ok(());
    }
    #[cfg(not(target_arch = "wasm32"))]
    if args.first().map(String::as_str) == Some("gnss-ku") {
        return starlink_downlink::simulation::gnss_ku::run(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("flight") {
        return run_flight(&args[1..]);
    }
    let ocm_paths = values(args, "--ocm");
    if ocm_paths.is_empty() {
        return Err(Error::InvalidArgument {
            message: "at least one --ocm FILE is required".to_string(),
        });
    }
    let latitude = required_f64(args, "--lat")?;
    let longitude = required_f64(args, "--lon")?;
    let height = required_f64(args, "--alt")?;
    let mask = optional(args, "--mask")
        .map(|text| parse_f64(text, "--mask"))
        .transpose()?
        .unwrap_or(0.0);
    let satellite_index = optional(args, "--satellite-index")
        .map(|text| parse_usize(text, "--satellite-index"))
        .transpose()?
        .unwrap_or(0);
    let epoch_index = optional(args, "--epoch-index")
        .map(|text| parse_usize(text, "--epoch-index"))
        .transpose()?
        .unwrap_or(0);
    let carrier_hz = optional(args, "--carrier-hz")
        .map(|text| parse_f64(text, "--carrier-hz"))
        .transpose()?;
    let max_frames = optional(args, "--max-frames")
        .map(|text| parse_usize(text, "--max-frames"))
        .transpose()?;
    let json = args.iter().any(|argument| argument == "--json");

    let mut inputs = Vec::with_capacity(ocm_paths.len());
    for path in &ocm_paths {
        let text = fs::read_to_string(path)?;
        inputs.push(OcmInput {
            source: (*path).to_string(),
            ocm: parse_ocm(&text)?,
        });
    }
    let receiver = Receiver::new(latitude, longitude, height)?;
    let report = evaluate(
        &inputs,
        receiver,
        ScenarioOptions {
            elevation_mask_deg: mask,
        },
    )?;
    let plan = plan_from_scenario(
        &report,
        satellite_index,
        epoch_index,
        carrier_hz,
        max_frames,
    )?;

    if json {
        print!("{}", plan_json(&plan, &report));
    } else {
        print_summary(&plan, &report);
    }
    Ok(())
}

fn read_flight_input(path: &str, role: &str, files: &mut Vec<serde_json::Value>) -> Result<String> {
    let input = fs::read_to_string(path)?;
    let sha256 = starlink_downlink::bits::sha256_hex(input.as_bytes());
    files.push(serde_json::json!({"role": role, "path":path, "sha256":sha256,
        "hash_unavailable_reason": sha256.is_none().then_some("No native digest backend in this build.")}));
    Ok(input)
}

fn read_json<T: serde::de::DeserializeOwned>(
    path: &str,
    role: &str,
    files: &mut Vec<serde_json::Value>,
) -> Result<T> {
    serde_json::from_str(&read_flight_input(path, role, files)?).map_err(|e| {
        Error::InvalidArgument {
            message: format!("{path}: {e}"),
        }
    })
}

fn run_flight(args: &[String]) -> Result<()> {
    use starlink_downlink::receiver::locks::ReceiverLog;
    use starlink_downlink::simulation::flight::{self, Antenna, Flight};
    let mut inputs = Vec::new();
    let mut files = Vec::new();
    #[cfg(not(target_arch = "wasm32"))]
    let mut recordings = Vec::new();
    let mut poses: Option<Flight> = None;
    let mut reference: Option<Flight> = None;
    let mut antenna: Option<Antenna> = None;
    let mut locks: Option<ReceiverLog> = None;
    let mut mask = None;
    let receiver_log_only = matches!(args, [key, _] if key == "--receiver-log");
    let mut args = args.iter().map(String::as_str);
    while let Some(key) = args.next() {
        let value = args
            .next()
            .filter(|s| !s.starts_with("--"))
            .ok_or_else(|| Error::InvalidArgument {
                message: format!("{key} requires a value"),
            })?;
        match key {
            "--telemetry" if poses.is_none() => {
                poses = Some(read_json(value, "flight", &mut files)?)
            }
            "--reference-telemetry" if reference.is_none() => {
                reference = Some(read_json(value, "reference_telemetry", &mut files)?)
            }
            "--antenna" if antenna.is_none() => {
                antenna = Some(read_json(value, "antenna", &mut files)?)
            }
            "--receiver-log" if locks.is_none() => {
                locks = Some(read_json(value, "receiver_locks", &mut files)?)
            }
            #[cfg(not(target_arch = "wasm32"))]
            "--sigmf" => recordings.push(starlink_downlink::iq::sigmf::Recording::open(
                std::path::Path::new(value),
            )?),
            "--mask" if mask.is_none() => mask = Some(parse_f64(value, key)?),
            "--ocm" => inputs.push(OcmInput {
                source: value.into(),
                ocm: parse_ocm(&read_flight_input(value, "ocm", &mut files)?)?,
            }),
            _ => {
                return Err(Error::InvalidArgument {
                    message: format!("unknown or duplicate flight option {key}"),
                })
            }
        }
    }
    let mut lock_report = locks.map(ReceiverLog::evaluate).transpose()?;
    if let Some(locks) = &mut lock_report {
        locks.bind_ranges(&inputs, &files)?;
    }
    if let (true, Some(locks)) = (receiver_log_only, &lock_report) {
        let mut report = serde_json::json!(locks);
        report["input_files"] = files.into();
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("serializable report")
        );
        return Ok(());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let has_iq = !recordings.is_empty();
    #[cfg(target_arch = "wasm32")]
    let has_iq = false;
    if inputs.is_empty()
        && poses.is_none()
        && reference.is_none()
        && lock_report.is_none()
        && !has_iq
    {
        return Err(Error::InvalidArgument {
            message: "flight requires a capture, OCM, pose file or receiver lock log".into(),
        });
    }
    let mut report = flight::evaluate_with_reference(
        &inputs,
        poses.as_ref(),
        antenna.as_ref(),
        mask.unwrap_or(0.0),
        reference.as_ref(),
    )?;
    if let Some(mut locks) = lock_report {
        let pose_source = if reference.is_some() {
            "reference_telemetry"
        } else {
            "flight"
        };
        locks.bind_arrival_poses(
            reference.as_ref().or(poses.as_ref()),
            files
                .iter()
                .find(|f| f["role"] == pose_source)
                .and_then(|f| f["sha256"].as_str()),
        );
        if locks.has_bound_ranges() {
            mark_exported_observations(&mut report);
        }
        if let Some(flight) = &poses {
            locks.attach(flight, &mut report)?;
        } else {
            report["receiver_log"] = serde_json::json!(locks);
            report["reception_reason"] = "No flight poses were supplied. Counts at receiver hardware ticks are in receiver_log.snapshots.".into();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if !recordings.is_empty() {
        let acquisition_poses = reference.as_ref().or(poses.as_ref());
        let mut sessions = recordings
            .iter()
            .map(|r| r.acquisition_evidence(acquisition_poses))
            .collect::<Result<Vec<_>>>()?;
        for session in &mut sessions {
            let records = session["segments"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|s| s["verified_code5_records"].as_array().into_iter().flatten());
            if let Some(check) = starlink_downlink::receiver::locks::recording_clock_check(
                &report["receiver_log"],
                files
                    .iter()
                    .find(|f| f["role"] == "receiver_locks")
                    .and_then(|f| f["sha256"].as_str()),
                &session["dataset"],
                records,
            ) {
                session["iq_clock_check"] = check;
            }
        }
        if sessions.iter().any(has_acquisition_ranges) {
            mark_exported_observations(&mut report);
        }
        report["acquisitions"] = sessions.into();
    }
    report["input_files"] = files.into();
    report["mask_source"] = if mask.is_some() {
        "user_supplied"
    } else {
        "geometric_horizon"
    }
    .into();
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("serializable report")
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn has_acquisition_ranges(session: &serde_json::Value) -> bool {
    session["dataset"]["ranging"]["observations"]
        .as_array()
        .is_some_and(|rows| !rows.is_empty())
}

fn mark_exported_observations(report: &mut serde_json::Value) {
    let localization = &mut report["localization"];
    localization["rank"] = serde_json::Value::Null;
    localization["missing_inputs"] = serde_json::json!(["per_epoch_navigation_solution"]);
    localization["reason"] = "This geometry report exports verified range observations. The Earth viewer computes rank, receiver position, clock and uncertainty for each acquisition epoch separately.".into();
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod acquisition_report_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_exported_observations_defer_the_rank_to_the_epoch_solver() {
        for unavailable in [
            json!({}),
            json!({"dataset":{"ranging":{"observations":[]}}}),
        ] {
            assert!(!has_acquisition_ranges(&unavailable));
        }
        let session = json!({"dataset":{"ranging":{"observations":[{"name":"test"}]}}});
        assert!(has_acquisition_ranges(&session));
        let mut report = json!({"localization":{"rank":0,"position":null,"status":"unavailable"}});
        mark_exported_observations(&mut report);
        assert!(report["localization"]["rank"].is_null());
        assert!(report["localization"]["position"].is_null());
        assert_eq!(
            report["localization"]["missing_inputs"],
            json!(["per_epoch_navigation_solution"])
        );
    }
}

fn print_usage() {
    println!(
        "starlink-simulate {}\n\
         \n\
         Usage:\n\
         \x20 starlink-simulate flight --receiver-log FILE [--telemetry FILE]\n\
         \x20 starlink-simulate flight [--sigmf FILE ...] [--ocm FILE ...] [--telemetry FILE] [--reference-telemetry FILE] [--antenna FILE] [--receiver-log FILE] [--mask DEG]\n\
         \x20 starlink-simulate replay --iq FILE | starlink-unpack capture250 --iq -\n\
         \x20 starlink-simulate replay --sigmf FILE [--pace]\n\
         \x20 starlink-simulate gnss-ku <check|trial> OBSERVED.json NAV.rnx TEMPLATES.json OUTPUT_DIR\n\
         \x20 starlink-simulate gnss-ku receive DATASET.sigmf-meta RECEIVER.jsonl\n\
         \x20 starlink-simulate gnss-ku reference INPUTS.json [ORIGINAL_IQ_OR_SIGMF_META]\n\
         \x20 starlink-simulate gnss-ku fusion-timing INPUTS.json [--consumer-process]\n\
         \x20 starlink-simulate gnss-ku fusion-audit INPUTS.json\n\
         \x20 starlink-simulate --ocm FILE [--ocm FILE ...] --lat DEG --lon DEG --alt M\n\
         \x20                    [--mask DEG] [--satellite-index N] [--epoch-index N]\n\
         \x20                    [--carrier-hz HZ] [--max-frames N] [--json]\n\
         \n\
         The static orbit plan describes a nominal 50 ms schedule anchored at\n\
         one printed OCM epoch. Replay sends recorded IQ; flight decodes supplied\n\
         captures and evaluates the available receiver and orbit evidence.",
        starlink_downlink::VERSION
    );
}

fn print_summary(plan: &SignalPlan, report: &starlink_downlink::scenario::ScenarioReport) {
    println!("satellite:   {}", plan.satellite_id);
    println!("anchor epoch: {}", plan.anchor_epoch_raw);
    println!("visible:     {}", plan.visible_at_anchor);
    println!(
        "carrier:     {}",
        plan.carrier_hz
            .map_or("unavailable".to_string(), |value| format!(
                "{value} Hz (user supplied, diagnostic)"
            ))
    );
    println!(
        "structure:   {} MS/s, {} samples, {} s, FFT {} + CP {}, {} slots, {} non-pilot resources",
        plan.structure.sample_rate_hz / 1_000_000,
        plan.structure.complex_samples,
        plan.structure.duration_s,
        plan.structure.fft_size,
        plan.structure.cyclic_prefix,
        plan.structure.slot_count,
        plan.structure.non_pilot_total
    );
    println!(
        "frames:      {} complete, partial frame: {}",
        plan.frames.len(),
        plan.structure.has_partial_frame()
    );
    println!("model:       {}", plan.model);
    println!("provenance:  {}", plan.provenance);
    println!(
        "receiver:    {} (structure compatible: {}, raw IQ: {})",
        plan.receiver_feasibility.status,
        plan.receiver_feasibility.structure_compatible,
        plan.receiver_feasibility.raw_iq_available
    );
    println!("  reason:    {}", plan.receiver_feasibility.reason);
    println!(
        "centimetre:  {} (min satellites: {})",
        report.centimeter.status,
        report
            .centimeter
            .min_satellites
            .map_or("null".to_string(), |value| value.to_string())
    );
    println!("missing:     {}", plan.missing_inputs.join(", "));
    if let Some(first) = plan.frames.first() {
        println!(
            "frame 0: range {} m, range rate {} m/s, delay {} s, diagnostic Doppler {} Hz",
            optional_number(first.range_m),
            optional_number(first.range_rate_m_s),
            optional_number(first.geometric_delay_s),
            optional_number(first.doppler_hz)
        );
    }
}

fn plan_json(plan: &SignalPlan, report: &starlink_downlink::scenario::ScenarioReport) -> String {
    let mut out = String::new();
    writeln!(out, "{{").unwrap();
    writeln!(out, "  \"status\": \"underdetermined\",").unwrap();
    writeln!(out, "  \"claim\": \"structural_signal_plan\",").unwrap();
    writeln!(out, "  \"provenance\": \"derived\",").unwrap();
    writeln!(
        out,
        "  \"configured_downlink_band_hz\": {{\"source\": \"user_supplied\", \"limits\": {:?}}},",
        DOWNLINK_BAND_HZ
    )
    .unwrap();
    writeln!(
        out,
        "  \"carrier_hz\": {},",
        plan.carrier_hz.map_or("null".to_string(), json_number)
    )
    .unwrap();
    writeln!(
        out,
        "  \"carrier_source\": {},",
        json_string(if plan.carrier_hz.is_some() {
            "user_supplied"
        } else {
            "unavailable"
        })
    )
    .unwrap();
    writeln!(out, "  \"diagnostic\": {},", plan.carrier_hz.is_some()).unwrap();
    writeln!(out, "  \"visible_at_anchor\": {},", plan.visible_at_anchor).unwrap();
    writeln!(out, "  \"satellite\": {{").unwrap();
    writeln!(
        out,
        "    \"object_name\": {},",
        json_string(&plan.satellite_id)
    )
    .unwrap();
    writeln!(
        out,
        "    \"anchor_epoch\": {},",
        json_string(&plan.anchor_epoch_raw)
    )
    .unwrap();
    writeln!(
        out,
        "    \"elevation_deg\": {}",
        plan.frames
            .first()
            .map_or("null".to_string(), |frame| optional_number(
                frame.elevation_deg
            ))
    )
    .unwrap();
    writeln!(out, "  }},").unwrap();
    writeln!(out, "  \"capture_structure\": {{").unwrap();
    let structure = plan.structure;
    writeln!(
        out,
        "    \"sample_rate_hz\": {}, \"complex_samples\": {}, \"duration_s\": {},",
        structure.sample_rate_hz,
        structure.complex_samples,
        json_number(structure.duration_s)
    )
    .unwrap();
    writeln!(
        out,
        "    \"grid_sample_rate_hz\": {}, \"fft_size\": {}, \"cyclic_prefix\": {},",
        structure.grid_sample_rate_hz, structure.fft_size, structure.cyclic_prefix
    )
    .unwrap();
    writeln!(
        out,
        "    \"subcarrier_spacing_hz\": {}, \"frame_rate_hz\": {},",
        structure.subcarrier_spacing_hz, structure.frame_rate_hz
    )
    .unwrap();
    writeln!(
        out,
        "    \"slot_count\": {}, \"analysed_slot_start\": {}, \"analysed_slot_end\": {},",
        structure.slot_count, structure.analysed_slot_start, structure.analysed_slot_end
    )
    .unwrap();
    writeln!(
        out,
        "    \"loaded_carriers_per_slot\": {}, \"edge_pilots_per_slot\": {}, \"non_pilot_per_slot\": {}, \"non_pilot_total\": {},",
        structure.loaded_carriers_per_slot,
        structure.edge_pilots_per_slot,
        structure.non_pilot_per_slot,
        structure.non_pilot_total
    )
    .unwrap();
    writeln!(
        out,
        "    \"complete_frames\": {}, \"has_partial_frame\": {}",
        structure.complete_frames(),
        structure.has_partial_frame()
    )
    .unwrap();
    writeln!(out, "  }},").unwrap();
    writeln!(out, "  \"model\": {},", json_string(plan.model)).unwrap();
    out.push_str("  \"frames\": [");
    for (index, frame) in plan.frames.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write!(
            out,
            "\n    {{\"frame_index\": {}, \"time_offset_s\": {}, \"range_m\": {}, \"range_rate_m_s\": {}, \"geometric_delay_s\": {}, \"doppler_hz\": {}, \"elevation_deg\": {}, \"provenance\": {}}}",
            frame.frame_index,
            json_number(frame.time_offset_s),
            optional_number(frame.range_m),
            optional_number(frame.range_rate_m_s),
            optional_number(frame.geometric_delay_s),
            frame.doppler_hz.map_or("null".to_string(), json_number),
            optional_number(frame.elevation_deg),
            json_string(frame.provenance)
        )
        .unwrap();
    }
    if !plan.frames.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");
    writeln!(out, "  \"receiver_feasibility\": {{").unwrap();
    writeln!(
        out,
        "    \"status\": {}, \"structure_compatible\": {}, \"raw_iq_available\": {},",
        json_string(plan.receiver_feasibility.status),
        plan.receiver_feasibility.structure_compatible,
        plan.receiver_feasibility.raw_iq_available
    )
    .unwrap();
    writeln!(
        out,
        "    \"missing_inputs\": {}, \"reason\": {}, \"provenance\": {}",
        json_string_array(&plan.receiver_feasibility.missing_inputs),
        json_string(plan.receiver_feasibility.reason),
        json_string(plan.receiver_feasibility.provenance)
    )
    .unwrap();
    writeln!(out, "  }},").unwrap();
    writeln!(
        out,
        "  \"orbit_coverage\": {},",
        serde_json::json!(report.orbit_coverage)
    )
    .unwrap();
    writeln!(out, "  \"theoretical_geometry\": {{\"best_design_rank\": {}, \"provenance\": \"derived\", \"note\": {}}},", report.theoretical.best_design_rank, json_string(&report.theoretical.note)).unwrap();
    writeln!(
        out,
        "  \"localization\": {{\"status\": \"unavailable\", \"rank\": 0, \"condition_number\": null, \"identifiable_2d\": false, \"position\": null, \"uncertainty\": {{\"axes\": []}}, \"missing_inputs\": {}, \"reason\": \"geometric visibility only; no receiver fix\", \"provenance\": \"unavailable\"}},",
        json_string_array(&report.missing_inputs)
    )
    .unwrap();
    writeln!(
        out,
        "  \"centimeter_localization\": {{\"status\": \"unavailable\", \"min_satellites\": null, \"rank\": {}, \"identifiable_2d\": false, \"position\": null, \"uncertainty\": {{\"axes\": []}}, \"condition_number\": null, \"missing_inputs\": {}, \"reason\": {}, \"provenance\": \"unavailable\"}},",
        serde_json::json!(report.centimeter.rank),
        json_string_array(&report.centimeter.missing_inputs),
        json_string(report.centimeter.reason)
    )
    .unwrap();
    writeln!(
        out,
        "  \"missing_inputs\": {},",
        json_string_array(&plan.missing_inputs)
    )
    .unwrap();
    writeln!(out, "  \"reason\": \"structural OCM-derived plan; raw IQ and demodulation are not implemented\"")
        .unwrap();
    out.push_str("}\n");
    out
}

fn optional<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|argument| argument == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

fn values<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    args.iter()
        .enumerate()
        .filter_map(|(index, argument)| {
            if argument == name {
                args.get(index + 1).map(String::as_str)
            } else {
                None
            }
        })
        .collect()
}

fn required_f64(args: &[String], name: &str) -> Result<f64> {
    let text = optional(args, name).ok_or_else(|| Error::InvalidArgument {
        message: format!("missing required option {name}"),
    })?;
    parse_f64(text, name)
}

fn parse_f64(text: &str, name: &str) -> Result<f64> {
    let value: f64 = text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects a number, got {text:?}"),
    })?;
    if !value.is_finite() {
        return Err(Error::InvalidArgument {
            message: format!("{name} must be finite, got {text:?}"),
        });
    }
    Ok(value)
}

fn parse_usize(text: &str, name: &str) -> Result<usize> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects an unsigned integer, got {text:?}"),
    })
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if (character as u32) < 0x20 => {
                write!(out, "\\u{:04x}", character as u32).unwrap();
            }
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

fn optional_number(value: Option<f64>) -> String {
    value.map_or_else(|| "null".into(), json_number)
}

fn json_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "null".to_string()
    }
}

fn json_string_array(values: &[&str]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| json_string(value))
            .collect::<Vec<_>>()
            .join(", ")
    )
}
