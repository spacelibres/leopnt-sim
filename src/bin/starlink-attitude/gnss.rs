//! Positions from the USB GNSS receiver.
use serde::Serialize;
use serde_json::{json, Value};
use starlink_downlink::{
    geodesy::ecef_to_geodetic,
    gnss_serial::{CasicNavSol, NavigationRecord, NavigationSolution, ReceiverGst},
};
use std::collections::{BTreeMap, VecDeque};
use std::fmt::{Display, Write};
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(test)]
#[path = "gnss_sse_benchmark.rs"]
mod sse_benchmark;

const FRESH_US: u64 = 3_000_000;
const CONFIRMED_FIX_MAX_AGE_US: u64 = 1_500_000;
const TIMING_CAPACITY: usize = 256;
const FIX_EVENT_CAPACITY: usize = 128;
const GST_PENDING_CAPACITY: usize = 16;
type Key = (&'static str, u16);

#[derive(Clone, Copy, Default)]
pub(super) enum Format {
    #[default]
    Nmea,
    CasicNavSol,
}

#[derive(Clone, Copy)]
struct Satellite {
    key: Key,
    elevation: Option<u8>,
    azimuth: Option<u16>,
    cn0: Option<u8>,
}

struct Fix {
    talker: [u8; 2],
    time: String,
    quality: u8,
    coordinates: Option<(f64, f64)>,
    altitude: Option<f64>,
    geoid: Option<f64>,
    used_count: Option<u16>,
    hdop: Option<f64>,
}

impl Fix {
    fn heights(&self, dimension: Option<u8>) -> (Option<f64>, Option<f64>) {
        let msl = self.altitude.filter(|_| self.coordinates.is_some() && dimension == Some(3));
        let ellipsoid = msl.zip(self.geoid).map(|(h, n)| h + n).filter(|h| h.is_finite());
        (msl, ellipsoid)
    }
}

#[derive(Clone, Copy, Serialize)]
struct Receipt {
    bridge_received_us: u64,
    host_received_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_byte_end: Option<u64>,
}

#[derive(Serialize)]
struct NmeaTiming {
    sentence: &'static str,
    utc_hhmmss: Option<String>,
    date: Option<String>,
    #[serde(flatten)]
    receipt: Receipt,
}

#[derive(Serialize)]
#[serde(untagged)]
enum SerialTiming {
    Nmea(NmeaTiming),
    NavSol {
        sentence: &'static str,
        receiver_uptime_ms: u32,
        receiver_gps_ns: Option<String>,
        utc: Option<String>,
        #[serde(flatten)]
        receipt: Receipt,
    },
    Gst {
        sentence: &'static str,
        #[serde(flatten)]
        fields: ReceiverGst,
        #[serde(flatten)]
        receipt: Receipt,
    },
}

impl From<NmeaTiming> for SerialTiming {
    fn from(timing: NmeaTiming) -> Self {
        Self::Nmea(timing)
    }
}

struct DateStamp {
    talker: [u8; 2],
    clock: String,
    date: String,
    receipt: Receipt,
}

struct RmcStamp {
    talker: [u8; 2],
    time: String,
    date_suffix: Option<String>,
    receipt: Receipt,
}

#[derive(Clone, Copy)]
struct DateEvidence<'a> {
    zda: Option<&'a DateStamp>,
    rmc: Option<(&'a RmcStamp, &'a DateStamp)>,
}

impl<'a> DateEvidence<'a> {
    fn available(self) -> Option<(&'a str, Receipt, &'static str)> {
        if let Some((rmc, anchor)) = self.rmc {
            if self.zda.is_none_or(|zda| rmc.receipt.bridge_received_us < zda.receipt.bridge_received_us) {
                return Some((&anchor.date, rmc.receipt, "same_epoch_rmc_zda_anchored"));
            }
        }
        self.zda.map(|zda| (zda.date.as_str(), zda.receipt, "same_second_zda"))
    }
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
    rmc_dates: VecDeque<RmcStamp>,
    timing: VecDeque<SerialTiming>,
    timing_next_sequence: u64,
    active: BTreeMap<&'static str, Active>,
    assembling: BTreeMap<Key, Gsv>,
    complete: BTreeMap<Key, Gsv>,
    last_nav_sol: Option<NavSolSnapshot>,
    nav_sol_watermark: Option<(u64, u32)>,
    pending_gst: PendingGst,
    pub(super) events: VecDeque<Arc<FixEvent>>,
}

#[derive(Default)]
struct PendingGst {
    rows: Vec<(ReceiverGst, Receipt)>,
    overflow: bool,
}

impl PendingGst {
    fn matching(&self, utc: &str, nav_sol_us: u64) -> Result<&(ReceiverGst, Receipt), &'static str> {
        if self.overflow {
            return Err("gst_sequence_overflow");
        }
        let mut matching = self.rows.iter().filter(|(gst, receipt)| {
            nav_sol_us.checked_sub(receipt.bridge_received_us).is_some_and(|age| age <= FRESH_US)
                && gst.matches_solution_utc(utc)
        });
        let gst = matching.next().ok_or("no_preceding_gst_at_fix_epoch")?;
        if matching.next().is_some() {
            return Err("ambiguous_preceding_gst_at_fix_epoch");
        }
        Ok(gst)
    }
}

struct NavSolSnapshot {
    received_us: u64,
    fix: Option<(u64, Value)>,
}

#[derive(Default)]
pub(super) struct Feed {
    pub(super) state: Mutex<State>,
    pub(super) changed: Condvar,
}

pub(super) struct FixEvent {
    pub(super) sequence: u64,
    pub(super) ready_us: u64,
    pub(super) latest_at_ready: bool,
    pub(super) fix_json: String,
    pub(super) gga: Option<GgaEpoch>,
}

pub(super) struct GgaEpoch {
    received_us: u64,
    date: String,
    time: String,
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

fn matching_time_tag(a: &str, b: &str) -> bool {
    let (time_a, fraction_a) = a.split_once('.').unwrap_or((a, ""));
    let (time_b, fraction_b) = b.split_once('.').unwrap_or((b, ""));
    time_a == time_b && fraction_a.trim_end_matches('0') == fraction_b.trim_end_matches('0')
}

fn rmc_date_suffix(fields: &[&str]) -> Option<String> {
    let date = get(fields, 9);
    // RMC carries DDMMYY. Retain it without assigning a century.
    if get(fields, 2) != "A" || !matches!(get(fields, 12), "" | "A" | "D" | "F" | "R" | "P")
        || date.len() != 6 || !date.bytes().all(|ch| ch.is_ascii_digit())
        || !date[..2].parse::<u8>().is_ok_and(|day| (1..=31).contains(&day))
        || !date[2..4].parse::<u8>().is_ok_and(|month| (1..=12).contains(&month))
    {
        return None;
    }
    Some(format!("{}-{}-{}", &date[4..], &date[2..4], &date[..2]))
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
    fn record_timing(&mut self, timing: impl Into<SerialTiming>) {
        if self.timing.len() == TIMING_CAPACITY {
            self.timing.pop_front();
        }
        self.timing.push_back(timing.into());
        self.timing_next_sequence += 1;
    }

    pub fn timing_snapshot(&self, session: &str) -> String {
        serde_json::json!({
            "session": session,
            "clock": "host_serial_read_completion",
            "first_sequence": self.timing_next_sequence - self.timing.len() as u64,
            "next_sequence": self.timing_next_sequence,
            "entries": self.timing,
        })
        .to_string()
    }

    fn ingest_received(&mut self, sentence: &str, receipt: Receipt) -> bool {
        let now = receipt.bridge_received_us;
        let Some((data, checksum)) = sentence
            .trim_end()
            .strip_prefix('$')
            .and_then(|s| s.rsplit_once('*'))
        else {
            return false;
        };
        if checksum.len() != 2
            || u8::from_str_radix(checksum, 16).ok() != Some(data.bytes().fold(0, |a, b| a ^ b))
        {
            return false;
        }
        let fields: Vec<_> = data.split(',').collect();
        let header = fields[0];
        if header.len() != 5 || !header.bytes().all(|b| b.is_ascii_uppercase()) {
            return false;
        }
        let (talker_id, message) = header.split_at(2);
        let talker_bytes = [header.as_bytes()[0], header.as_bytes()[1]];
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
                        talker: talker_bytes,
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
                self.record_timing(NmeaTiming {
                    sentence: "GSA",
                    utc_hhmmss: None,
                    date: None,
                    receipt,
                });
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
                        talker: talker_bytes,
                        clock,
                        date,
                        receipt,
                    });
                }
            }
            "RMC" => {
                let time = get(&fields, 1);
                let time = valid_utc(time).then(|| time.to_owned());
                let date_suffix = rmc_date_suffix(&fields);
                self.record_timing(NmeaTiming {
                    sentence: "RMC",
                    utc_hhmmss: time.clone(),
                    date: date_suffix.as_ref().map(|_| get(&fields, 9).to_owned()),
                    receipt,
                });
                if let Some(time) = time {
                    if self.rmc_dates.len() == 4 {
                        self.rmc_dates.pop_front();
                    }
                    self.rmc_dates.push_back(RmcStamp {
                        talker: talker_bytes,
                        time,
                        date_suffix,
                        receipt,
                    });
                }
            }
            _ => {}
        }
        matches!(message, "GGA" | "ZDA" | "RMC" | "GSA")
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

    fn date_evidence(&self, fix: &Fix, now: u64) -> DateEvidence<'_> {
        let zda = fix.time.get(..6).and_then(|clock| {
            self.utc_dates.iter().rev()
                .find(|stamp| fresh(now, stamp.receipt.bridge_received_us) && stamp.clock == clock)
        });
        let rmc = self.rmc_dates.iter().rev().find(|stamp| {
            stamp.talker == fix.talker && fresh(now, stamp.receipt.bridge_received_us)
                && matching_time_tag(&stamp.time, &fix.time)
        }).and_then(|rmc| {
            // The same receiver must already have supplied a four-digit date.
            // Match the RMC day explicitly, including when midnight intervenes.
            let anchor = self.utc_dates.iter().rev().find(|stamp| {
                stamp.talker == fix.talker && rmc.receipt.bridge_received_us
                    .checked_sub(stamp.receipt.bridge_received_us).is_some_and(|age| age <= FRESH_US)
            })?;
            let suffix = rmc.date_suffix.as_deref()?;
            (anchor.date.get(2..) == Some(suffix) && zda.is_none_or(|zda| zda.date == anchor.date))
                .then_some((rmc, anchor))
        });
        DateEvidence { zda, rmc }
    }

    fn dimension(&self, now: u64) -> Option<u8> {
        self.active.values().filter(|entry| fresh(now, entry.tick) && entry.mode >= 2)
            .map(|entry| entry.mode).max()
    }

    pub(super) fn event_sequence(&self) -> u64 {
        self.events.back().map_or(0, |fix| fix.sequence)
    }

    pub(super) fn current_fix_sequence(&self, now: u64) -> Option<u64> {
        if let Some(nav) = &self.last_nav_sol {
            return (now.saturating_sub(nav.received_us) <= CONFIRMED_FIX_MAX_AGE_US)
                .then(|| nav.fix.as_ref().map(|(sequence, _)| *sequence))
                .flatten();
        }
        let (receipt, fix) = self.fixes.back()?;
        if now.saturating_sub(receipt.bridge_received_us) > CONFIRMED_FIX_MAX_AGE_US
            || fix.heights(self.dimension(now)).1.is_none()
        {
            return None;
        }
        let (date, _, _) = self.date_evidence(fix, now).available()?;
        self.events.iter().rev().find(|event| {
            event.gga.as_ref().is_some_and(|gga| gga.received_us == receipt.bridge_received_us
                && gga.date == date && matching_time_tag(&gga.time, &fix.time))
        }).map(|event| event.sequence)
    }

    fn record_fix_events(&mut self, now: u64) -> bool {
        let dimension = self.dimension(now);
        if dimension != Some(3) {
            return false;
        }
        let previous = self.event_sequence();
        // One date or GSA sentence can unlock more than one received GGA.
        // Keep their qualification order even if the latest snapshot has moved on.
        for (index, (receipt, fix)) in self.fixes.iter().enumerate() {
            if !fresh(now, receipt.bridge_received_us) || fix.heights(dimension).1.is_none() {
                continue;
            }
            let evidence = self.date_evidence(fix, now);
            let Some((date, _, _)) = evidence.available() else { continue };
            if self.events.iter().rev().any(|event| {
                event.gga.as_ref().is_some_and(|gga| gga.date == date
                    && matching_time_tag(&gga.time, &fix.time))
            }) {
                continue;
            }
            let mut fix_json = String::new();
            write_fix(&mut fix_json, receipt, fix, evidence, now, dimension);
            let event = FixEvent {
                sequence: self.event_sequence() + 1,
                ready_us: now,
                latest_at_ready: index + 1 == self.fixes.len(),
                fix_json,
                gga: Some(GgaEpoch {
                    received_us: receipt.bridge_received_us,
                    date: date.to_owned(),
                    time: fix.time.clone(),
                }),
            };
            if self.events.len() == FIX_EVENT_CAPACITY {
                self.events.pop_front();
            }
            self.events.push_back(Arc::new(event));
        }
        self.event_sequence() != previous
    }

    fn ingest_gst(&mut self, gst: ReceiverGst, receipt: Receipt) {
        if self.pending_gst.rows.len() == GST_PENDING_CAPACITY {
            self.pending_gst.overflow = true;
        } else {
            self.pending_gst.rows.push((gst.clone(), receipt));
        }
        self.record_timing(SerialTiming::Gst { sentence: "GST", fields: gst, receipt });
    }

    fn ingest_nav_sol(&mut self, solution: NavigationSolution, receipt: Receipt, now: u64) -> bool {
        let received_us = receipt.bridge_received_us;
        let pending_gst = std::mem::take(&mut self.pending_gst);
        self.record_timing(SerialTiming::NavSol {
            sentence: "NAV-SOL",
            receiver_uptime_ms: solution.receiver_uptime_ms,
            receiver_gps_ns: solution.gps_time.as_ref().map(|(ns, _)| ns.to_string()),
            utc: solution.gps_time.as_ref().map(|(_, utc)| utc.clone()),
            receipt,
        });
        let (Ok(position), Some((gps_ns, utc))) = (solution.position, solution.gps_time) else {
            self.last_nav_sol = Some(NavSolSnapshot { received_us, fix: None });
            return false;
        };
        let uptime = solution.receiver_uptime_ms;
        if self.nav_sol_watermark.is_some_and(|(last_gps, last_uptime)| gps_ns <= last_gps || uptime == last_uptime) {
            return false;
        }
        self.nav_sol_watermark = Some((gps_ns, uptime));
        // Only use quality already available for this fix. Later sentences do
        // not delay the fix or revise previously published events.
        let gst = pending_gst.matching(&utc, received_us);
        let point = ecef_to_geodetic(position);
        let fix = json!({
            "status":"available", "source":"casic_nav_sol", "utc":utc,
            "utc_provenance":"derived", "receiver_gps_ns":gps_ns.to_string(),
            "receiver_uptime_ms":uptime, "receiver_solution_completed_us":null,
            "age_us":now.saturating_sub(received_us), "quality":null, "dimension":3,
            "position_ecef_m":position, "velocity_ecef_m_s":solution.velocity,
            "latitude_deg":point.latitude_deg, "longitude_deg":point.longitude_deg,
            "msl_m":null, "ellipsoid_m":point.height_m, "ellipsoid_height_provenance":"derived",
            "used_count":solution.used_count, "hdop":null,
            "rank":null, "identifiable_2d":null, "uncertainty":{"axes":[],
                "receiver_reported_3d_position_variance_m2":solution.position_variance_m2,
                "receiver_reported_3d_velocity_variance_m2_s2":solution.velocity_variance_m2_s2},
            "receiver_position_quality":{
                "gst":gst.ok().map(|(fields, _)| fields),
                "gst_status":gst.err().unwrap_or("unique_preceding_gst_at_fix_epoch"),
                "gst_provenance":gst.is_ok().then_some("decoded"),
                "fusion_covariance_ecef_m2":null,
                "fusion_covariance_reason":"receiver_marginal_variances_do_not_establish_calibrated_covariance",
            },
            "missing_inputs":["module_covariance","raw_pseudoranges"],
            "reason":"receiver_reported_standalone_3d_position", "provenance":"decoded",
            "timing":{"nav_sol":receipt, "gst":gst.ok().map(|(_, receipt)| receipt),
                "utc_status":"casic_nav_sol_gps_time"},
        });
        let sequence = self.event_sequence() + 1;
        if self.events.len() == FIX_EVENT_CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(Arc::new(FixEvent {
            sequence, ready_us: now, latest_at_ready: true, fix_json: fix.to_string(), gga: None,
        }));
        self.last_nav_sol = Some(NavSolSnapshot { received_us, fix: Some((sequence, fix)) });
        true
    }

    fn clear_serial(&mut self) {
        *self = Self {
            events: std::mem::take(&mut self.events),
            timing_next_sequence: self.timing_next_sequence,
            nav_sol_watermark: self.nav_sol_watermark,
            ..Self::default()
        };
    }

    pub fn snapshot(&self, now: u64, session: u128) -> String {
        if let Some(nav) = &self.last_nav_sol {
            let connected = fresh(now, nav.received_us);
            let fix = nav.fix.as_ref().filter(|_| connected).map(|(_, fix)| {
                let mut fix = fix.clone();
                fix["age_us"] = json!(now.saturating_sub(nav.received_us));
                fix
            });
            return json!({"status":if connected {"available"} else {"unavailable"}, "fix":fix,
                "confirmed_fix":null,"satellites":[],"session":session.to_string(),"bridge_snapshot_us":now}).to_string();
        }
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
        let dimension = self.dimension(now);
        let fix = self
            .fixes
            .back()
            .filter(|(receipt, _)| connected && fresh(now, receipt.bridge_received_us))
            .map(|(receipt, fix)| (receipt, fix, self.date_evidence(fix, now)));
        for (&system, entry) in &self.active {
            if connected && fresh(now, entry.tick) && entry.mode >= 2 {
                for &id in &entry.ids {
                    used.insert(satellite_key(system, id), ());
                }
            }
        }
        if let Some((receipt, fix, evidence)) = fix {
            write_fix(&mut out, receipt, fix, evidence, now, dimension);
        } else {
            out.push_str("null");
        }
        out.push_str(",\"confirmed_fix\":");
        let confirmed = fix
            .filter(|(_, fix, evidence)| fix.coordinates.is_some() && evidence.available().is_none())
            .and_then(|_| {
                self.fixes.iter().rev().find_map(|(receipt, fix)| {
                    if now.saturating_sub(receipt.bridge_received_us) > CONFIRMED_FIX_MAX_AGE_US
                        || fix.coordinates.is_none()
                    {
                        return None;
                    }
                    let evidence = self.date_evidence(fix, now);
                    evidence.available().map(|_| (receipt, fix, evidence))
                })
            });
        if let Some((receipt, fix, evidence)) = confirmed {
            write_fix(&mut out, receipt, fix, evidence, now, dimension);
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
                fix.is_some_and(|(_, fix, _)| fix.coordinates.is_some()) && used.contains_key(&sat.key)).unwrap();
        }
        write!(out, "],\"session\":\"{session}\",\"bridge_snapshot_us\":{now}}}").unwrap();
        out
    }
}

fn write_fix(
    out: &mut String,
    receipt: &Receipt,
    fix: &Fix,
    evidence: DateEvidence<'_>,
    now: u64,
    dimension: Option<u8>,
) {
    let fix_age = now.saturating_sub(receipt.bridge_received_us);
    let date = evidence.available();
    let timing = serde_json::json!({
        "gga": receipt,
        "matched_zda": evidence.zda.map(|stamp| stamp.receipt),
        "matched_rmc": evidence.rmc.map(|(stamp, _)| stamp.receipt),
        "rmc_date_anchor_zda": evidence.rmc.map(|(_, anchor)| anchor.receipt),
        "date_ready_bridge_us": date.map(|(_, receipt, _)| receipt.bridge_received_us),
        "utc_status": date.map(|(_, _, source)| source).unwrap_or_else(|| if fix.time.is_empty() {
            "invalid_gga_time"
        } else { "no_fresh_qualified_utc_date" }),
    });
    let (latitude, longitude) = fix.coordinates.unzip();
    let (msl, ellipsoid) = fix.heights(dimension);
    let time = if fix.time.is_empty() {
        "null".into()
    } else {
        format!("\"{}\"", fix.time)
    };
    let utc = date.map_or_else(
        || "null".to_owned(),
        |(date, _, _)| {
            format!(
                "\"{}T{}:{}:{}Z\"",
                date,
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

#[derive(Default)]
struct CasicInput {
    stream: CasicNavSol,
    read_spans: VecDeque<(u64, Receipt)>,
    received: u64,
}

#[derive(Default)]
struct NmeaInput {
    packet: Vec<u8>,
    consumed: u64,
}

impl NmeaInput {
    fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(u64, &str)) {
        for &byte in bytes {
            self.consumed += 1;
            match byte {
                b'$' => {
                    self.packet.clear();
                    self.packet.push(byte);
                }
                b'\n' if !self.packet.is_empty() => {
                    if let Ok(line) = std::str::from_utf8(&self.packet) {
                        emit(self.consumed, line);
                    }
                    self.packet.clear();
                }
                _ if self.packet.len() == 160 => self.packet.clear(),
                _ if !self.packet.is_empty() => self.packet.push(byte),
                _ => {}
            }
        }
    }
}

pub(super) struct ReceivedFix {
    pub(super) fix: Arc<FixEvent>,
    pub(super) evidence_ready_tick: u64,
    pub(super) evidence_frame_end: u64,
    pub(super) evidence_message: &'static str,
}

pub(super) fn replay_receipts(
    capture: &starlink_downlink::host_receipts::Capture,
    format: Format,
) -> std::io::Result<(usize, Vec<ReceivedFix>)> {
    use std::io;
    let bad_time = || io::Error::new(io::ErrorKind::InvalidData, "invalid GNSS frame receipt time");
    let mut state = State::default();
    let mut nmea = NmeaInput::default();
    let mut casic = CasicNavSol::default();
    let mut frames = 0;
    let mut fixes = Vec::new();
    for read in capture.reads() {
        let bytes = &capture.bytes()[read.start_byte as usize..read.end_byte as usize];
        let now = capture.relative_us(read.tick).ok_or_else(bad_time)?;
        let mut ready = |state: &State, previous, frame_end, evidence_message| {
            fixes.extend(state.events.iter().filter(|event| event.sequence > previous).map(|event| ReceivedFix {
                fix: Arc::clone(event), evidence_ready_tick: read.tick, evidence_frame_end: frame_end, evidence_message,
            }));
        };
        match format {
            Format::Nmea => nmea.feed(bytes, |end, line| {
                let receipt = Receipt { bridge_received_us: now, host_received_unix_ms: None, source_byte_end: Some(end) };
                let previous = state.event_sequence();
                if state.ingest_received(line, receipt) {
                    let message = match line.as_bytes().get(3..6) {
                        Some(b"GGA") => "GGA",
                        Some(b"GSA") => "GSA",
                        Some(b"RMC") => "RMC",
                        Some(b"ZDA") => "ZDA",
                        _ => return,
                    };
                    frames += usize::from(message == "GGA");
                    if state.record_fix_events(now) {
                        ready(&state, previous, end, message);
                    }
                }
            }),
            Format::CasicNavSol => {
                casic.feed(bytes);
                while let Some((end, record)) = casic.next_record() {
                    let tail = capture.frame_receipt(end).ok_or_else(bad_time)?;
                    let receipt = Receipt {
                        bridge_received_us: capture.relative_us(tail.tick).ok_or_else(bad_time)?,
                        host_received_unix_ms: None,
                        source_byte_end: Some(end),
                    };
                    match record {
                        NavigationRecord::Solution(solution) => {
                            frames += 1;
                            let previous = state.event_sequence();
                            if state.ingest_nav_sol(solution, receipt, now) {
                                ready(&state, previous, end, "NAV-SOL");
                            }
                        }
                        NavigationRecord::Quality(gst) => state.ingest_gst(gst, receipt),
                    }
                }
            }
        }
    }
    Ok((frames, fixes))
}

impl CasicInput {
    fn ingest(&mut self, bytes: &[u8], receipt: Receipt, clock: Instant, feed: &Feed) {
        self.received += bytes.len() as u64;
        self.read_spans.push_back((self.received, receipt));
        self.stream.feed(bytes);
        while let Some((end, record)) = self.stream.next_record() {
            // A damaged frame can make the decoder rescan an earlier read.
            // Keep the actual read timestamp for each recovered record's tail.
            let mut receipt = self.read_spans.iter().find(|(read_end, _)| end <= *read_end).unwrap().1;
            receipt.source_byte_end = receipt.source_byte_end.map(|_| end);
            let mut state = feed.state.lock().unwrap();
            match record {
                NavigationRecord::Solution(solution) => {
                    if state.ingest_nav_sol(solution, receipt, super::tick(clock)) {
                        drop(state);
                        feed.changed.notify_all();
                    }
                }
                NavigationRecord::Quality(gst) => state.ingest_gst(gst, receipt),
            }
        }
        while self.read_spans.front().is_some_and(|(end, _)| *end <= self.stream.consumed()) {
            self.read_spans.pop_front();
        }
    }
}

pub(super) fn acquire(
    port: &str, baud: u32, format: Format, feed: &Feed, clock: Instant,
    mut capture: Option<(Duration, std::path::PathBuf)>,
) -> ! {
    loop {
        match super::serial::open(port, baud) {
            Ok(mut file) => {
                let mut recorder = capture.take().and_then(|(duration, destination)| {
                    match super::serial_record::Recorder::open(port, baud, duration, &destination) {
                        Ok(recorder) => Some(recorder),
                        Err(error) => { eprintln!("{port} GNSS capture: {error}"); None }
                    }
                });
                let mut chunk = [0; 512];
                let mut nmea = NmeaInput::default();
                let mut casic = CasicInput::default();
                loop {
                    if recorder.as_ref().is_some_and(super::serial_record::Recorder::expired) {
                        if let Err(error) = recorder.take().unwrap().finish(None) {
                            eprintln!("{port} GNSS capture footer: {error}");
                        }
                    }
                    match file.read(&mut chunk) {
                        Ok(n) => {
                            if n == 0 {
                                continue;
                            }
                            let mut receipt = Receipt {
                                bridge_received_us: super::tick(clock),
                                host_received_unix_ms: SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .ok()
                                    .and_then(|time| time.as_millis().try_into().ok()),
                                source_byte_end: None,
                            };
                            if let Some(active) = &mut recorder {
                                match active.append(&chunk[..n]) {
                                    Ok(end) => receipt.source_byte_end = Some(end),
                                    Err(error) => {
                                        eprintln!("{port} GNSS capture write: {error}");
                                        recorder = None;
                                    }
                                }
                            }
                            if matches!(format, Format::CasicNavSol) {
                                casic.ingest(&chunk[..n], receipt, clock, feed);
                                continue;
                            }
                            nmea.feed(&chunk[..n], |end, line| {
                                let receipt = Receipt { source_byte_end: receipt.source_byte_end.map(|_| end), ..receipt };
                                let mut state = feed.state.lock().unwrap();
                                if state.ingest_received(line, receipt)
                                    && state.record_fix_events(super::tick(clock))
                                {
                                    drop(state);
                                    feed.changed.notify_all();
                                }
                            });
                        }
                        Err(error) => {
                            eprintln!("{port}: {error}");
                            if let Some(active) = recorder.take() {
                                if let Err(footer) = active.finish(Some(error.to_string())) {
                                    eprintln!("{port} GNSS capture footer: {footer}");
                                }
                            }
                            break;
                        }
                    }
                }
            }
            Err(error) => eprintln!("{port}: {error}"),
        }
        feed.state.lock().unwrap().clear_serial();
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nav(uptime: u32, tow_s: f64) -> Vec<u8> {
        let mut payload = [0; 72];
        payload[..4].copy_from_slice(&uptime.to_le_bytes());
        payload[4] = 7;
        payload[14..16].copy_from_slice(&2449_u16.to_le_bytes());
        payload[16..24].copy_from_slice(&tow_s.to_le_bytes());
        payload[24..32].copy_from_slice(&starlink_downlink::geodesy::WGS84_A.to_le_bytes());
        let mut frame = vec![0xba, 0xce, 72, 0, 1, 2];
        frame.extend(payload);
        let checksum = frame[2..].chunks_exact(4).fold(0_u32, |sum, word| {
            sum.wrapping_add(u32::from_le_bytes(word.try_into().unwrap()))
        });
        frame.extend(checksum.to_le_bytes());
        frame
    }

    #[test]
    fn host_replay_preserves_the_frame_tail_time_when_a_later_read_unlocks_it() {
        use sha2::{Digest, Sha256};
        use starlink_downlink::host_receipts::Capture;
        use std::fs;

        let root = std::env::temp_dir().join(format!("leopnt-rescanned-fix-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("receiver.bin");
        let mut raw = vec![0xba, 0xce, 128, 0, 0, 0];
        raw.extend(nav(1000, 192843.125));
        let frame_end = raw.len();
        raw.resize(138, 0);
        fs::write(&path, &raw).unwrap();
        let rows = [
            json!({"event":"start","schema":"leopnt.serial-receipts/v1","timing_scope":"host_read_completion",
                "host_monotonic":{"source":"windows_query_performance_counter","capture_session":"synthetic-host-replay",
                    "start_tick":"1000","ticks_per_second":"1000"}}),
            json!({"event":"read","byte_offset":0,"length":frame_end,"host_monotonic_tick":"1100"}),
            json!({"event":"read","byte_offset":frame_end,"length":raw.len()-frame_end,"host_monotonic_tick":"1300"}),
            json!({"event":"end","status":"completed","bytes":raw.len(),"read_batches":2,"host_monotonic_tick":"1400",
                "source_sha256":starlink_downlink::bits::format_hex_bytes(&Sha256::digest(&raw))}),
        ];
        let receipts = path.with_extension("bin.receipts.jsonl");
        fs::write(&receipts, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
        let capture = Capture::open(&path).unwrap();
        let (frames, fixes) = replay_receipts(&capture, Format::CasicNavSol).unwrap();
        assert_eq!(frames, 1);
        assert_eq!(fixes.len(), 1);
        assert_eq!(fixes[0].evidence_ready_tick, 1300);
        assert_eq!(fixes[0].evidence_message, "NAV-SOL");
        let fix: Value = serde_json::from_str(&fixes[0].fix.fix_json).unwrap();
        assert_eq!(fix["timing"]["nav_sol"]["source_byte_end"], frame_end);
        assert_eq!(capture.frame_receipt(frame_end as u64).unwrap().tick, 1100);

        let trace = root.join("consumer.jsonl");
        let header = json!({"event":"start","schema":"leopnt.gnss-stream-consumer/v1",
            "host_monotonic":rows[0]["host_monotonic"]});
        let consumer = json!({"event":"fix","fix_source":"casic_nav_sol","outcome":"new_source_epoch",
            "event_id":"bridge:1","source_epoch_utc":fix["utc"],"host_monotonic_tick":"1301"});
        let footer = json!({"event":"end","host_monotonic_tick":"1500"});
        let audit = |fix: &Value, mut consumer: Value| {
            consumer["received_event_payload_json"] = json!(json!({"session":"bridge","sequence":1,"fix":fix}).to_string());
            fs::write(&trace, format!("{header}\n{consumer}\n{footer}\n")).unwrap();
            super::super::nav_sol_publication::audit(&path, &trace).unwrap()
        };
        let verified = audit(&fix, consumer.clone());
        assert_eq!(verified["matched_fixes"], 1);
        assert_eq!(verified["p95_serial_read_to_native_consumer_ms"], json!([200.0, 202.0]));
        assert_eq!(verified["serial_read_to_consumer_deadline"],
            json!({"budget_ms":200.0,"on_time":0,"late":0,"boundary_uncertain":1}));
        assert_eq!(verified["matches"][0]["serial_read_to_consumer_deadline_status"], "boundary_uncertain");
        for (tick, status) in [("1299", "on_time"), ("1302", "late")] {
            let mut row = consumer.clone();
            row["host_monotonic_tick"] = json!(tick);
            let result = audit(&fix, row);
            assert_eq!(result["serial_read_to_consumer_deadline"][status], 1);
            assert_eq!(result["matches"][0]["serial_read_to_consumer_deadline_status"], status);
        }
        assert!(verified["receiver_solution_completion"].is_null());
        assert!(verified["fused_hardware_publication"].is_null());

        let mut changed = fix.clone();
        changed["position_ecef_m"][0] = json!(starlink_downlink::geodesy::WGS84_A + 1.0);
        let changed = audit(&changed, consumer.clone());
        assert_eq!(changed["wrong_raw_frame_or_payload"], 1);
        assert!(changed["p95_serial_read_to_native_consumer_ms"].is_null());
        assert_eq!(changed["serial_read_to_consumer_deadline"],
            json!({"budget_ms":200.0,"on_time":0,"late":0,"boundary_uncertain":0}));

        let mut no_binding = fix.clone();
        no_binding["timing"]["nav_sol"]["source_byte_end"] = Value::Null;
        let no_binding = audit(&no_binding, consumer.clone());
        assert_eq!(no_binding["no_capture_byte_binding"], 1);
        assert!(no_binding["p95_serial_read_to_native_consumer_ms"].is_null());

        let mut unordered = consumer;
        unordered["host_monotonic_tick"] = json!("1101");
        let unordered = audit(&fix, unordered);
        assert_eq!(unordered["consumer_order_unconfirmed"], 1);
        assert!(unordered["p95_serial_read_to_native_consumer_ms"].is_null());

        fs::remove_file(trace).unwrap();
        fs::remove_file(receipts).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn live_quality_is_attached_once_without_waiting_for_missing_or_ambiguous_gst() {
        let gst = |label: &str| {
            let body = format!("GNGST,{label},0.5,,,,1.0,2.0,3.0");
            let checksum = body.bytes().fold(0_u8, |sum, byte| sum ^ byte);
            format!("${body}*{checksum:02X}\r\n").into_bytes()
        };
        let receipt = |bridge_received_us| Receipt { bridge_received_us, host_received_unix_ms: None, source_byte_end: None };
        let clock = Instant::now() - Duration::from_secs(1);
        let feed = Feed::default();
        let mut input = CasicInput::default();
        let quality = gst("053345.125");
        input.ingest(&quality[..15], receipt(10), clock, &feed);
        input.ingest(&quality[15..], receipt(20), clock, &feed);
        input.ingest(&nav(1000, 192843.125), receipt(30), clock, &feed);
        let first = feed.state.lock().unwrap().events.back().unwrap().clone();
        let first_fix: Value = serde_json::from_str(&first.fix_json).unwrap();
        assert_eq!(first_fix["timing"]["gst"]["bridge_received_us"], 20);
        assert_eq!(first_fix["receiver_position_quality"]["gst"]["reported_sigma_enu_m"], json!([2.0, 1.0, 3.0]));
        assert!(first_fix["receiver_position_quality"]["fusion_covariance_ecef_m2"].is_null());

        input.ingest(&nav(1200, 192843.325), receipt(200_030), clock, &feed);
        input.ingest(&gst("053345.325"), receipt(210_000), clock, &feed);
        let quality = gst("053345.525");
        input.ingest(&quality, receipt(370_000), clock, &feed);
        input.ingest(&quality, receipt(390_000), clock, &feed);
        input.ingest(&nav(1400, 192843.525), receipt(400_030), clock, &feed);
        let state = feed.state.lock().unwrap();
        let second_fix: Value = serde_json::from_str(&state.events[1].fix_json).unwrap();
        let third_fix: Value = serde_json::from_str(&state.events[2].fix_json).unwrap();
        assert_eq!(second_fix["receiver_position_quality"]["gst_status"], "no_preceding_gst_at_fix_epoch");
        assert_eq!(third_fix["receiver_position_quality"]["gst_status"], "ambiguous_preceding_gst_at_fix_epoch");
        assert!(second_fix["timing"]["gst"].is_null());
        assert!(third_fix["timing"]["gst"].is_null());
        assert_eq!(state.events.len(), 3);
    }

    #[test]
    fn binary_fix_honors_stream_freshness_and_clears_on_an_invalid_position() {
        let decode = |mode: u8, uptime: u32, tow_s: f64| {
            let mut payload = [0; 72];
            payload[..4].copy_from_slice(&uptime.to_le_bytes());
            payload[4..7].copy_from_slice(&[mode, mode, 0]);
            payload[14..16].copy_from_slice(&2449_u16.to_le_bytes());
            payload[16..24].copy_from_slice(&tow_s.to_le_bytes());
            payload[24..32].copy_from_slice(&starlink_downlink::geodesy::WGS84_A.to_le_bytes());
            let mut frame = vec![0xba, 0xce, 72, 0, 1, 2];
            frame.extend(payload);
            let checksum = frame[2..].chunks_exact(4).fold(0_u32, |sum, word| {
                sum.wrapping_add(u32::from_le_bytes(word.try_into().unwrap()))
            });
            frame.extend(checksum.to_le_bytes());
            let mut decoder = CasicNavSol::default();
            frame.into_iter().find_map(|byte| decoder.push(byte)).unwrap()
        };
        let read = |bridge_received_us| Receipt { bridge_received_us, host_received_unix_ms: None, source_byte_end: None };
        let mut state = State::default();
        assert!(state.ingest_nav_sol(decode(7, 1000, 192843.125), read(10), 12));
        assert_eq!(state.current_fix_sequence(12), Some(1));
        assert!(!state.ingest_nav_sol(decode(7, 1000, 192843.126), read(30), 32));
        let snapshot: Value = serde_json::from_str(&state.snapshot(40, 42)).unwrap();
        assert_eq!(snapshot["fix"]["source"], "casic_nav_sol");
        assert_eq!(snapshot["fix"]["age_us"], 30);
        assert_eq!(snapshot["fix"]["timing"]["nav_sol"]["bridge_received_us"], 10);
        assert!(snapshot["fix"]["msl_m"].is_null());
        assert_eq!(state.current_fix_sequence(10 + CONFIRMED_FIX_MAX_AGE_US + 1), None);
        assert!(!state.ingest_nav_sol(decode(3, 1200, 192843.325), read(50), 52));
        assert_eq!(state.current_fix_sequence(52), None);
        let snapshot: Value = serde_json::from_str(&state.snapshot(52, 42)).unwrap();
        assert!(snapshot["fix"].is_null());
        let timing: Value = serde_json::from_str(&state.timing_snapshot("42")).unwrap();
        assert_eq!(timing["next_sequence"], 3);
        assert_eq!(timing["entries"][0]["sentence"], "NAV-SOL");
        assert!(timing["entries"][2]["utc"].is_null());
        state.clear_serial();
        assert!(!state.ingest_nav_sol(decode(7, 1000, 192843.125), read(60), 62));
        assert!(state.ingest_nav_sol(decode(7, 200, 192843.525), read(70), 72));
        assert_eq!(state.current_fix_sequence(72), Some(2));
    }

    impl State {
        fn ingest(&mut self, sentence: &str, tick: u64) {
            if self.ingest_received(
                sentence,
                Receipt {
                    bridge_received_us: tick,
                    host_received_unix_ms: None,
                    source_byte_end: None,
                },
            ) {
                self.record_fix_events(tick);
            }
        }
    }

    fn with_checksum(sentence: &str) -> String {
        let checksum = sentence.bytes().fold(0, |a, b| a ^ b);
        format!("${sentence}*{checksum:02X}")
    }

    #[test]
    fn publishes_each_qualified_epoch_even_when_the_latest_gga_has_advanced() {
        let mut state = State::default();
        let gga = |time| with_checksum(&format!("GNGGA,{time},2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"));
        let gsa = |dimension| with_checksum(&format!("GNGSA,A,{dimension},01,02,04,07,10,13,23,25,28,,,,1.2,0.7,0.9,4"));
        state.ingest(&gsa(2), 1);
        state.ingest(&gga("123501.00"), 2);
        state.ingest(&gga("123501.20"), 3);
        state.ingest(&with_checksum("GNZDA,123501.00,31,12,2025,00,00"), 4);
        assert!(state.events.is_empty());
        state.ingest(&gsa(3), 5);
        assert_eq!(state.current_fix_sequence(5), Some(2));
        let first = &state.events[0];
        let second = &state.events[1];
        assert_eq!((first.sequence, first.ready_us, first.latest_at_ready), (1, 5, false));
        assert_eq!((second.sequence, second.ready_us, second.latest_at_ready), (2, 5, true));
        let fix: serde_json::Value = serde_json::from_str(&first.fix_json).unwrap();
        assert_eq!(fix["timing"]["gga"]["bridge_received_us"], 2);
        assert_eq!(fix["timing"]["date_ready_bridge_us"], 4);
        assert_eq!(fix["utc"], "2025-12-31T12:35:01.00Z");
        assert!(fix["rank"].is_null());
        state.ingest(&gga("123501.2"), 6);
        state.ingest(&with_checksum("GNGGA,123501.40,,,,,0,00,,,,,,,"), 7);
        assert_eq!(state.event_sequence(), 2);
        assert!(state.current_fix_sequence(7).is_none());
        state.clear_serial();
        assert_eq!(state.event_sequence(), 2);
        assert!(state.current_fix_sequence(7).is_none());
        state.ingest(&gsa(3), 8);
        state.ingest(&gga("123502.00"), 9);
        assert_eq!(state.event_sequence(), 2);
        state.ingest(&with_checksum("GNZDA,123502.00,31,12,2025,00,00"), 10);
        assert_eq!(state.current_fix_sequence(10), Some(3));
        assert!(state.current_fix_sequence(CONFIRMED_FIX_MAX_AGE_US + 11).is_none());
    }

    #[test]
    fn fix_event_retention_is_bounded_without_renumbering() {
        let mut state = State::default();
        state.ingest(&with_checksum("GNGSA,A,3,01,02,04,07,10,13,23,25,28,,,,1.2,0.7,0.9,4"), 1);
        state.ingest(&with_checksum("GNZDA,123501.00,31,12,2025,00,00"), 2);
        for index in 0..(FIX_EVENT_CAPACITY + 3) {
            let gga = with_checksum(&format!("GNGGA,123501.{index:03},2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"));
            state.ingest(&gga, index as u64 + 3);
        }
        assert_eq!(state.events.len(), FIX_EVENT_CAPACITY);
        assert_eq!(state.events.front().unwrap().sequence, 4);
        assert_eq!(state.event_sequence(), FIX_EVENT_CAPACITY as u64 + 3);
    }

    #[test]
    fn date_is_joined_to_the_matching_position_second() {
        let mut state = State::default();
        state.ingest(&with_checksum("GNZDA,123459.00,31,12,2025,00,00"), 1);
        state.ingest(
            &with_checksum("GNGGA,123500.00,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            2,
        );
        assert!(state.snapshot(2, 0).contains("\"utc\":null"));
        state.ingest(&with_checksum("GNZDA,123500.00,31,12,2025,00,00"), 3);
        assert!(
            state
                .snapshot(3, 0)
                .contains("\"utc\":\"2025-12-31T12:35:00.00Z\"")
        );
        state.ingest(
            &with_checksum("GNGGA,123501.00,2300.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            1_000_002,
        );
        let pending: serde_json::Value = serde_json::from_str(&state.snapshot(1_000_003, 0)).unwrap();
        assert_eq!(pending["fix"]["latitude_deg"], 23);
        assert!(pending["fix"]["utc"].is_null());
        assert_eq!(
            pending["fix"]["timing"]["utc_status"],
            "no_fresh_qualified_utc_date"
        );
        assert_eq!(pending["confirmed_fix"]["latitude_deg"], 22);
        assert_eq!(pending["confirmed_fix"]["utc"], "2025-12-31T12:35:00.00Z");
        let expired: serde_json::Value = serde_json::from_str(&state.snapshot(1_500_003, 0)).unwrap();
        assert!(expired["confirmed_fix"].is_null());
        state.ingest(
            &with_checksum("GNZDA,123501.00,31,12,2025,00,00"),
            1_600_003,
        );
        assert!(
            state
                .snapshot(1_600_003, 0)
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
            source_byte_end: None,
        };
        state.ingest_received(
            &with_checksum("GNGGA,000000.15,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"),
            receipt,
        );
        let parse = |raw: String| serde_json::from_str::<serde_json::Value>(&raw).unwrap();
        let pending = parse(state.snapshot(30, 123));
        assert_eq!(pending["session"], "123");
        assert_eq!(pending["bridge_snapshot_us"], 30);
        assert_eq!(pending["fix"]["utc_hhmmss"], "000000.15");
        assert!(pending["fix"]["utc"].is_null());
        assert!(pending["fix"]["timing"]["matched_zda"].is_null());
        assert_eq!(pending["fix"]["age_us"], 20);
        assert_eq!(
            pending["fix"]["timing"]["gga"]["host_received_unix_ms"],
            1_767_225_600_100_u64
        );
        state.ingest(&with_checksum("GNZDA,000000.00,01,01,2026,00,00"), 31);
        let matched = parse(state.snapshot(32, 123));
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
    fn timing_snapshot_identifies_entries_lost_to_rollover_even_with_a_shared_receipt_time() {
        let mut state = State::default();
        let gga = with_checksum("GNGGA,123500.100,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,");
        for _ in 0..TIMING_CAPACITY + 2 {
            state.ingest(&gga, 20);
        }
        let trace: serde_json::Value = serde_json::from_str(&state.timing_snapshot("test")).unwrap();
        assert_eq!(trace["first_sequence"], 2);
        assert_eq!(trace["next_sequence"], TIMING_CAPACITY + 2);
        assert_eq!(trace["entries"].as_array().unwrap().len(), TIMING_CAPACITY);
        let first = &trace["entries"][0];
        assert_eq!(first["bridge_received_us"], 20);
        state.clear_serial();
        let reset: serde_json::Value = serde_json::from_str(&state.timing_snapshot("test")).unwrap();
        assert_eq!(reset["first_sequence"], TIMING_CAPACITY + 2);
        assert_eq!(reset["next_sequence"], TIMING_CAPACITY + 2);
        assert!(reset["entries"].as_array().unwrap().is_empty());
        state.ingest(&gga, 21);
        let reopened: serde_json::Value =
            serde_json::from_str(&state.timing_snapshot("test")).unwrap();
        assert_eq!(reopened["first_sequence"], TIMING_CAPACITY + 2);
        assert_eq!(reopened["next_sequence"], TIMING_CAPACITY + 3);
    }

    #[test]
    fn rmc_dates_a_fix_early_only_with_a_matching_epoch_and_prior_full_date() {
        let mut state = State::default();
        let gga = with_checksum("GNGGA,123500.100,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,");
        let rmc = |talker, time, status, date, mode| {
            with_checksum(&format!("{talker}RMC,{time},{status},2200.0,N,11400.0,E,0,0,{date},,,{mode}"))
        };
        let read = |state: &State, now| serde_json::from_str::<serde_json::Value>(&state.snapshot(now, 0)).unwrap();
        state.ingest(&gga, 20);
        state.ingest(&rmc("GN", "123500.1", "A", "311225", "A"), 21);
        assert!(read(&state, 21)["fix"]["utc"].is_null());
        state.ingest(&with_checksum("GNZDA,123459.00,31,12,2025,00,00"), 22);
        assert!(read(&state, 22)["fix"]["utc"].is_null());
        for sentence in [
            rmc("GP", "123500.1", "A", "311225", "A"),
            rmc("GN", "123500.2", "A", "311225", "A"),
            rmc("GN", "123500.1", "V", "311225", "A"),
            rmc("GN", "123500.1", "A", "311225", "N"),
            rmc("GN", "123500.1", "A", "010126", "A"),
        ] {
            state.ingest(&sentence, 23);
            assert!(read(&state, 23)["fix"]["utc"].is_null());
        }
        state.ingest(&rmc("GN", "123500.1", "A", "311225", "A"), 24);
        let early = read(&state, 24);
        assert_eq!(early["fix"]["utc"], "2025-12-31T12:35:00.100Z");
        assert_eq!(early["fix"]["timing"]["date_ready_bridge_us"], 24);
        assert_eq!(early["fix"]["timing"]["utc_status"], "same_epoch_rmc_zda_anchored");
        assert_eq!(early["fix"]["timing"]["rmc_date_anchor_zda"]["bridge_received_us"], 22);
        assert!(early["fix"]["timing"]["matched_zda"].is_null());
        state.ingest(&with_checksum("GNZDA,123500.00,31,12,2025,00,00"), 25);
        let both = read(&state, 25);
        assert_eq!(both["fix"]["timing"]["matched_zda"]["bridge_received_us"], 25);
        assert_eq!(both["fix"]["timing"]["date_ready_bridge_us"], 24);

        state.ingest(&with_checksum("GNZDA,235959.00,31,12,2025,00,00"), 26);
        state.ingest(&with_checksum("GNGGA,000000.00,2200.0,N,11400.0,E,1,09,0.7,17.0,M,-4.0,M,,"), 27);
        state.ingest(&rmc("GN", "000000", "A", "010126", "A"), 28);
        assert!(read(&state, 28)["fix"]["utc"].is_null());
        state.ingest(&with_checksum("GNZDA,000000.00,01,01,2026,00,00"), 29);
        let new_date = read(&state, 29);
        assert_eq!(new_date["fix"]["utc"], "2026-01-01T00:00:00.00Z");
        assert_eq!(new_date["fix"]["timing"]["utc_status"], "same_second_zda");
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
        assert!(state.snapshot(2, 0).contains("\"ellipsoid_m\":13"));
        state.ingest(&with_checksum("GNGGA,091116.000,,,,,0,00,,,,,,,"), 3);
        let snapshot = state.snapshot(3, 0);
        assert!(
            snapshot.starts_with("{\"status\":\"available\",\"fix\":{\"status\":\"unavailable\"")
        );
        assert!(snapshot.contains("\"latitude_deg\":null"));
        assert!(snapshot.contains("\"ellipsoid_m\":null"));
        assert!(state.snapshot(FRESH_US + 4, 0).contains("\"fix\":null"));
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
        assert!(state.snapshot(2, 0).contains("\"satellites\":[]"));
        state.ingest("$BDGSV,3,3,09,28,48,218,34,0*00", 3);
        assert!(state.snapshot(3, 0).contains("\"satellites\":[]"));
        state.ingest("$BDGSV,3,3,09,28,48,218,34,0*47", 4);
        assert_eq!(state.snapshot(4, 0).matches("\"system\":\"BDS\"").count(), 9);
        assert!(
            state
                .snapshot(4 + FRESH_US + 1, 0)
                .contains("\"satellites\":[]")
        );
    }
}
