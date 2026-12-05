//! NMEA observations from the UAV's USB GNSS receiver.
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::{Display, Write};
use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FRESH_US: u64 = 3_000_000;
const CONFIRMED_FIX_MAX_AGE_US: u64 = 1_500_000;
const TIMING_CAPACITY: usize = 256;
type Key = (&'static str, u16);

#[derive(Clone, Copy)]
struct Satellite {
    key: Key,
    elevation: Option<u8>,
    azimuth: Option<u16>,
    cn0: Option<u8>,
}

struct Fix {
    time: String,
    quality: u8,
    coordinates: Option<(f64, f64)>,
    altitude: Option<f64>,
    geoid: Option<f64>,
    used_count: Option<u16>,
    hdop: Option<f64>,
}

#[derive(Clone, Copy, Serialize)]
struct Receipt {
    bridge_received_us: u64,
    host_received_unix_ms: Option<u64>,
}

#[derive(Serialize)]
struct NmeaTiming {
    sentence: &'static str,
    utc_hhmmss: Option<String>,
    date: Option<String>,
    #[serde(flatten)]
    receipt: Receipt,
}

struct DateStamp {
    clock: String,
    date: String,
    receipt: Receipt,
}

struct Gsv {
    total: u8,
    count: u16,
    next: u8,
    tick: u64,
    rows: Vec<Satellite>,
}

struct Active {
    tick: u64,
    mode: u8,
    ids: Vec<u16>,
}

#[derive(Default)]
pub struct State {
    last_nmea: Option<u64>,
    fixes: VecDeque<(Receipt, Fix)>,
    utc_dates: VecDeque<DateStamp>,
    timing: VecDeque<NmeaTiming>,
    active: BTreeMap<&'static str, Active>,
    assembling: BTreeMap<Key, Gsv>,
    complete: BTreeMap<Key, Gsv>,
}

fn talker(id: &str) -> Option<&'static str> {
    Some(match id {
        "GP" => "GPS",
        "BD" | "GB" => "BDS",
        "GQ" | "QZ" => "QZSS",
        "GL" => "GLONASS",
        "GA" => "GALILEO",
        "GI" => "NAVIC",
        _ => return None,
    })
}

fn system(id: &str) -> Option<&'static str> {
    Some(match id {
        "1" => "GPS",
        "2" => "GLONASS",
        "3" => "GALILEO",
        "4" => "BDS",
        "5" => "QZSS",
        "6" => "NAVIC",
        _ => return None,
    })
}

fn satellite_key(constellation: &'static str, id: u16) -> Key {
    // This receiver includes extended QZSS IDs in its GP / system-1 records.
    match (constellation, id) {
        ("GPS", 193..=202) => ("QZSS", id),
        _ => (constellation, id),
    }
}

fn get<'a>(fields: &[&'a str], index: usize) -> &'a str {
    fields.get(index).copied().unwrap_or("")
}

fn finite(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn coordinate(value: &str, hemi: &str, limit: f64) -> Option<f64> {
    let value = finite(value)?;
    let degrees = (value / 100.0).floor();
    let minutes = value - 100.0 * degrees;
    let decimal = degrees + minutes / 60.0;
    if !(0.0..60.0).contains(&minutes) || !(0.0..=limit).contains(&decimal) {
        return None;
    }
    match (limit == 90.0, hemi) {
        (true, "N") | (false, "E") => Some(decimal),
        (true, "S") | (false, "W") => Some(-decimal),
        _ => None,
    }
}

fn valid_utc(time: &str) -> bool {
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    clock.len() == 6
        && clock
            .bytes()
            .chain(fraction.bytes())
            .all(|v| v.is_ascii_digit())
        && clock[..2].parse::<u8>().is_ok_and(|v| v < 24)
        && clock[2..4].parse::<u8>().is_ok_and(|v| v < 60)
        && clock[4..].parse::<u8>().is_ok_and(|v| v <= 60)
}

fn metric(fields: &[&str], index: usize) -> Option<f64> {
    (get(fields, index + 1) == "M")
        .then(|| finite(get(fields, index)))
        .flatten()
}

fn zda(fields: &[&str]) -> Option<(String, String)> {
    let time = get(fields, 1);
    let (day, month, year) = (
        get(fields, 2).parse::<u8>().ok()?,
        get(fields, 3).parse::<u8>().ok()?,
        get(fields, 4).parse::<u16>().ok()?,
    );
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !valid_utc(time)
        || !(1..=12).contains(&month)
        || !(1980..=2099).contains(&year)
        || !(1..=days[usize::from(month - 1)]).contains(&day)
    {
        return None;
    }
    Some((
        time[..6].to_owned(),
        format!("{year:04}-{month:02}-{day:02}"),
    ))
}

impl State {
    fn record_timing(&mut self, timing: NmeaTiming) {
        if self.timing.len() == TIMING_CAPACITY {
            self.timing.pop_front();
        }
        self.timing.push_back(timing);
    }

    pub fn timing_snapshot(&self, session: &str) -> String {
        serde_json::json!({
            "session": session,
            "clock": "host_serial_read_completion",
            "entries": self.timing,
        })
        .to_string()
    }

    fn ingest_received(&mut self, sentence: &str, receipt: Receipt) {
        let now = receipt.bridge_received_us;
        let Some((data, checksum)) = sentence
            .trim_end()
            .strip_prefix('$')
            .and_then(|s| s.rsplit_once('*'))
        else {
            return;
        };
        if checksum.len() != 2
            || u8::from_str_radix(checksum, 16).ok() != Some(data.bytes().fold(0, |a, b| a ^ b))
        {
            return;
        }
        let fields: Vec<_> = data.split(',').collect();
        let header = fields[0];
        if header.len() != 5 || !header.bytes().all(|b| b.is_ascii_uppercase()) {
            return;
        }
        let (talker_id, message) = header.split_at(2);
        self.last_nmea = Some(now);
        match message {
            "GGA" => {
                let time = get(&fields, 1);
                let quality = get(&fields, 6).parse().unwrap_or(0);
                let time = valid_utc(time).then(|| time.to_owned());
                let coordinates = if matches!(quality, 1..=5) && time.is_some() {
                    coordinate(get(&fields, 2), get(&fields, 3), 90.0).zip(coordinate(
                        get(&fields, 4),
                        get(&fields, 5),
                        180.0,
                    ))
                } else {
                    None
                };
                self.record_timing(NmeaTiming {
                    sentence: "GGA",
                    utc_hhmmss: time.clone(),
                    date: None,
                    receipt,
                });
                if self.fixes.len() == 4 {
                    self.fixes.pop_front();
                }
                self.fixes.push_back((
                    receipt,
                    Fix {
                        time: time.unwrap_or_default(),
                        quality,
                        coordinates,
                        altitude: metric(&fields, 9),
                        geoid: metric(&fields, 11),
                        used_count: get(&fields, 7).parse().ok(),
                        hdop: finite(get(&fields, 8)).filter(|&v| v > 0.0),
                    },
                ));
            }
            "GSA" => {
                let name = system(get(&fields, 18)).or_else(|| talker(talker_id));
                if let (Some(name), Ok(mode @ 1..=3)) = (name, get(&fields, 2).parse()) {
                    let ids = (3..15)
                        .filter_map(|i| get(&fields, i).parse().ok())
                        .collect();
                    self.active.insert(
                        name,
                        Active {
                            tick: now,
                            mode,
                            ids,
                        },
                    );
                }
            }
            "GSV" => {
                if let Some(name) = talker(talker_id) {
                    self.ingest_gsv(name, &fields, now);
                }
            }
            "ZDA" => {
                let stamp = zda(&fields);
                self.record_timing(NmeaTiming {
                    sentence: "ZDA",
                    utc_hhmmss: valid_utc(get(&fields, 1)).then(|| get(&fields, 1).to_owned()),
                    date: stamp.as_ref().map(|(_, date)| date.clone()),
                    receipt,
                });
                if let Some((clock, date)) = stamp {
                    if self.utc_dates.len() == 4 {
                        self.utc_dates.pop_front();
                    }
                    self.utc_dates.push_back(DateStamp {
                        clock,
                        date,
                        receipt,
                    });
                }
            }
            _ => {}
        }
    }

    fn ingest_gsv(&mut self, name: &'static str, fields: &[&str], now: u64) {
        let (Ok(total @ 1..=32), Ok(part), Ok(count)) = (
            get(fields, 1).parse::<u8>(),
            get(fields, 2).parse::<u8>(),
            get(fields, 3).parse::<u16>(),
        ) else {
            return;
        };
        if part == 0 || part > total || fields.len() < 4 {
            return;
        }
        let data = &fields[4..];
        let (signal, groups) = match data.len() % 4 {
            0 => (0, data),
            1 => (
                data.last()
                    .and_then(|v| v.parse::<u8>().ok())
                    .map_or(0, |v| 1 + u16::from(v)),
                &data[..data.len() - 1],
            ),
            _ => return,
        };
        let key = (name, signal);
        if part == 1 {
            self.assembling.insert(
                key,
                Gsv {
                    total,
                    count,
                    next: 1,
                    tick: now,
                    rows: Vec::new(),
                },
            );
        }
        let Some(series) = self.assembling.get_mut(&key) else {
            return;
        };
        if series.next != part
            || series.total != total
            || series.count != count
            || !fresh(now, series.tick)
        {
            self.assembling.remove(&key);
            return;
        }
        for group in groups.chunks_exact(4) {
            let Ok(id @ 1..=999) = group[0].parse() else {
                continue;
            };
            series.rows.push(Satellite {
                key: satellite_key(name, id),
                elevation: group[1].parse().ok().filter(|&v| v <= 90),
                azimuth: group[2].parse().ok().filter(|&v| v < 360),
                cn0: group[3].parse().ok().filter(|&v| v <= 99),
            });
        }
        series.next += 1;
        if part == total {
            let mut series = self.assembling.remove(&key).unwrap();
            if series.rows.len() == usize::from(count) {
                series.tick = now;
                self.complete.insert(key, series);
            }
        }
    }

    pub fn snapshot(&self, now: u64) -> String {
        let connected = self.last_nmea.is_some_and(|stamp| fresh(now, stamp));
        let mut out = format!(
            "{{\"status\":\"{}\",\"fix\":",
            if connected {
                "available"
            } else {
                "unavailable"
            }
        );
        let mut used = BTreeMap::new();
        let mut dimension = None;
        let fix = self
            .fixes
            .back()
            .filter(|(receipt, _)| connected && fresh(now, receipt.bridge_received_us));
        for (&system, entry) in &self.active {
            if connected && fresh(now, entry.tick) && entry.mode >= 2 {
                dimension = Some(dimension.map_or(entry.mode, |v: u8| v.max(entry.mode)));
                for &id in &entry.ids {
                    used.insert(satellite_key(system, id), ());
                }
            }
        }
        let date_of = |fix: &Fix| {
            let clock = fix.time.get(..6)?;
            self.utc_dates
                .iter()
                .rev()
                .find(|stamp| fresh(now, stamp.receipt.bridge_received_us) && stamp.clock == clock)
        };
        if let Some((receipt, fix)) = fix {
            write_fix(&mut out, receipt, fix, date_of(fix), now, dimension);
        } else {
            out.push_str("null");
        }
        out.push_str(",\"confirmed_fix\":");
        let confirmed = fix
            .filter(|(_, fix)| fix.coordinates.is_some())
            .and_then(|latest| {
                if date_of(&latest.1).is_some() {
                    return None;
                }
                self.fixes.iter().rev().find_map(|(receipt, fix)| {
                    if now.saturating_sub(receipt.bridge_received_us) > CONFIRMED_FIX_MAX_AGE_US
                        || fix.coordinates.is_none()
                    {
                        return None;
                    }
                    date_of(fix).map(|stamp| (receipt, fix, stamp))
                })
            });
        if let Some((receipt, fix, stamp)) = confirmed {
            write_fix(&mut out, receipt, fix, Some(stamp), now, dimension);
        } else {
            out.push_str("null");
        }
        out.push_str(",\"satellites\":[");
        let mut satellites: BTreeMap<Key, Satellite> = BTreeMap::new();
        for series in self
            .complete
            .values()
            .filter(|series| connected && fresh(now, series.tick))
        {
            for &sat in &series.rows {
                let current = satellites.entry(sat.key).or_insert(sat);
                let rating = |s: &Satellite| (s.elevation.is_some() && s.azimuth.is_some(), s.cn0);
                if rating(&sat) > rating(current) {
                    *current = sat;
                }
            }
        }
        for (i, ((name, id), sat)) in satellites.into_iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            write!(out, "{{\"system\":\"{name}\",\"id\":{id},\"elevation_deg\":{},\"azimuth_deg\":{},\"cn0_db_hz\":{},\"used\":{}}}",
                nullable(sat.elevation), nullable(sat.azimuth), nullable(sat.cn0),
                fix.is_some_and(|(_, fix)| fix.coordinates.is_some()) && used.contains_key(&sat.key)).unwrap();
        }
        out.push_str("]}");
        out
    }
}

fn write_fix(
    out: &mut String,
    receipt: &Receipt,
    fix: &Fix,
    date: Option<&DateStamp>,
    now: u64,
    dimension: Option<u8>,
) {
    let fix_age = now.saturating_sub(receipt.bridge_received_us);
    let timing = serde_json::json!({
        "gga": receipt,
        "matched_zda": date.map(|stamp| stamp.receipt),
        "utc_status": if date.is_some() {
            "same_second_zda"
        } else if fix.time.is_empty() {
            "invalid_gga_time"
        } else {
            "no_fresh_same_second_zda"
        },
    });
    let (latitude, longitude) = fix.coordinates.unzip();
    let msl = (latitude.is_some() && dimension == Some(3))
        .then_some(fix.altitude)
        .flatten();
    let ellipsoid = msl.zip(fix.geoid).map(|(h, n)| h + n);
    let time = if fix.time.is_empty() {
        "null".into()
    } else {
        format!("\"{}\"", fix.time)
    };
    let utc = date.map_or_else(
        || "null".to_owned(),
        |stamp| {
            format!(
                "\"{}T{}:{}:{}Z\"",
                stamp.date,
                &fix.time[..2],
                &fix.time[2..4],
                &fix.time[4..]
            )
        },
    );
    let (status, reason, provenance) = if latitude.is_some() {
        ("available", "gnss_module_gga_fix", "decoded")
    } else {
        ("unavailable", "no_valid_gga_position", "unavailable")
    };
    write!(out, concat!(
        "{{\"status\":\"{status}\",\"utc_hhmmss\":{time},\"utc\":{utc},\"age_us\":{},\"quality\":{},\"dimension\":{},",
        "\"latitude_deg\":{},\"longitude_deg\":{},\"msl_m\":{},\"ellipsoid_m\":{},",
        "\"ellipsoid_height_provenance\":\"{}\",\"used_count\":{},\"hdop\":{},",
        "\"rank\":null,\"identifiable_2d\":null,\"uncertainty\":{{\"axes\":[]}},",
        "\"missing_inputs\":[\"module_covariance\",\"raw_pseudoranges\"],",
        "\"reason\":\"{reason}\",\"provenance\":\"{provenance}\",\"timing\":{timing}}}"),
        fix_age, fix.quality, nullable(dimension), nullable(latitude), nullable(longitude),
        nullable(msl), nullable(ellipsoid), if ellipsoid.is_some() { "derived" } else { "unavailable" },
        nullable(fix.used_count), nullable(fix.hdop),
        status = status, time = time, utc = utc, reason = reason, provenance = provenance, timing = timing).unwrap();
}

fn nullable(value: Option<impl Display>) -> String {
    value.map_or_else(|| "null".to_owned(), |value| value.to_string())
}

fn fresh(now: u64, stamp: u64) -> bool {
    now.saturating_sub(stamp) <= FRESH_US
}

pub fn acquire(port: &str, shared: &Mutex<State>, clock: Instant) -> ! {
    loop {
        match super::serial::open(port, 9_600) {
            Ok(mut file) => {
                let mut chunk = [0; 512];
                let mut packet = Vec::with_capacity(128);
                loop {
                    match file.read(&mut chunk) {
                        Ok(n) => {
                            if n == 0 {
                                continue;
                            }
                            let receipt = Receipt {
                                bridge_received_us: super::tick(clock),
                                host_received_unix_ms: SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .ok()
                                    .and_then(|time| time.as_millis().try_into().ok()),
                            };
                            for &byte in &chunk[..n] {
                                match byte {
                                    b'$' => {
                                        packet.clear();
                                        packet.push(byte);
                                    }
                                    b'\n' if !packet.is_empty() => {
                                        if let Ok(line) = std::str::from_utf8(&packet) {
                                            shared.lock().unwrap().ingest_received(line, receipt);
                                        }
                                        packet.clear();
                                    }
                                    _ if packet.len() == 160 => packet.clear(),
                                    _ if !packet.is_empty() => packet.push(byte),
                                    _ => {}
                                }
                            }
                        }
                        Err(error) => {
                            eprintln!("{port}: {error}");
                            break;
                        }
                    }
                }
            }
            Err(error) => eprintln!("{port}: {error}"),
        }
        *shared.lock().unwrap() = State::default();
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl State {
        fn ingest(&mut self, sentence: &str, tick: u64) {
            self.ingest_received(
                sentence,
                Receipt {
                    bridge_received_us: tick,
                    host_received_unix_ms: None,
                },
            );
        }
    }

    fn with_checksum(sentence: &str) -> String {
        let checksum = sentence.bytes().fold(0, |a, b| a ^ b);
        format!("${sentence}*{checksum:02X}")
    }

    #[test]
    fn date_is_joined_to_the_matching_position_second() {
        let mut state = State::default();
        state.ingest(&with_checksum("GNZDA,123459.00,31,12,2025,00,00"), 1);
        state.ingest(
            &with_checksum("GNGGA,123500.00,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            2,
        );
        assert!(state.snapshot(2).contains("\"utc\":null"));
        state.ingest(&with_checksum("GNZDA,123500.00,31,12,2025,00,00"), 3);
        assert!(
            state
                .snapshot(3)
                .contains("\"utc\":\"2025-12-31T12:35:00.00Z\"")
        );
        state.ingest(
            &with_checksum("GNGGA,123501.00,2300.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            1_000_002,
        );
        let pending: serde_json::Value = serde_json::from_str(&state.snapshot(1_000_003)).unwrap();
        assert_eq!(pending["fix"]["latitude_deg"], 23);
        assert!(pending["fix"]["utc"].is_null());
        assert_eq!(
            pending["fix"]["timing"]["utc_status"],
            "no_fresh_same_second_zda"
        );
        assert_eq!(pending["confirmed_fix"]["latitude_deg"], 22);
        assert_eq!(pending["confirmed_fix"]["utc"], "2025-12-31T12:35:00.00Z");
        let expired: serde_json::Value = serde_json::from_str(&state.snapshot(1_500_003)).unwrap();
        assert!(expired["confirmed_fix"].is_null());
        state.ingest(
            &with_checksum("GNZDA,123501.00,31,12,2025,00,00"),
            1_600_003,
        );
        assert!(
            state
                .snapshot(1_600_003)
                .contains("\"utc\":\"2025-12-31T12:35:01.00Z\"")
        );
    }

    #[test]
    fn tracks_sentence_receipts_without_reusing_the_date_at_midnight() {
        let mut state = State::default();
        state.ingest(&with_checksum("GNZDA,235959.00,31,12,2025,00,00"), 1);
        let receipt = Receipt {
            bridge_received_us: 10,
            host_received_unix_ms: Some(1_767_225_600_100),
        };
        state.ingest_received(
            &with_checksum("GNGGA,000000.15,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            receipt,
        );
        let parse = |raw: String| serde_json::from_str::<serde_json::Value>(&raw).unwrap();
        let pending = parse(state.snapshot(30));
        assert_eq!(pending["fix"]["utc_hhmmss"], "000000.15");
        assert!(pending["fix"]["utc"].is_null());
        assert!(pending["fix"]["timing"]["matched_zda"].is_null());
        assert_eq!(pending["fix"]["age_us"], 20);
        assert_eq!(
            pending["fix"]["timing"]["gga"]["host_received_unix_ms"],
            1_767_225_600_100_u64
        );
        state.ingest(&with_checksum("GNZDA,000000.00,01,01,2026,00,00"), 31);
        let matched = parse(state.snapshot(32));
        assert_eq!(matched["fix"]["utc"], "2026-01-01T00:00:00.15Z");
        assert_eq!(
            matched["fix"]["timing"]["matched_zda"]["bridge_received_us"],
            31
        );
        assert!(matched["fix"]["timing"]["matched_zda"]["host_received_unix_ms"].is_null());
        let trace = parse(state.timing_snapshot("test"));
        assert_eq!(trace["entries"][0]["date"], "2025-12-31");
        assert_eq!(trace["entries"][1]["sentence"], "GGA");
        assert_eq!(trace["entries"][2]["date"], "2026-01-01");
    }
    #[test]
    fn invalid_fix_clears_coordinates_without_clearing_the_receiver() {
        let mut state = State::default();
        state.ingest(
            "$GNGSA,A,3,01,02,04,07,10,13,23,25,28,,,,1.2,0.7,0.9,4*36",
            1,
        );
        state.ingest(
            &with_checksum("GNGGA,091115.000,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            2,
        );
        assert!(state.snapshot(2).contains("\"ellipsoid_m\":13"));
        state.ingest(&with_checksum("GNGGA,091116.000,,,,,0,00,,,,,,,"), 3);
        let snapshot = state.snapshot(3);
        assert!(
            snapshot.starts_with("{\"status\":\"available\",\"fix\":{\"status\":\"unavailable\"")
        );
        assert!(snapshot.contains("\"latitude_deg\":null"));
        assert!(snapshot.contains("\"ellipsoid_m\":null"));
        assert!(state.snapshot(FRESH_US + 4).contains("\"fix\":null"));
    }

    #[test]
    fn waits_for_complete_valid_gsv_and_expires_old_satellites() {
        let mut state = State::default();
        state.ingest(
            "$BDGSV,3,1,09,01,37,146,34,02,29,227,36,04,23,126,33,07,55,171,36,0*70",
            1,
        );
        state.ingest(
            "$BDGSV,3,2,09,10,66,174,29,13,78,198,30,23,78,153,29,25,29,138,34,0*79",
            2,
        );
        assert!(state.snapshot(2).contains("\"satellites\":[]"));
        state.ingest("$BDGSV,3,3,09,28,48,218,34,0*00", 3);
        assert!(state.snapshot(3).contains("\"satellites\":[]"));
        state.ingest("$BDGSV,3,3,09,28,48,218,34,0*47", 4);
        assert_eq!(state.snapshot(4).matches("\"system\":\"BDS\"").count(), 9);
        assert!(
            state
                .snapshot(4 + FRESH_US + 1)
                .contains("\"satellites\":[]")
        );
    }
}
