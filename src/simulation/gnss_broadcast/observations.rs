//! Read GPS L1 C/A and BeiDou B1I receiver observables in RINEX 3/4.
//!
//! This reader retains the recorded reception epoch and original observations.
//! A RINEX observation record contains neither a broadcast state nor truth.
use super::rinex::System;
use crate::ephemeris::ocm::Epoch;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const GPS_ORIGIN_NS: i128 = 315_964_800_000_000_000;
const BDT_TO_GPS_S: i64 = 14;

#[derive(Clone, Copy, Serialize)]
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
    pub(super) approximate_marker_m: Option<[f64; 3]>,
    pub(super) applied_code_biases: BTreeSet<u8>,
    pub(super) epochs: Vec<RecordedEpoch>,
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

#[derive(Serialize)]
pub(super) struct RecordedObservation {
    pub(super) id: String,
    pub(super) system: System,
    pub(super) code: &'static str,
    pub(super) pseudorange_m: Option<f64>,
    pub(super) doppler_hz: Option<f64>,
    pub(super) carrier_phase: Option<CarrierPhase>,
    signal_strength: Option<f64>,
    cn0_db_hz: Option<f64>,
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct CarrierPhase {
    pub(super) cycles: f64,
    pub(super) loss_of_lock_indicator: Option<u8>,
}

pub(super) fn interval_s(previous: &RecordedEpoch, current: &RecordedEpoch) -> f64 {
    (current.gps_seconds - previous.gps_seconds) as f64
        + (current.gps_picoseconds as f64 - previous.gps_picoseconds as f64) * 1e-12
}

impl ObservationFile {
    pub(super) fn summary(&self) -> serde_json::Value {
        let counts = |system| {
            let mut pseudoranges = 0;
            let mut doppler = 0;
            let mut carrier_phase = 0;
            let mut cn0 = 0;
            for observation in self.epochs.iter().flat_map(|epoch| &epoch.observations) {
                if observation.system == system {
                    pseudoranges += usize::from(observation.pseudorange_m.is_some());
                    doppler += usize::from(observation.doppler_hz.is_some());
                    carrier_phase += usize::from(observation.carrier_phase.is_some());
                    cn0 += usize::from(observation.cn0_db_hz.is_some());
                }
            }
            serde_json::json!({ "pseudoranges": pseudoranges, "doppler": doppler, "carrier_phase": carrier_phase, "cn0": cn0 })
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
            "cn0_unit_declared": self.cn0_unit_declared,
            "declared_interval_s": self.declared_interval_s,
            "epochs": self.epochs.len(),
            "first_epoch": &self.epochs[0].original_time,
            "last_epoch": &self.epochs[self.epochs.len() - 1].original_time,
            "median_interval_s": median_interval_s,
            "gps": counts(System::Gps),
            "bds": counts(System::Bds),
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

pub(super) fn read(text: &str) -> Result<ObservationFile, &'static str> {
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
    let mut approximate_marker_m = None;
    let mut applied_code_biases = BTreeSet::new();
    let mut types = BTreeMap::<u8, Types>::new();
    let mut last_system = None;
    loop {
        let line = lines.next().ok_or("RINEX 观测文件头未结束")?;
        let (content, label) = line.split_at(line.len().min(60));
        match label.trim() {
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

    let mut epochs = Vec::<RecordedEpoch>::new();
    for_epoch(
        &mut lines,
        &types,
        time_scale,
        cn0_unit_declared,
        &mut epochs,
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
        approximate_marker_m,
        applied_code_biases,
        epochs,
    })
}

fn for_epoch<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    types: &BTreeMap<u8, Types>,
    scale: TimeScale,
    cn0_unit_declared: bool,
    epochs: &mut Vec<RecordedEpoch>,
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
            observations.push(RecordedObservation {
                id: id.to_owned(),
                system,
                code,
                pseudorange_m,
                doppler_hz,
                carrier_phase: item.carrier_phase(line, phase),
                signal_strength,
                cn0_db_hz,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn header(contents: &str, label: &str) -> String {
        format!("{contents:60}{label}\n")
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
