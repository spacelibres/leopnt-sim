//! Receiver geometry report over one or more OCM messages.
//!
//! This binary deliberately reports `underdetermined` rather than inventing a
//! receiver fix.  It also refuses to answer the centimetre-level and 250 MS/s
//! reception questions with a number: the inputs for those claims are absent.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::process::ExitCode;

use starlink_downlink::ephemeris::ocm::parse_ocm;
use starlink_downlink::scenario::{
    evaluate, orbit_coverage, CentimeterAssessment, EpochGeometry, OcmInput, OrbitCoverage,
    Receiver, SatelliteTrack, ScenarioOptions, ScenarioReport,
};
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
        println!("starlink-scenario {}", starlink_downlink::VERSION);
        return Ok(());
    }

    let ocm_paths = values(args, "--ocm");
    if ocm_paths.is_empty() {
        return Err(Error::InvalidArgument {
            message: "at least one --ocm FILE is required".to_string(),
        });
    }
    let json = args.iter().any(|argument| argument == "--json");
    let series = args.iter().any(|argument| argument == "--series");

    let mut inputs = Vec::with_capacity(ocm_paths.len());
    for path in &ocm_paths {
        let text = fs::read_to_string(path)?;
        let ocm = parse_ocm(&text)?;
        inputs.push(OcmInput {
            source: (*path).to_string(),
            ocm,
        });
    }

    let latitude = optional(args, "--lat")
        .map(|text| parse_f64(text, "--lat"))
        .transpose()?;
    let longitude = optional(args, "--lon")
        .map(|text| parse_f64(text, "--lon"))
        .transpose()?;
    let height = optional(args, "--alt")
        .map(|text| parse_f64(text, "--alt"))
        .transpose()?;

    let (Some(latitude), Some(longitude), Some(height)) = (latitude, longitude, height) else {
        let coverage = orbit_coverage(&inputs)?;
        if json {
            print!(
                "{}",
                unavailable_json(
                    &inputs,
                    &coverage,
                    latitude,
                    longitude,
                    height,
                    "receiver coordinate is incomplete; supply --lat, --lon, and --alt"
                )
            );
        } else {
            println!("status:      unavailable");
            println!("loaded OCM:  {} message(s)", inputs.len());
            println!(
                "shared orbit epochs: {}",
                serde_json::json!(coverage.common_epochs)
            );
            println!("receiver:    null (supply --lat, --lon, and --alt)");
            println!("reason:      no receiver coordinate; no visibility or localization computed");
        }
        return Ok(());
    };

    let receiver = Receiver::new(latitude, longitude, height)?;
    let mask = optional(args, "--mask")
        .map(|text| parse_f64(text, "--mask"))
        .transpose()?
        .unwrap_or(0.0);
    let report = evaluate(
        &inputs,
        receiver,
        ScenarioOptions {
            elevation_mask_deg: mask,
        },
    )?;

    if json {
        print!("{}", report_json(&report, &inputs, series));
    } else {
        print_summary(&report, &inputs);
    }
    Ok(())
}

fn print_usage() {
    println!(
        "starlink-scenario {}\n\
         \n\
         Usage:\n\
         \x20 starlink-scenario --ocm FILE [--ocm FILE ...] --lat DEG --lon DEG --alt M\n\
         \x20                    [--mask DEG] [--json] [--series]\n\
         \n\
         The receiver is a WGS84 site supplied by the caller.  The report evaluates\n\
         OCM CARTPV states only at their printed epochs; it does not interpolate,\n\
         propagate, or time-shift a state.  It never turns geometric visibility into\n\
         a receiver fix, a centimetre-level claim, or an RF reception claim.",
        starlink_downlink::VERSION
    );
}

fn print_summary(report: &ScenarioReport, inputs: &[OcmInput]) {
    println!("status:       {}", report.status);
    println!(
        "receiver:     {:.9} deg, {:.9} deg, {:.3} m WGS84 ellipsoid",
        report.receiver.latitude_deg,
        report.receiver.longitude_deg,
        report.receiver.ellipsoid_height_m
    );
    println!("elevation mask: {:.3} deg", report.elevation_mask_deg);
    println!("loaded OCM:   {} message(s)", inputs.len());
    println!("usable sats:  {}", report.theoretical.loaded_satellites);
    println!("any orbit epochs: {}", report.theoretical.any_object_epochs);
    println!(
        "shared orbit epochs: {}",
        serde_json::json!(report.theoretical.common_epochs)
    );
    println!(
        "multi-sat epochs: {}",
        report.theoretical.multi_satellite_epochs
    );
    println!(
        "max visible:  {} at {}",
        serde_json::json!(report.theoretical.max_visible_loaded_set),
        report
            .theoretical
            .max_visible_epoch
            .as_deref()
            .unwrap_or("null")
    );
    println!(
        "best rank:    {} (rank-4 epochs: {})",
        report.theoretical.best_design_rank, report.theoretical.epochs_with_rank_4
    );
    println!(
        "best GDOP:    {}",
        report
            .theoretical
            .best_gdop
            .map_or("null".to_string(), |value| format!("{value:.6}"))
    );
    println!(
        "orbit 1sigma max: {} m",
        report
            .theoretical
            .orbit_sigma_max_m
            .map_or("null".to_string(), |value| format!("{value:.6}"))
    );
    println!(
        "theoretical pseudorange 3D+clock minimum: {} satellites",
        report.theoretical.pseudorange_3d_clock_min_satellites
    );
    print_centimeter(&report.centimeter);
    println!(
        "250 MS/s simultaneous reception: {}",
        report.capture.simultaneous_reception
    );
    println!(
        "  sample rate {} Hz, duration {} s",
        report.capture.sample_rate_hz, report.capture.duration_s
    );
    println!("missing:      {}", report.missing_inputs.join(", "));
    if !report.unusable.is_empty() {
        println!("unusable:");
        for input in &report.unusable {
            println!(
                "  {} {}: {}",
                input.source,
                input.object_name.as_deref().unwrap_or("null"),
                input.reason
            );
        }
    }
    println!();
    println!("note: geometry only; not a receiver fix and not a centimetre claim.");
}

fn print_centimeter(centimeter: &CentimeterAssessment) {
    println!("centimetre:   {}", centimeter.status);
    println!(
        "  min satellites: {}",
        centimeter
            .min_satellites
            .map_or("null".to_string(), |value| value.to_string())
    );
    println!("  identifiable 2D: {}", centimeter.identifiable_2d);
    println!("  reason: {}", centimeter.reason);
}

fn report_json(report: &ScenarioReport, inputs: &[OcmInput], series: bool) -> String {
    let mut out = String::new();
    writeln!(out, "{{").unwrap();
    writeln!(out, "  \"status\": {},", json_string(report.status)).unwrap();
    writeln!(out, "  \"claim\": \"ocm_geometric_visibility\",").unwrap();
    writeln!(out, "  \"provenance\": {},", json_string(report.provenance)).unwrap();
    writeln!(
        out,
        "  \"receiver\": {{\"status\": \"available\", \"source\": \"user_supplied\", \"latitude_deg\": {}, \"longitude_deg\": {}, \"ellipsoid_height_m\": {}, \"ecef_m\": {}}},",
        json_number(report.receiver.latitude_deg),
        json_number(report.receiver.longitude_deg),
        json_number(report.receiver.ellipsoid_height_m),
        json_numbers(&report.receiver.ecef_m())
    )
    .unwrap();
    writeln!(
        out,
        "  \"elevation_mask_deg\": {},",
        json_number(report.elevation_mask_deg)
    )
    .unwrap();
    writeln!(out, "  \"loaded_ocm_messages\": {},", inputs.len()).unwrap();
    writeln!(
        out,
        "  \"loaded_satellites\": {},",
        report.theoretical.loaded_satellites
    )
    .unwrap();
    writeln!(
        out,
        "  \"orbit_coverage\": {},",
        serde_json::json!(report.orbit_coverage)
    )
    .unwrap();
    writeln!(out, "  \"theoretical\": {{").unwrap();
    writeln!(
        out,
        "    \"pseudorange_3d_clock_min_satellites\": {},",
        report.theoretical.pseudorange_3d_clock_min_satellites
    )
    .unwrap();
    writeln!(
        out,
        "    \"any_object_epochs\": {},",
        report.theoretical.any_object_epochs
    )
    .unwrap();
    writeln!(
        out,
        "    \"common_epochs\": {},",
        serde_json::json!(report.theoretical.common_epochs)
    )
    .unwrap();
    writeln!(
        out,
        "    \"multi_satellite_epochs\": {},",
        report.theoretical.multi_satellite_epochs
    )
    .unwrap();
    writeln!(
        out,
        "    \"max_visible_loaded_set\": {},",
        serde_json::json!(report.theoretical.max_visible_loaded_set)
    )
    .unwrap();
    writeln!(
        out,
        "    \"max_visible_epoch\": {},",
        json_opt(report.theoretical.max_visible_epoch.as_deref())
    )
    .unwrap();
    writeln!(
        out,
        "    \"best_design_rank\": {},",
        report.theoretical.best_design_rank
    )
    .unwrap();
    writeln!(
        out,
        "    \"epochs_with_rank_4\": {},",
        report.theoretical.epochs_with_rank_4
    )
    .unwrap();
    writeln!(
        out,
        "    \"best_gdop\": {},",
        json_opt_f64(report.theoretical.best_gdop)
    )
    .unwrap();
    writeln!(
        out,
        "    \"best_gdop_epoch\": {},",
        json_opt(report.theoretical.best_gdop_epoch.as_deref())
    )
    .unwrap();
    writeln!(
        out,
        "    \"orbit_sigma_max_m\": {},",
        json_opt_f64(report.theoretical.orbit_sigma_max_m)
    )
    .unwrap();
    writeln!(
        out,
        "    \"note\": {}",
        json_string(&report.theoretical.note)
    )
    .unwrap();
    writeln!(out, "  }},").unwrap();

    writeln!(out, "  \"centimeter_localization\": {{").unwrap();
    writeln!(
        out,
        "    \"status\": {},",
        json_string(report.centimeter.status)
    )
    .unwrap();
    writeln!(
        out,
        "    \"min_satellites\": {},",
        report
            .centimeter
            .min_satellites
            .map_or("null".to_string(), |value| value.to_string())
    )
    .unwrap();
    writeln!(
        out,
        "    \"rank\": {},",
        report
            .centimeter
            .rank
            .map_or("null".to_string(), |value| value.to_string())
    )
    .unwrap();
    writeln!(
        out,
        "    \"identifiable_2d\": {},",
        report.centimeter.identifiable_2d
    )
    .unwrap();
    writeln!(
        out,
        "    \"position\": null, \"condition_number\": null, \"uncertainty\": {{\"axes\": []}},"
    )
    .unwrap();
    writeln!(
        out,
        "    \"missing_inputs\": {},",
        json_string_array(&report.centimeter.missing_inputs)
    )
    .unwrap();
    writeln!(
        out,
        "    \"reason\": {},",
        json_string(report.centimeter.reason)
    )
    .unwrap();
    writeln!(
        out,
        "    \"provenance\": {}",
        json_string(report.centimeter.provenance)
    )
    .unwrap();
    writeln!(out, "  }},").unwrap();

    writeln!(out, "  \"capture_250ms\": {{").unwrap();
    writeln!(
        out,
        "    \"status\": \"unavailable\", \"sample_rate_hz\": {}, \"duration_s\": {},",
        report.capture.sample_rate_hz,
        json_number(report.capture.duration_s)
    )
    .unwrap();
    writeln!(
        out,
        "    \"simultaneous_reception\": {},",
        json_string(report.capture.simultaneous_reception)
    )
    .unwrap();
    writeln!(
        out,
        "    \"missing_inputs\": {},",
        json_string_array(&report.capture.missing_inputs)
    )
    .unwrap();
    writeln!(
        out,
        "    \"reason\": {}, \"provenance\": {}",
        json_string(report.capture.reason),
        json_string(report.capture.provenance)
    )
    .unwrap();
    writeln!(out, "  }},").unwrap();

    writeln!(
        out,
        "  \"missing_inputs\": {},",
        json_string_array(&report.missing_inputs)
    )
    .unwrap();
    writeln!(out, "  \"reason\": {},", json_string(report.reason)).unwrap();

    out.push_str("  \"tracks\": [");
    for (index, track) in report.tracks.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write!(out, "\n    {}", track_json(track)).unwrap();
    }
    if !report.tracks.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");

    out.push_str("  \"unusable\": [");
    for (index, input) in report.unusable.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write!(
            out,
            "\n    {{\"source\": {}, \"object_name\": {}, \"reason\": {}}}",
            json_string(&input.source),
            json_opt(input.object_name.as_deref()),
            json_string(&input.reason)
        )
        .unwrap();
    }
    if !report.unusable.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");

    if series {
        out.push_str("  \"epoch_series\": [");
        for (index, epoch) in report.epochs.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write!(out, "\n    {}", epoch_json(epoch)).unwrap();
        }
        if !report.epochs.is_empty() {
            out.push('\n');
            out.push_str("  ");
        }
        out.push_str("]\n");
    } else {
        out.push_str("  \"epoch_series_omitted\": true\n");
    }
    out.push_str("}\n");
    out
}

fn track_json(track: &SatelliteTrack) -> String {
    format!(
        "{{\"source\": {}, \"object_name\": {}, \"object_designator\": {}, \"ref_frame\": {}, \"epoch_count\": {}}}",
        json_string(&track.source),
        json_opt(track.object_name.as_deref()),
        json_opt(track.object_designator.as_deref()),
        json_opt(track.ref_frame.as_deref()),
        track.epochs.len()
    )
}

fn epoch_json(epoch: &EpochGeometry) -> String {
    format!(
        "{{\"epoch\": {}, \"unix_ns\": {}, \"satellite_count\": {}, \"visible_count\": {}, \"visible_satellites\": {}, \"design_rank\": {}, \"identifiable_3d\": {}, \"gdop\": {}, \"orbit_sigma_max_m\": {}}}",
        json_string(&epoch.epoch_raw),
        json_opt_i128(epoch.unix_ns),
        epoch.satellite_count,
        epoch.visible_count,
        json_string_array_owned(&epoch.visible_satellites),
        epoch.design_rank,
        epoch.identifiable_3d,
        json_opt_f64(epoch.gdop),
        json_opt_f64(epoch.orbit_sigma_max_m)
    )
}

fn unavailable_json(
    inputs: &[OcmInput],
    coverage: &OrbitCoverage,
    latitude: Option<f64>,
    longitude: Option<f64>,
    height: Option<f64>,
    reason: &str,
) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "status": "unavailable",
        "claim": "ocm_geometric_visibility",
        "provenance": "unavailable",
        "receiver": {"status": "unavailable", "source":"unavailable",
            "latitude_deg":null, "longitude_deg":null,"ellipsoid_height_m":null},
        "supplied_receiver_components":{"source":"user_supplied","latitude_deg":latitude,
            "longitude_deg":longitude,"ellipsoid_height_m":height},
        "loaded_ocm_messages":inputs.len(),
        "orbit_coverage":coverage,
        "geometrically_visible_loaded_count":null,
        "missing_inputs":["receiver_coordinate"],
        "reason":reason,
        "centimeter_localization": {
            "status":"unavailable", "min_satellites":null, "rank":0,
            "identifiable_2d":false,"position":null,"condition_number":null,
            "uncertainty":{"axes":[]},"missing_inputs":["synchronized_navigation_observations","receiver_clock","measurement_covariance"],
            "reason":"Only predicted orbits were supplied. No receiver observables were provided.","provenance":"unavailable"
        }
    })).expect("serializable scenario report") + "\n"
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
            (argument == name)
                .then(|| args.get(index + 1))
                .flatten()
                .map(String::as_str)
        })
        .collect()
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

fn json_opt(value: Option<&str>) -> String {
    value.map_or_else(|| "null".to_string(), json_string)
}

fn json_opt_i128(value: Option<i128>) -> String {
    value.map_or_else(|| "null".to_string(), |value| value.to_string())
}

fn json_opt_f64(value: Option<f64>) -> String {
    value.map_or_else(|| "null".to_string(), json_number)
}

fn json_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "null".to_string()
    }
}

fn json_numbers(values: &[f64]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| json_number(*value))
            .collect::<Vec<_>>()
            .join(", ")
    )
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

fn json_string_array_owned(values: &[String]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| json_string(value))
            .collect::<Vec<_>>()
            .join(", ")
    )
}
