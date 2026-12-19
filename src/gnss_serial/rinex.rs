//! Convert documented raw receiver signals into RINEX observation columns.

use super::{rxm2, serial_items, Protocol, SerialItem};
use crate::bits::sha256_hex;
use serde_json::{json, Value};
use sgp4::chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const TICKS_PER_SEC: i64 = 10_000_000;
const SECONDS_PER_WEEK: i64 = 604_800;

pub struct RinexExport {
    pub observation: Option<String>,
    pub audit: Value,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Signal {
    system: char,
    band: &'static str,
    reference_phase: bool,
}

fn signal(gnss: u8, id: u8) -> Option<Signal> {
    let (system, band, reference_phase) = match (gnss, id) {
        (0, 0) => ('G', "1C", true),
        (0, 3) => ('G', "2L", false),
        (0, 4) => ('G', "2S", false),
        (0, 6) => ('G', "5I", false),
        (0, 7) => ('G', "5Q", false),
        (3, 0 | 1) => ('C', "2I", true),
        (3, 2 | 3) => ('C', "7I", true),
        (3, 4 | 10) => ('C', "6I", true),
        (3, 5) => ('C', "1P", false),
        (3, 6) => ('C', "1D", false),
        (3, 7) => ('C', "5P", false),
        (3, 8) => ('C', "5D", false),
        _ => return None,
    };
    Some(Signal {
        system,
        band,
        reference_phase,
    })
}

#[derive(Clone, Copy)]
struct Measurement {
    code: Option<f64>,
    phase: Option<f64>,
    doppler: Option<f64>,
    strength: f64,
    lock_ms: u16,
    flags: u8,
    lli: u8,
}

type Address = (Signal, u8);

struct Epoch {
    ticks: i64,
    measurements: BTreeMap<Address, Measurement>,
}

fn decimal_value(value: f64) -> Option<f64> {
    (value.is_finite() && format!("{value:.3}").len() <= 14).then_some(value)
}

fn ubx_measurement(obs: &[u8]) -> Option<(Address, Measurement)> {
    let signal = signal(obs[20], obs[22]).filter(|_| (1..=99).contains(&obs[21]))?;
    let flags = obs[30];
    let code = (flags & 1 != 0)
        .then(|| f64::from_le_bytes(obs[0..8].try_into().unwrap()))
        .filter(|value| *value > 0.0)
        .and_then(decimal_value);
    let phase = (flags & 2 != 0 && signal.reference_phase)
        .then(|| f64::from_le_bytes(obs[8..16].try_into().unwrap()))
        .and_then(decimal_value);
    let doppler = (flags & 3 != 0)
        .then(|| f64::from(f32::from_le_bytes(obs[16..20].try_into().unwrap())))
        .and_then(decimal_value);
    Some((
        (signal, obs[21]),
        Measurement {
            code,
            phase,
            doppler,
            strength: f64::from(obs[26]),
            lock_ms: u16::from_le_bytes([obs[24], obs[25]]),
            flags,
            lli: 0,
        },
    ))
}

fn casic_measurement(obs: &[u8]) -> Option<(Address, Measurement)> {
    let sample = rxm2::Measurement::read(obs);
    let (system, band, wavelength_m) = sample.rinex_signal()?;
    let signal = Signal {
        system,
        band,
        reference_phase: true,
    };
    Some((
        (signal, sample.prn()),
        Measurement {
            code: sample.code_m().and_then(decimal_value),
            phase: sample
                .phase_m()
                .and_then(|metres| decimal_value(metres / wavelength_m)),
            doppler: sample
                .phase_rate_m_s()
                .and_then(|rate| decimal_value(-rate / wavelength_m)),
            strength: sample.cn0_db_hz(),
            lock_ms: sample.lock_ms(),
            flags: sample.flags(),
            lli: 0,
        },
    ))
}

fn protocol_major(body: &[u8]) -> Option<u8> {
    body.get(40..)?.chunks_exact(30).find_map(|field| {
        let end = field
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(field.len());
        let text = std::str::from_utf8(&field[..end]).ok()?;
        text.strip_prefix("PROTVER=")?
            .split('.')
            .next()?
            .parse()
            .ok()
    })
}

fn calendar(ticks: i64) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(1980, 1, 6)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        + Duration::seconds(ticks / TICKS_PER_SEC)
        + Duration::nanoseconds(ticks % TICKS_PER_SEC * 100)
}

fn seconds(date: NaiveDateTime) -> String {
    format!("{:2}.{:07}", date.second(), date.nanosecond() / 100)
}

fn header(out: &mut String, content: &str, name: &str) {
    writeln!(out, "{content:60}{name}").unwrap();
}

fn field(out: &mut String, value: Option<f64>, lli: u8) {
    match value {
        Some(value) if lli == 0 => write!(out, "{value:14.3}  ").unwrap(),
        Some(value) => write!(out, "{value:14.3}{lli} ").unwrap(),
        None => out.push_str("                "),
    }
}

fn render(
    epochs: &[Epoch],
    signals: &BTreeSet<Signal>,
    digest: &str,
    exporter: &str,
) -> Option<String> {
    let first = calendar(epochs.first()?.ticks);
    let mut out = String::new();
    let system = if signals.iter().map(|s| s.system).all(|s| s == 'G') {
        'G'
    } else if signals.iter().map(|s| s.system).all(|s| s == 'C') {
        'C'
    } else {
        'M'
    };
    header(
        &mut out,
        &format!(
            "{:>9}           {:20}{system}",
            "3.05", "O: OBSERVATION DATA"
        ),
        "RINEX VERSION / TYPE",
    );
    header(&mut out, exporter, "PGM / RUN BY / DATE");
    header(
        &mut out,
        "Receiver-local GPS-labelled epochs; clock offset unavailable",
        "COMMENT",
    );
    header(
        &mut out,
        "Marker and antenna calibration metadata unavailable",
        "COMMENT",
    );
    header(
        &mut out,
        "Capture SHA-256 (concatenate following two comments)",
        "COMMENT",
    );
    header(&mut out, &digest[..32], "COMMENT");
    header(&mut out, &digest[32..], "COMMENT");
    header(&mut out, "", "MARKER NAME");
    header(&mut out, "", "OBSERVER / AGENCY");
    header(&mut out, "", "REC # / TYPE / VERS");
    header(&mut out, "", "ANT # / TYPE");
    header(&mut out, "", "APPROX POSITION XYZ");
    header(&mut out, "", "ANTENNA: DELTA H/E/N");
    for system in ['G', 'C'] {
        let codes: Vec<String> = signals
            .iter()
            .filter(|s| s.system == system)
            .flat_map(|s| {
                (if s.reference_phase { "CLDS" } else { "CDS" })
                    .chars()
                    .map(move |kind| format!("{kind}{}", s.band))
            })
            .collect();
        for (line, codes_on_line) in codes.chunks(13).enumerate() {
            let start = if line == 0 {
                format!("{system}  {:3} ", codes.len())
            } else {
                "       ".to_owned()
            };
            header(
                &mut out,
                &(start + &codes_on_line.join(" ")),
                "SYS / # / OBS TYPES",
            );
        }
    }
    header(&mut out, "DBHZ", "SIGNAL STRENGTH UNIT");
    header(&mut out, "     0", "RCV CLOCK OFFS APPL");
    for signal in signals.iter().filter(|signal| signal.reference_phase) {
        header(
            &mut out,
            &format!("{} L{}", signal.system, signal.band),
            "SYS / PHASE SHIFT",
        );
    }
    header(
        &mut out,
        &format!(
            "{:6}{:6}{:6}{:6}{:6}{:>13}     GPS",
            first.year(),
            first.month(),
            first.day(),
            first.hour(),
            first.minute(),
            seconds(first)
        ),
        "TIME OF FIRST OBS",
    );
    header(&mut out, "", "END OF HEADER");
    for epoch in epochs {
        let at = calendar(epoch.ticks);
        let satellites: BTreeSet<_> = epoch
            .measurements
            .keys()
            .map(|(s, prn)| (s.system, *prn))
            .collect();
        writeln!(
            out,
            "> {:04} {:02} {:02} {:02} {:02} {}  0{:3}",
            at.year(),
            at.month(),
            at.day(),
            at.hour(),
            at.minute(),
            seconds(at),
            satellites.len()
        )
        .unwrap();
        for (system, prn) in satellites {
            write!(out, "{system}{prn:02}").unwrap();
            for &s in signals.iter().filter(|s| s.system == system) {
                let m = epoch.measurements.get(&(s, prn));
                field(&mut out, m.and_then(|value| value.code), 0);
                if s.reference_phase {
                    field(
                        &mut out,
                        m.and_then(|value| value.phase),
                        m.map_or(0, |value| value.lli),
                    );
                }
                field(&mut out, m.and_then(|value| value.doppler), 0);
                field(&mut out, m.map(|value| value.strength), 0);
            }
            out.push('\n');
        }
    }
    Some(out)
}

/// Read one receiver clock domain using documented UBX RAWX v1 or CASIC RXM2.
/// The OBS file keeps receiver-local time at RINEX field precision.
pub fn export_rinex(bytes: &[u8]) -> RinexExport {
    let protocol_majors: BTreeSet<_> = serial_items(bytes)
        .filter_map(|(_, item)| {
            let SerialItem::Binary(Protocol::Ubx, Ok(frame)) = item else {
                return None;
            };
            if (frame.class, frame.id) == (0x0a, 0x04) {
                protocol_major(frame.payload)
            } else {
                None
            }
        })
        .collect();
    let legacy_signal_ids = protocol_majors.first().is_some_and(|&major| major < 27);
    let mut epochs = Vec::<Epoch>::new();
    let mut signals = BTreeSet::new();
    let mut previous = BTreeMap::<Address, (u16, bool, usize)>::new();
    let (mut rawx, mut casic, mut rxm2_frames, mut skipped_rxm2, mut skipped_rawx) =
        (0, 0, 0, 0, 0);
    let (mut unsupported, mut overlaps, mut resets) = (0, 0, 0);
    let mut code_observations = 0;
    for (_, item) in serial_items(bytes) {
        let SerialItem::Binary(protocol, Ok(frame)) = item else {
            continue;
        };
        let body = frame.payload;
        let (timestamp, is_rxm2, skipped_frames) = match (protocol, frame.class, frame.id) {
            (Protocol::Casic, 0x03, 0x10) => {
                casic += 1;
                continue;
            }
            (Protocol::Casic, 0x13, 0x00) => {
                rxm2_frames += 1;
                let time = rxm2::Frame::read(body)
                    .and_then(|frame| Some((frame.epoch_100ns()?, frame.clock_jump)));
                (time, true, &mut skipped_rxm2)
            }
            (Protocol::Ubx, 0x02, 0x15) => {
                rawx += 1;
                let time = if legacy_signal_ids {
                    None
                } else {
                    ubx_epoch(body)
                };
                (time, false, &mut skipped_rawx)
            }
            _ => continue,
        };
        let Some((ticks, reset)) = timestamp else {
            *skipped_frames += 1;
            continue;
        };
        resets += usize::from(reset);
        if epochs.last().is_some_and(|last| ticks <= last.ticks) {
            *skipped_frames += 1;
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut measurements = BTreeMap::new();
        for obs in body[16..].chunks_exact(32) {
            let decoded = if is_rxm2 {
                casic_measurement(obs)
            } else {
                ubx_measurement(obs)
            };
            let Some((address, observed)) = decoded else {
                unsupported += 1;
                continue;
            };
            if !seen.insert(address) {
                overlaps += 1;
                measurements.remove(&address);
                continue;
            }
            if observed.code.is_some() || observed.phase.is_some() || observed.doppler.is_some() {
                measurements.insert(address, observed);
            }
        }
        for (&address, m) in &mut measurements {
            signals.insert(address.0);
            code_observations += usize::from(m.code.is_some());
            if m.phase.is_some() {
                let sub_half = m.flags & 8 != 0;
                let frame_index = rawx + rxm2_frames;
                let interrupted = previous
                    .insert(address, (m.lock_ms, sub_half, frame_index))
                    .is_some_and(|(lock, half, frame)| {
                        m.lock_ms < lock || half != sub_half || frame + 1 != frame_index
                    });
                m.lli = u8::from(interrupted || reset) | (u8::from(m.flags & 4 == 0) << 1);
            }
        }
        if !measurements.is_empty() {
            epochs.push(Epoch {
                ticks,
                measurements,
            });
        }
    }
    let digest = sha256_hex(bytes).expect("SHA-256 digest");
    let mixed_sources = rawx > 0 && rxm2_frames > 0;
    let exporter = if rxm2_frames > 0 {
        "leopnt RXM2 export"
    } else {
        "leopnt RAWX export"
    };
    let observation = if mixed_sources || (rxm2_frames > 0 && code_observations == 0) {
        None
    } else {
        render(&epochs, &signals, &digest, exporter)
    };
    let mut audit = json!({
        "schema":"leopnt.gnss-rinex-export/v1",
        "status":if observation.is_some() {"available"} else {"unavailable"},
        "reason":if observation.is_some() {None}
            else if mixed_sources {Some("mixed_ubx_and_casic_raw_clock_domains")}
            else if rxm2_frames > 0 {Some("no_supported_unambiguous_rxm2_pseudoranges_with_valid_receiver_time")}
            else if rawx > 0 && legacy_signal_ids {Some("ubx_protocol_does_not_document_rawx_signal_id")}
            else if rawx > 0 {Some("no_supported_valid_rawx_observations")}
            else if casic > 0 {Some("casic_measx_has_no_documented_signal_id")} else {Some("no_raw_measurement_frames")},
        "source_sha256":digest,"source_bytes":bytes.len(),
        "observation_sha256":observation.as_ref().and_then(|text| sha256_hex(text.as_bytes())),
        "time_scope":observation.as_ref().map(|_| "receiver_local_time_approximately_aligned_to_gps"),
        "declared_ubx_protocol_majors":protocol_majors,
        "independent_receiver_clock_offset_s":null,
        "epochs":if observation.is_some() { epochs.len() } else { 0 },
        "pseudoranges":if observation.is_some() { code_observations } else { 0 },"ubx_rawx_frames":rawx,
        "casic_measx_frames_without_signal_id":casic,"skipped_rawx_frames":skipped_rawx,
        "unsupported_signal_records":unsupported,"duplicate_signal_records":overlaps,"receiver_clock_resets":resets,
        "carrier_phase_scope":"unshifted_reference_signals_only",
    });
    if rxm2_frames > 0 {
        audit["casic_rxm2_measx_frames"] = json!(rxm2_frames);
        audit["skipped_casic_rxm2_frames"] = json!(skipped_rxm2);
        if observation.is_some() {
            audit["time_scope"] =
                json!("receiver_local_gps_week_and_time_of_week_uncorrected_tcxo");
        }
    }
    audit["rinex_input_preflight"] = match observation.as_deref() {
        Some(text) => match crate::simulation::inspect_rinex_observations(text) {
            Ok(summary) => {
                json!({"status":"available","reason":null,"observation_coverage":summary})
            }
            Err(error) => {
                json!({"status":"unavailable","reason":error,"observation_coverage":null})
            }
        },
        None => {
            json!({"status":"unavailable","reason":audit["reason"],"observation_coverage":null})
        }
    };
    RinexExport { observation, audit }
}

fn ubx_epoch(body: &[u8]) -> Option<(i64, bool)> {
    let header = body.get(..16)?;
    if body.len() != 16 + usize::from(header[11]) * 32 || header[13] != 1 {
        return None;
    }
    let tow = f64::from_le_bytes(header[..8].try_into().ok()?);
    if !(0.0..SECONDS_PER_WEEK as f64).contains(&tow) {
        return None;
    }
    let week = u16::from_le_bytes([header[8], header[9]]);
    let ticks = i64::from(week) * SECONDS_PER_WEEK * TICKS_PER_SEC
        + (tow * TICKS_PER_SEC as f64).round() as i64;
    Some((ticks, header[12] & 2 != 0))
}
