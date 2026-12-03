//! RINEX 3/4 legacy GPS LNAV and BeiDou B1I broadcast records.
use super::code;
use crate::ephemeris::ocm::Epoch;
use serde::{Deserialize, Serialize};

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
    pub fit_half_s: f64,
    pub clock: [f64; 3],
    pub tgd: f64,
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

fn parse_record(lines: &[&str], system: System, product_epoch: Option<f64>) -> Option<Ephemeris> {
    let first = lines[0];
    let prn = first.get(1..3)?.parse::<u8>().ok()?;
    let date = first.get(4..23)?.replace(' ', "-");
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
    let toc = Epoch::parse_utc(&iso).ok()?.unix_ns? as f64 * 1e-9 - system.epoch_unix();
    let clock = [number(first, 23)?, number(first, 42)?, number(first, 61)?];
    let field = |row: usize, col: usize| number(lines[row], 4 + 19 * col);
    let week = field(5, 2)?;
    let toe_s = field(3, 0)?;
    if week.fract() != 0.0 || !(0.0..WEEK).contains(&toe_s) || field(6, 1)? != 0.0 || prn == 0 {
        return None;
    }
    let toe = week * WEEK + toe_s;
    let transmission = field(7, 0)
        .filter(|t| t.abs() < 2.0 * WEEK)
        .map(|transmit_s| toe + (transmit_s - toe_s + WEEK / 2.0).rem_euclid(WEEK) - WEEK / 2.0);
    if (toe - toc).abs() > 4.0 * 3600.0
        || transmission.is_some_and(|t| (t - toe).abs() > 4.0 * 3600.0)
    {
        return None;
    }
    let fit_half_s = match (system, field(7, 1)) {
        (System::Gps, Some(hours)) if hours >= 4.0 => (hours * 1800.0).min(10_800.0),
        _ => 7200.0, // Conservative validity policy for nominal legacy records.
    };
    let ecc = field(2, 1)?;
    let sqrt_a = field(2, 3)?;
    if !(0.0..0.5).contains(&ecc) || !(4000.0..8000.0).contains(&sqrt_a) {
        return None;
    }
    Some(Ephemeris {
        system,
        prn,
        toc,
        toe,
        transmission,
        product_epoch,
        fit_half_s,
        clock,
        tgd: field(6, 2)?,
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
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GpsIonosphere {
    pub(super) alpha: [f64; 4],
    pub(super) beta: [f64; 4],
    pub(super) product_epoch_gps_s: f64,
}

pub(super) struct NavProduct {
    pub(super) ephemerides: Vec<Ephemeris>,
    pub(super) gps_ionosphere: Option<GpsIonosphere>,
}

fn coefficients(line: &str) -> Option<[f64; 4]> {
    let read = |i: usize| rinex_number(line.get(5 + 12 * i..17 + 12 * i)?);
    Some([read(0)?, read(1)?, read(2)?, read(3)?])
}

fn legacy_message_header(header: &str) -> Option<(&str, System)> {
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
        (b'C', "D1") if !code::bds_geo(prn) => System::Bds,
        (b'C', "D2") if code::bds_geo(prn) => System::Bds,
        _ => return None,
    };
    code::supported(system, prn).then_some((id, system))
}

fn read_v4_ephemerides<'a>(
    lines: impl Iterator<Item = &'a str>,
    product_epoch: Option<f64>,
) -> Vec<Ephemeris> {
    let mut lines = lines.peekable();
    let mut records = Vec::new();
    while let Some(header) = lines.next() {
        let Some((id, system)) = legacy_message_header(header) else {
            continue;
        };
        let mut rows = [""; 8];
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
        if count == rows.len()
            && rows[0].get(..3) == Some(id)
            && rows[1..].iter().all(|line| line.starts_with("    "))
        {
            records.extend(parse_record(&rows, system, product_epoch));
        }
    }
    records
}

fn read_v3_ephemerides<'a>(
    lines: impl Iterator<Item = &'a str>,
    product_epoch: Option<f64>,
) -> Vec<Ephemeris> {
    let mut lines = lines.peekable();
    let mut records = Vec::new();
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
            records.extend(parse_record(&record, system, product_epoch));
        }
    }
    records
}

pub(super) fn read(text: &str) -> Result<Vec<Ephemeris>, &'static str> {
    Ok(read_product(text)?.ephemerides)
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
    let mut gps_alpha = None;
    let mut gps_beta = None;
    let mut ambiguous_ionosphere = false;
    loop {
        let line = lines.next().ok_or("RINEX 缺少完整文件头")?;
        match line.get(60..).map(str::trim) {
            Some("END OF HEADER") => break,
            Some("PGM / RUN BY / DATE") => {
                product_epoch = line.get(40..60).and_then(|stamp| {
                    let mut fields = stamp.split_whitespace();
                    let day = fields.next()?;
                    let clock = fields.next()?;
                    if fields.next()? != "UTC" {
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
                let coefficient = match line.get(..4) {
                    Some("GPSA") => &mut gps_alpha,
                    Some("GPSB") => &mut gps_beta,
                    _ => continue,
                };
                match coefficients(line) {
                    Some(values) if coefficient.map_or(true, |previous| previous == values) => {
                        *coefficient = Some(values);
                    }
                    _ => ambiguous_ionosphere = true,
                }
            }
            _ => {}
        }
    }
    let ephemerides = if version >= 4.0 {
        read_v4_ephemerides(lines, product_epoch)
    } else {
        read_v3_ephemerides(lines, product_epoch)
    };
    let gps_ionosphere = gps_alpha
        .zip(gps_beta)
        .zip(product_epoch)
        .filter(|_| !ambiguous_ionosphere)
        .map(|((alpha, beta), product_epoch_gps_s)| GpsIonosphere {
            alpha,
            beta,
            product_epoch_gps_s,
        });
    Ok(NavProduct {
        ephemerides,
        gps_ionosphere,
    })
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
        let old = read(&v3).unwrap();
        assert_eq!(old.len(), 3);
        assert_eq!(read(&v4).unwrap(), old);
        assert_eq!(old[1].toe + old[1].system.epoch_in_gps() - old[0].toe, 14.0);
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
        assert!(parsed.gps_ionosphere.is_none());
        assert!(read(&header(4.02, 'O')).is_err());
    }
}
