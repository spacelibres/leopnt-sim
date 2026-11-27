//! Command-line front end for the unpacking layers.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use starlink_downlink::allocation::{build_working_map, MapInputs, RegionKind};
use starlink_downlink::bits;
use starlink_downlink::code5::{fec, fields, ByteOrder, DecodeConfig};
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
        "code5" => command_code5(rest),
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
         \x20 starlink-unpack code5 structure\n\
         \x20 starlink-unpack code5 encode --hex SYSTEM_HEX\n\
         \x20 starlink-unpack code5 syndrome --hex CODEWORD_HEX\n\
         \x20 starlink-unpack code5 decode --bits 0101...|--llr FILE\n\
         \x20 starlink-unpack code5 fields --hex SYSTEM_HEX [--order big|little]\n\
         \x20 starlink-unpack code5 crc --hex BYTES_HEX [--init 0x...]\n\
         \x20 starlink-unpack version\n\
         \n\
         DATA_DIR defaults to `data`.\n\
         Code 5 uses 1024-bit system blocks (128 bytes, 256 hex chars).",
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

fn command_code5(args: &[String]) -> Result<()> {
    let Some(subcommand) = args.first().map(String::as_str) else {
        return Err(Error::InvalidArgument {
            message: "code5 needs a subcommand: structure, encode, syndrome, decode, fields, crc"
                .to_string(),
        });
    };
    let rest = &args[1..];
    match subcommand {
        "structure" => code5_structure(),
        "encode" => code5_encode(rest),
        "syndrome" => code5_syndrome(rest),
        "decode" => code5_decode(rest),
        "fields" => code5_fields(rest),
        "crc" => code5_crc(rest),
        other => Err(Error::InvalidArgument {
            message: format!("unknown code5 subcommand {other:?}"),
        }),
    }
}

fn code5_structure() -> Result<()> {
    let code = fec::default_code();
    let histogram = code.column_weight_histogram();
    let row_weight = code.h_rows().first().map_or(0, |row| row.weight());
    println!("Code 5 QC-LDPC (Figure 12a)");
    println!("N={} K={} Z={}", fec::N, fec::K, fec::Z);
    println!(
        "base matrix: {} rows x {} blocks",
        fec::BASE_ROWS,
        fec::BASE_COLS
    );
    println!("H rank:       {} / {}", code.h_rank(), fec::CHECK_NODES);
    println!("Hp rank:      {}", code.hp_rank());
    println!("row weight:   {row_weight}");
    println!(
        "column weights: 2x{} 3x{} 4x{}",
        histogram[2], histogram[3], histogram[4]
    );
    println!("edges:        {}", fec::CHECK_NODES * 6);
    Ok(())
}

fn code5_encode(args: &[String]) -> Result<()> {
    let bytes = system_bytes(args)?;
    let systematic = bits::bytes_to_bits_msb(&bytes);
    let code = fec::default_code();
    let codeword = code.encode_systematic(&systematic)?;
    let codeword_bytes = bits::bits_to_bytes_msb(&codeword)?;
    println!("system:   {}", bits::format_hex_bytes(&bytes));
    println!("codeword: {}", bits::format_hex_bytes(&codeword_bytes));
    println!("syndrome: {}", code.syndrome_weight(&codeword)?);
    Ok(())
}

fn code5_syndrome(args: &[String]) -> Result<()> {
    let bytes = bits::parse_hex_bytes(require(args, "--hex")?)?;
    if bytes.len() * 8 != fec::N {
        return Err(Error::InvalidArgument {
            message: format!(
                "--hex must carry {} bytes ({} bits), found {}",
                fec::N / 8,
                fec::N,
                bytes.len()
            ),
        });
    }
    let codeword = bits::bytes_to_bits_msb(&bytes);
    let weight = fec::default_code().syndrome_weight(&codeword)?;
    println!("checks:   {}", fec::CHECK_NODES);
    println!("failed:   {weight}");
    println!(
        "status:   {}",
        if weight == 0 {
            "valid codeword"
        } else {
            "INVALID"
        }
    );
    Ok(())
}

fn code5_decode(args: &[String]) -> Result<()> {
    let llr = if let Some(text) = optional(args, "--bits") {
        let magnitude = optional(args, "--magnitude")
            .map(|value| parse_f32(value, "--magnitude"))
            .transpose()?
            .unwrap_or(1.0);
        hard_bits_to_llr(text, magnitude)?
    } else if let Some(path) = optional(args, "--llr") {
        read_llr_file(path)?
    } else {
        return Err(Error::InvalidArgument {
            message: "code5 decode needs --bits or --llr".to_string(),
        });
    };

    let iterations = optional(args, "--iterations")
        .map(|value| parse_usize(value, "--iterations"))
        .transpose()?
        .unwrap_or(fec::DEFAULT_ITERATIONS);
    let eta = optional(args, "--eta")
        .map(|value| parse_f32(value, "--eta"))
        .transpose()?
        .unwrap_or(fec::DEFAULT_ETA);
    let config = DecodeConfig {
        max_iterations: iterations,
        eta,
    };

    let code = fec::default_code();
    let result = code.decode_llr(&llr, config)?;
    let system = bits::bits_to_bytes_msb(&result.bits[..fec::K])?;
    println!("iterations: {}", result.iterations);
    println!("converged:  {}", result.converged);
    println!("syndrome:   {}", result.syndrome_weight);
    println!("system:     {}", bits::format_hex_bytes(&system));
    if args.iter().any(|argument| argument == "--full") {
        let codeword = bits::bits_to_bytes_msb(&result.bits)?;
        println!("codeword:   {}", bits::format_hex_bytes(&codeword));
    }
    Ok(())
}

fn code5_fields(args: &[String]) -> Result<()> {
    let bytes = system_bytes(args)?;
    let order = match optional(args, "--order").unwrap_or("big") {
        "big" => ByteOrder::Big,
        "little" => ByteOrder::Little,
        other => {
            return Err(Error::InvalidArgument {
                message: format!("--order expects `big` or `little`, got {other:?}"),
            })
        }
    };
    let block = fields::SystemBlock::from_bytes(&bytes)?;
    let state = block.orbital_state(order)?;
    let time = block.gps_time()?;
    println!(
        "position: x={:.6} y={:.6} z={:.6} m",
        state.position[0], state.position[1], state.position[2]
    );
    println!(
        "velocity: x={:.6} y={:.6} z={:.6} m/s",
        state.velocity[0], state.velocity[1], state.velocity[2]
    );
    println!(
        "GPS:      seconds={} nanoseconds={} raw=0x{:016X}",
        time.seconds, time.nanoseconds, time.raw
    );
    println!("valid:    {}", time.is_valid());
    Ok(())
}

fn code5_crc(args: &[String]) -> Result<()> {
    let bytes = bits::parse_hex_bytes(require(args, "--hex")?)?;
    let init = optional(args, "--init")
        .map(|value| parse_hex_u32(value, "--init"))
        .transpose()?
        .unwrap_or(0);
    let crc = fields::crc24_reflected(&bytes, init);
    println!("bytes: {}", bytes.len());
    println!("init:  0x{init:06X}");
    println!("crc24: 0x{crc:06X}");
    Ok(())
}

fn system_bytes(args: &[String]) -> Result<Vec<u8>> {
    let bytes = bits::parse_hex_bytes(require(args, "--hex")?)?;
    if bytes.len() != fields::SYSTEM_BYTES {
        return Err(Error::InvalidArgument {
            message: format!(
                "--hex must carry {} system bytes, found {}",
                fields::SYSTEM_BYTES,
                bytes.len()
            ),
        });
    }
    Ok(bytes)
}

fn hard_bits_to_llr(text: &str, magnitude: f32) -> Result<Vec<f32>> {
    let compact: String = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    if compact.len() != fec::N {
        return Err(Error::InvalidArgument {
            message: format!("--bits expects {} symbols, found {}", fec::N, compact.len()),
        });
    }
    compact
        .chars()
        .map(|ch| match ch {
            '0' => Ok(magnitude),
            '1' => Ok(-magnitude),
            '?' => Ok(0.0),
            other => Err(Error::InvalidArgument {
                message: format!("--bits expects 0, 1, or ?, found {other:?}"),
            }),
        })
        .collect()
}

fn read_llr_file(path: &str) -> Result<Vec<f32>> {
    let text = fs::read_to_string(path)?;
    let values: Vec<f32> = text
        .split_whitespace()
        .map(|value| parse_f32(value, "--llr"))
        .collect::<Result<_>>()?;
    if values.len() != fec::N {
        return Err(Error::InvalidArgument {
            message: format!("--llr expects {} values, found {}", fec::N, values.len()),
        });
    }
    Ok(values)
}

fn parse_f32(text: &str, name: &str) -> Result<f32> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects a number, got {text:?}"),
    })
}

fn parse_hex_u32(text: &str, name: &str) -> Result<u32> {
    let digits = text
        .trim()
        .strip_prefix("0x")
        .or_else(|| text.trim().strip_prefix("0X"))
        .unwrap_or(text.trim());
    u32::from_str_radix(digits, 16).map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects a hexadecimal integer, got {text:?}"),
    })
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
