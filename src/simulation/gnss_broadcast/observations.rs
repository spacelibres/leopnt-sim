//! Read GPS and BeiDou receiver observables in RINEX 3/4.
//!
//! This reader retains the recorded reception epoch and original observations.
//! A RINEX observation record contains neither a broadcast state nor truth.
use super::rinex::System;
use crate::ephemeris::ocm::Epoch;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const GPS_ORIGIN_NS: i128 = 315_964_800_000_000_000;
const BDT_TO_GPS_S: i64 = 14;

#[derive(Clone, Copy, PartialEq, Serialize)]
enum TimeScale {
    #[serde(rename = "GPS")]
    Gps,
    #[serde(rename = "BDT")]
    Bdt,
}

#[derive(Serialize)]
pub(super) struct ObservationFile {
    major_version: u8,
    time_scale: TimeScale,
    receiver_clock_offset_applied: bool,
    cn0_unit_declared: bool,
    pub(super) declared_interval_s: Option<f64>,
    #[serde(skip)]
    marker_name: Option<String>,
    #[serde(skip)]
    pub(super) archive_cadence: Option<ArchiveCadence>,
    pub(super) approximate_marker_m: Option<[f64; 3]>,
    pub(super) applied_code_biases: BTreeSet<u8>,
    pub(super) epochs: Vec<RecordedEpoch>,
    #[serde(skip)]
    dual_coverage: BTreeMap<DualSignal, DualCoverage>,
}

#[derive(Clone, Serialize)]
pub(super) struct ArchiveCadence {
    original_filename: String,
    interval_s: f64,
    matching_single_intervals: usize,
    provenance: &'static str,
}

#[derive(Serialize)]
pub(super) struct RecordedEpoch {
    pub(super) original_time: String,
    pub(super) gps_seconds: i64,
    pub(super) gps_picoseconds: u64,
    receiver_clock_offset_s: Option<f64>,
    power_interruption: bool,
    pub(super) phase_break_before: bool,
    pub(super) observations: Vec<RecordedObservation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct ReferenceEpoch {
    pub(super) gps_seconds: i64,
    pub(super) gps_picoseconds: u64,
    pub(super) source: &'static str,
}

impl ReferenceEpoch {
    /// Highest representable GPS second that does not exceed the OBS reception epoch.
    pub(super) fn gps_receipt_cutoff(self) -> f64 {
        let seconds = self.gps_seconds as f64;
        let fraction = self.gps_picoseconds as f64 * 1e-12;
        let rounded = seconds + fraction;
        if rounded - seconds <= fraction || rounded == 0.0 {
            return rounded;
        }
        let bits = rounded.to_bits();
        f64::from_bits(if rounded > 0.0 { bits - 1 } else { bits + 1 })
    }

    pub(super) fn interval_s_since(self, previous: Self) -> f64 {
        gps_interval_s(
            (previous.gps_seconds, previous.gps_picoseconds),
            (self.gps_seconds, self.gps_picoseconds),
        )
    }
}

#[derive(Clone, PartialEq, Serialize)]
pub(super) struct RecordedObservation {
    pub(super) id: String,
    pub(super) system: System,
    pub(super) code: &'static str,
    pub(super) pseudorange_m: Option<f64>,
    pub(super) doppler_hz: Option<f64>,
    pub(super) carrier_phase: Option<CarrierPhase>,
    signal_strength: Option<f64>,
    pub(super) cn0_db_hz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) dual_code: Option<DualCode>,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
pub(super) struct DualCode {
    pub(super) signal: DualSignal,
    pub(super) pseudoranges_m: [f64; 2],
    pub(super) cn0_db_hz: [Option<f64>; 2],
    pub(super) carrier_phase: [Option<CarrierPhase>; 2],
    pub(super) doppler_hz: [Option<f64>; 2],
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub(super) enum DualSignal {
    #[serde(rename = "C1W/C2W")]
    GpsW,
    #[serde(rename = "C1P/C2P")]
    GpsP,
    #[serde(rename = "C1Y/C2Y")]
    GpsY,
    #[serde(rename = "C1C/C2S")]
    GpsL2cM,
    #[serde(rename = "C1C/C2L")]
    GpsL2cL,
    #[serde(rename = "C1C/C2X")]
    GpsL2cCombined,
    #[serde(rename = "C2I/C6I")]
    BdsI,
    #[serde(rename = "C2I/C7I")]
    BdsB2i,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum BdsSecondary {
    B3i,
    B2i,
}

impl DualSignal {
    const GPS_LEGACY: [Self; 3] = [Self::GpsW, Self::GpsP, Self::GpsY];
    const GPS_CIVIL: [Self; 3] = [Self::GpsL2cCombined, Self::GpsL2cL, Self::GpsL2cM];

    pub(super) fn uses_gps_cnav(self) -> bool {
        matches!(self, Self::GpsL2cM | Self::GpsL2cL | Self::GpsL2cCombined)
    }

    pub(super) fn system(self) -> System {
        if matches!(self, Self::BdsI | Self::BdsB2i) {
            System::Bds
        } else {
            System::Gps
        }
    }

    pub(super) fn codes(self) -> [&'static str; 2] {
        match self {
            Self::GpsW => ["C1W", "C2W"],
            Self::GpsP => ["C1P", "C2P"],
            Self::GpsY => ["C1Y", "C2Y"],
            Self::GpsL2cM => ["C1C", "C2S"],
            Self::GpsL2cL => ["C1C", "C2L"],
            Self::GpsL2cCombined => ["C1C", "C2X"],
            Self::BdsI => ["C2I", "C6I"],
            Self::BdsB2i => ["C2I", "C7I"],
        }
    }

    fn strengths(self) -> [&'static str; 2] {
        match self {
            Self::GpsW => ["S1W", "S2W"],
            Self::GpsP => ["S1P", "S2P"],
            Self::GpsY => ["S1Y", "S2Y"],
            Self::GpsL2cM => ["S1C", "S2S"],
            Self::GpsL2cL => ["S1C", "S2L"],
            Self::GpsL2cCombined => ["S1C", "S2X"],
            Self::BdsI => ["S2I", "S6I"],
            Self::BdsB2i => ["S2I", "S7I"],
        }
    }

    pub(super) fn phases(self) -> [&'static str; 2] {
        match self {
            Self::GpsW => ["L1W", "L2W"],
            Self::GpsP => ["L1P", "L2P"],
            Self::GpsY => ["L1Y", "L2Y"],
            Self::GpsL2cM => ["L1C", "L2S"],
            Self::GpsL2cL => ["L1C", "L2L"],
            Self::GpsL2cCombined => ["L1C", "L2X"],
            Self::BdsI => ["L2I", "L6I"],
            Self::BdsB2i => ["L2I", "L7I"],
        }
    }

    fn dopplers(self) -> [&'static str; 2] {
        match self {
            Self::GpsW => ["D1W", "D2W"],
            Self::GpsP => ["D1P", "D2P"],
            Self::GpsY => ["D1Y", "D2Y"],
            Self::GpsL2cM => ["D1C", "D2S"],
            Self::GpsL2cL => ["D1C", "D2L"],
            Self::GpsL2cCombined => ["D1C", "D2X"],
            Self::BdsI => ["D2I", "D6I"],
            Self::BdsB2i => ["D2I", "D7I"],
        }
    }
}

#[derive(Default, Serialize)]
struct DualCoverage {
    code_satellite_epochs: usize,
    phase_satellite_epochs: usize,
    doppler_satellite_epochs: usize,
    complete_satellite_epochs: usize,
    epochs_with_complete_satellite: usize,
    #[serde(skip)]
    last_complete_epoch: Option<usize>,
}

impl DualCoverage {
    fn observe(&mut self, pair: DualCode, epoch_index: usize) {
        let phase = pair.carrier_phase.iter().all(|item| {
            item.is_some_and(|phase| phase.loss_of_lock_indicator.unwrap_or(0) & 2 == 0)
        });
        let doppler = pair.doppler_hz.iter().all(Option::is_some);
        self.code_satellite_epochs += 1;
        self.phase_satellite_epochs += usize::from(phase);
        self.doppler_satellite_epochs += usize::from(doppler);
        if phase && doppler {
            self.complete_satellite_epochs += 1;
            if self.last_complete_epoch != Some(epoch_index) {
                self.epochs_with_complete_satellite += 1;
                self.last_complete_epoch = Some(epoch_index);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize)]
pub(super) struct CarrierPhase {
    pub(super) cycles: f64,
    pub(super) loss_of_lock_indicator: Option<u8>,
}

impl ObservationFile {
    pub(super) fn continuity_interval_s(&self) -> Option<f64> {
        self.declared_interval_s.or_else(|| {
            self.archive_cadence
                .as_ref()
                .map(|archive| archive.interval_s)
        })
    }

    pub(super) fn verify_archive_cadence(&mut self, filename: &str) {
        if self.declared_interval_s.is_some() {
            return;
        }
        self.archive_cadence = self.verified_archive_cadence(filename);
    }

    fn verified_archive_cadence(&self, filename: &str) -> Option<ArchiveCadence> {
        let (stem, extension) = filename.split_once('.')?;
        if !matches!(
            extension,
            "rnx" | "crx" | "rnx.gz" | "crx.gz" | "rnx.bz2" | "crx.bz2" | "rnx.zip" | "crx.zip"
        ) {
            return None;
        }
        let [station, source, stamp, period, cadence, kind] =
            stem.split('_').collect::<Vec<_>>()[..]
        else {
            return None;
        };
        if station.len() != 9
            || !station
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            || Some(station) != self.marker_name.as_deref()
            || !matches!(source, "R" | "S" | "U")
            || !matches!(kind, "MO" | "GO" | "CO")
            || !matches!(
                period.as_bytes(),
                [b'0'..=b'9', b'0'..=b'9', b'M' | b'H' | b'D' | b'Y' | b'U']
            )
        {
            return None;
        }
        let first = self.epochs.first()?;
        let year = first.original_time.get(..4)?;
        let year_start = gpst_civil_time(&format!("{year}-01-01T00:00:00"), "")?.0;
        let first_civil = gpst_civil_time(first.original_time.get(..19)?, "")?.0;
        let ordinal = (first_civil - year_start) / 86400 + 1;
        let hour = first.original_time.get(11..13)?;
        let minute = first.original_time.get(14..16)?;
        if stamp != format!("{year}{ordinal:03}{hour}{minute}") {
            return None;
        }
        let [a @ b'0'..=b'9', b @ b'0'..=b'9', unit] = *cadence.as_bytes() else {
            return None;
        };
        let rate = f64::from((a - b'0') * 10 + (b - b'0'));
        if rate == 0.0 {
            return None;
        }
        let nominal = match unit {
            b'C' => 1.0 / (rate * 100.0),
            b'Z' => 1.0 / rate,
            b'S' => rate,
            b'M' => rate * 60.0,
            b'H' => rate * 3600.0,
            b'D' => rate * 86400.0,
            _ => return None,
        };
        let mut matching_single_intervals = 0;
        for pair in self
            .epochs
            .windows(2)
            .filter(|pair| !pair[1].phase_break_before)
        {
            let periods = interval_s(&pair[0], &pair[1]) / nominal;
            let nearest = periods.round();
            if nearest < 1.0 || (periods - nearest).abs() > 0.01 {
                return None;
            }
            matching_single_intervals += usize::from(nearest == 1.0);
        }
        (matching_single_intervals >= 2).then(|| ArchiveCadence {
            original_filename: filename.to_owned(),
            interval_s: nominal,
            matching_single_intervals,
            provenance: "derived",
        })
    }

    pub(super) fn original_epoch_indices(
        &self,
        original: &Self,
    ) -> Result<Vec<usize>, &'static str> {
        if self.time_scale != original.time_scale
            || self.receiver_clock_offset_applied != original.receiver_clock_offset_applied
            || self.cn0_unit_declared != original.cn0_unit_declared
            || self.applied_code_biases != original.applied_code_biases
        {
            return Err("原始与裁剪 OBS 的时标、接收机钟差或信号校正声明不一致");
        }
        let stamp = |epoch: &RecordedEpoch| (epoch.gps_seconds, epoch.gps_picoseconds);
        let mut entries = original.epochs.iter().enumerate().peekable();
        self.epochs
            .iter()
            .map(|epoch| {
                while entries
                    .peek()
                    .is_some_and(|(_, source)| stamp(source) < stamp(epoch))
                {
                    entries.next();
                }
                let (index, source) = entries.next().ok_or("裁剪 OBS 历元不在原始文件中")?;
                if stamp(source) != stamp(epoch) {
                    return Err("裁剪 OBS 历元不在原始文件中");
                }
                if source.receiver_clock_offset_s != epoch.receiver_clock_offset_s
                    || source.power_interruption != epoch.power_interruption
                    || source.observations != epoch.observations
                {
                    return Err("裁剪 OBS 与原始文件的同历元观测字段不一致");
                }
                Ok(index)
            })
            .collect()
    }
}

pub(super) fn interval_s(previous: &RecordedEpoch, current: &RecordedEpoch) -> f64 {
    gps_interval_s(
        (previous.gps_seconds, previous.gps_picoseconds),
        (current.gps_seconds, current.gps_picoseconds),
    )
}

pub(super) fn gps_interval_s((old_s, old_ps): (i64, u64), (new_s, new_ps): (i64, u64)) -> f64 {
    (new_s - old_s) as f64 + (new_ps as f64 - old_ps as f64) * 1e-12
}

impl ObservationFile {
    /// An epoch for independent RTK matching. Keep the original epoch, code
    /// and phase in the same clock convention for the observation equations.
    pub(super) fn reference_epoch(&self, epoch: &RecordedEpoch) -> Option<ReferenceEpoch> {
        const PICOS_PER_SECOND: i128 = 1_000_000_000_000;
        let (offset_ps, source) = if self.receiver_clock_offset_applied {
            (0, "rinex_receiver_clock_already_applied")
        } else {
            let offset_s = epoch.receiver_clock_offset_s?;
            // RINEX F15.12 offsets fit well within this bound and round back
            // to their recorded picosecond precision.
            if offset_s.abs() >= 100.0 {
                return None;
            }
            (
                (offset_s * PICOS_PER_SECOND as f64).round() as i128,
                "rinex_epoch_receiver_clock_offset",
            )
        };
        let stamp = i128::from(epoch.gps_seconds) * PICOS_PER_SECOND
            + i128::from(epoch.gps_picoseconds)
            - offset_ps;
        Some(ReferenceEpoch {
            gps_seconds: i64::try_from(stamp.div_euclid(PICOS_PER_SECOND)).ok()?,
            gps_picoseconds: u64::try_from(stamp.rem_euclid(PICOS_PER_SECOND)).ok()?,
            source,
        })
    }

    pub(super) fn summary(&self) -> serde_json::Value {
        let counts = |system| {
            let mut pseudoranges = 0;
            let mut doppler = 0;
            let mut carrier_phase = 0;
            let mut cn0 = 0;
            let mut dual_code_pairs = 0;
            for observation in self.epochs.iter().flat_map(|epoch| &epoch.observations) {
                if observation.system == system {
                    pseudoranges += usize::from(observation.pseudorange_m.is_some());
                    doppler += usize::from(observation.doppler_hz.is_some());
                    carrier_phase += usize::from(observation.carrier_phase.is_some());
                    cn0 += usize::from(observation.cn0_db_hz.is_some());
                    dual_code_pairs += usize::from(observation.dual_code.is_some());
                }
            }
            serde_json::json!({ "pseudoranges": pseudoranges, "doppler": doppler, "carrier_phase": carrier_phase, "cn0": cn0, "dual_code_pairs":dual_code_pairs })
        };
        let mut intervals: Vec<_> = self
            .epochs
            .windows(2)
            .map(|pair| {
                let [previous, current] = pair else {
                    unreachable!()
                };
                interval_s(previous, current)
            })
            .collect();
        intervals.sort_unstable_by(f64::total_cmp);
        let count = intervals.len();
        let median_interval_s =
            (count != 0).then(|| 0.5 * (intervals[(count - 1) / 2] + intervals[count / 2]));
        serde_json::json!({
            "major_version": self.major_version,
            "time_scale": self.time_scale,
            "receiver_clock_offset_applied": self.receiver_clock_offset_applied,
            "clock_referenced_epochs": self.epochs.iter().filter(|epoch| self.reference_epoch(epoch).is_some()).count(),
            "cn0_unit_declared": self.cn0_unit_declared,
            "declared_interval_s": self.declared_interval_s,
            "epochs": self.epochs.len(),
            "first_epoch": &self.epochs[0].original_time,
            "last_epoch": &self.epochs[self.epochs.len() - 1].original_time,
            "median_interval_s": median_interval_s,
            "gps": counts(System::Gps),
            "bds": counts(System::Bds),
            "dual_signal_coverage": self.dual_coverage,
        })
    }
}

struct Types {
    count: usize,
    codes: Vec<String>,
}

impl Types {
    fn field_start(&self, code: &str) -> Option<usize> {
        self.codes
            .iter()
            .position(|value| value == code)
            .map(|index| 3 + 16 * index)
    }

    fn measurement(&self, line: &str, code: &str) -> Result<Option<f64>, &'static str> {
        let Some(start) = self.field_start(code) else {
            return Ok(None);
        };
        fixed_number(line, start, 14)
    }

    fn carrier_phase(&self, line: &str, code: &str) -> Option<CarrierPhase> {
        let start = self.field_start(code)?;
        let cycles = fixed_number(line, start, 14).ok()??;
        if cycles == 0.0 {
            return None;
        }
        let loss_of_lock_indicator = match line.as_bytes().get(start + 14).copied() {
            None | Some(b' ') => None,
            Some(flag @ b'0'..=b'7') => Some(flag - b'0'),
            _ => return None,
        };
        Some(CarrierPhase {
            cycles,
            loss_of_lock_indicator,
        })
    }
}

fn fixed_number(line: &str, start: usize, width: usize) -> Result<Option<f64>, &'static str> {
    let tail = line.get(start..).unwrap_or("");
    match tail.get(..width) {
        Some(field) => finite(field.trim()),
        None if tail.trim().is_empty() => Ok(None),
        None => Err("RINEX 数值字段不完整"),
    }
}

fn finite(value: &str) -> Result<Option<f64>, &'static str> {
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .map(Some)
        .ok_or("RINEX 观测或钟差字段不是有效数值")
}

pub(super) fn fractional_picoseconds(fraction: &str) -> Option<u64> {
    if fraction.len() > 12 || !fraction.bytes().all(|value| value.is_ascii_digit()) {
        return None;
    }
    format!("{fraction:0<12}").parse().ok()
}

pub(super) fn gpst_civil_time(second: &str, fraction: &str) -> Option<(i64, u64)> {
    // A continuous time-scale label uses only the proleptic calendar value.
    let calendar = Epoch::parse_utc(&format!("{second}Z")).ok()?.unix_ns?;
    let seconds = (calendar - GPS_ORIGIN_NS).div_euclid(1_000_000_000);
    Some((seconds.try_into().ok()?, fractional_picoseconds(fraction)?))
}

fn parse_time(
    fields: &[&str],
    scale: TimeScale,
    extra_seconds_digits: &str,
) -> Option<(String, i64, u64)> {
    let year: u32 = fields[0].parse().ok()?;
    let month: u8 = fields[1].parse().ok()?;
    let day: u8 = fields[2].parse().ok()?;
    let hour: u8 = fields[3].parse().ok()?;
    let minute: u8 = fields[4].parse().ok()?;
    let (whole, fraction) = fields[5].split_once('.').unwrap_or((fields[5], ""));
    let seconds: u8 = whole.parse().ok()?;
    if seconds >= 60
        || fraction.len() > 7
        || !fraction.bytes().all(|v| v.is_ascii_digit())
        || (!extra_seconds_digits.is_empty()
            && (fraction.len() != 7
                || extra_seconds_digits.len() != 5
                || !extra_seconds_digits.bytes().all(|v| v.is_ascii_digit())))
    {
        return None;
    }
    let second = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{seconds:02}");
    let fraction = format!("{fraction}{extra_seconds_digits}");
    let (seconds, picos) = gpst_civil_time(&second, &fraction)?;
    let offset = if matches!(scale, TimeScale::Bdt) {
        BDT_TO_GPS_S
    } else {
        0
    };
    Some((format!("{second}.{fraction:0<7}"), seconds + offset, picos))
}

#[cfg(test)]
pub(super) fn read(text: &str) -> Result<ObservationFile, &'static str> {
    read_with_dual_selection(text, None, false)
}

pub(super) fn inspect(text: &str) -> Result<serde_json::Value, &'static str> {
    Ok(parse(text, None, false, true)?.summary())
}

pub(super) fn read_with_dual_selection(
    text: &str,
    secondary: Option<BdsSecondary>,
    select_gps_civil: bool,
) -> Result<ObservationFile, &'static str> {
    parse(text, secondary, select_gps_civil, false)
}

fn parse(
    text: &str,
    secondary: Option<BdsSecondary>,
    select_gps_civil: bool,
    inspect_dual_coverage: bool,
) -> Result<ObservationFile, &'static str> {
    if !text.is_ascii() {
        return Err("RINEX 观测文件应为 ASCII 文本");
    }
    let mut lines = text.lines();
    let header = lines.next().ok_or("缺少 RINEX 文件头")?;
    if header.get(60..).map(str::trim) != Some("RINEX VERSION / TYPE")
        || header.as_bytes().get(20) != Some(&b'O')
    {
        return Err("需要 RINEX 观测文件");
    }
    let version = finite(header.get(..9).unwrap_or("").trim())?.ok_or("缺少 RINEX 版本")?;
    if !(3.0..5.0).contains(&version) {
        return Err("支持 RINEX 3 和 4 观测文件");
    }
    let default_scale = match header.as_bytes().get(40) {
        Some(b'G') => Some(TimeScale::Gps),
        Some(b'C') => Some(TimeScale::Bdt),
        _ => None,
    };
    let mut time_scale = None;
    let mut receiver_clock_offset_applied = false;
    let mut cn0_unit_declared = false;
    let mut declared_interval_s = None;
    let mut marker_name = None;
    let mut approximate_marker_m = None;
    let mut applied_code_biases = BTreeSet::new();
    let mut types = BTreeMap::<u8, Types>::new();
    let mut last_system = None;
    loop {
        let line = lines.next().ok_or("RINEX 观测文件头未结束")?;
        let (content, label) = line.split_at(line.len().min(60));
        match label.trim() {
            "MARKER NAME" => marker_name = Some(content.trim().to_owned()),
            "SYS / # / OBS TYPES" => {
                let system = match content.as_bytes().first().copied() {
                    Some(id) if id.is_ascii_uppercase() => {
                        let count = content
                            .get(3..6)
                            .and_then(|s| s.trim().parse().ok())
                            .filter(|count| (1..=96).contains(count))
                            .ok_or("RINEX 观测类型数量无效")?;
                        if types
                            .insert(
                                id,
                                Types {
                                    count,
                                    codes: Vec::new(),
                                },
                            )
                            .is_some()
                        {
                            return Err("RINEX 观测类型定义重复");
                        }
                        last_system = Some(id);
                        id
                    }
                    Some(b' ') => last_system.ok_or("RINEX 观测类型续行缺少星座")?,
                    _ => return Err("RINEX 观测类型缺少星座"),
                };
                let item = types.get_mut(&system).unwrap();
                for field in content.get(7..).unwrap_or("").split_ascii_whitespace() {
                    if field.len() != 3
                        || item.codes.len() == item.count
                        || item.codes.iter().any(|value| value == field)
                    {
                        return Err("RINEX 观测类型无效或重复");
                    }
                    item.codes.push(field.to_owned());
                }
            }
            "TIME OF FIRST OBS" => {
                time_scale = match content.split_ascii_whitespace().nth(6) {
                    Some("GPS") => Some(TimeScale::Gps),
                    Some("BDT") => Some(TimeScale::Bdt),
                    Some(_) => return Err("当前仅支持 GPS 时标和北斗时标的 RINEX 观测"),
                    None => None,
                };
            }
            "SIGNAL STRENGTH UNIT" => cn0_unit_declared = content.trim() == "DBHZ",
            "INTERVAL" => {
                declared_interval_s = content
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite() && *value > 0.0);
            }
            "APPROX POSITION XYZ" => {
                if let (Some(x), Some(y), Some(z)) = (
                    fixed_number(content, 0, 14)?,
                    fixed_number(content, 14, 14)?,
                    fixed_number(content, 28, 14)?,
                ) {
                    approximate_marker_m = Some([x, y, z]);
                }
            }
            "SYS / DCBS APPLIED" => {
                if let Some((&system, metadata)) = content.as_bytes().split_first() {
                    if metadata.iter().any(|value| !value.is_ascii_whitespace()) {
                        applied_code_biases.insert(system);
                    }
                }
            }
            "RCV CLOCK OFFS APPL" => {
                receiver_clock_offset_applied = match content.trim() {
                    "0" => false,
                    "1" => true,
                    _ => return Err("RINEX 接收机钟差应用标志无效"),
                };
            }
            "SYS / SCALE FACTOR" => {
                if content.split_ascii_whitespace().nth(1) != Some("1") {
                    return Err("当前不处理带观测缩放系数的 RINEX 记录");
                }
            }
            "END OF HEADER" => break,
            _ => {}
        }
    }
    let time_scale = time_scale
        .or(default_scale)
        .ok_or("混合 RINEX 观测缺少显式时标")?;
    if types.is_empty() || types.values().any(|item| item.codes.len() != item.count) {
        return Err("RINEX 观测类型表缺失或不完整");
    }

    // A receiver has a different inter-frequency code bias for each pair.
    // Keep one BeiDou pair per file so it can share one fitted clock.
    let bds_signal = match secondary {
        Some(BdsSecondary::B2i) => DualSignal::BdsB2i,
        Some(BdsSecondary::B3i) => DualSignal::BdsI,
        None if types
            .get(&b'C')
            .is_some_and(|item| item.field_start("C6I").is_some()) =>
        {
            DualSignal::BdsI
        }
        None => DualSignal::BdsB2i,
    };
    let gps_civil_signal = types.get(&b'G').and_then(|item| {
        DualSignal::GPS_CIVIL.into_iter().find(|signal| {
            signal
                .codes()
                .iter()
                .all(|code| item.field_start(code).is_some())
        })
    });
    // Keep one civil code pair per receiver file to keep the same clock datum.
    let gps_signals = if select_gps_civil {
        gps_civil_signal.as_slice()
    } else {
        &DualSignal::GPS_LEGACY
    };

    let mut dual_coverage = BTreeMap::new();
    if inspect_dual_coverage {
        for signal in DualSignal::GPS_LEGACY
            .into_iter()
            .chain(DualSignal::GPS_CIVIL)
            .chain([DualSignal::BdsI, DualSignal::BdsB2i])
        {
            let system = if signal.system() == System::Gps {
                b'G'
            } else {
                b'C'
            };
            if types.get(&system).is_some_and(|item| {
                signal
                    .codes()
                    .iter()
                    .all(|code| item.field_start(code).is_some())
            }) {
                dual_coverage.insert(signal, DualCoverage::default());
            }
        }
    }
    let mut epochs = Vec::<RecordedEpoch>::new();
    for_epoch(
        &mut lines,
        &types,
        time_scale,
        cn0_unit_declared,
        bds_signal,
        gps_signals,
        &mut epochs,
        &mut dual_coverage,
    )?;
    if epochs.is_empty() {
        return Err("RINEX 观测文件中没有观测历元");
    }
    Ok(ObservationFile {
        major_version: version as u8,
        time_scale,
        receiver_clock_offset_applied,
        cn0_unit_declared,
        declared_interval_s,
        marker_name,
        archive_cadence: None,
        approximate_marker_m,
        applied_code_biases,
        epochs,
        dual_coverage,
    })
}

fn for_epoch<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    types: &BTreeMap<u8, Types>,
    scale: TimeScale,
    cn0_unit_declared: bool,
    bds_signal: DualSignal,
    gps_signals: &[DualSignal],
    epochs: &mut Vec<RecordedEpoch>,
    dual_coverage: &mut BTreeMap<DualSignal, DualCoverage>,
) -> Result<(), &'static str> {
    let mut phase_break = false;
    while let Some(line) = lines.next() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with('>') {
            return Err("RINEX 观测历元缺少起始标记");
        }
        let fields: Vec<_> = line
            .get(2..29)
            .unwrap_or("")
            .split_ascii_whitespace()
            .collect();
        if fields.len() != 6 {
            return Err("RINEX 观测历元字段不完整");
        }
        let flag: u8 = line
            .get(31..32)
            .and_then(|value| value.parse().ok())
            .ok_or("RINEX 历元标志无效")?;
        let count: u16 = line
            .get(32..35)
            .and_then(|value| value.trim().parse().ok())
            .ok_or("RINEX 历元记录数无效")?;
        match flag {
            0 | 1 => {}
            2 | 3 | 5 | 6 => {
                if lines.by_ref().take(usize::from(count)).count() != usize::from(count) {
                    return Err("RINEX 历元事件记录不完整");
                }
                phase_break = true;
                continue;
            }
            4 => return Err("当前不处理历元内更新观测文件头的 RINEX 记录"),
            _ => return Err("RINEX 历元标志无效"),
        }
        let extra_digits = line.get(57..).unwrap_or("").trim();
        let (original_time, gps_seconds, gps_picoseconds) =
            parse_time(&fields, scale, extra_digits).ok_or("RINEX 观测历元时刻无效")?;
        if epochs.last().is_some_and(|last| {
            (last.gps_seconds, last.gps_picoseconds) >= (gps_seconds, gps_picoseconds)
        }) {
            return Err("RINEX 观测历元必须按时间严格递增");
        }
        let receiver_clock_offset_s = fixed_number(line, 41, 15)?;
        let mut observations = Vec::new();
        let mut seen = BTreeSet::new();
        for _ in 0..count {
            let line = lines.next().ok_or("RINEX 卫星观测记录不完整")?;
            let id = line.get(..3).ok_or("RINEX 卫星标识无效")?;
            let [system, b'0'..=b'9', b'0'..=b'9'] = id.as_bytes() else {
                return Err("RINEX 卫星标识无效");
            };
            if !seen.insert(id) {
                return Err("同一 RINEX 历元包含重复卫星");
            }
            let (system, code, doppler, phase, strength) = match system {
                b'G' => (System::Gps, "C1C", "D1C", "L1C", "S1C"),
                b'C' => (System::Bds, "C2I", "D2I", "L2I", "S2I"),
                _ => continue,
            };
            let item = types
                .get(&id.as_bytes()[0])
                .ok_or("RINEX 卫星星座缺少观测类型表")?;
            let pseudorange_m = item.measurement(line, code)?.filter(|v| *v > 0.0);
            let doppler_hz = item.measurement(line, doppler)?;
            let signal_strength = item.measurement(line, strength)?;
            let cn0_db_hz = cn0_unit_declared.then_some(signal_strength).flatten();
            let signals = match system {
                System::Gps => gps_signals,
                System::Bds => std::slice::from_ref(&bds_signal),
                System::Other => &[],
            };
            for (&signal, coverage) in dual_coverage
                .iter_mut()
                .filter(|(signal, _)| signal.system() == system)
            {
                if let Some(pair) =
                    dual_code(item, line, std::slice::from_ref(&signal), cn0_unit_declared)
                {
                    coverage.observe(pair, epochs.len());
                }
            }
            let dual_code = dual_code(item, line, signals, cn0_unit_declared);
            observations.push(RecordedObservation {
                id: id.to_owned(),
                system,
                code,
                pseudorange_m,
                doppler_hz,
                carrier_phase: item.carrier_phase(line, phase),
                signal_strength,
                cn0_db_hz,
                dual_code,
            });
        }
        epochs.push(RecordedEpoch {
            original_time,
            gps_seconds,
            gps_picoseconds,
            receiver_clock_offset_s,
            power_interruption: flag == 1,
            phase_break_before: flag == 1 || phase_break,
            observations,
        });
        phase_break = false;
    }
    Ok(())
}

fn dual_code(
    item: &Types,
    line: &str,
    supported: &[DualSignal],
    cn0_unit_declared: bool,
) -> Option<DualCode> {
    for &signal in supported {
        let codes = signal.codes();
        let read = |code| item.measurement(line, code).ok().flatten();
        let pair = read(codes[0]).zip(read(codes[1]));
        if let Some((first, second)) = pair.filter(|&(a, b)| a > 0.0 && b > 0.0) {
            return Some(DualCode {
                signal,
                pseudoranges_m: [first, second],
                carrier_phase: signal.phases().map(|code| item.carrier_phase(line, code)),
                doppler_hz: signal.dopplers().map(read),
                cn0_db_hz: if cn0_unit_declared {
                    signal.strengths().map(read)
                } else {
                    [None; 2]
                },
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(contents: &str, label: &str) -> String {
        format!("{contents:60}{label}\n")
    }

    #[test]
    fn selects_one_bds_pair_with_exact_legacy_b2i_codes() {
        let item = Types {
            count: 7,
            codes: ["C2I", "C6I", "C7I", "L7I", "D7I", "S7I", "C7D"]
                .map(str::to_owned)
                .into(),
        };
        let values = [
            25_000_000.0,
            25_000_001.0,
            25_000_002.0,
            120_000_000.0,
            130.0,
            42.0,
            25_000_003.0,
        ];
        let line = format!(
            "C06{}",
            values
                .iter()
                .map(|value| format!("{value:14.3}  "))
                .collect::<String>()
        );
        let b2i = dual_code(&item, &line, &[DualSignal::BdsB2i], true).unwrap();
        assert_eq!(b2i.pseudoranges_m, [values[0], values[2]]);
        assert_eq!(b2i.carrier_phase[1].unwrap().cycles, values[3]);
        assert_eq!(b2i.doppler_hz[1], Some(values[4]));
        assert_eq!(b2i.cn0_db_hz[1], Some(values[5]));
        let without_b2i = format!("{}{:16}{}", &line[..35], "", &line[51..]);
        assert!(dual_code(&item, &without_b2i, &[DualSignal::BdsB2i], true).is_none());
        let b3i = dual_code(&item, &without_b2i, &[DualSignal::BdsI], true).unwrap();
        assert_eq!(b3i.pseudoranges_m, [values[0], values[1]]);
    }

    fn fixture(system: &str, clock: Option<&str>) -> String {
        let mut text = header(
            &format!(
                "{:>9}           {:20}{system}",
                "3.05", "O: OBSERVATION DATA"
            ),
            "RINEX VERSION / TYPE",
        );
        text += &header("G    4 C1C L1C D1C S1C", "SYS / # / OBS TYPES");
        text += &header("C    3 C2I D2I S2I", "SYS / # / OBS TYPES");
        if let Some(clock) = clock {
            text += &header(
                &format!("  2026    12     3     0     0    0.0000000     {clock}"),
                "TIME OF FIRST OBS",
            );
        }
        text += &header("DBHZ", "SIGNAL STRENGTH UNIT");
        text += &header("     1", "RCV CLOCK OFFS APPL");
        text += &header("", "END OF HEADER");
        text
    }

    #[test]
    fn archive_cadence_requires_matching_station_start_and_observed_intervals() {
        let mut text = fixture("G", Some("GPS")).replace(
            &header("", "END OF HEADER"),
            &(header("BRUX00BEL", "MARKER NAME") + &header("", "END OF HEADER")),
        );
        for second in [0, 1, 2, 4] {
            text += &format!("> 2026 12 03 00 00 {:>10.7}  0  0\n", f64::from(second));
        }
        let source = read(&text).unwrap();
        let valid = "BRUX00BEL_S_20263370000_15M_01S_MO.crx.gz";
        let cadence = source.verified_archive_cadence(valid).unwrap();
        assert_eq!(cadence.interval_s, 1.0);
        assert_eq!(cadence.matching_single_intervals, 2);
        for invalid in [
            valid.replace("BRUX", "ABCD"),
            valid.replace("3370000", "3370015"),
            valid.replace("01S", "02S"),
            valid.replace("01S", "05Z"),
            valid.replace("_MO", "_MN"),
        ] {
            assert!(source.verified_archive_cadence(&invalid).is_none());
        }
        let mut with_header = read(&text.replace(
            &header("", "END OF HEADER"),
            &(header("     1.000", "INTERVAL") + &header("", "END OF HEADER")),
        ))
        .unwrap();
        with_header.verify_archive_cadence(valid);
        assert!(with_header.archive_cadence.is_none());
    }

    fn ubx_frame(class: u8, id: u8, body: &[u8]) -> Vec<u8> {
        let mut frame = vec![0xb5, 0x62, class, id];
        frame.extend((body.len() as u16).to_le_bytes());
        frame.extend(body);
        let (a, b) = frame[2..].iter().fold((0u8, 0u8), |(a, b), value| {
            let a = a.wrapping_add(*value);
            (a, b.wrapping_add(a))
        });
        frame.extend([a, b]);
        frame
    }

    #[test]
    fn generated_rawx_round_trips_signal_ids_validity_and_receiver_time() {
        // Synthetic messages exercise the serial framing and the production OBS reader.
        let mut body = vec![0; 16 + 5 * 32];
        body[..8].copy_from_slice(&0.2_f64.to_le_bytes());
        body[8..10].copy_from_slice(&2200_u16.to_le_bytes());
        body[11] = 5;
        body[13] = 1;
        for (slot, (gnss, sv, signal, flags, range)) in body[16..].chunks_exact_mut(32).zip([
            (0, 7, 0, 7, 25_000_000.0_f64),
            (0, 7, 3, 7, 25_000_008.0),
            (3, 13, 0, 2, 31_000_002.0),
            (3, 13, 4, 7, 31_000_006.0),
            (3, 18, 0, 7, 31_000_012.0),
        ]) {
            slot[..8].copy_from_slice(&range.to_le_bytes());
            slot[8..16].copy_from_slice(&1000.0_f64.to_le_bytes());
            slot[16..20].copy_from_slice(&(-321.0_f32).to_le_bytes());
            slot[20..23].copy_from_slice(&[gnss, sv, signal]);
            slot[24..26].copy_from_slice(&1500_u16.to_le_bytes());
            slot[26] = 39;
            slot[30] = flags;
        }
        let mut capture = ubx_frame(2, 21, &body);
        body[..8].copy_from_slice(&0.4_f64.to_le_bytes());
        body[12] = 2;
        body[16 + 2 * 32 + 30] = 7;
        let next = ubx_frame(2, 21, &body);
        capture.extend(&next);
        capture.extend(&next);
        let result = crate::gnss_serial::export_rinex(&capture);
        let obs = result.observation.unwrap();
        assert!(obs.contains("C2L D2L S2L"));
        assert!(!obs.contains("L2L"));
        assert!(obs.contains(&header("G L1C", "SYS / PHASE SHIFT")));
        assert!(obs.contains(&header("C L6I", "SYS / PHASE SHIFT")));
        assert_eq!(result.audit["epochs"], 2);
        assert_eq!(result.audit["skipped_rawx_frames"], 1);
        let file = read(&obs).unwrap();
        assert!(!file.receiver_clock_offset_applied);
        assert!(file.approximate_marker_m.is_none());
        let first = &file.epochs[0];
        assert_eq!(first.gps_picoseconds, 200_000_000_000);
        assert!(file.reference_epoch(first).is_none());
        let bds = &first.observations[0];
        assert_eq!(&bds.id, "C13");
        assert_eq!(bds.pseudorange_m, None);
        assert_eq!(bds.doppler_hz, Some(-321.0));
        assert_eq!(bds.cn0_db_hz, Some(39.0));
        assert_eq!(bds.carrier_phase.unwrap().loss_of_lock_indicator, Some(2));
        let second = &file.epochs[1].observations[0];
        assert_eq!(second.dual_code.unwrap().signal, DualSignal::BdsI);
        assert_eq!(
            second.carrier_phase.unwrap().loss_of_lock_indicator,
            Some(1)
        );

        let mut mon_ver = [0; 70];
        mon_ver[40..53].copy_from_slice(b"PROTVER=23.01");
        capture.extend(ubx_frame(0x0a, 0x04, &mon_ver));
        let legacy = crate::gnss_serial::export_rinex(&capture);
        assert!(legacy.observation.is_none());
        assert_eq!(
            legacy.audit["reason"],
            "ubx_protocol_does_not_document_rawx_signal_id"
        );
    }

    #[test]
    fn extracts_recorded_fields_and_keeps_missing_values() {
        let mut text = fixture("M", Some("GPS"));
        text += "> 2026 12 03 00 00  0.2000000  1  2\n";
        text += &format!(
            "G07{:14.3}  {:16}{:14.3}  {:14.3}  \n",
            25_000_000.0, "", -321.0, 39.0
        );
        text += &format!("C13{:16}{:14.3}  {:14.3}  \n", "", 0.0, 31.5);
        let file = read(&text).unwrap();
        assert!(file.receiver_clock_offset_applied);
        let epoch = &file.epochs[0];
        assert!(epoch.power_interruption);
        assert!(epoch.receiver_clock_offset_s.is_none());
        assert_eq!(epoch.gps_picoseconds, 200_000_000_000);
        assert_eq!(epoch.observations[0].pseudorange_m, Some(25_000_000.0));
        assert_eq!(epoch.observations[0].doppler_hz, Some(-321.0));
        assert_eq!(epoch.observations[0].cn0_db_hz, Some(39.0));
        assert_eq!(epoch.observations[1].pseudorange_m, None);
        assert_eq!(epoch.observations[1].doppler_hz, Some(0.0));
        assert_eq!(file.summary()["bds"]["pseudoranges"], 0);
    }

    #[test]
    fn keeps_only_same_satellite_supported_pairs_and_preserves_single_frequency_inputs() {
        let mut text = fixture("M", Some("GPS"))
            .replace("G    4 C1C L1C D1C S1C", "G    4 C1C C1W C2W C2X")
            .replace(
                &header("C    3 C2I D2I S2I", "SYS / # / OBS TYPES"),
                &header("C    2 C2I C6I", "SYS / # / OBS TYPES"),
            );
        text += "> 2026 12 03 00 00  0.2000000  0  3\n";
        text += &format!(
            "G07{:14.3}  {:14.3}  {:14.3}  {:16}\n",
            25_000_000.0, 25_000_001.0, 25_000_005.0, ""
        );
        text += &format!(
            "G08{:14.3}  {:14.3}  {:16}{:14.3}  \n",
            25_000_002.0, 25_000_008.0, "", 25_000_013.0
        );
        text += &format!("C13{:14.3}  {:14.3}  \n", 31_000_002.0, 31_000_006.0);
        let file = read(&text).unwrap();
        let observations = &file.epochs[0].observations;
        assert_eq!(observations[0].pseudorange_m, Some(25_000_000.0));
        assert_eq!(observations[0].dual_code.unwrap().signal, DualSignal::GpsW);
        assert_eq!(observations[1].pseudorange_m, Some(25_000_002.0));
        assert!(observations[1].dual_code.is_none());
        assert_eq!(observations[2].dual_code.unwrap().signal, DualSignal::BdsI);
        assert_eq!(file.summary()["bds"]["dual_code_pairs"], 1);
        assert_eq!(file.summary()["gps"]["dual_code_pairs"], 1);
    }

    #[test]
    fn resolves_only_supported_time_scales() {
        let epoch = "> 2026 12 03 00 00  0.1000000  0  0\n";
        let gps = read(&(fixture("G", None) + epoch)).unwrap();
        let bdt = read(&(fixture("C", None) + epoch)).unwrap();
        assert_eq!(bdt.epochs[0].gps_seconds - gps.epochs[0].gps_seconds, 14);
        assert_eq!(bdt.epochs[0].gps_picoseconds, gps.epochs[0].gps_picoseconds);
        assert!(read(&(fixture("M", None) + epoch)).is_err());
        assert!(read(&(fixture("M", Some("GAL")) + epoch)).is_err());
        assert!(read(&(fixture("M", Some("GPS")) + epoch + epoch)).is_err());
    }

    #[test]
    fn references_clock_offsets_once_without_changing_recorded_observations() {
        let applied_header = fixture("G", None);
        let raw_header = applied_header.replace("     1", "     0");
        let row = format!("G07{:14.3}  {:14.3}  \n", 25_000_000.0, 1_000.0);
        let raw_line = format!(
            "{:41}{:15.12}\n{row}",
            "> 2026 12 03 00 00  0.0000000  0  1", 1e-12
        );
        let applied_line = format!(
            "{:41}{:15.12} 12345\n{row}",
            "> 2026 12 02 23 59 59.9999999  0  1", 1e-12
        );
        let raw = read(&(raw_header.clone() + &raw_line)).unwrap();
        let recorded = &raw.epochs[0];
        let corrected = raw.reference_epoch(recorded).unwrap();
        assert_eq!(corrected.gps_seconds, recorded.gps_seconds - 1);
        assert_eq!(corrected.gps_picoseconds, 999_999_999_999);
        assert!(corrected.gps_receipt_cutoff() < recorded.gps_seconds as f64);
        assert_eq!(
            ReferenceEpoch {
                gps_seconds: recorded.gps_seconds,
                gps_picoseconds: 0,
                source: corrected.source
            }
            .gps_receipt_cutoff(),
            recorded.gps_seconds as f64
        );
        assert_eq!(recorded.observations[0].pseudorange_m, Some(25_000_000.0));
        assert_eq!(
            recorded.observations[0].carrier_phase.unwrap().cycles,
            1_000.0
        );

        let applied = read(&(applied_header.replacen("3.05", "4.02", 1) + &applied_line)).unwrap();
        let recorded = &applied.epochs[0];
        let corrected = applied.reference_epoch(recorded).unwrap();
        assert_eq!(corrected.gps_seconds, recorded.gps_seconds);
        assert_eq!(corrected.gps_picoseconds, recorded.gps_picoseconds);

        let missing = read(&(raw_header + "> 2026 12 03 00 00  0.0000000  0  0\n")).unwrap();
        assert!(missing.reference_epoch(&missing.epochs[0]).is_none());
    }

    #[test]
    fn preserves_rinex_402_extended_epoch_without_a_clock_offset() {
        let text = fixture("G", None).replacen("3.05", "4.02", 1)
            + &format!("{:57}12345\n", "> 2026 12 03 00 00  0.1000000  0  0");
        let file = read(&text).unwrap();
        assert_eq!(file.epochs[0].gps_picoseconds, 100_000_012_345);
        assert!(file.epochs[0].receiver_clock_offset_s.is_none());
    }

    #[test]
    fn rejects_truncated_numbers_and_allows_absent_trailing_fields() {
        assert_eq!(fixed_number("G01", 3, 14), Ok(None));
        assert!(fixed_number("G01  25000000.", 3, 14).is_err());
    }

    #[test]
    fn keeps_phase_cycles_flags_and_event_boundary_without_losing_code() {
        let mut text = fixture("G", None).replace(
            "                                                            END OF HEADER",
            &format!("{}{:60}END OF HEADER", header("0.200", "INTERVAL"), ""),
        );
        for (i, phase, flag) in [
            (0, -9_876.125, ' '),
            (1, -9_879.5, '3'),
            (2, 0.0, ' '),
            (3, 5.0, '9'),
        ] {
            if i == 1 {
                text += "> 2026 12 03 00 00  0.1000000  6  0\n";
            }
            text += &format!("> 2026 12 03 00 00  {:9.7}  0  1\n", i as f64 * 0.2);
            text += &format!("G07{:14.3}  {phase:14.3}{flag} \n", 25_000_000.0);
        }
        let file = read(&text).unwrap();
        assert_eq!(file.declared_interval_s, Some(0.2));
        let first = file.epochs[0].observations[0].carrier_phase.unwrap();
        assert_eq!(first.cycles, -9_876.125);
        assert_eq!(first.loss_of_lock_indicator, None);
        let second = &file.epochs[1];
        assert!(second.phase_break_before);
        assert_eq!(
            second.observations[0]
                .carrier_phase
                .unwrap()
                .loss_of_lock_indicator,
            Some(3)
        );
        assert!(!file.epochs[2].phase_break_before);
        assert!(file.epochs[2..]
            .iter()
            .all(|epoch| epoch.observations[0].carrier_phase.is_none()
                && epoch.observations[0].pseudorange_m == Some(25_000_000.0)));
    }
}
