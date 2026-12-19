//! RINEX 3/4 legacy GPS LNAV and BeiDou B1I broadcast records.
use super::code;
use crate::ephemeris::ocm::Epoch;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const WEEK: f64 = 604_800.0;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum System {
    #[serde(rename = "GPS")]
    Gps,
    #[serde(rename = "BDS")]
    Bds,
    #[serde(other)]
    Other,
}

impl System {
    pub(super) fn code(self) -> char {
        match self {
            Self::Gps => 'G',
            Self::Bds => 'C',
            Self::Other => '?',
        }
    }

    pub(super) fn epoch_unix(self) -> f64 {
        match self {
            Self::Gps => 315_964_800.0,
            Self::Bds => 1_136_073_600.0,
            Self::Other => unreachable!("only GPS/BDS records are parsed"),
        }
    }

    pub(super) fn epoch_in_gps(self) -> f64 {
        match self {
            Self::Gps => 0.0,
            Self::Bds => 1_356.0 * WEEK + 14.0,
            Self::Other => unreachable!("only GPS/BDS records are parsed"),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Ephemeris {
    pub system: System,
    pub prn: u8,
    pub toc: f64,
    pub toe: f64,
    pub transmission: Option<f64>,
    pub product_epoch: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_gps_s: Option<f64>,
    pub fit_half_s: f64,
    pub clock: [f64; 3],
    pub tgd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bds_tgd2_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gps_cnav: Option<GpsCnav>,
    pub m0: f64,
    pub dn: f64,
    pub ecc: f64,
    pub sqrt_a: f64,
    pub omega0: f64,
    pub i0: f64,
    pub argument: f64,
    pub omega_dot: f64,
    pub idot: f64,
    pub crs: f64,
    pub crc: f64,
    pub cuc: f64,
    pub cus: f64,
    pub cic: f64,
    pub cis: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct GpsCnav {
    pub semimajor_axis_rate_m_s: f64,
    pub delta_mean_motion_rate_rad_s2: f64,
    pub l1ca_isc_s: Option<f64>,
    pub l2c_isc_s: Option<f64>,
}

impl Ephemeris {
    pub(super) fn id(self) -> String {
        format!("{}{:02}", self.system.code(), self.prn)
    }

    pub(super) fn available(self, first_gps: f64, last_gps: f64) -> bool {
        let offset = self.system.epoch_in_gps();
        let first = first_gps - offset;
        let last = last_gps - offset;
        let already_broadcast = match self.transmission {
            Some(transmitted) => transmitted <= first,
            None => {
                self.product_epoch
                    .is_some_and(|published| published <= first_gps)
                    && self.toe <= first
                    && self.toc <= first
            }
        };
        already_broadcast
            && first >= self.toe - self.fit_half_s
            && last <= self.toe + self.fit_half_s
    }

    pub(super) fn recency(self) -> f64 {
        self.transmission.unwrap_or(self.toe)
    }

    pub(super) fn transmitted_gps_s(self) -> Option<f64> {
        self.transmission.map(|time| time + self.system.epoch_in_gps())
    }
}

/// Retain health evidence even when its orbit cannot be propagated.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct UnhealthyBroadcast {
    #[serde(skip)]
    pub(super) system: System,
    #[serde(skip)]
    pub(super) prn: u8,
    pub(super) health_code: u8,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) gps_cnav_alert: bool,
    pub(super) transmission_gps_s: f64,
    pub(super) file_available_gps_s: Option<f64>,
}

impl UnhealthyBroadcast {
    pub(super) fn id(self) -> String {
        format!("{}{:02}", self.system.code(), self.prn)
    }

    pub(super) fn supersedes(self, record: Ephemeris) -> bool {
        record
            .transmitted_gps_s()
            .map_or(true, |time| time <= self.transmission_gps_s)
    }
}

pub(super) fn latest_unhealthy(
    notices: &[UnhealthyBroadcast],
    transmission_cutoff_gps_s: f64,
    available_by_gps_s: f64,
) -> Option<UnhealthyBroadcast> {
    notices
        .iter()
        .copied()
        .filter(|notice| {
            notice.transmission_gps_s <= transmission_cutoff_gps_s
                && notice
                    .file_available_gps_s
                    .map_or(true, |time| time <= available_by_gps_s)
        })
        .max_by(|a, b| {
            a.transmission_gps_s.total_cmp(&b.transmission_gps_s)
                .then_with(|| a.health_code.cmp(&b.health_code))
        })
}

pub(super) fn number(line: &str, start: usize) -> Option<f64> {
    rinex_number(line.get(start..start + 19)?)
}

fn rinex_number(field: &str) -> Option<f64> {
    field
        .trim()
        .replace(['D', 'd'], "E")
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
}

fn nav_epoch(line: &str, system: System) -> Option<f64> {
    let date = line.get(4..23)?.replace(' ', "-");
    let bytes = date.as_str();
    let iso = format!(
        "{}T{}:{}:{}Z",
        bytes.get(..10)?,
        bytes.get(11..13)?,
        bytes.get(14..16)?,
        bytes.get(17..19)?
    );
    // Calendar labels in a navigation record are GPST or BDT. Use the
    // proleptic calendar value only, with that system's own epoch.
    let unix_s = Epoch::parse_utc(&iso)
        .ok()?
        .unix_ns?
        .div_euclid(1_000_000_000);
    Some(unix_s as f64 - system.epoch_unix())
}

enum NavigationRecord {
    Orbit(Ephemeris),
    Unhealthy(UnhealthyBroadcast),
}

fn cnav_group_delay(value: Option<f64>) -> Option<f64> {
    // IS-GPS-200 Table 30-IV: 13 signed bits at a scale of 2^-35 seconds.
    let limit = 2f64.powi(-23);
    value.filter(|delay| (-limit..limit).contains(delay))
}

fn parse_record(
    lines: &[&str],
    system: System,
    product_epoch: Option<f64>,
    cnav: bool,
) -> Option<NavigationRecord> {
    let first = lines[0];
    let prn = first.get(1..3)?.parse::<u8>().ok()?;
    let toc = nav_epoch(first, system)?;
    let field = |row: usize, col: usize| number(lines[row], 4 + 19 * col);
    // RINEX Table A10 provides t_op in orbit row 3. GPS CNAV toe equals toc.
    let (week, toe_s, transmission) = if cnav {
        let time = field(8, 0)?;
        if !(-WEEK..2.0 * WEEK).contains(&time) {
            return None;
        }
        let week = toc.div_euclid(WEEK);
        (week, toc.rem_euclid(WEEK), Some(week * WEEK + time))
    } else {
        let week = field(5, 2)?;
        let toe_s = field(3, 0)?;
        let transmission = field(7, 0).filter(|t| t.abs() < 2.0 * WEEK).map(|time| {
            week * WEEK + toe_s + (time - toe_s + WEEK / 2.0).rem_euclid(WEEK) - WEEK / 2.0
        });
        (week, toe_s, transmission)
    };
    if week.fract() != 0.0 || !(0.0..WEEK).contains(&toe_s) || prn == 0 {
        return None;
    }
    let toe = week * WEEK + toe_s;
    if (toe - toc).abs() > 4.0 * 3600.0
        || transmission.is_some_and(|t| (t - toe).abs() > 4.0 * 3600.0)
    {
        return None;
    }
    let health = field(6, 1)?;
    let mut alert = false;
    let unhealthy = if cnav {
        if health.fract() != 0.0 || !(0.0..=7.0).contains(&health) {
            return None;
        }
        // The three bits are L1, L2 and L5 in that order. The first two
        // signals must be healthy for either side of this paired trial.
        if let Some(flags) = field(8, 2) {
            if flags.fract() != 0.0 || !(0.0..=7.0).contains(&flags) {
                return None;
            }
            alert = flags as u8 & 4 != 0;
        }
        alert || health as u8 & 0b110 != 0
    } else {
        health != 0.0
    };
    if unhealthy {
        let maximum = if system == System::Gps { 63.0 } else { 1.0 };
        if health.fract() != 0.0 || !(0.0..=maximum).contains(&health) {
            return None;
        }
        return Some(NavigationRecord::Unhealthy(UnhealthyBroadcast {
            system,
            prn,
            health_code: health as u8,
            gps_cnav_alert: alert,
            transmission_gps_s: transmission? + system.epoch_in_gps(),
            file_available_gps_s: None,
        }));
    }
    let fit_half_s = if cnav {
        5400.0 // IS-GPS-200: nominal three-hour fit, also gated by actual message transmission.
    } else {
        match (system, field(7, 1)) {
            (System::Gps, Some(hours)) if hours >= 4.0 => (hours * 1800.0).min(10_800.0),
            _ => 7200.0, // Conservative validity policy for nominal legacy records.
        }
    };
    let ecc = field(2, 1)?;
    let sqrt_a = field(2, 3)?;
    if !(0.0..0.5).contains(&ecc) || !(4000.0..8000.0).contains(&sqrt_a) {
        return None;
    }
    Some(NavigationRecord::Orbit(Ephemeris {
        system,
        prn,
        toc,
        toe,
        transmission,
        product_epoch,
        available_gps_s: None,
        fit_half_s,
        clock: [number(first, 23)?, number(first, 42)?, number(first, 61)?],
        tgd: if cnav { cnav_group_delay(field(6, 2))? } else { field(6, 2)? },
        bds_tgd2_s: (system == System::Bds)
            .then(|| field(6, 3))
            .flatten()
            // BDS legacy TGD2 is signed 10-bit in 0.1 ns steps.
            .filter(|delay| (-51.2e-9..=51.1e-9).contains(delay)),
        gps_cnav: if cnav {
            Some(GpsCnav {
                semimajor_axis_rate_m_s: field(1, 0)?,
                delta_mean_motion_rate_rad_s2: field(5, 1)?,
                l1ca_isc_s: cnav_group_delay(field(7, 0)),
                l2c_isc_s: cnav_group_delay(field(7, 1)),
            })
        } else {
            None
        },
        crs: field(1, 1)?,
        dn: field(1, 2)?,
        m0: field(1, 3)?,
        cuc: field(2, 0)?,
        ecc,
        cus: field(2, 2)?,
        sqrt_a,
        cic: field(3, 1)?,
        omega0: field(3, 2)?,
        cis: field(3, 3)?,
        i0: field(4, 0)?,
        crc: field(4, 1)?,
        argument: field(4, 2)?,
        omega_dot: field(4, 3)?,
        idot: field(5, 0)?,
    }))
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct BroadcastIonosphere {
    pub(super) system: System,
    pub(super) alpha: [f64; 4],
    pub(super) beta: [f64; 4],
    pub(super) transmitted_gps_s: Option<f64>,
    pub(super) file_generated_gps_s: Option<f64>,
    pub(super) source_prn: Option<u8>,
    pub(super) source_hour_bdt: Option<u8>,
}

impl BroadcastIonosphere {
    /// RINEX 3 has no full transmission epoch in its ionosphere header.
    pub(super) fn dated_gps_s(self) -> Option<f64> {
        self.transmitted_gps_s.or(self.file_generated_gps_s)
    }
}

#[derive(Default)]
pub(super) struct NavProduct {
    pub(super) ephemerides: Vec<Ephemeris>,
    pub(super) ionosphere: Vec<BroadcastIonosphere>,
    pub(super) unhealthy: Vec<UnhealthyBroadcast>,
    pub(super) gps_cnav_ephemerides: Vec<Ephemeris>,
    pub(super) gps_cnav_unhealthy: Vec<UnhealthyBroadcast>,
}

impl NavProduct {
    fn add_record(&mut self, lines: &[&str], system: System, product_epoch: Option<f64>, cnav: bool) {
        match parse_record(lines, system, product_epoch, cnav) {
            Some(NavigationRecord::Orbit(record)) if cnav => self.gps_cnav_ephemerides.push(record),
            Some(NavigationRecord::Unhealthy(notice)) if cnav => self.gps_cnav_unhealthy.push(notice),
            Some(NavigationRecord::Orbit(record)) => self.ephemerides.push(record),
            Some(NavigationRecord::Unhealthy(notice)) => self.unhealthy.push(notice),
            None => {}
        }
    }
}

fn coefficients(line: &str) -> Option<[f64; 4]> {
    let read = |i: usize| rinex_number(line.get(5 + 12 * i..17 + 12 * i)?);
    Some([read(0)?, read(1)?, read(2)?, read(3)?])
}

fn ephemeris_message_header(header: &str) -> Option<(&str, System, bool)> {
    let mut fields = header.split_ascii_whitespace();
    let [Some(">"), Some("EPH"), Some(id), Some(message), None] =
        std::array::from_fn(|_| fields.next())
    else {
        return None;
    };
    let &[prefix, tens, units] = id.as_bytes() else {
        return None;
    };
    if !tens.is_ascii_digit() || !units.is_ascii_digit() {
        return None;
    }
    let prn = (tens - b'0') * 10 + units - b'0';
    let system = match (prefix, message) {
        (b'G', "LNAV") => System::Gps,
        (b'G', "CNAV") => System::Gps,
        (b'C', "D1") if !code::bds_geo(prn) => System::Bds,
        (b'C', "D2") if code::bds_geo(prn) => System::Bds,
        _ => return None,
    };
    code::supported(system, prn).then_some((id, system, message == "CNAV"))
}

fn read_v4_navigation<'a>(
    lines: impl Iterator<Item = &'a str>,
    product_epoch: Option<f64>,
) -> NavProduct {
    let mut lines = lines.peekable();
    let mut product = NavProduct::default();
    while let Some(header) = lines.next() {
        if header.starts_with("> ION ") {
            let mut rows = [""; 3];
            let mut count = 0;
            while let Some(line) = lines.next_if(|line| !line.starts_with('>')) {
                if line.trim().is_empty() {
                    continue;
                }
                if let Some(slot) = rows.get_mut(count) {
                    *slot = line;
                }
                count += 1;
            }
            if count == rows.len() {
                product.ionosphere.extend(parse_v4_ionosphere(header, rows, product_epoch));
            }
            continue;
        }
        let Some((id, system, cnav)) = ephemeris_message_header(header) else {
            continue;
        };
        let expected_rows = if cnav { 9 } else { 8 };
        let mut rows = [""; 9];
        let mut count = 0;
        while let Some(line) = lines.next_if(|line| !line.starts_with('>')) {
            if line.trim().is_empty() {
                continue;
            }
            if let Some(slot) = rows.get_mut(count) {
                *slot = line;
            }
            count += 1;
        }
        if count == expected_rows
            && rows[0].get(..3) == Some(id)
            && rows[1..count].iter().all(|line| line.starts_with("    "))
        {
            product.add_record(&rows[..count], system, product_epoch, cnav);
        }
    }
    product
}

fn parse_v4_ionosphere(
    header: &str,
    rows: [&str; 3],
    file_generated_gps_s: Option<f64>,
) -> Option<BroadcastIonosphere> {
    let mut fields = header.split_ascii_whitespace();
    let [Some(">"), Some("ION"), Some(id), Some(message), None] =
        std::array::from_fn(|_| fields.next())
    else {
        return None;
    };
    let system = match (id.as_bytes().first()?, message) {
        (b'G', "LNAV" | "CNVX") => System::Gps,
        (b'C', "D1D2") => System::Bds,
        _ => return None,
    };
    let source_prn = match id.len() {
        1 if system == System::Gps => None,
        3 => Some(
            id.get(1..)?
                .parse::<u8>()
                .ok()
                .filter(|&prn| code::supported(system, prn))?,
        ),
        _ => return None,
    };
    let transmitted_gps_s = nav_epoch(rows[0], system)? + system.epoch_in_gps();
    if transmitted_gps_s < system.epoch_in_gps()
        || file_generated_gps_s.is_some_and(|time| time < transmitted_gps_s)
        || rows.iter().any(|line| !line.starts_with("    "))
    {
        return None;
    }
    Some(BroadcastIonosphere {
        system,
        source_prn,
        source_hour_bdt: None,
        file_generated_gps_s,
        transmitted_gps_s: Some(transmitted_gps_s),
        alpha: [
            number(rows[0], 23)?,
            number(rows[0], 42)?,
            number(rows[0], 61)?,
            number(rows[1], 4)?,
        ],
        beta: [
            number(rows[1], 23)?,
            number(rows[1], 42)?,
            number(rows[1], 61)?,
            number(rows[2], 4)?,
        ],
    })
}

fn read_v3_navigation<'a>(
    lines: impl Iterator<Item = &'a str>,
    product_epoch: Option<f64>,
) -> NavProduct {
    let mut lines = lines.peekable();
    let mut product = NavProduct::default();
    while let Some(first) = lines.next() {
        let system = match first.as_bytes().first() {
            Some(b'G') => System::Gps,
            Some(b'C') => System::Bds,
            _ => continue,
        };
        let mut record = vec![first];
        while let Some(line) = lines.next_if(|line| line.starts_with("    ")) {
            record.push(line);
        }
        if record.len() == 8 {
            product.add_record(&record, system, product_epoch, false);
        }
    }
    product
}

pub(super) fn read_product(text: &str) -> Result<NavProduct, &'static str> {
    let mut lines = text.lines();
    let first = lines.next().ok_or("RINEX 文件为空")?;
    let version = first
        .get(..9)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| (3.0..5.0).contains(v) && first.as_bytes().get(20) == Some(&b'N'))
        .ok_or("需要 RINEX 3／4 广播导航文件")?;
    let mut product_epoch = None;
    let mut legacy_ionosphere = BTreeMap::new();
    loop {
        let line = lines.next().ok_or("RINEX 缺少完整文件头")?;
        match line.get(60..).map(str::trim) {
            Some("END OF HEADER") => break,
            Some("PGM / RUN BY / DATE") => {
                product_epoch = line.get(40..60).and_then(|stamp| {
                    let mut fields = stamp.split_whitespace();
                    let day = fields.next()?;
                    let clock = fields.next()?;
                    // RINEX 3 publishes BCEmerge examples tagged GMT. At this
                    // calendar field's whole-second precision, use the same UTC label.
                    if !matches!(fields.next()?, "UTC" | "GMT") {
                        return None;
                    }
                    let iso = format!(
                        "{}-{}-{}T{}:{}:{}Z",
                        day.get(..4)?,
                        day.get(4..6)?,
                        day.get(6..8)?,
                        clock.get(..2)?,
                        clock.get(2..4)?,
                        clock.get(4..6)?
                    );
                    let (_, tai) = Epoch::parse_with_tai(&iso, 0).ok()?;
                    Some((tai?.sec() - stkcraft_time::convert::gps_to_tai(0.0).sec()) as f64)
                });
            }
            Some("IONOSPHERIC CORR") if version < 4.0 => {
                let (system_key, index) = match line.get(..4) {
                    Some("GPSA") => (b'G', 0),
                    Some("GPSB") => (b'G', 1),
                    Some("BDSA") => (b'C', 0),
                    Some("BDSB") => (b'C', 1),
                    _ => continue,
                };
                let (hour, prn) = if system_key == b'C' {
                    let Some(&mark @ b'A'..=b'X') = line.as_bytes().get(54) else {
                        continue;
                    };
                    let Some(prn) = line
                        .get(56..58)
                        .and_then(|field| field.trim().parse::<u8>().ok())
                        .filter(|&prn| code::supported(System::Bds, prn))
                    else {
                        continue;
                    };
                    (Some(mark - b'A'), Some(prn))
                } else {
                    (None, None)
                };
                let (pair, ambiguous) = legacy_ionosphere
                    .entry((system_key, hour, prn))
                    .or_insert(([None; 2], false));
                let coefficient = &mut pair[index];
                match coefficients(line) {
                    Some(values) if coefficient.map_or(true, |previous| previous == values) => {
                        *coefficient = Some(values);
                    }
                    _ => *ambiguous = true,
                }
            }
            _ => {}
        }
    }
    if version >= 4.0 {
        return Ok(read_v4_navigation(lines, product_epoch));
    }
    let ionosphere = legacy_ionosphere
        .into_iter()
        .filter_map(
            |((system, source_hour_bdt, source_prn), (pair, ambiguous))| {
                let ([Some(alpha), Some(beta)], false) = (pair, ambiguous) else {
                    return None;
                };
                Some(BroadcastIonosphere {
                    system: if system == b'G' {
                        System::Gps
                    } else {
                        System::Bds
                    },
                    alpha,
                    beta,
                    transmitted_gps_s: None,
                    file_generated_gps_s: product_epoch,
                    source_prn,
                    source_hour_bdt,
                })
            },
        )
        .collect();
    let mut product = read_v3_navigation(lines, product_epoch);
    product.ionosphere = ionosphere;
    Ok(product)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(version: f64, kind: char) -> String {
        format!(
            "{version:9.2}           {kind:40}RINEX VERSION / TYPE\n{:60}END OF HEADER\n",
            ""
        )
    }

    #[test]
    fn reads_dated_ionosphere_messages_and_pairs_legacy_bds_fields() {
        let lines = format!("    2024 01 01 00 00 00{:19.12e}{:19.12e}{:19.12e}\n    {:19.12e}{:19.12e}{:19.12e}{:19.12e}\n    {:19.12e}\n",
            2e-8, 0.0, 0.0, 0.0, 90_000.0, 0.0, 0.0, 0.0);
        let modern = read_product(&format!(
            "{}> ION G03 LNAV\n{lines}> ION C03 D1D2\n{lines}> ION C03 CNVX\n{lines}",
            header(4.02, 'N')
        ))
        .unwrap();
        assert_eq!(modern.ionosphere.len(), 2);
        let gps = modern.ionosphere[0];
        let bds = modern.ionosphere[1];
        assert_eq!(gps.alpha, [2e-8, 0.0, 0.0, 0.0]);
        assert_eq!(bds.beta, [90_000.0, 0.0, 0.0, 0.0]);
        assert_eq!(bds.source_prn, Some(3));
        assert_eq!(
            bds.transmitted_gps_s.unwrap() - gps.transmitted_gps_s.unwrap(),
            14.0
        );
        assert!(modern.ephemerides.is_empty());

        let mut legacy = header(3.05, 'N');
        let offset = legacy.find('\n').unwrap() + 1;
        let row = |kind: &str, first: f64, mark: char, prn: u8| {
            format!(
                "{kind} {first:12.4e}{:12.4e}{:12.4e}{:12.4e} {mark} {prn:02}  IONOSPHERIC CORR\n",
                0.0, 0.0, 0.0
            )
        };
        legacy.insert_str(
            offset,
            &(row("BDSA", 2e-8, 'A', 3)
                + &row("BDSB", 90_000.0, 'A', 3)
                + &row("BDSA", 3e-8, 'B', 3)
                + &row("BDSB", 90_000.0, 'B', 4)),
        );
        let legacy = read_product(&legacy).unwrap();
        assert_eq!(legacy.ionosphere.len(), 1);
        assert_eq!(legacy.ionosphere[0].source_hour_bdt, Some(0));
        assert_eq!(legacy.ionosphere[0].dated_gps_s(), None);
    }

    #[test]
    fn accepts_bce_merge_gmt_generation_stamp_without_inventing_broadcast_time() {
        let template = header(3.04, 'N');
        let (version, end) = template.split_once('\n').unwrap();
        let navigation = |zone| {
            format!(
                "{version}\n{:<20}{:<20}{:<20}PGM / RUN BY / DATE\n{:<60}IONOSPHERIC CORR\n{:<60}IONOSPHERIC CORR\n{end}",
                "BCEmerge", "congo", format!("20240315 004604 {zone}"),
                "GPSA   2.1420e-08  7.4506e-09 -1.1921e-07  0.0000e+00",
                "GPSB   1.2288e+05  0.0000e+00 -2.6214e+05  1.9661e+05"
            )
        };
        let gmt = read_product(&navigation("GMT")).unwrap().ionosphere[0];
        let utc = read_product(&navigation("UTC")).unwrap().ionosphere[0];
        assert!(gmt.file_generated_gps_s.is_some());
        assert_eq!(gmt.file_generated_gps_s, utc.file_generated_gps_s);
        assert!(gmt.transmitted_gps_s.is_none());
        assert!(read_product(&navigation("LCL")).unwrap().ionosphere[0]
            .file_generated_gps_s
            .is_none());
    }

    // Synthetic fields with aligned GPST and BDT week numbering and nominal health.
    fn record(id: &str, week: f64, semimajor_sqrt: f64) -> String {
        let fields = |row: &[f64]| {
            row.iter()
                .map(|value| format!("{value:19.12e}"))
                .collect::<String>()
        };
        let mut record = format!("{id} 2024 01 01 00 00 00{}\n", fields(&[3e-5, 1e-12, 0.0]));
        for row in [
            [4.0, -2.0, 4e-9, 0.5],
            [1e-8, 0.01, 6e-6, semimajor_sqrt],
            [86400.0, 0.0, -0.2, 1e-7],
            [0.95, 250.0, -0.9, -8e-9],
            [1e-10, 0.0, week, 0.0],
            [2.0, 0.0, -9e-9, 2e-9],
            [85000.0, 4.0, 0.0, 0.0],
        ] {
            record.push_str(&format!("    {}\n", fields(&row)));
        }
        record
    }

    #[test]
    fn legacy_ephemerides_match_across_rinex_versions() {
        let gps = record("G04", 2295.0, 5153.0);
        let d1 = record("C06", 939.0, 5282.0);
        let d2 = record("C05", 939.0, 6493.0);
        let v3 = header(3.05, 'N') + &gps + &d1 + &d2;
        let v4 = header(4.02, 'N')
            + "> EPH G04 LNAV\n"
            + &gps
            + "> EPH C06 D1\n"
            + &d1
            + "> EPH C05 D2\n"
            + &d2;
        let old = read_product(&v3).unwrap().ephemerides;
        assert_eq!(old.len(), 3);
        assert_eq!(read_product(&v4).unwrap().ephemerides, old);
        assert_eq!(old[1].toe + old[1].system.epoch_in_gps() - old[0].toe, 14.0);
    }

    #[test]
    fn retains_dated_unhealthy_records_without_requiring_usable_orbital_parameters() {
        let with_health = |id, week, code: f64| {
            let text = record(id, week, 0.0);
            let mut rows: Vec<_> = text.lines().map(str::to_owned).collect();
            rows[6].replace_range(23..42, &format!("{code:19.12e}"));
            rows.join("\n") + "\n"
        };
        let gps = with_health("G04", 2295.0, 63.0);
        let bds = with_health("C06", 939.0, 1.0);
        let legacy = read_product(&(header(3.05, 'N') + &gps + &bds)).unwrap();
        let modern = read_product(
            &(header(4.00, 'N') + "> EPH G04 LNAV\n" + &gps + "> EPH C06 D1\n" + &bds),
        )
        .unwrap();
        assert!(modern.ephemerides.is_empty());
        assert_eq!(modern.unhealthy, legacy.unhealthy);
        assert_eq!(modern.unhealthy[0].health_code, 63);
        assert_eq!(modern.unhealthy[1].health_code, 1);
        assert_eq!(
            modern.unhealthy[1].transmission_gps_s - modern.unhealthy[0].transmission_gps_s,
            14.0
        );
    }

    #[test]
    fn modern_navigation_requires_a_matching_supported_message_header() {
        let gps = record("G04", 2295.0, 5153.0);
        let bds = record("C06", 939.0, 5282.0);
        let file = header(4.02, 'N')
            + &gps
            + "> EPH G04 CNAV\n"
            + &gps
            + "> EPH G05 LNAV\n"
            + &gps
            + "> EPH G04 LNAV\n"
            + gps.lines().next().unwrap()
            + "\n"
            + "> EPH C06 D2\n"
            + &bds
            + "> EPH C06 CNV1\n"
            + &bds
            + "> EPH C06 D1\n"
            + &bds;
        let parsed = read_product(&file).unwrap();
        assert_eq!(parsed.ephemerides.len(), 1);
        assert_eq!(parsed.ephemerides[0].id(), "C06");
        assert!(parsed.ionosphere.is_empty());
        assert!(read_product(&header(4.02, 'O')).is_err());
    }

    #[test]
    fn parses_cnav_reference_epoch_health_and_the_two_inter_signal_corrections() {
        let cnav = |health: f64, flags: f64| {
            let mut text = "> EPH G04 CNAV\nG04 2024 01 01 01 30 00".to_owned();
            let fields = |values: [f64; 4]| values.into_iter().map(|value| format!("{value:19.12e}")).collect::<String>();
            text += &fields([1e-4, 1e-12, 0.0, 0.0])[..57];
            text.push('\n');
            for row in [
                [0.01, 14.0, 2e-9, 2.0], [0.0, 0.012, 0.0, 5153.75],
                [70_000.0, 0.0, 1.0, 0.0], [0.96, 9.0, 0.4, -7e-9],
                [0.0, -5e-13, -4.0, 0.0], [0.0, health, -8e-9, 0.0],
                [2e-9, -1e-8, 0.0, 0.0], [86_406.0, 2295.0, flags, 0.0],
            ] {
                text += &format!("    {}\n", fields(row));
            }
            text
        };
        let file = header(4.02, 'N') + &cnav(1.0, 0.0) + &cnav(2.0, 0.0) + &cnav(0.0, 4.0);
        let product = read_product(&file).unwrap();
        assert!(product.ephemerides.is_empty() && product.unhealthy.is_empty());
        assert_eq!(product.gps_cnav_ephemerides.len(), 1);
        let ephemeris = product.gps_cnav_ephemerides[0];
        assert_eq!(ephemeris.toe, ephemeris.toc);
        assert_eq!(ephemeris.toe.rem_euclid(WEEK), 91_800.0);
        assert_eq!(ephemeris.transmission.unwrap().rem_euclid(WEEK), 86_406.0);
        assert_eq!(ephemeris.fit_half_s, 5400.0);
        assert_eq!(ephemeris.tgd, -8e-9);
        let model = ephemeris.gps_cnav.unwrap();
        assert_eq!(model.semimajor_axis_rate_m_s, 0.01);
        assert_eq!(model.delta_mean_motion_rate_rad_s2, -5e-13);
        assert_eq!(model.l1ca_isc_s, Some(2e-9));
        assert_eq!(model.l2c_isc_s, Some(-1e-8));
        assert_eq!(product.gps_cnav_unhealthy.len(), 2);
        assert_eq!(product.gps_cnav_unhealthy[0].health_code, 2);
        assert!(product.gps_cnav_unhealthy[1].gps_cnav_alert);
        assert_eq!(product.gps_cnav_unhealthy[1].health_code, 0);
    }
}
