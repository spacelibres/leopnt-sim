//! RTKLIB ECEF position output in GPST. Keys retain exact reported epochs.
use super::{checked_ecef, observations, Vector};
use std::collections::BTreeMap;

pub(crate) type Epoch = (i64, u64);
pub(crate) type Fix = (Epoch, Vector);

#[derive(Debug, Default)]
pub(crate) struct Track {
    fixed: BTreeMap<Epoch, Vector>,
    pub(crate) nonfixed_rows: usize,
}

impl Track {
    pub(crate) fn fixed_count(&self) -> usize {
        self.fixed.len()
    }

    pub(crate) fn at(&self, gps_seconds: i64, gps_picoseconds: u64) -> Option<Vector> {
        self.fixed.get(&(gps_seconds, gps_picoseconds)).copied()
    }

    pub(crate) fn around(&self, epoch: Epoch) -> [Option<Fix>; 2] {
        if let Some(point) = self.at(epoch.0, epoch.1) {
            return [Some((epoch, point)), None];
        }
        let before = self.fixed.range(..epoch).next_back();
        let after = self.fixed.range(epoch..).next();
        [before, after].map(|fix| fix.map(|(&time, &point)| (time, point)))
    }
}

fn tokens(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|value| !value.is_empty())
}

fn time_tag(first: &str, second: &str) -> Option<(i64, u64)> {
    if first.contains('/') || first.contains('-') {
        let date = first.replace('/', "-");
        let (hour_minute, seconds) = second.rsplit_once(':')?;
        let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
        let whole: u8 = whole.parse().ok()?;
        if whole >= 60 {
            return None;
        }
        return observations::gpst_civil_time(
            &format!("{date}T{hour_minute}:{whole:02}"),
            fraction,
        );
    }
    let week: u32 = first.parse().ok()?;
    let (whole, fraction) = second.split_once('.').unwrap_or((second, ""));
    let seconds: u32 = whole.parse().ok()?;
    if seconds >= 604_800 {
        return None;
    }
    Some((
        i64::from(week) * 604_800 + i64::from(seconds),
        observations::fractional_picoseconds(fraction)?,
    ))
}

pub(crate) fn read(text: &str) -> Result<Track, String> {
    let mut supported_header = false;
    let mut track = Track::default();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('%') {
            let headings: Vec<_> = tokens(header).take(5).collect();
            if matches!(headings.first(), Some(&("GPST" | "UTC" | "JST"))) {
                if headings != ["GPST", "x-ecef(m)", "y-ecef(m)", "z-ecef(m)", "Q"] {
                    return Err("参考轨迹需要 RTKLIB GPST 与 ECEF 米制坐标".into());
                }
                supported_header = true;
            }
            continue;
        }
        if !supported_header {
            return Err(
                "参考轨迹需要含 GPST、x-ecef(m)、y-ecef(m)、z-ecef(m) 和 Q 表头的 RTKLIB POS 文件"
                    .into(),
            );
        }
        let fields: Vec<_> = tokens(line).take(6).collect();
        let invalid = || format!("参考轨迹第 {} 行数据无效", i + 1);
        let [first, second, x, y, z, quality] = fields.as_slice() else {
            return Err(invalid());
        };
        let epoch = time_tag(first, second).ok_or_else(invalid)?;
        let quality: u8 = quality.parse().map_err(|_| invalid())?;
        if quality != 1 {
            track.nonfixed_rows += 1;
            continue;
        }
        let point: Vector = [
            x.parse().map_err(|_| invalid())?,
            y.parse().map_err(|_| invalid())?,
            z.parse().map_err(|_| invalid())?,
        ];
        if !checked_ecef(point) {
            return Err(invalid());
        }
        if let Some(prior) = track.fixed.insert(epoch, point) {
            if prior != point {
                return Err(format!("参考轨迹第 {} 行与同历元固定解坐标冲突", i + 1));
            }
        }
    }
    if !supported_header {
        return Err("参考轨迹缺少 RTKLIB 的 GPST ECEF 表头".into());
    }
    Ok(track)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q ns\n";

    #[test]
    fn matches_only_the_exact_fixed_epoch_and_accepts_week_time() {
        let text = format!("{HEADER}1980/01/06 00:00:00.200000001 6378137 0 0 1 10\n0 0.4 6378137 0 2 2 10\n0 0.6 6378137 0 3 1 10\n");
        let track = read(&text).unwrap();
        assert_eq!(track.fixed_count(), 2);
        assert_eq!(track.nonfixed_rows, 1);
        assert_eq!(track.at(0, 200_000_001_000), Some([6378137.0, 0.0, 0.0]));
        assert!(track.at(0, 200_000_000_000).is_none());
        assert!(track.at(0, 400_000_000_000).is_none());
        assert_eq!(track.at(0, 600_000_000_000), Some([6378137.0, 0.0, 3.0]));
    }

    #[test]
    fn rejects_wrong_labels_and_conflicting_fixes() {
        assert!(read(&HEADER.replace("GPST", "UTC")).is_err());
        assert!(read(&format!("{HEADER}0 604800 6378137 0 0 1\n")).is_err());
        assert!(read(&format!("{HEADER}0 0 6378137 0 0 1\n0 0 6378137 0 1 1\n")).is_err());
    }
}
