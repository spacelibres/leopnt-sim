//! Command-line front end for the Starlink public ephemeris pipeline.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::process::ExitCode;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use starlink_downlink::ephemeris::fetch::{
    download_manifest, fetch_entries, FetchOptions, FetchReport, DEFAULT_JOBS,
};
#[cfg(not(target_arch = "wasm32"))]
use starlink_downlink::ephemeris::manifest::MANIFEST_URL;
use starlink_downlink::ephemeris::manifest::{
    duplicate_satellites, parse_manifest, unique_entries, SATELLITE_PREFIX,
};
use starlink_downlink::ephemeris::ocm::{
    parse_ocm, CovarianceEpoch, ManeuverTime, Ocm, StateVector,
};
use starlink_downlink::{Error, Result};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[String]) -> Result<()> {
    let Some(command) = args.first().map(String::as_str) else {
        print_usage();
        return Ok(());
    };
    let rest = &args[1..];
    match command {
        "version" | "-V" | "--version" => {
            println!("starlink-ephemeris {}", starlink_downlink::VERSION);
            Ok(())
        }
        "help" | "-h" | "--help" => {
            print_usage();
            Ok(())
        }
        #[cfg(not(target_arch = "wasm32"))]
        "fetch-manifest" => command_fetch_manifest(rest),
        "manifest" => command_manifest(rest),
        #[cfg(not(target_arch = "wasm32"))]
        "fetch" => command_fetch(rest),
        #[cfg(target_arch = "wasm32")]
        "fetch-manifest" | "fetch" => Err(Error::InvalidArgument {
            message: "network ephemeris retrieval requires a native build".into(),
        }),
        "parse" => command_parse(rest),
        other => Err(Error::InvalidArgument {
            message: format!("unknown command {other:?}; run `starlink-ephemeris help`"),
        }),
    }
}

#[cfg(target_arch = "wasm32")]
fn print_usage() {
    println!("starlink-ephemeris {}\nCommands: manifest, parse, version. Network retrieval requires a native build.", starlink_downlink::VERSION);
}

#[cfg(not(target_arch = "wasm32"))]
fn print_usage() {
    println!(
        "starlink-ephemeris {}\n\
         \n\
         Usage:\n\
         \x20 starlink-ephemeris fetch-manifest [--url URL] [--out FILE] [--timeout SECS]\n\
         \x20 starlink-ephemeris manifest [--manifest FILE] [--out FILE] [--limit N] [--satellite ID]\n\
         \x20 starlink-ephemeris fetch [--manifest FILE] [--out DIR] [--jobs N] [--limit N]\n\
         \x20                           [--satellite ID] [--retries N] [--timeout SECS]\n\
         \x20                           [--overwrite] [--quiet] [--dry-run] [--all]\n\
         \x20 starlink-ephemeris parse FILE [--json] [--include-states] [--include-covariance]\n\
         \x20 starlink-ephemeris version\n\
         \n\
         Defaults:\n\
         \x20 manifest  data/ephemerides/MANIFEST.txt\n\
         \x20 output    data/ephemerides/\n\
         \x20 jobs      {DEFAULT_JOBS}\n\
         \n\
         `fetch` without --satellite/--limit/--all fetches one entry by default;\n\
         use --all only when you intend to download the whole manifest.\n\
         \n\
         The fetcher extracts the `STARLINK-NNNNN` token from every manifest line\n\
         and retrieves `https://starlink.com/public-files/ephemerides/STARLINK-NNNNN.txt`.\n\
         Existing files are skipped only when they begin with `CCSDS_OCM_VERS`.\n\
         `fetch` does not interpolate or propagate the orbits; `parse` reports only\n\
         what the OCM text contains and marks derived epoch/covariance fields.",
        starlink_downlink::VERSION
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn command_fetch_manifest(args: &[String]) -> Result<()> {
    let url = optional(args, "--url").unwrap_or(MANIFEST_URL);
    let out = optional(args, "--out").unwrap_or("data/ephemerides/MANIFEST.txt");
    let timeout = parse_timeout(args)?;

    eprintln!("downloading {url}");
    let text = download_manifest(url, timeout)?;
    let entries = parse_manifest(&text)?;
    let unique = unique_entries(entries.clone());
    write_atomic(Path::new(out), text.as_bytes())?;
    println!(
        "manifest: {} entries, {} unique satellites",
        entries.len(),
        unique.len()
    );
    println!("written:  {out}");
    Ok(())
}

fn command_manifest(args: &[String]) -> Result<()> {
    let manifest_path = optional(args, "--manifest").unwrap_or("data/ephemerides/MANIFEST.txt");
    let text = fs::read_to_string(manifest_path)?;
    let entries = parse_manifest(&text)?;
    let duplicates = duplicate_satellites(&entries);
    let unique = unique_entries(entries.clone());

    println!("file:      {manifest_path}");
    println!("entries:   {}", entries.len());
    println!("unique:    {}", unique.len());
    println!("duplicates: {}", duplicates.len());
    if let Some(first) = unique.first() {
        println!("first:     {} ({})", first.satellite_id, first.line);
    }
    if let Some(last) = unique.last() {
        println!("last:      {} ({})", last.satellite_id, last.line);
    }
    for satellite in &duplicates {
        println!("duplicate: {satellite}");
    }

    if let Some(out) = optional(args, "--out") {
        let limit = optional(args, "--limit")
            .map(|text| parse_usize(text, "--limit"))
            .transpose()?
            .unwrap_or(usize::MAX);
        let satellite = optional(args, "--satellite")
            .map(normalize_satellite)
            .transpose()?;
        let mut body = String::new();
        let mut written = 0_usize;
        for entry in &unique {
            if let Some(wanted) = &satellite {
                if entry.satellite_id != *wanted {
                    continue;
                }
            }
            if written >= limit {
                break;
            }
            writeln!(body, "{}\t{}", entry.satellite_id, entry.ocm_url()).unwrap();
            written += 1;
        }
        write_atomic(Path::new(out), body.as_bytes())?;
        println!("written:   {out} ({written} entries)");
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn command_fetch(args: &[String]) -> Result<()> {
    let manifest_path = optional(args, "--manifest").unwrap_or("data/ephemerides/MANIFEST.txt");
    let out_dir = PathBuf::from(optional(args, "--out").unwrap_or("data/ephemerides"));
    let timeout = parse_timeout(args)?;

    let text = if Path::new(manifest_path).is_file() {
        fs::read_to_string(manifest_path)?
    } else {
        eprintln!("manifest {manifest_path} not found; downloading {MANIFEST_URL}");
        let text = download_manifest(MANIFEST_URL, timeout)?;
        parse_manifest(&text)?;
        write_atomic(Path::new(manifest_path), text.as_bytes())?;
        text
    };

    let entries = unique_entries(parse_manifest(&text)?);
    let satellite = optional(args, "--satellite")
        .map(normalize_satellite)
        .transpose()?;
    let all = args.iter().any(|argument| argument == "--all");
    if all && (satellite.is_some() || optional(args, "--limit").is_some()) {
        return Err(Error::InvalidArgument {
            message: "use --all alone, or use --satellite/--limit for a bounded fetch".to_string(),
        });
    }
    let limit = match optional(args, "--limit") {
        Some(text) => Some(parse_usize(text, "--limit")?),
        None if all => None,
        None => Some(1),
    };
    if !all && satellite.is_none() && optional(args, "--limit").is_none() {
        eprintln!(
            "no --satellite/--limit/--all: fetching one satellite by default; add --all for the full manifest"
        );
    }
    let options = FetchOptions {
        out_dir: out_dir.clone(),
        jobs: optional(args, "--jobs")
            .map(|text| parse_usize(text, "--jobs"))
            .transpose()?
            .unwrap_or(DEFAULT_JOBS),
        retries: optional(args, "--retries")
            .map(|text| parse_u32(text, "--retries"))
            .transpose()?
            .unwrap_or(3),
        timeout,
        limit,
        satellite: satellite.clone(),
        overwrite: args.iter().any(|argument| argument == "--overwrite"),
        quiet: args.iter().any(|argument| argument == "--quiet"),
    };

    let matching = entries
        .iter()
        .filter(|entry| {
            satellite
                .as_ref()
                .map_or(true, |wanted| entry.satellite_id == wanted.as_str())
        })
        .count();
    if let Some(wanted) = &satellite {
        if matching == 0 {
            return Err(Error::InvalidArgument {
                message: format!("{wanted} is not present in {manifest_path}"),
            });
        }
    }

    if args.iter().any(|argument| argument == "--dry-run") {
        let selected = options.limit.unwrap_or(matching).min(matching);
        println!(
            "manifest:  {manifest_path} ({} entries, {} unique)",
            entries.len(),
            entries.len()
        );
        println!("selected:  {selected} satellite(s)");
        println!("output:    {}", out_dir.display());
        println!("no files were downloaded (--dry-run)");
        return Ok(());
    }

    let report = fetch_entries(&entries, &options)?;
    print_report(&report, &out_dir);

    if !report.failures.is_empty() {
        let error_path = out_dir.join("fetch-errors.txt");
        let mut body = String::new();
        for failure in &report.failures {
            writeln!(
                body,
                "{}\t{}\t{}",
                failure.satellite_id, failure.url, failure.reason
            )
            .unwrap();
        }
        write_atomic(&error_path, body.as_bytes())?;
        println!("errors:    {}", error_path.display());
        return Err(Error::EphemerisFetch {
            url: "batch".to_string(),
            reason: format!(
                "{} of {} downloads failed; see {}",
                report.failed,
                report.requested,
                error_path.display()
            ),
        });
    }

    let stale_errors = out_dir.join("fetch-errors.txt");
    if stale_errors.is_file() {
        fs::remove_file(&stale_errors)?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn print_report(report: &FetchReport, out_dir: &Path) {
    println!("requested:  {}", report.requested);
    println!("downloaded: {}", report.downloaded);
    println!("skipped:    {}", report.skipped);
    println!("failed:     {}", report.failed);
    println!(
        "bytes:      {} ({:.2} MiB)",
        report.bytes,
        report.bytes as f64 / 1_048_576.0
    );
    println!("elapsed:    {:.2} s", report.elapsed.as_secs_f64());
    println!("output:     {}", out_dir.display());
    for failure in report.failures.iter().take(10) {
        eprintln!(
            "failed: {} {}: {}",
            failure.satellite_id, failure.url, failure.reason
        );
    }
    if report.failures.len() > 10 {
        eprintln!("... {} more failures", report.failures.len() - 10);
    }
}

fn command_parse(args: &[String]) -> Result<()> {
    let path = args
        .iter()
        .find(|argument| !argument.starts_with("--"))
        .ok_or_else(|| Error::InvalidArgument {
            message: "parse requires an OCM file path".to_string(),
        })?;
    let text = fs::read_to_string(path)?;
    let ocm = parse_ocm(&text)?;

    let json = args.iter().any(|argument| argument == "--json");
    if json {
        let include_states = args.iter().any(|argument| argument == "--include-states");
        let include_covariance = args
            .iter()
            .any(|argument| argument == "--include-covariance");
        print!(
            "{}",
            ocm_json(&ocm, path, include_states, include_covariance)
        );
    } else {
        print_summary(&ocm, path);
    }
    Ok(())
}

fn print_summary(ocm: &Ocm, path: &str) {
    println!("source:      {path}");
    println!("CCSDS OCM:   {}", ocm.version);
    println!("message id:  {}", ocm.message_id().unwrap_or("null"));
    println!(
        "object:      {} (designator {})",
        ocm.object_name().unwrap_or("null"),
        ocm.object_designator().unwrap_or("null")
    );
    println!("time system: {}", ocm.time_system().unwrap_or("null"));
    println!("epoch tzero: {}", ocm.epoch_tzero().unwrap_or("null"));
    println!(
        "validity:    {} -> {}",
        ocm.start_time().unwrap_or("null"),
        ocm.stop_time().unwrap_or("null")
    );
    if let Some(value) = ocm.comment_value("TIME_LAST_OBSERVATION_GPS_NS") {
        println!("last obs GPS ns: {value}");
    }

    println!("TRAJ sections: {}", ocm.trajectories.len());
    for (index, trajectory) in ocm.trajectories.iter().enumerate() {
        let range = match (trajectory.states.first(), trajectory.states.last()) {
            (Some(first), Some(last)) => format!("{} -> {}", first.epoch.raw, last.epoch.raw),
            _ => "no records".to_string(),
        };
        println!(
            "  [{index}] frame={} type={} states={} ({range})",
            trajectory.ref_frame.as_deref().unwrap_or("null"),
            trajectory.trajectory_type.as_deref().unwrap_or("null"),
            trajectory.states.len()
        );
    }

    println!("COV sections: {}", ocm.covariances.len());
    for (index, covariance) in ocm.covariances.iter().enumerate() {
        let matrices = covariance
            .epochs
            .iter()
            .filter(|epoch| epoch.matrix.is_some())
            .count();
        println!(
            "  [{index}] frame={} type={} ordering={} records={} matrices={matrices}",
            covariance.ref_frame.as_deref().unwrap_or("null"),
            covariance.covariance_type.as_deref().unwrap_or("null"),
            covariance.ordering.as_deref().unwrap_or("null"),
            covariance.epochs.len()
        );
    }

    println!("MAN sections: {}", ocm.maneuvers.len());
    for (index, maneuver) in ocm.maneuvers.iter().enumerate() {
        println!(
            "  [{index}] records={} frame={}",
            maneuver.records.len(),
            maneuver
                .fields
                .iter()
                .find(|field| field.key == "MAN_REF_FRAME")
                .map_or("null", |field| field.value.as_str())
        );
    }

    println!("COMMENT lines: {}", ocm.comments.len());
    println!("USER sections: {}", ocm.user_sections.len());
    let missing = missing_inputs(ocm);
    if missing.is_empty() {
        println!("missing:     none of META/TRAJ/COV/MAN");
    } else {
        println!("missing:     {}", missing.join(", "));
    }
}

fn missing_inputs(ocm: &Ocm) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if ocm.meta.is_none() {
        missing.push("META");
    } else {
        if ocm.time_system().is_none() {
            missing.push("TIME_SYSTEM");
        }
        if ocm.epoch_tzero().is_none() {
            missing.push("EPOCH_TZERO");
        }
        if ocm.start_time().is_none() {
            missing.push("START_TIME");
        }
        if ocm.stop_time().is_none() {
            missing.push("STOP_TIME");
        }
    }
    if ocm.trajectories.is_empty() {
        missing.push("TRAJ");
    }
    if ocm.covariances.is_empty() {
        missing.push("COV");
    }
    if ocm.maneuvers.is_empty() {
        missing.push("MAN");
    }
    missing
}

fn ocm_json(ocm: &Ocm, path: &str, include_states: bool, include_covariance: bool) -> String {
    let missing = missing_inputs(ocm);
    let mut out = String::new();
    writeln!(out, "{{").unwrap();
    writeln!(out, "  \"status\": \"available\",").unwrap();
    writeln!(out, "  \"provenance\": \"decoded\",").unwrap();
    writeln!(
        out,
        "  \"derived_fields\": [\"epoch.unix_ns\", \"epoch.et_seconds\", \"covariance.matrix\"],"
    )
    .unwrap();
    writeln!(out, "  \"claim\": \"decoded_ocm_message\",").unwrap();
    writeln!(
        out,
        "  \"localization\": {{\"status\": \"unavailable\", \"rank\": 0, \"identifiable_2d\": false, \"position\": null, \"uncertainty\": {{\"axes\": []}}, \"missing_inputs\": [\"receiver observation\"], \"reason\": \"the OCM contains satellite state vectors only; it is not a receiver fix\", \"provenance\": \"unavailable\"}},"
    )
    .unwrap();
    writeln!(out, "  \"source\": {},", json_string(path)).unwrap();
    writeln!(
        out,
        "  \"ccsds_ocm_version\": {},",
        json_string(&ocm.version)
    )
    .unwrap();
    writeln!(out, "  \"message_id\": {},", json_opt(ocm.message_id())).unwrap();
    writeln!(
        out,
        "  \"creation_date\": {},",
        json_opt(ocm.creation_date())
    )
    .unwrap();
    writeln!(out, "  \"originator\": {},", json_opt(ocm.originator())).unwrap();
    writeln!(out, "  \"object_name\": {},", json_opt(ocm.object_name())).unwrap();
    writeln!(
        out,
        "  \"object_designator\": {},",
        json_opt(ocm.object_designator())
    )
    .unwrap();
    writeln!(out, "  \"time_system\": {},", json_opt(ocm.time_system())).unwrap();
    writeln!(out, "  \"epoch_tzero\": {},", json_opt(ocm.epoch_tzero())).unwrap();
    writeln!(out, "  \"start_time\": {},", json_opt(ocm.start_time())).unwrap();
    writeln!(out, "  \"stop_time\": {},", json_opt(ocm.stop_time())).unwrap();
    writeln!(
        out,
        "  \"time_last_observation_gps_ns\": {},",
        json_opt(ocm.comment_value("TIME_LAST_OBSERVATION_GPS_NS"))
    )
    .unwrap();

    out.push_str("  \"comments\": [");
    for (index, comment) in ocm.comments.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write!(
            out,
            "\n    {{\"line\": {}, \"text\": {}}}",
            comment.line,
            json_string(&comment.text)
        )
        .unwrap();
    }
    if !ocm.comments.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");

    out.push_str("  \"trajectories\": [");
    for (index, trajectory) in ocm.trajectories.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("\n    {");
        write!(
            out,
            "\"center_name\": {}, \"ref_frame\": {}, \"type\": {}, \"units\": {}, ",
            json_opt(trajectory.center_name.as_deref()),
            json_opt(trajectory.ref_frame.as_deref()),
            json_opt(trajectory.trajectory_type.as_deref()),
            json_opt_strings(trajectory.units.as_deref())
        )
        .unwrap();
        write!(
            out,
            "\"state_count\": {}, \"first_epoch\": {}, \"last_epoch\": {}, ",
            trajectory.states.len(),
            json_opt(
                trajectory
                    .states
                    .first()
                    .map(|state| state.epoch.raw.as_str())
            ),
            json_opt(
                trajectory
                    .states
                    .last()
                    .map(|state| state.epoch.raw.as_str())
            )
        )
        .unwrap();
        if trajectory.trajectory_type.as_deref() != Some("CARTPV") {
            out.push_str(
                "\"position_status\": \"unavailable\", \"position_reason\": \"TRAJ_TYPE is not CARTPV\", ",
            );
        }
        if include_states {
            out.push_str("\"states\": [");
            for (state_index, state) in trajectory.states.iter().enumerate() {
                if state_index > 0 {
                    out.push(',');
                }
                out.push_str(&state_json(state));
            }
            out.push_str("], ");
        }
        if out.ends_with(", ") {
            out.truncate(out.len() - 2);
        }
        out.push('}');
    }
    if !ocm.trajectories.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");

    out.push_str("  \"covariances\": [");
    for (index, covariance) in ocm.covariances.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let matrices = covariance
            .epochs
            .iter()
            .filter(|epoch| epoch.matrix.is_some())
            .count();
        out.push_str("\n    {");
        write!(
            out,
            "\"ref_frame\": {}, \"type\": {}, \"ordering\": {}, \"units\": {}, ",
            json_opt(covariance.ref_frame.as_deref()),
            json_opt(covariance.covariance_type.as_deref()),
            json_opt(covariance.ordering.as_deref()),
            json_opt_strings(covariance.units.as_deref())
        )
        .unwrap();
        write!(
            out,
            "\"epoch_count\": {}, \"matrix_available\": {matrices}, ",
            covariance.epochs.len()
        )
        .unwrap();
        if include_covariance {
            out.push_str("\"epochs\": [");
            for (epoch_index, epoch) in covariance.epochs.iter().enumerate() {
                if epoch_index > 0 {
                    out.push(',');
                }
                out.push_str(&covariance_epoch_json(epoch));
            }
            out.push_str("], ");
        }
        if out.ends_with(", ") {
            out.truncate(out.len() - 2);
        }
        out.push('}');
    }
    if !ocm.covariances.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");

    out.push_str("  \"maneuvers\": [");
    for (index, maneuver) in ocm.maneuvers.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write!(
            out,
            "\n    {{\"record_count\": {}, \"records\": [",
            maneuver.records.len()
        )
        .unwrap();
        for (record_index, record) in maneuver.records.iter().enumerate() {
            if record_index > 0 {
                out.push(',');
            }
            let time = match &record.time {
                ManeuverTime::Utc(epoch) => format!(
                    "{{\"kind\": \"utc\", \"utc\": {}, \"unix_ns\": {}, \"et_seconds\": {}}}",
                    json_string(&epoch.raw),
                    json_opt_i128(epoch.unix_ns),
                    json_opt_f64(epoch.et_seconds)
                ),
                ManeuverTime::RelativeSeconds(value) => format!(
                    "{{\"kind\": \"relative_seconds\", \"seconds\": {}}}",
                    json_number(*value)
                ),
                ManeuverTime::Unparsed(token) => format!(
                    "{{\"kind\": \"unparsed\", \"token\": {}}}",
                    json_string(token)
                ),
            };
            write!(
                out,
                "{{\"time\": {time}, \"values\": {}}}",
                json_numbers(&record.values)
            )
            .unwrap();
        }
        out.push_str("]}");
    }
    if !ocm.maneuvers.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");

    out.push_str("  \"user_sections\": [");
    for (index, section) in ocm.user_sections.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write!(
            out,
            "\n    {{\"name\": {}, \"line_count\": {}}}",
            json_string(&section.name),
            section.lines.len()
        )
        .unwrap();
    }
    if !ocm.user_sections.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("],\n");

    writeln!(
        out,
        "  \"missing_inputs\": [{}],",
        missing
            .iter()
            .map(|item| json_string(item))
            .collect::<Vec<_>>()
            .join(", ")
    )
    .unwrap();
    writeln!(
        out,
        "  \"reason\": \"parsed verbatim from the OCM text; no interpolation, propagation, or frame rotation was performed\""
    )
    .unwrap();
    out.push_str("}\n");
    out
}

fn state_json(state: &StateVector) -> String {
    let mut out = String::new();
    out.push_str("{\"epoch\": ");
    out.push_str(&json_string(&state.epoch.raw));
    write!(
        out,
        ", \"provenance\": \"decoded\", \"unix_ns\": {}, \"et_seconds\": {}, ",
        json_opt_i128(state.epoch.unix_ns),
        json_opt_f64(state.epoch.et_seconds)
    )
    .unwrap();
    match (state.position_km, state.velocity_km_s) {
        (Some(position), Some(velocity)) => {
            write!(
                out,
                "\"position_status\": \"available\", \"position_km\": {}, \"velocity_km_s\": {}, ",
                json_numbers(&position),
                json_numbers(&velocity)
            )
            .unwrap();
        }
        _ => {
            out.push_str(
                "\"position_status\": \"unavailable\", \"position_km\": null, \"velocity_km_s\": null, \"position_reason\": \"TRAJ_TYPE is not CARTPV\", ",
            );
        }
    }
    write!(out, "\"values\": {}}}", json_numbers(&state.values)).unwrap();
    out
}

fn covariance_epoch_json(epoch: &CovarianceEpoch) -> String {
    let mut out = String::new();
    out.push_str("{\"epoch\": ");
    out.push_str(&json_string(&epoch.epoch.raw));
    write!(
        out,
        ", \"provenance\": \"derived\", \"unix_ns\": {}, \"et_seconds\": {}, ",
        json_opt_i128(epoch.epoch.unix_ns),
        json_opt_f64(epoch.epoch.et_seconds)
    )
    .unwrap();
    match &epoch.matrix {
        Some(matrix) => {
            out.push_str("\"matrix_status\": \"available\", \"matrix\": [");
            for (row_index, row) in matrix.iter().enumerate() {
                if row_index > 0 {
                    out.push(',');
                }
                out.push_str(&json_numbers(row));
            }
            out.push_str("], ");
        }
        None => {
            out.push_str(
                "\"matrix_status\": \"unavailable\", \"matrix\": null, \"matrix_reason\": \"COV_TYPE is not CARTPV or COV_ORDERING is missing or unsupported\", ",
            );
        }
    }
    write!(out, "\"values\": {}}}", json_numbers(&epoch.values)).unwrap();
    out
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

fn json_opt_strings(values: Option<&[String]>) -> String {
    match values {
        Some(values) => json_string_array(values),
        None => "null".to_string(),
    }
}

fn json_string_array(values: &[String]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| json_string(value))
            .collect::<Vec<_>>()
            .join(", ")
    )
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

fn json_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "null".to_string()
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_timeout(args: &[String]) -> Result<Duration> {
    let seconds = optional(args, "--timeout")
        .map(|text| parse_u64(text, "--timeout"))
        .transpose()?
        .unwrap_or(120);
    if seconds == 0 {
        return Err(Error::InvalidArgument {
            message: "--timeout must be greater than zero".to_string(),
        });
    }
    Ok(Duration::from_secs(seconds))
}

fn normalize_satellite(text: &str) -> Result<String> {
    let text = text.trim();
    let identifier = if text.starts_with(SATELLITE_PREFIX) {
        text.to_string()
    } else {
        format!("{SATELLITE_PREFIX}{text}")
    };
    let digits = &identifier[SATELLITE_PREFIX.len()..];
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::InvalidArgument {
            message: format!(
                "--satellite expects {SATELLITE_PREFIX}NNNNN (or NNNNN), got {text:?}"
            ),
        });
    }
    Ok(identifier)
}

fn optional<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|argument| argument == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

fn parse_usize(text: &str, name: &str) -> Result<usize> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects an unsigned integer, got {text:?}"),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_u32(text: &str, name: &str) -> Result<u32> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects an unsigned integer, got {text:?}"),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_u64(text: &str, name: &str) -> Result<u64> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects an unsigned integer, got {text:?}"),
    })
}
