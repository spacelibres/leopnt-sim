//! Command-line front end for the unpacking layers.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use starlink_downlink::allocation::{build_working_map, MapInputs, RegionKind};
use starlink_downlink::complex::Complex32;
use starlink_downlink::dataset::Dataset;
use starlink_downlink::grid::{self, Resource};
use starlink_downlink::header::PduHeader;
use starlink_downlink::pn::Pn15;
use starlink_downlink::{validation, Error, Result};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = dispatch(&args);
    match result {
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
            println!("starlink-unpack {}", starlink_downlink::VERSION);
            Ok(())
        }
        "help" | "-h" | "--help" => {
            print_usage();
            Ok(())
        }
        "validate" => command_validate(rest),
        "header" => command_header(rest),
        "pn" => command_pn(rest),
        "map" => command_map(rest),
        other => Err(Error::InvalidArgument {
            message: format!("unknown command {other:?}; run `starlink-unpack help`"),
        }),
    }
}

fn print_usage() {
    println!(
        "starlink-unpack {}\n\
         \n\
         Usage:\n\
         \x20 starlink-unpack validate [DATA_DIR]\n\
         \x20 starlink-unpack header [--blocks N] --words 0x...;0x...\n\
         \x20 starlink-unpack pn --slot S --carrier K\n\
         \x20 starlink-unpack map [--data-dir DIR] --frame LABEL\n\
         \x20 starlink-unpack version\n\
         \n\
         DATA_DIR defaults to `data`.",
        starlink_downlink::VERSION
    );
}

fn command_validate(args: &[String]) -> Result<()> {
    let dir = args
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data"));
    let report = validation::validate_dataset_dir(&dir)?;
    println!("data directory: {}", dir.display());
    println!("headers:        {}", report.headers);
    println!("frames:         {}", report.frames);
    println!("MCS pairs:      {}", report.mcs_pairs);
    println!("coding blocks:  {}", report.coding_blocks);
    println!("code5 words:    {}", report.code5_words);
    println!("complete maps:  {}", report.modelled_maps);
    if report.conditional_only_frames.is_empty() {
        println!("conditional-only frames: none");
    } else {
        println!(
            "conditional-only frames: {}",
            report.conditional_only_frames.join(", ")
        );
    }
    println!("validation: OK");
    Ok(())
}

fn command_header(args: &[String]) -> Result<()> {
    let words = bits_words(require(args, "--words")?)?;
    let blocks = match optional(args, "--blocks") {
        Some(value) => parse_usize(value, "--blocks")?,
        None => words.len(),
    };
    let header = PduHeader::from_words(&words)?;
    if header.blocks != blocks {
        return Err(Error::InvalidArgument {
            message: format!(
                "--blocks {blocks} disagrees with {} decoded words",
                words.len()
            ),
        });
    }

    println!("blocks:        {}", header.blocks);
    println!("prefix:        0x{:04X}", header.prefix);
    println!(
        "CRC:           computed 0x{:02X}, observed 0x{:02X}",
        header.crc_computed, header.crc_observed
    );
    println!("MCS pairs (D): {}", header.entries.len());
    println!("padding bits:  {}", header.padding_bits);
    for (index, entry) in header.entries.iter().enumerate() {
        let raw: String = entry.raw.iter().map(|bit| char::from(b'0' + bit)).collect();
        println!(
            "  #{index}: raw={raw} index7={} unresolved={} index8={} quantity={}",
            entry.index_7bit, entry.unresolved_bit, entry.index_8bit, entry.quantity
        );
    }
    Ok(())
}

fn command_pn(args: &[String]) -> Result<()> {
    let slot = parse_u16(require(args, "--slot")?, "--slot")?;
    let carrier = parse_i16(require(args, "--carrier")?, "--carrier")?;
    let resource = grid::pn_index(slot, carrier)?;
    let pn = Pn15::new();
    let (h, l) = pn.components(resource);
    let quarter = pn.phase_quarter(resource);
    let reference = Complex32::from_quarter_turns(quarter);

    println!("slot:          {slot}");
    println!("carrier:       {carrier}");
    println!("a(k):          {}", grid::carrier_ordinal(carrier)?);
    println!("d(s,k):        {resource}");
    println!("h, l:          {h}, {l}");
    println!("rho:           {quarter}");
    println!("reference:     {:.1}{:+.1}j", reference.re, reference.im);
    Ok(())
}

fn command_map(args: &[String]) -> Result<()> {
    let dir = match optional(args, "--data-dir") {
        Some(value) => PathBuf::from(value),
        None => PathBuf::from("data"),
    };
    let label = require(args, "--frame")?;
    let dataset = Dataset::load_dir(&dir)?;
    let frame = dataset.frame(label).ok_or_else(|| Error::UnknownFrame {
        frame: label.to_string(),
    })?;
    let header1 = dataset
        .header(frame.source_record_id, 1)
        .ok_or_else(|| Error::UnknownFrame {
            frame: label.to_string(),
        })?;
    let header2 = dataset
        .header(frame.source_record_id, 2)
        .ok_or_else(|| Error::UnknownFrame {
            frame: label.to_string(),
        })?;
    let decoded1 = PduHeader::from_words(&header1.words)?;
    let decoded2 = PduHeader::from_words(&header2.words)?;
    let map = build_working_map(&MapInputs {
        header1: &decoded1,
        header2: &decoded2,
        pdu1: frame.pdu1,
        code5: frame.code5,
        pdu2: frame.pdu2,
    })?;

    println!(
        "{} (record {}, TOA {:.3} ms), {} regions, {} symbols",
        frame.label,
        frame.source_record_id,
        frame.toa_ms,
        map.regions.len(),
        map.total_symbols()
    );
    println!(
        "{:<3} {:<18} {:<16} {:<16} {:>9}",
        "#", "region", "start (s,q,k)", "end (s,q,k)", "symbols"
    );
    for (index, region) in map.regions.iter().enumerate() {
        println!(
            "{:<3} {:<18} {:<16} {:<16} {:>9}",
            index + 1,
            region_label(&region.kind),
            format_resource(region.range.start),
            format_resource(region.range.end),
            region.range.symbols
        );
    }
    Ok(())
}

fn region_label(kind: &RegionKind) -> String {
    match kind {
        RegionKind::Pdu1 { blocks } => format!("PDU1 ({blocks} blocks)"),
        RegionKind::Code5 { words } => format!("Code5 ({words} words)"),
        RegionKind::Pdu2 { blocks } => format!("PDU2 ({blocks} blocks)"),
        RegionKind::Mcs { index, quantity } => format!("MCS {index} x{quantity}"),
        RegionKind::BinarySuffix => "binary suffix".to_string(),
    }
}

fn format_resource(resource: Resource) -> String {
    format!("({}, {}, {})", resource.slot, resource.q, resource.carrier)
}

fn require<'a>(args: &'a [String], name: &str) -> Result<&'a str> {
    optional(args, name).ok_or_else(|| Error::InvalidArgument {
        message: format!("missing required option {name}"),
    })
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

fn parse_u16(text: &str, name: &str) -> Result<u16> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects an unsigned integer, got {text:?}"),
    })
}

fn parse_i16(text: &str, name: &str) -> Result<i16> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects a signed integer, got {text:?}"),
    })
}

fn bits_words(text: &str) -> Result<Vec<u32>> {
    starlink_downlink::bits::parse_hex_words(text)
}
