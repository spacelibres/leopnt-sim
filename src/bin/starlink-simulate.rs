//! Structural 250 MS/s signal plan derived from OCM geometry.
//!
//! This binary emits the capture structure, per-frame geometry, and receiver
//! feasibility.  It does not emit raw IQ and does not claim a demodulation or
//! centimetre-localization result.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::process::ExitCode;

use starlink_downlink::ephemeris::ocm::parse_ocm;
use starlink_downlink::scenario::{evaluate, OcmInput, Receiver, ScenarioOptions};
use starlink_downlink::simulation::{plan_from_scenario, SignalPlan};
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

fn print_usage() {
    println!(
        "starlink-simulate {}\n\
         \n\
         Usage:\n\
         \x20 starlink-simulate --ocm FILE [--ocm FILE ...] --lat DEG --lon DEG --alt M\n\
         \x20                    [--mask DEG] [--satellite-index N] [--epoch-index N]\n\
         \x20                    [--carrier-hz HZ] [--max-frames N] [--json]\n\
         \n\
         The output is a structural plan, not raw IQ.  The 50 ms range model is a\n\
         labelled first-order simulation model anchored at one printed OCM epoch.\n\
         Raw IQ, demodulation, and centimetre localization remain unavailable.",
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
            "frame 0:     range {:.3} m, range rate {:.3} m/s, delay {:.12} s, Doppler {}",
            first.range_m,
            first.range_rate_m_s,
            first.geometric_delay_s,
            first
                .doppler_hz
                .map_or("unavailable".to_string(), |value| format!(
                    "{value:.6} Hz (diagnostic)"
                ))
        );
    }
}

fn plan_json(plan: &SignalPlan, report: &starlink_downlink::scenario::ScenarioReport) -> String {
    let mut out = String::new();
    writeln!(out, "{{").unwrap();
    writeln!(out, "  \"status\": \"underdetermined\",").unwrap();
    writeln!(out, "  \"claim\": \"structural_signal_plan\",").unwrap();
    writeln!(out, "  \"provenance\": \"simulation_model\",").unwrap();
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
            .map_or("null".to_string(), |frame| json_number(frame.elevation_deg))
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
            json_number(frame.range_m),
            json_number(frame.range_rate_m_s),
            json_number(frame.geometric_delay_s),
            frame.doppler_hz.map_or("null".to_string(), json_number),
            json_number(frame.elevation_deg),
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
        "  \"localization\": {{\"status\": \"underdetermined\", \"rank\": {}, \"identifiable_2d\": false, \"position\": null, \"uncertainty\": {{\"axes\": []}}, \"missing_inputs\": {}, \"reason\": \"geometric visibility only; no receiver fix\", \"provenance\": \"unavailable\"}},",
        report.theoretical.best_design_rank,
        json_string_array(&report.missing_inputs)
    )
    .unwrap();
    writeln!(
        out,
        "  \"centimeter_localization\": {{\"status\": \"unavailable\", \"min_satellites\": null, \"rank\": null, \"identifiable_2d\": false, \"position\": null, \"uncertainty\": {{\"axes\": []}}, \"reason\": {}, \"provenance\": \"unavailable\"}},",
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
