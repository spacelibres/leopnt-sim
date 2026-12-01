//! CCSDS Orbit Comprehensive Message (OCM) version 3.0, KVN form.
//!
//! # Data source and provenance
//!
//! The parser accepts the public Starlink OCM files
//! (`https://starlink.com/public-files/ephemerides/STARLINK-NNNNN.txt`) or any
//! other OCM 3.0 KVN text supplied by the caller.  The message text is the
//! authority:
//!
//! * every numeric value stored here is `decoded` verbatim from the message;
//! * [`Epoch::unix_ns`] is `derived` with integer Gregorian arithmetic;
//! * [`Epoch::et_seconds`] is `derived` through `stkcraft-time` and the
//!   bundled NAIF leap-second kernel, and is `None` if that conversion is not
//!   available;
//! * [`CovarianceEpoch::matrix`] is `derived` by expanding the declared LTM,
//!   UTM, or FULL ordering into a symmetric 6x6 matrix;
//! * interpolation, smoothing, and propagation are **not** performed.
//!
//! Missing sections and missing keys stay `None` or empty; they are never
//! replaced by zero or a "typical" value.  A `CARTPV` record with the wrong
//! number of components is rejected rather than truncated or padded.

use std::sync::OnceLock;

use stkcraft_time::convert::{tai_to_et, utc_to_tai};
use stkcraft_time::{Calendar, LeapSecondTable, TimeError, UtcDateTime};

use crate::{Error, Result};

/// A `KEY = VALUE` line retained verbatim.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    /// Upper-case keyword.
    pub key: String,
    /// Text after the first `=`, trimmed.
    pub value: String,
    /// One-based source line.
    pub line: usize,
}

/// A `COMMENT` line.  Starlink uses comments to carry extra key/value data
/// such as `TIME_LAST_OBSERVATION_GPS_NS`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comment {
    /// Text after the `COMMENT` keyword.
    pub text: String,
    /// One-based source line.
    pub line: usize,
}

/// A UTC epoch decoded from an OCM time tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Epoch {
    /// Exact UTC tag with fixed-width fields and nanosecond precision for joining.
    pub canonical_utc: String,
    /// Time tag exactly as written in the message.
    pub raw: String,
    /// POSIX-style nanoseconds since 1970-01-01T00:00:00, derived with the
    /// proleptic Gregorian calendar and no leap-second insertion.  `None` for
    /// a `23:59:60` leap-second tag, which POSIX time cannot represent
    /// unambiguously.
    pub unix_ns: Option<i128>,
    /// TDB/ET seconds past J2000 from `stkcraft-time` with the bundled
    /// `naif0012.tls` kernel.  `None` when the kernel is unavailable or does
    /// not cover the date.
    pub et_seconds: Option<f64>,
}

impl Epoch {
    /// Parse an ISO-8601 UTC time tag of the form
    /// `YYYY-MM-DDTHH:MM:SS[.fraction]Z`.
    pub fn parse_utc(text: &str) -> Result<Self> {
        Self::parse_utc_at(text, 0)
    }

    fn parse_utc_at(text: &str, line: usize) -> Result<Self> {
        Self::parse_with_tai(text, line).map(|(epoch, _)| epoch)
    }

    pub(crate) fn parse_with_tai(
        text: &str,
        line: usize,
    ) -> Result<(Self, Option<stkcraft_time::Epoch>)> {
        let fail = |reason: String| Error::Ocm { line, reason };

        let body = text
            .strip_suffix('Z')
            .ok_or_else(|| fail(format!("epoch {text:?} does not end in 'Z'")))?;
        let (date, time) = body
            .split_once('T')
            .ok_or_else(|| fail(format!("epoch {text:?} is not ISO-8601 UTC")))?;

        let mut date_parts = date.split('-');
        let year = parse_component(date_parts.next(), "year", line)?;
        if year > 9999 {
            return Err(fail(format!(
                "epoch {text:?} exceeds the four-digit UTC year field"
            )));
        }
        let month = parse_component(date_parts.next(), "month", line)?;
        let day = parse_component(date_parts.next(), "day", line)?;
        if date_parts.next().is_some() {
            return Err(fail(format!("epoch {text:?} has an extra date field")));
        }
        if !(1..=12).contains(&month) {
            return Err(fail(format!("epoch {text:?} has month {month}")));
        }
        let max_day = days_in_month(year, month);
        if !(1..=max_day).contains(&day) {
            return Err(fail(format!(
                "epoch {text:?} has day {day} outside 1..={max_day}"
            )));
        }

        let mut time_parts = time.split(':');
        let hour = parse_component(time_parts.next(), "hour", line)?;
        let minute = parse_component(time_parts.next(), "minute", line)?;
        let second_text = time_parts
            .next()
            .ok_or_else(|| fail(format!("epoch {text:?} has no seconds")))?;
        if time_parts.next().is_some() {
            return Err(fail(format!("epoch {text:?} has an extra time field")));
        }

        let (second_whole, fraction) = match second_text.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (second_text, None),
        };
        let second: u8 = parse_u8(second_whole, "second", line)?;
        if second > 60 {
            return Err(fail(format!("epoch {text:?} has second {second}")));
        }
        if hour > 23 {
            return Err(fail(format!("epoch {text:?} has hour {hour}")));
        }
        if minute > 59 {
            return Err(fail(format!("epoch {text:?} has minute {minute}")));
        }

        let (fraction_seconds, fraction_ns) = match fraction {
            None => (0.0, 0_i64),
            Some("") => {
                return Err(fail(format!("epoch {text:?} has an empty fraction")));
            }
            Some(digits) if !digits.bytes().all(|byte| byte.is_ascii_digit()) => {
                return Err(fail(format!("epoch {text:?} has a non-numeric fraction")));
            }
            Some(digits) if digits.len() > 9 => {
                return Err(fail(format!(
                    "epoch {text:?} has {} fractional digits; only nanoseconds (9) are representable",
                    digits.len()
                )));
            }
            Some(digits) => {
                let seconds: f64 = format!("0.{digits}")
                    .parse()
                    .map_err(|_| fail(format!("epoch {text:?} has an invalid fraction")))?;
                let mut padded = digits.to_string();
                while padded.len() < 9 {
                    padded.push('0');
                }
                let nanos: i64 = padded
                    .parse()
                    .map_err(|_| fail(format!("epoch {text:?} has an invalid fraction")))?;
                (seconds, nanos)
            }
        };
        let unix_ns = if second == 60 {
            None
        } else {
            let days = days_from_civil(year, month, day);
            let seconds_of_day =
                i128::from(hour) * 3600 + i128::from(minute) * 60 + i128::from(second);
            Some(
                (i128::from(days) * 86400 + seconds_of_day) * 1_000_000_000
                    + i128::from(fraction_ns),
            )
        };

        let utc = UtcDateTime::new(
            year,
            month as u8,
            day as u8,
            hour as u8,
            minute as u8,
            f64::from(second) + fraction_seconds,
        );
        let tai = match builtin_lsk().map(|lsk| utc_to_tai(&utc, Calendar::Gregorian, lsk)) {
            Some(Ok(tai)) => Some(tai),
            Some(Err(TimeError::InvalidLeapSecond)) => {
                return Err(fail(format!(
                    "epoch {text:?} has an invalid UTC leap-second label"
                )));
            }
            _ if second == 60 => {
                return Err(fail(format!(
                    "leap-second label in {text:?} could not be verified"
                )));
            }
            _ => None,
        };
        let et_seconds = tai.zip(builtin_lsk()).map(|(t, lsk)| tai_to_et(t, lsk));

        Ok((
            Self {
                canonical_utc: format!(
                "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction_ns:09}Z"
            ),
                raw: text.to_string(),
                unix_ns,
                et_seconds,
            },
            tai,
        ))
    }
}

fn builtin_lsk() -> Option<&'static LeapSecondTable> {
    static LSK: OnceLock<Option<LeapSecondTable>> = OnceLock::new();
    LSK.get_or_init(|| LeapSecondTable::builtin().ok()).as_ref()
}

fn parse_component(text: Option<&str>, name: &str, line: usize) -> Result<i32> {
    let text = text.ok_or_else(|| Error::Ocm {
        line,
        reason: format!("epoch is missing its {name}"),
    })?;
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Ocm {
            line,
            reason: format!("epoch {name} {text:?} is not an unsigned integer"),
        });
    }
    text.parse().map_err(|_| Error::Ocm {
        line,
        reason: format!("epoch {name} {text:?} does not fit in 32 bits"),
    })
}

fn parse_u8(text: &str, name: &str, line: usize) -> Result<u8> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Ocm {
            line,
            reason: format!("epoch {name} {text:?} is not an unsigned integer"),
        });
    }
    text.parse().map_err(|_| Error::Ocm {
        line,
        reason: format!("epoch {name} {text:?} is out of range"),
    })
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 in the proleptic Gregorian calendar.
fn days_from_civil(year: i32, month: i32, day: i32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_index = i64::from(month) + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * month_index + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// A state-vector record from `TRAJ`.
#[derive(Clone, Debug, PartialEq)]
pub struct StateVector {
    /// Record epoch.
    pub epoch: Epoch,
    /// Numbers after the epoch, in `TRAJ_UNITS` order.
    pub values: Vec<f64>,
    /// Position in kilometres, present only for a `CARTPV` record with exactly
    /// six components.
    pub position_km: Option<[f64; 3]>,
    /// Velocity in kilometres per second, present only for a `CARTPV` record
    /// with exactly six components.
    pub velocity_km_s: Option<[f64; 3]>,
    /// One-based source line.
    pub line: usize,
}

/// One `TRAJ` section.
#[derive(Clone, Debug, PartialEq)]
pub struct Trajectory {
    /// `CENTER_NAME`, verbatim.
    pub center_name: Option<String>,
    /// `TRAJ_REF_FRAME`, verbatim.  No frame rotation is performed here.
    pub ref_frame: Option<String>,
    /// `TRAJ_TYPE`, verbatim.
    pub trajectory_type: Option<String>,
    /// Parsed `TRAJ_UNITS` list.
    pub units: Option<Vec<String>>,
    /// All `KEY = VALUE` lines in the section.
    pub fields: Vec<Field>,
    /// State records in message order.
    pub states: Vec<StateVector>,
}

/// A covariance record from `COV`.
#[derive(Clone, Debug, PartialEq)]
pub struct CovarianceEpoch {
    /// Record epoch.
    pub epoch: Epoch,
    /// Declared elements in message order.
    pub values: Vec<f64>,
    /// Symmetric 6x6 matrix in `[position; velocity]` order, present only for
    /// `COV_TYPE = CARTPV` with a recognised ordering and the exact element
    /// count (21 for LTM/UTM, 36 for FULL).
    pub matrix: Option<[[f64; 6]; 6]>,
    /// One-based source line.
    pub line: usize,
}

/// One `COV` section.
#[derive(Clone, Debug, PartialEq)]
pub struct Covariance {
    /// `COV_REF_FRAME`, verbatim.
    pub ref_frame: Option<String>,
    /// `COV_TYPE`, verbatim.
    pub covariance_type: Option<String>,
    /// `COV_ORDERING`, verbatim (`LTM`, `UTM`, or `FULL`).
    pub ordering: Option<String>,
    /// Parsed `COV_UNITS` list.
    pub units: Option<Vec<String>>,
    /// All `KEY = VALUE` lines in the section.
    pub fields: Vec<Field>,
    /// Covariance records in message order.
    pub epochs: Vec<CovarianceEpoch>,
}

/// The time field of a manoeuvre record.
#[derive(Clone, Debug, PartialEq)]
pub enum ManeuverTime {
    /// `TIME_ABSOLUTE` decoded as UTC.
    Utc(Epoch),
    /// `TIME_RELATIVE` decoded as seconds.
    RelativeSeconds(f64),
    /// The composition was absent or unsupported, so no interpretation is
    /// claimed.
    Unparsed(String),
}

/// One manoeuvre record.
#[derive(Clone, Debug, PartialEq)]
pub struct ManeuverRecord {
    /// Time field according to `MAN_COMPOSITION`.
    pub time: ManeuverTime,
    /// Numeric fields after the time field.
    pub values: Vec<f64>,
    /// All whitespace-separated tokens, retained verbatim.
    pub tokens: Vec<String>,
    /// One-based source line.
    pub line: usize,
}

/// One `MAN` section.
#[derive(Clone, Debug, PartialEq)]
pub struct Maneuver {
    /// All `KEY = VALUE` lines in the section.
    pub fields: Vec<Field>,
    /// Maneuver records in message order.
    pub records: Vec<ManeuverRecord>,
}

/// An unparsed `USER` section, retained verbatim.
#[derive(Clone, Debug, PartialEq)]
pub struct RawSection {
    /// Text after `USER_START`, if any.
    pub name: String,
    /// Raw lines and their one-based source line numbers.
    pub lines: Vec<(usize, String)>,
}

/// A parsed OCM document.
#[derive(Clone, Debug, PartialEq)]
pub struct Ocm {
    /// `CCSDS_OCM_VERS`, verbatim.
    pub version: String,
    /// Header comments in message order.
    pub comments: Vec<Comment>,
    /// Header `KEY = VALUE` lines other than the version.
    pub header_fields: Vec<Field>,
    /// The single `META` section, if present.
    pub meta: Option<Meta>,
    /// All `TRAJ` sections.
    pub trajectories: Vec<Trajectory>,
    /// All `COV` sections.
    pub covariances: Vec<Covariance>,
    /// All `MAN` sections.
    pub maneuvers: Vec<Maneuver>,
    /// All `USER` sections.
    pub user_sections: Vec<RawSection>,
}

/// The `META` section.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    /// All `KEY = VALUE` lines.
    pub fields: Vec<Field>,
}

impl Meta {
    /// First value for `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|field| field.key == key)
            .map(|field| field.value.as_str())
    }
}

impl Ocm {
    /// First `META` value for `key`.
    pub fn meta_value(&self, key: &str) -> Option<&str> {
        self.meta.as_ref().and_then(|meta| meta.get(key))
    }

    /// `META/OBJECT_NAME`, verbatim.
    pub fn object_name(&self) -> Option<&str> {
        self.meta_value("OBJECT_NAME")
    }

    /// `META/OBJECT_DESIGNATOR`, verbatim.
    pub fn object_designator(&self) -> Option<&str> {
        self.meta_value("OBJECT_DESIGNATOR")
    }

    /// `META/TIME_SYSTEM`, verbatim.
    pub fn time_system(&self) -> Option<&str> {
        self.meta_value("TIME_SYSTEM")
    }

    /// `META/EPOCH_TZERO`, verbatim.
    pub fn epoch_tzero(&self) -> Option<&str> {
        self.meta_value("EPOCH_TZERO")
    }

    /// `META/START_TIME`, verbatim.
    pub fn start_time(&self) -> Option<&str> {
        self.meta_value("START_TIME")
    }

    /// `META/STOP_TIME`, verbatim.
    pub fn stop_time(&self) -> Option<&str> {
        self.meta_value("STOP_TIME")
    }

    /// Header `MESSAGE_ID`, verbatim.
    pub fn message_id(&self) -> Option<&str> {
        self.header_value("MESSAGE_ID")
    }

    /// Header `CREATION_DATE`, verbatim.
    pub fn creation_date(&self) -> Option<&str> {
        self.header_value("CREATION_DATE")
    }

    /// Header `ORIGINATOR`, verbatim.
    pub fn originator(&self) -> Option<&str> {
        self.header_value("ORIGINATOR")
    }

    /// First header value for `key`.
    pub fn header_value(&self, key: &str) -> Option<&str> {
        self.header_fields
            .iter()
            .find(|field| field.key == key)
            .map(|field| field.value.as_str())
    }

    /// Value embedded in a `COMMENT KEY = VALUE` line.
    ///
    /// Starlink publishes `COMMENT TIME_LAST_OBSERVATION_GPS_NS = ...`.  The
    /// value is returned only when the comment begins with `key`; no other
    /// comment text is interpreted.
    pub fn comment_value(&self, key: &str) -> Option<&str> {
        for comment in &self.comments {
            let Some(rest) = comment.text.strip_prefix(key) else {
                continue;
            };
            if !rest.is_empty() && !rest.starts_with(char::is_whitespace) && !rest.starts_with('=')
            {
                continue;
            }
            let value = rest.trim_start().strip_prefix('=')?.trim();
            if !value.is_empty() {
                return Some(value);
            }
        }
        None
    }
}

#[derive(Default)]
struct TrajectoryBuilder {
    fields: Vec<Field>,
    data: Vec<RawDatum>,
}

#[derive(Default)]
struct CovarianceBuilder {
    fields: Vec<Field>,
    data: Vec<RawDatum>,
}

#[derive(Default)]
struct ManeuverBuilder {
    fields: Vec<Field>,
    data: Vec<RawDatum>,
}

struct RawDatum {
    line: usize,
    tokens: Vec<String>,
}

enum State {
    Top,
    Meta(Vec<Field>),
    Traj(TrajectoryBuilder),
    Cov(CovarianceBuilder),
    Man(ManeuverBuilder),
    User {
        name: String,
        lines: Vec<(usize, String)>,
    },
}

/// Parse a complete OCM 3.0 KVN message.
pub fn parse_ocm(text: &str) -> Result<Ocm> {
    let mut state = State::Top;
    let mut version: Option<String> = None;
    let mut comments = Vec::new();
    let mut header_fields = Vec::new();
    let mut meta: Option<Meta> = None;
    let mut trajectories = Vec::new();
    let mut covariances = Vec::new();
    let mut maneuvers = Vec::new();
    let mut user_sections = Vec::new();

    for (index, raw_line) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }

        // A USER section is opaque: preserve every line until USER_STOP.
        if let State::User { lines, .. } = &mut state {
            if line == "USER_STOP" {
                let State::User { name, lines } = std::mem::replace(&mut state, State::Top) else {
                    unreachable!();
                };
                user_sections.push(RawSection { name, lines });
            } else {
                lines.push((line_number, line.to_string()));
            }
            continue;
        }

        if let Some(rest) = line.strip_prefix("COMMENT") {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) || rest.starts_with('=') {
                let text = rest.trim_start().strip_prefix('=').unwrap_or(rest).trim();
                comments.push(Comment {
                    text: text.to_string(),
                    line: line_number,
                });
                continue;
            }
        }

        match line {
            "META_START" => {
                require_top(&state, line_number)?;
                if meta.is_some() {
                    return Err(Error::Ocm {
                        line: line_number,
                        reason: "duplicate META section".to_string(),
                    });
                }
                state = State::Meta(Vec::new());
                continue;
            }
            "META_STOP" => {
                let State::Meta(fields) = std::mem::replace(&mut state, State::Top) else {
                    return Err(Error::Ocm {
                        line: line_number,
                        reason: "META_STOP without META_START".to_string(),
                    });
                };
                meta = Some(Meta { fields });
                continue;
            }
            "TRAJ_START" => {
                require_top(&state, line_number)?;
                state = State::Traj(TrajectoryBuilder::default());
                continue;
            }
            "TRAJ_STOP" => {
                let State::Traj(builder) = std::mem::replace(&mut state, State::Top) else {
                    return Err(Error::Ocm {
                        line: line_number,
                        reason: "TRAJ_STOP without TRAJ_START".to_string(),
                    });
                };
                trajectories.push(finalize_trajectory(builder, line_number)?);
                continue;
            }
            "COV_START" => {
                require_top(&state, line_number)?;
                state = State::Cov(CovarianceBuilder::default());
                continue;
            }
            "COV_STOP" => {
                let State::Cov(builder) = std::mem::replace(&mut state, State::Top) else {
                    return Err(Error::Ocm {
                        line: line_number,
                        reason: "COV_STOP without COV_START".to_string(),
                    });
                };
                covariances.push(finalize_covariance(builder, line_number)?);
                continue;
            }
            "MAN_START" => {
                require_top(&state, line_number)?;
                state = State::Man(ManeuverBuilder::default());
                continue;
            }
            "MAN_STOP" => {
                let State::Man(builder) = std::mem::replace(&mut state, State::Top) else {
                    return Err(Error::Ocm {
                        line: line_number,
                        reason: "MAN_STOP without MAN_START".to_string(),
                    });
                };
                maneuvers.push(finalize_maneuver(builder, line_number)?);
                continue;
            }
            _ if line.starts_with("USER_START") => {
                require_top(&state, line_number)?;
                let rest = line["USER_START".len()..].trim();
                let name = rest.strip_prefix('=').unwrap_or(rest).trim().to_string();
                state = State::User {
                    name,
                    lines: Vec::new(),
                };
                continue;
            }
            _ if line.starts_with("USER_STOP") => {
                return Err(Error::Ocm {
                    line: line_number,
                    reason: "USER_STOP without USER_START".to_string(),
                });
            }
            _ => {}
        }

        if line.contains('=') {
            let Some((key, value)) = split_key_value(line) else {
                return Err(Error::Ocm {
                    line: line_number,
                    reason: format!("line contains '=' but is not KEY = VALUE: {line:?}"),
                });
            };
            let field = Field {
                key,
                value,
                line: line_number,
            };
            match &mut state {
                State::Top => {
                    if field.key == "CCSDS_OCM_VERS" {
                        if version.is_some() {
                            return Err(Error::Ocm {
                                line: line_number,
                                reason: "duplicate CCSDS_OCM_VERS".to_string(),
                            });
                        }
                        version = Some(field.value.clone());
                    } else {
                        header_fields.push(field);
                    }
                }
                State::Meta(fields) => fields.push(field),
                State::Traj(builder) => builder.fields.push(field),
                State::Cov(builder) => builder.fields.push(field),
                State::Man(builder) => builder.fields.push(field),
                State::User { .. } => unreachable!(),
            }
            continue;
        }

        let tokens: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        match &mut state {
            State::Top => {
                return Err(Error::Ocm {
                    line: line_number,
                    reason: format!("data line outside a section: {line:?}"),
                });
            }
            State::Meta(_) => {
                return Err(Error::Ocm {
                    line: line_number,
                    reason: format!("non-KEY = VALUE line in META: {line:?}"),
                });
            }
            State::Traj(builder) => builder.data.push(RawDatum {
                line: line_number,
                tokens,
            }),
            State::Cov(builder) => builder.data.push(RawDatum {
                line: line_number,
                tokens,
            }),
            State::Man(builder) => builder.data.push(RawDatum {
                line: line_number,
                tokens,
            }),
            State::User { .. } => unreachable!(),
        }
    }

    if !matches!(state, State::Top) {
        let line = text.lines().count().max(1);
        return Err(Error::Ocm {
            line,
            reason: "unterminated section at end of message".to_string(),
        });
    }

    let version = version.ok_or_else(|| Error::Ocm {
        line: 1,
        reason: "missing CCSDS_OCM_VERS".to_string(),
    })?;
    if version.is_empty() {
        return Err(Error::Ocm {
            line: 1,
            reason: "CCSDS_OCM_VERS is empty".to_string(),
        });
    }

    if let Some(meta) = &meta {
        if let Some(system) = meta.get("TIME_SYSTEM") {
            if system != "UTC" {
                return Err(Error::Ocm {
                    line: meta
                        .fields
                        .iter()
                        .find(|field| field.key == "TIME_SYSTEM")
                        .map_or(1, |field| field.line),
                    reason: format!(
                        "TIME_SYSTEM = {system}; this parser only converts UTC epochs and will not reinterpret {system}"
                    ),
                });
            }
        }
    }

    Ok(Ocm {
        version,
        comments,
        header_fields,
        meta,
        trajectories,
        covariances,
        maneuvers,
        user_sections,
    })
}

fn require_top(state: &State, line: usize) -> Result<()> {
    if matches!(state, State::Top) {
        Ok(())
    } else {
        Err(Error::Ocm {
            line,
            reason: "section start inside another section".to_string(),
        })
    }
}

fn split_key_value(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    if key.is_empty()
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return None;
    }
    Some((key.to_string(), value.trim().to_string()))
}

fn field_value<'a>(fields: &'a [Field], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|field| field.key == key)
        .map(|field| field.value.as_str())
}

fn parse_units(value: &str, line: usize) -> Result<Vec<String>> {
    let inner = value
        .trim()
        .strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'))
        .ok_or_else(|| Error::Ocm {
            line,
            reason: format!("units {value:?} are not a bracketed list"),
        })?;
    let units: Vec<String> = inner
        .split(',')
        .map(|item| item.trim().to_string())
        .collect();
    if units.is_empty() || units.iter().any(String::is_empty) {
        return Err(Error::Ocm {
            line,
            reason: format!("units {value:?} contain an empty element"),
        });
    }
    Ok(units)
}

fn parse_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

fn parse_number(token: &str, line: usize, what: &str) -> Result<f64> {
    let value: f64 = token.parse().map_err(|_| Error::Ocm {
        line,
        reason: format!("{what} {token:?} is not a number"),
    })?;
    if !value.is_finite() {
        return Err(Error::Ocm {
            line,
            reason: format!("{what} {token:?} is not finite"),
        });
    }
    Ok(value)
}

fn parse_epoch_token(token: &str, line: usize) -> Result<Epoch> {
    Epoch::parse_utc_at(token, line)
}

fn finalize_trajectory(builder: TrajectoryBuilder, stop_line: usize) -> Result<Trajectory> {
    let trajectory_type = field_value(&builder.fields, "TRAJ_TYPE").map(str::to_string);
    let units = match field_value(&builder.fields, "TRAJ_UNITS") {
        Some(value) => Some(parse_units(value, stop_line)?),
        None => None,
    };

    if trajectory_type.as_deref() == Some("CARTPV") {
        if let Some(units) = &units {
            if units.len() != 6 {
                return Err(Error::Ocm {
                    line: stop_line,
                    reason: format!("CARTPV requires 6 TRAJ_UNITS, found {}", units.len()),
                });
            }
        }
    }

    let mut states = Vec::with_capacity(builder.data.len());
    for datum in builder.data {
        if datum.tokens.is_empty() {
            continue;
        }
        let epoch = parse_epoch_token(&datum.tokens[0], datum.line)?;
        let mut values = Vec::with_capacity(datum.tokens.len().saturating_sub(1));
        for token in &datum.tokens[1..] {
            values.push(parse_number(token, datum.line, "state component")?);
        }

        let (position_km, velocity_km_s) = if trajectory_type.as_deref() == Some("CARTPV") {
            if values.len() != 6 {
                return Err(Error::Ocm {
                    line: datum.line,
                    reason: format!("CARTPV state has {} components, expected 6", values.len()),
                });
            }
            (
                Some([values[0], values[1], values[2]]),
                Some([values[3], values[4], values[5]]),
            )
        } else {
            (None, None)
        };

        states.push(StateVector {
            epoch,
            values,
            position_km,
            velocity_km_s,
            line: datum.line,
        });
    }

    Ok(Trajectory {
        center_name: field_value(&builder.fields, "CENTER_NAME").map(str::to_string),
        ref_frame: field_value(&builder.fields, "TRAJ_REF_FRAME").map(str::to_string),
        trajectory_type,
        units,
        fields: builder.fields,
        states,
    })
}

fn finalize_covariance(builder: CovarianceBuilder, stop_line: usize) -> Result<Covariance> {
    let covariance_type = field_value(&builder.fields, "COV_TYPE").map(str::to_string);
    let ordering = field_value(&builder.fields, "COV_ORDERING").map(str::to_string);
    let units = match field_value(&builder.fields, "COV_UNITS") {
        Some(value) => Some(parse_units(value, stop_line)?),
        None => None,
    };

    let is_cartpv = covariance_type.as_deref() == Some("CARTPV");
    if is_cartpv {
        if let Some(units) = &units {
            if units.len() != 6 {
                return Err(Error::Ocm {
                    line: stop_line,
                    reason: format!("CARTPV requires 6 COV_UNITS, found {}", units.len()),
                });
            }
        }
    }

    let mut epochs = Vec::with_capacity(builder.data.len());
    for datum in builder.data {
        if datum.tokens.is_empty() {
            continue;
        }
        let epoch = parse_epoch_token(&datum.tokens[0], datum.line)?;
        let mut values = Vec::with_capacity(datum.tokens.len().saturating_sub(1));
        for token in &datum.tokens[1..] {
            values.push(parse_number(token, datum.line, "covariance element")?);
        }

        let matrix = if is_cartpv {
            match ordering.as_deref() {
                Some("LTM") => {
                    if values.len() != 21 {
                        return Err(Error::Ocm {
                            line: datum.line,
                            reason: format!(
                                "LTM CARTPV covariance has {} elements, expected 21",
                                values.len()
                            ),
                        });
                    }
                    Some(ltm_to_matrix(&values))
                }
                Some("UTM") => {
                    if values.len() != 21 {
                        return Err(Error::Ocm {
                            line: datum.line,
                            reason: format!(
                                "UTM CARTPV covariance has {} elements, expected 21",
                                values.len()
                            ),
                        });
                    }
                    Some(utm_to_matrix(&values))
                }
                Some("FULL") => {
                    if values.len() != 36 {
                        return Err(Error::Ocm {
                            line: datum.line,
                            reason: format!(
                                "FULL CARTPV covariance has {} elements, expected 36",
                                values.len()
                            ),
                        });
                    }
                    let matrix = full_to_matrix(&values);
                    if !is_symmetric(&matrix) {
                        return Err(Error::Ocm {
                            line: datum.line,
                            reason: "FULL covariance is not symmetric; refusing to present it as a covariance matrix"
                                .to_string(),
                        });
                    }
                    Some(matrix)
                }
                _ => None,
            }
        } else {
            None
        };

        epochs.push(CovarianceEpoch {
            epoch,
            values,
            matrix,
            line: datum.line,
        });
    }

    Ok(Covariance {
        ref_frame: field_value(&builder.fields, "COV_REF_FRAME").map(str::to_string),
        covariance_type,
        ordering,
        units,
        fields: builder.fields,
        epochs,
    })
}

fn ltm_to_matrix(values: &[f64]) -> [[f64; 6]; 6] {
    let mut matrix = [[0.0_f64; 6]; 6];
    let mut index = 0;
    for row in 0..6 {
        for column in 0..=row {
            matrix[row][column] = values[index];
            matrix[column][row] = values[index];
            index += 1;
        }
    }
    matrix
}

fn utm_to_matrix(values: &[f64]) -> [[f64; 6]; 6] {
    let mut matrix = [[0.0_f64; 6]; 6];
    let mut index = 0;
    for row in 0..6 {
        for column in row..6 {
            matrix[row][column] = values[index];
            matrix[column][row] = values[index];
            index += 1;
        }
    }
    matrix
}

fn full_to_matrix(values: &[f64]) -> [[f64; 6]; 6] {
    let mut matrix = [[0.0_f64; 6]; 6];
    for (index, value) in values.iter().enumerate() {
        matrix[index / 6][index % 6] = *value;
    }
    matrix
}

fn is_symmetric(matrix: &[[f64; 6]; 6]) -> bool {
    (0..6).all(|row| (0..6).all(|column| matrix[row][column] == matrix[column][row]))
}

fn finalize_maneuver(builder: ManeuverBuilder, stop_line: usize) -> Result<Maneuver> {
    let composition = field_value(&builder.fields, "MAN_COMPOSITION").map(parse_list);
    let had_data = !builder.data.is_empty();
    let mut records = Vec::with_capacity(builder.data.len());

    for datum in builder.data {
        if datum.tokens.is_empty() {
            continue;
        }
        let tokens = datum.tokens;
        let (time, first_value) = match &composition {
            Some(composition)
                if composition.first().map(String::as_str) == Some("TIME_ABSOLUTE") =>
            {
                let epoch = parse_epoch_token(&tokens[0], datum.line)?;
                (ManeuverTime::Utc(epoch), 1)
            }
            Some(composition)
                if composition.first().map(String::as_str) == Some("TIME_RELATIVE") =>
            {
                let value = parse_number(&tokens[0], datum.line, "relative time")?;
                (ManeuverTime::RelativeSeconds(value), 1)
            }
            Some(_) => (ManeuverTime::Unparsed(tokens[0].clone()), 1),
            None => {
                let time = if tokens[0].ends_with('Z') {
                    ManeuverTime::Utc(parse_epoch_token(&tokens[0], datum.line)?)
                } else {
                    ManeuverTime::Unparsed(tokens[0].clone())
                };
                (time, 1)
            }
        };

        if let Some(composition) = &composition {
            let expected = composition.len();
            if tokens.len() != expected {
                return Err(Error::Ocm {
                    line: datum.line,
                    reason: format!(
                        "maneuver has {} fields but MAN_COMPOSITION declares {expected}",
                        tokens.len()
                    ),
                });
            }
        }

        let mut values = Vec::with_capacity(tokens.len().saturating_sub(first_value));
        for token in &tokens[first_value..] {
            values.push(parse_number(token, datum.line, "maneuver component")?);
        }

        records.push(ManeuverRecord {
            time,
            values,
            tokens,
            line: datum.line,
        });
    }

    if records.is_empty() && had_data {
        return Err(Error::Ocm {
            line: stop_line,
            reason: "MAN section has no usable records".to_string(),
        });
    }

    Ok(Maneuver {
        fields: builder.fields,
        records,
    })
}
