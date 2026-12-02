//! NMEA observations from the UAV's USB GNSS receiver.
use std::collections::{BTreeMap, VecDeque};
use std::fmt::{Display, Write};
use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FRESH_US: u64 = 3_000_000;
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
    fixes: VecDeque<(u64, Fix)>,
    utc_dates: VecDeque<(u64, String, String)>,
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
    fn ingest(&mut self, sentence: &str, now: u64) {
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
                let coordinates = if matches!(quality, 1..=5) && valid_utc(time) {
                    coordinate(get(&fields, 2), get(&fields, 3), 90.0).zip(coordinate(
                        get(&fields, 4),
                        get(&fields, 5),
                        180.0,
                    ))
                } else {
                    None
                };
                if self.fixes.len() == 4 {
                    self.fixes.pop_front();
                }
                self.fixes.push_back((
                    now,
                    Fix {
                        time: if valid_utc(time) {
                            time.to_owned()
                        } else {
                            String::new()
                        },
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
                if let Some((clock, date)) = zda(&fields) {
                    if self.utc_dates.len() == 4 {
                        self.utc_dates.pop_front();
                    }
                    self.utc_dates.push_back((now, clock, date));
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
        let date_of = |fix: &Fix| {
            fix.time.get(..6).and_then(|time| {
                self.utc_dates
                    .iter()
                    .rev()
                    .find(|(tick, clock, _)| fresh(now, *tick) && time == clock)
                    .map(|(_, _, date)| date)
            })
        };
        let latest = self
            .fixes
            .back()
            .filter(|(stamp, _)| connected && fresh(now, *stamp));
        let fix = match latest {
            Some((_, fix)) if fix.coordinates.is_some() && date_of(fix).is_none() => self
                .fixes
                .iter()
                .rev()
                .find(|(stamp, prior)| {
                    now.saturating_sub(*stamp) <= 1_500_000
                        && prior.coordinates.is_some()
                        && date_of(prior).is_some()
                })
                .or(latest),
            _ => latest,
        };
        let fix_age = fix.map(|(stamp, _)| now.saturating_sub(*stamp));
        for (&system, entry) in &self.active {
            if connected && fresh(now, entry.tick) && entry.mode >= 2 {
                dimension = Some(dimension.map_or(entry.mode, |v: u8| v.max(entry.mode)));
                for &id in &entry.ids {
                    used.insert(satellite_key(system, id), ());
                }
            }
        }
        if let Some((_, fix)) = fix {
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
            let utc = date_of(fix).map_or_else(
                || "null".to_owned(),
                |date| {
                    format!(
                        "\"{date}T{}:{}:{}Z\"",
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
                "\"reason\":\"{reason}\",\"provenance\":\"{provenance}\"}}"),
                nullable(fix_age), fix.quality, nullable(dimension), nullable(latitude), nullable(longitude),
                nullable(msl), nullable(ellipsoid), if ellipsoid.is_some() { "derived" } else { "unavailable" },
                nullable(fix.used_count), nullable(fix.hdop),
                status = status, time = time, utc = utc, reason = reason, provenance = provenance).unwrap();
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
                            for &byte in &chunk[..n] {
                                match byte {
                                    b'$' => {
                                        packet.clear();
                                        packet.push(byte);
                                    }
                                    b'\n' if !packet.is_empty() => {
                                        if let Ok(line) = std::str::from_utf8(&packet) {
                                            shared.lock().unwrap().ingest(line, super::tick(clock));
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
        assert!(state
            .snapshot(3)
            .contains("\"utc\":\"2025-12-31T12:35:00.00Z\""));
        state.ingest(
            &with_checksum("GNGGA,123501.00,2300.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            1_000_002,
        );
        assert!(state.snapshot(1_000_003).contains("\"latitude_deg\":22"));
        assert!(state.snapshot(1_600_003).contains("\"utc\":null"));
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
        assert!(state
            .snapshot(4 + FRESH_US + 1)
            .contains("\"satellites\":[]"));
    }
}
