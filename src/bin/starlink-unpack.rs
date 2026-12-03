//! Command-line front end for the unpacking layers.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use starlink_downlink::allocation::{build_working_map, MapInputs, RegionKind};
use starlink_downlink::bits;
use starlink_downlink::code5::{fec, fields, record, ByteOrder, DecodeConfig};
use starlink_downlink::complex::Complex32;
use starlink_downlink::dataset::Dataset;
use starlink_downlink::grid::{self, Resource};
use starlink_downlink::header::PduHeader;
use starlink_downlink::pn::Pn15;
use starlink_downlink::receiver::capture::{CaptureOptions, CaptureReport};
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
        "capture250" => command_capture250(rest),
        #[cfg(not(target_arch = "wasm32"))]
        "track-paced250" => {
            let mut path = None;
            let mut wait = None;
            let mut skip_expired = false;
            let mut audit_packets = false;
            let argument_error = || Error::InvalidArgument {
                message: "track-paced250 requires --sigmf FILE [--wait-ms N] [--skip-expired] [--audit-packets]".into(),
            };
            let mut args = rest.iter().map(String::as_str);
            while let Some(arg) = args.next() {
                match arg {
                    "--sigmf" if path.is_none() => {
                        path = Some(args.next().ok_or_else(argument_error)?);
                    }
                    "--wait-ms" if wait.is_none() => {
                        let value = args.next().ok_or_else(argument_error)?;
                        wait = Some(value.parse::<u64>().map_err(|_| Error::InvalidNumber {
                            field: "wait-ms", value: value.to_owned(),
                        })?);
                    }
                    "--skip-expired" if !skip_expired => skip_expired = true,
                    "--audit-packets" if !audit_packets => audit_packets = true,
                    _ => return Err(argument_error()),
                }
            }
            let path = path.ok_or_else(argument_error)?;
            let wait = wait.unwrap_or(60);
            let input = starlink_downlink::iq::sigmf::Recording::open(std::path::Path::new(path))?;
            let output = std::io::stdout().lock();
            if audit_packets {
                input.track_paced_file_with_packet_audit(output, wait, skip_expired)
            } else if skip_expired {
                input.track_paced_file_skipping_expired(output, wait)
            } else {
                input.track_paced_file(output, wait)
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        "stream250" => {
            let mut path = None;
            let mut stdin = false;
            let mut fixed = false;
            let mut args = rest.iter().map(String::as_str);
            while let Some(arg) = args.next() {
                match arg {
                    "--fixed-dwells" if !fixed => fixed = true,
                    "--sigmf" if path.is_none() => path = args.next(),
                    "--iq" if !stdin && args.next() == Some("-") => stdin = true,
                    _ => {
                        return Err(Error::InvalidArgument {
                            message: "stream250 requires --sigmf FILE [--iq -] [--fixed-dwells]"
                                .into(),
                        })
                    }
                }
            }
            let path = path.ok_or_else(|| Error::InvalidArgument {
                message: "missing --sigmf FILE".into(),
            })?;
            let recording =
                starlink_downlink::iq::sigmf::Recording::open(std::path::Path::new(path))?;
            let output = std::io::stdout().lock();
            match (stdin, fixed) {
                (true, true) => recording.receive_fixed_dwells(std::io::stdin().lock(), output),
                (false, true) => recording.receive_fixed_file(output),
                (true, false) => recording.receive(std::io::stdin().lock(), output),
                (false, false) => recording.receive_file(output),
            }
        }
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
         \x20 starlink-unpack stream250 --sigmf FILE [--iq -] [--fixed-dwells]\n\
         \x20 starlink-unpack track-paced250 --sigmf FILE [--wait-ms N] [--skip-expired] [--audit-packets]\n\
         \x20 starlink-unpack header [--blocks N] --words 0x...;0x...\n\
         \x20 starlink-unpack pn --slot S --carrier K\n\
         \x20 starlink-unpack map [--data-dir DIR] --frame LABEL\n\
         \x20 starlink-unpack code5 structure\n\
         \x20 starlink-unpack code5 encode --hex SYSTEM_HEX\n\
         \x20 starlink-unpack code5 syndrome --hex CODEWORD_HEX\n\
         \x20 starlink-unpack code5 decode --bits 0101...|--llr FILE\n\
         \x20 starlink-unpack code5 fields --hex RECORD_PAYLOAD_HEX [--order big|little]\n\
         \x20 starlink-unpack code5 record --hex CODEWORD_HEX|--systematic-hex SYSTEM_HEX\n\
         \x20 starlink-unpack code5 descramble --hex CODEWORD_HEX\n\
         \x20 starlink-unpack code5 crc --hex DIRECTORY_PREFIX_HEX\n\
         \x20 starlink-unpack capture250 [--iq FILE] [--json FILE] [--report FILE] [--summary-json FILE] [--max-candidates N] [--pss-threshold F] [--carrier-hz HZ] [--no-tracking] [--quiet]\n\
         \x20 starlink-unpack version\n\
         \n\
         DATA_DIR defaults to `data`.\n\
         `capture250` uses only the 250 MS/s IQ file and writes a JSON/Markdown report.\n\
         Code 5 uses 1024-bit system blocks (128 bytes, 256 hex chars).\n\
         `code5 record` accepts N complete 2048-bit codewords (512 hex each).",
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
    println!("reference:     {}{:+}j", reference.re, reference.im);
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
        "{} (record {}, TOA {} ms), {} regions, {} symbols",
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
        "record" => code5_record(rest),
        "descramble" => code5_descramble(rest),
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
        "position: x={} y={} z={} m",
        state.position[0], state.position[1], state.position[2]
    );
    println!(
        "velocity: x={} y={} z={} m/s",
        state.velocity[0], state.velocity[1], state.velocity[2]
    );
    println!(
        "GPS:      seconds={} nanoseconds={} raw=0x{:016X}",
        time.seconds, time.nanoseconds, time.raw
    );
    println!("valid:    {}", time.is_valid());
    Ok(())
}

fn code5_record(args: &[String]) -> Result<()> {
    let parsed = if let Some(text) = optional(args, "--systematic-hex") {
        let data = bits::parse_hex_bytes(text)?;
        if data.is_empty() || data.len() % record::WORD_BYTES != 0 {
            return Err(Error::InvalidArgument {
                message: format!(
                    "--systematic-hex expects a multiple of {} bytes",
                    record::WORD_BYTES
                ),
            });
        }
        record::Code5Record::from_system_bytes(&data, data.len() / record::WORD_BYTES)?
    } else if let Some(text) = optional(args, "--hex") {
        let data = bits::parse_hex_bytes(text)?;
        let codeword_bytes = fec::N / 8;
        if data.is_empty() || data.len() % codeword_bytes != 0 {
            return Err(Error::InvalidArgument {
                message: format!(
                    "--hex expects complete {}-byte Code 5 codewords",
                    codeword_bytes
                ),
            });
        }
        let codewords: Vec<Vec<u8>> = data
            .chunks_exact(codeword_bytes)
            .map(bits::bytes_to_bits_msb)
            .collect();
        record::Code5Record::from_codewords(&codewords)?
    } else {
        return Err(Error::InvalidArgument {
            message: "code5 record needs --hex or --systematic-hex".to_string(),
        });
    };
    print_record(&parsed);
    Ok(())
}

fn print_record(parsed: &record::Code5Record) {
    println!(
        "directory: L={} records={:?} starts={:?} padding={} total={} crc={}",
        parsed.directory.length,
        parsed.directory.record_lengths,
        parsed.directory.record_starts,
        parsed.directory.padding_bytes,
        parsed.directory.total_bytes,
        if parsed.crc_ok { "pass" } else { "FAIL" }
    );
    println!(
        "capacity: {}  padding_zero: {:?}  span: {}",
        parsed.capacity, parsed.padding_zero, parsed.span
    );
    println!(
        "first structure: prefix={} anchor={} full={} reverse_tag={} next_record={} offset={}",
        parsed.first.prefix,
        parsed.first.anchor,
        parsed.first.full_match,
        parsed.first.reverse_tag_variant,
        parsed.first.next_record_match,
        parsed.first.record_offset
    );
    if !parsed.first.rows.is_empty() {
        let ids: Vec<String> = parsed
            .first
            .rows
            .iter()
            .map(|row| {
                format!(
                    "{:02x}{:02x}:{:04x}@{}",
                    row.tag[0], row.tag[1], row.id, row.ordinal
                )
            })
            .collect();
        println!("first rows: {}", ids.join(" "));
    }
    println!(
        "state: pos=({}, {}, {}) m vel=({}, {}, {}) m/s",
        parsed.orbital_state.position[0],
        parsed.orbital_state.position[1],
        parsed.orbital_state.position[2],
        parsed.orbital_state.velocity[0],
        parsed.orbital_state.velocity[1],
        parsed.orbital_state.velocity[2]
    );
    let satellite = parsed.satellite_geodetic();
    println!(
        "satellite WGS84: lat={} deg lon={} deg height={} m radius={} m",
        satellite.latitude_deg,
        satellite.longitude_deg,
        satellite.height_m,
        parsed.satellite_geocentric_radius_m()
    );
    match parsed.ground_geodetic() {
        Some(ground) => println!(
            "H3 ground vector: ECEF=({}, {}, {}) m lat={} deg lon={} deg height={} m residual={}",
            parsed.ground_vector.unwrap()[0],
            parsed.ground_vector.unwrap()[1],
            parsed.ground_vector.unwrap()[2],
            ground.latitude_deg,
            ground.longitude_deg,
            ground.height_m,
            starlink_downlink::geodesy::ellipsoid_residual(parsed.ground_vector.unwrap())
        ),
        None => println!("H3 ground vector: unavailable"),
    }
    println!(
        "GPS: seconds={} nanoseconds={} valid={}",
        parsed.gps.seconds,
        parsed.gps.nanoseconds,
        parsed.gps.is_valid()
    );
    println!(
        "counter: {} (14-bit {})  fleet: {}",
        parsed.counter, parsed.counter_14bit, parsed.fleet_number
    );
    if let Some(entries) = &parsed.second {
        let hex: Vec<String> = entries
            .iter()
            .map(|entry| bits::format_hex_bytes(entry))
            .collect();
        println!(
            "second record: {} entries [{}]",
            entries.len(),
            hex.join(", ")
        );
    } else {
        println!("second record: unavailable");
    }
    let later: Vec<String> = parsed
        .later
        .iter()
        .map(|entry| match entry {
            record::LaterRecord::Type01 { counter } => format!("type01 counter={counter}"),
            record::LaterRecord::Type03 { counter } => format!("type03 counter={counter}"),
            record::LaterRecord::Type02 { field } => format!("type02 field=0x{field:08X}"),
            record::LaterRecord::Other { tag } => format!("type{tag:02x}"),
        })
        .collect();
    println!("later records: {}", later.join("; "));
    if let Some(timing) = parsed.timing {
        println!(
            "timing: raw=0x{:04X} countdown={} groups={} other=0x{:04X}",
            timing.raw, timing.countdown, timing.groups, timing.other_bits
        );
    }
    println!(
        "selector65: {:?}  optional_ids: {:?}  record_bit_963: {:?}",
        parsed.selector_65, parsed.optional_ids, parsed.record_bit_963
    );
    println!(
        "tail_slots: {}  zero_tail: {:?}",
        parsed
            .tail_slots
            .map(|slots| bits::format_hex_bytes(&slots))
            .unwrap_or_else(|| "none".to_string()),
        parsed.zero_tail
    );
}

fn code5_descramble(args: &[String]) -> Result<()> {
    let data = bits::parse_hex_bytes(require(args, "--hex")?)?;
    if data.len() != fec::N / 8 {
        return Err(Error::InvalidArgument {
            message: format!("--hex expects one {}-byte codeword", fec::N / 8),
        });
    }
    let bits = bits::bytes_to_bits_msb(&data);
    let pn = starlink_downlink::pn::Pn15::new();
    let systems = record::descramble_codeword(&bits, &pn)?;
    println!("system: {}", bits::format_hex_bytes(&systems));
    Ok(())
}

fn code5_crc(args: &[String]) -> Result<()> {
    let bytes = bits::parse_hex_bytes(require(args, "--hex")?)?;
    let crc = record::directory_crc24(&bytes);
    println!("bytes: {}", bytes.len());
    println!("crc24: {}", bits::format_hex_bytes(&crc));
    Ok(())
}

fn system_bytes(args: &[String]) -> Result<Vec<u8>> {
    let bytes = bits::parse_hex_bytes(require(args, "--hex")?)?;
    if bytes.len() != fields::SYSTEM_BYTES {
        return Err(Error::InvalidArgument {
            message: format!(
                "--hex must carry {} record-payload bytes, found {}",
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

fn parse_f64(text: &str, name: &str) -> Result<f64> {
    text.parse().map_err(|_| Error::InvalidArgument {
        message: format!("{name} expects a number, got {text:?}"),
    })
}

fn command_capture250(args: &[String]) -> Result<()> {
    let mut path = "data/Starlink_Downlink_IQ_250MSps.bin";
    let mut options = CaptureOptions {
        verbose: true,
        ..Default::default()
    };
    let (mut json_path, mut report_path, mut summary_path) = (None, None, None);
    let mut args = args.iter().map(String::as_str);
    while let Some(option) = args.next() {
        let mut value = || {
            args.next()
                .filter(|v| !v.starts_with("--"))
                .ok_or_else(|| Error::InvalidArgument {
                    message: format!("{option} requires a value"),
                })
        };
        match option {
            "--iq" => path = value()?,
            "--json" => json_path = Some(value()?),
            "--report" => report_path = Some(value()?),
            "--summary-json" => summary_path = Some(value()?),
            "--quiet" => options.verbose = false,
            "--no-tracking" => options.no_tracking = true,
            "--max-candidates" => options.max_candidates = Some(parse_usize(value()?, option)?),
            "--pss-threshold" => {
                options.pss_threshold = parse_f64(value()?, option)?;
                if !(0.0..=1.0).contains(&options.pss_threshold) {
                    return Err(Error::InvalidArgument {
                        message: format!("{option} must be in [0, 1]"),
                    });
                }
            }
            "--carrier-hz" => {
                let hz = parse_f64(value()?, option)?;
                if !hz.is_finite() || hz <= 0.0 {
                    return Err(Error::InvalidArgument {
                        message: format!("{option} must be finite and positive"),
                    });
                }
                options.carrier_hz = Some(hz);
            }
            _ => {
                return Err(Error::InvalidArgument {
                    message: format!("unknown capture250 option {option}"),
                })
            }
        }
    }
    let report = if path == "-" {
        CaptureReport::run_reader(std::io::stdin().lock(), "stdin", &options)?
    } else {
        CaptureReport::run_file(path, &options)?
    };
    println!(
        "source: {path} ({} complex samples, 250 MS/s)",
        report.source_samples
    );
    println!("{}", report.summary());

    if let Some(path) = json_path {
        fs::write(path, report.to_json())?;
        println!("json: {path}");
    }
    if let Some(path) = report_path {
        fs::write(path, report.to_markdown())?;
        println!("report: {path}");
    }
    if let Some(path) = summary_path {
        fs::write(path, report.to_summary_json())?;
        println!("summary json: {path}");
    }
    if json_path.is_none() && report_path.is_none() && summary_path.is_none() {
        print!("{}", report.to_markdown());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_capture_options_fail_before_opening_iq() {
        for args in [
            vec!["--carrier-hz", "NaN"],
            vec!["--carrier-hz", "0"],
            vec!["--carrier-hz", "inf"],
            vec!["--pss-threshold", "NaN"],
            vec!["--pss-threshold", "1.1"],
            vec!["--carrier-hz"],
            vec!["--iq"],
            vec!["--json", "--quiet"],
            vec!["--carier-hz", "1"],
        ] {
            let args: Vec<_> = args.into_iter().map(str::to_owned).collect();
            assert!(matches!(
                command_capture250(&args),
                Err(Error::InvalidArgument { .. })
            ));
        }
    }
}
