//! NAIF/SPICE time calibration for the decoded GPS epochs.
//!
//! The GPS seconds and nanoseconds are decoded from Code 5 and are the primary
//! values.  The civil UTC string, TT and TDB/ET are derived with the
//! `stkcraft-time` crate, which implements the NAIF SPICE time subsystem and
//! reads its leap seconds from a Leapseconds Kernel (LSK).  No leap-second
//! value is hard-coded here.
//!
//! GPS is converted to TAI exactly: GPS time is `TAI - 19 s`, so the integer
//! TAI seconds and the nanosecond remainder are preserved without a lossy
//! `f64` round trip.  UTC, TT and ET then come from the LSK-driven library.

use stkcraft_time::calendar::{self, Calendar};
use stkcraft_time::convert::{gps_to_tai, tai_to_et, tai_to_tt, tai_to_utc};
use stkcraft_time::{Epoch, LeapSecondTable, UtcDateTime};

/// The NAIF time scales derived from one decoded GPS epoch.
#[derive(Clone, Debug, PartialEq)]
pub struct NaifTime {
    /// Civil UTC representation, including `23:59:60.x` when applicable.
    pub utc: UtcDateTime,
    /// Exact ISO-8601 UTC string with the decoded nanoseconds.
    pub utc_string: String,
    /// TAI whole seconds since `2000-01-01T00:00:00 TAI`.
    pub tai_seconds_since_2000: i64,
    /// TAI nanosecond remainder.
    pub tai_nanoseconds: u32,
    /// TT seconds past the J2000 TT epoch.
    pub tt_seconds_past_j2000: f64,
    /// TDB seconds past the J2000 epoch (`ET`), the NAIF/SPICE scale.
    pub et_tdb_seconds_past_j2000: f64,
    /// `TAI - UTC` in whole seconds from the LSK.
    pub tai_minus_utc_seconds: i32,
    /// `GPS - UTC` in whole seconds, equal to `TAI - UTC - 19`.
    pub gps_minus_utc_seconds: i32,
    /// `TDB - TT` implied by the NAIF model, in seconds.
    pub tdb_minus_tt_seconds: f64,
}

impl NaifTime {
    /// TAI seconds as a floating-point value, for consumers that need it.
    pub fn tai_seconds(&self) -> f64 {
        self.tai_seconds_since_2000 as f64 + self.tai_nanoseconds as f64 * 1.0e-9
    }
}

/// Description of the LSK used for calibration.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeCalibration {
    /// Library that performed the calibration.
    pub library: &'static str,
    /// Kernel snapshot name.
    pub kernel: &'static str,
    /// First UTC date covered by the kernel.
    pub coverage_first_utc: String,
    /// Last UTC date with an explicit leap-second entry.
    pub coverage_last_utc: String,
    /// `TAI - GPS`, a fixed 19 seconds.
    pub tai_minus_gps_seconds: i32,
}

/// Return the NAIF LSK calibration description.
pub fn calibration() -> Result<TimeCalibration, String> {
    let lsk = LeapSecondTable::builtin().map_err(|error| error.to_string())?;
    let (first_jdn, last_jdn) = lsk.coverage();
    Ok(TimeCalibration {
        library: "stkcraft-time 0.2.1 (NAIF/SPICE-aligned)",
        kernel: "builtin naif0012.tls snapshot",
        coverage_first_utc: jdn_date(first_jdn),
        coverage_last_utc: jdn_date(last_jdn),
        tai_minus_gps_seconds: 19,
    })
}

/// Calibrate one decoded GPS epoch through the NAIF time scales.
pub fn calibrate(gps_seconds: u32, gps_nanoseconds: u32) -> Result<NaifTime, String> {
    if gps_nanoseconds >= 1_000_000_000 {
        return Err(format!(
            "GPS nanoseconds {gps_nanoseconds} are outside 0..1e9"
        ));
    }
    let lsk = LeapSecondTable::builtin().map_err(|error| error.to_string())?;

    // GPS epoch in TAI: gps_to_tai(0.0) is an exact integer second count.
    let gps_epoch = gps_to_tai(0.0);
    let tai = Epoch::from_parts(
        gps_epoch.sec() + i64::from(gps_seconds),
        i64::from(gps_epoch.nanos()) + i64::from(gps_nanoseconds),
    );

    let utc = tai_to_utc(tai, Calendar::Gregorian, &lsk).map_err(|error| error.to_string())?;
    let jdn = calendar::calendar_to_jdn(utc.year, utc.month, utc.day, Calendar::Gregorian)
        .map_err(|error| error.to_string())?;
    let tai_minus_utc_seconds = lsk.delta_at_for_jdn(jdn).ok_or_else(|| {
        format!(
            "LSK has no TAI-UTC entry for {}-{:02}-{:02}",
            utc.year, utc.month, utc.day
        )
    })?;
    let gps_minus_utc_seconds = tai_minus_utc_seconds - 19;

    let tt_seconds_past_j2000 = tai_to_tt(tai, &lsk);
    let et_tdb_seconds_past_j2000 = tai_to_et(tai, &lsk);
    let utc_string = format_utc(&utc, gps_nanoseconds)?;

    Ok(NaifTime {
        utc,
        utc_string,
        tai_seconds_since_2000: tai.sec(),
        tai_nanoseconds: tai.nanos(),
        tt_seconds_past_j2000,
        et_tdb_seconds_past_j2000,
        tai_minus_utc_seconds,
        gps_minus_utc_seconds,
        tdb_minus_tt_seconds: et_tdb_seconds_past_j2000 - tt_seconds_past_j2000,
    })
}

/// Format the civil UTC representation with the exact decoded nanoseconds.
fn format_utc(utc: &UtcDateTime, nanoseconds: u32) -> Result<String, String> {
    let whole = utc.second.floor();
    if !(0.0..61.0).contains(&whole) {
        return Err(format!("UTC second {} is outside 0..61", utc.second));
    }
    let library_nanoseconds = ((utc.second - whole) * 1.0e9).round() as i64;
    if library_nanoseconds != i64::from(nanoseconds) {
        return Err(format!(
            "UTC fraction mismatch: library {library_nanoseconds} ns, decoded {nanoseconds} ns"
        ));
    }
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{nanoseconds:09}Z",
        utc.year, utc.month, utc.day, utc.hour, utc.minute, whole as u32
    ))
}

fn jdn_date(jdn: i64) -> String {
    let (year, month, day) = calendar::jdn_to_calendar(jdn, Calendar::Gregorian);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_clock_matches_every_bundled_naif_transition() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../viewer/web/reports/naif0012-delta-at.json"))
                .unwrap();
        let rows = table["entries"].as_array().unwrap();
        let lsk = LeapSecondTable::builtin().unwrap();
        assert_eq!(rows.len(), lsk.entries().len());
        for (row, entry) in rows.iter().zip(lsk.entries()) {
            assert_eq!(
                *row,
                serde_json::json!([jdn_date(entry.jdn), entry.delta_at])
            );
        }
    }

    #[test]
    fn first_frame_utc_matches_the_reference() {
        let time = calibrate(1_421_546_979, 258_466_222).unwrap();
        assert_eq!(time.utc_string, "2025-01-22T02:09:21.258466222Z");
        assert_eq!(time.tai_minus_utc_seconds, 37);
        assert_eq!(time.gps_minus_utc_seconds, 18);
    }

    #[test]
    fn last_frame_utc_matches_the_reference() {
        let time = calibrate(1_421_546_979, 307_798_837).unwrap();
        assert_eq!(time.utc_string, "2025-01-22T02:09:21.307798837Z");
    }

    #[test]
    fn et_matches_the_naif_wgc_reference_epoch() {
        let lsk = LeapSecondTable::builtin().unwrap();
        let utc = UtcDateTime::new(2000, 1, 1, 12, 0, 0.0);
        let et = stkcraft_time::convert::utc_to_et(&utc, Calendar::Gregorian, &lsk).unwrap();
        assert!((et - 64.183_927_284_731_08).abs() < 1.0e-9);
    }

    #[test]
    fn leap_second_epoch_matches_the_naif_reference() {
        let lsk = LeapSecondTable::builtin().unwrap();
        let utc = UtcDateTime::new(2016, 12, 31, 23, 59, 60.5);
        let et = stkcraft_time::convert::utc_to_et(&utc, Calendar::Gregorian, &lsk).unwrap();
        assert!((et - 536_500_868.683_929_8).abs() < 1.0e-6);
    }

    #[test]
    fn calibration_reports_the_lsk_coverage() {
        let calibration = calibration().unwrap();
        assert_eq!(calibration.tai_minus_gps_seconds, 19);
        assert_eq!(calibration.coverage_last_utc, "2017-01-01");
    }
}
