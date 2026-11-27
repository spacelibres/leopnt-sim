//! GPS time conversion used by the summary JSON.
//!
//! The GPS epoch and the current GPS-UTC leap-second offset are time-standard
//! constants, not capture-external measurement data.  The decoded GPS seconds
//! and nanoseconds remain the primary values; the UTC string is a convenience.

/// Unix time of the GPS epoch, 1980-01-06T00:00:00Z.
pub const GPS_EPOCH_UNIX_SECONDS: i64 = 315_964_800;
/// GPS-UTC leap-second offset for the capture epoch.
pub const GPS_UTC_LEAP_SECONDS: i64 = 18;

/// Format a decoded GPS time as an ISO-8601 UTC string.
pub fn utc_string(gps_seconds: u32, nanoseconds: u32) -> String {
    let unix_seconds = i64::from(gps_seconds) + GPS_EPOCH_UNIX_SECONDS - GPS_UTC_LEAP_SECONDS;
    let days = unix_seconds.div_euclid(86_400);
    let seconds_of_day = unix_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{nanoseconds:09}Z",
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60,
        seconds_of_day % 60
    )
}

/// Convert days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_frame_utc_matches_the_reference() {
        assert_eq!(
            utc_string(1_421_546_979, 258_466_222),
            "2025-01-22T02:09:21.258466222Z"
        );
    }

    #[test]
    fn last_frame_utc_matches_the_reference() {
        assert_eq!(
            utc_string(1_421_546_979, 307_798_837),
            "2025-01-22T02:09:21.307798837Z"
        );
    }
}
