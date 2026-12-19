//! Time tags and position estimates shared by satellite-only and inertial replay.

use super::{gps_ns, invalid, json, Deserialize, Result, Value};
use crate::navigation::inertial::{
    cholesky, matrix, position_covariance, product, solve, transpose,
};
use crate::simulation::{
    attitude::rotate,
    checked_ecef,
    numerics::{add, dot, sub, Vector},
    rinex_observations::RinexObservations,
};
use std::{cmp::Ordering, collections::BTreeSet};

pub(super) type Matrix3 = [[f64; 3]; 3];
pub(super) type Check<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy)]
pub(super) struct ObservationSupport<'a> {
    pub(super) ids: Option<&'a [String]>,
    pub(super) rinex: Option<&'a RinexObservations>,
}

impl ObservationSupport<'_> {
    pub(super) fn validate(self) -> Result<()> {
        let mut unique = BTreeSet::new();
        if self.ids.is_some_and(|ids| {
            ids.is_empty() || ids.iter().any(|id| id.is_empty() || id.trim() != id || !unique.insert(id))
        }) {
            return Err(invalid(
                "position observation IDs must be a nonempty list of unique, nonblank identifiers",
            ));
        }
        if self.rinex.is_some_and(|rinex| !rinex.valid()) {
            return Err(invalid("invalid RINEX position observation digest or satellite epoch spans"));
        }
        Ok(())
    }

    pub(super) fn known(self) -> bool {
        self.ids.is_some() || self.rinex.is_some()
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LeverArm {
    pub(super) source: String,
    pub(super) target_reference_point: String,
    pub(super) imu_to_reference_frd_m: Vector,
}

impl LeverArm {
    pub(super) fn displacement(
        &self,
        initial_attitude: [f64; 4],
        current_attitude: [f64; 4],
    ) -> Vector {
        let arm = self.imu_to_reference_frd_m;
        sub(rotate(current_attitude, arm), rotate(initial_attitude, arm))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GpsStamp {
    gps_ns: String,
    fraction_ns: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Time {
    pub(super) ns: u64,
    fraction: f64,
}

impl Eq for Time {}

impl Ord for Time {
    fn cmp(&self, other: &Self) -> Ordering {
        self.ns
            .cmp(&other.ns)
            .then_with(|| self.fraction.total_cmp(&other.fraction))
    }
}

impl PartialOrd for Time {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl From<u64> for Time {
    fn from(ns: u64) -> Self {
        Self { ns, fraction: 0.0 }
    }
}

impl Time {
    pub(super) fn read(utc: Option<&str>, stamp: Option<&GpsStamp>) -> Result<Option<Self>> {
        match (utc, stamp) {
            (Some(utc), None) => {
                if utc.split_once('.').is_some_and(|(_, suffix)| {
                    suffix.bytes().take_while(u8::is_ascii_digit).count() > 9
                }) {
                    return Err(invalid(
                        "use a split GPS timestamp for sub-nanosecond position events",
                    ));
                }
                gps_ns(utc).map(|time| Some(time.into()))
            }
            (None, Some(stamp)) if (0.0..1.0).contains(&stamp.fraction_ns) => {
                let ns = stamp
                    .gps_ns
                    .parse()
                    .map_err(|_| invalid("position GPS nanoseconds must be an integer string"))?;
                Ok(Some(Self {
                    ns,
                    fraction: stamp.fraction_ns + 0.0,
                }))
            }
            (None, None) => Ok(None),
            _ => Err(invalid(
                "use one UTC or split GPS timestamp per position event",
            )),
        }
    }

    pub(super) fn from_rtk(
        (seconds, picoseconds): crate::simulation::rtk_reference::Epoch,
    ) -> Option<Self> {
        let ns = u64::try_from(seconds)
            .ok()?
            .checked_mul(1_000_000_000)?
            .checked_add(picoseconds / 1000)?;
        Some(Self {
            ns,
            fraction: (picoseconds % 1000) as f64 / 1000.0,
        })
    }

    pub(super) fn checked_add_ns(self, ns: u64) -> Option<Self> {
        Some(Self {
            ns: self.ns.checked_add(ns)?,
            fraction: self.fraction,
        })
    }

    pub(super) fn elapsed_whole_ns(self, earlier: Self) -> Option<u64> {
        self.ns
            .checked_sub(earlier.ns)?
            .checked_sub(u64::from(self.fraction < earlier.fraction))
    }

    pub(super) fn since(self, earlier: Self) -> f64 {
        (i128::from(self.ns) - i128::from(earlier.ns)) as f64 + (self.fraction - earlier.fraction)
    }

    pub(super) fn json(self) -> Value {
        json!({"gps_ns":self.ns.to_string(),"fraction_ns":self.fraction})
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TrackInput {
    pub(super) source: String,
    pub(super) time_sync_source: String,
    pub(super) uncertainty_source: String,
    pub(super) reference_point: String,
    pub(super) relative_clock_bound_ms: f64,
    pub(super) lever_arm: Option<LeverArm>,
    solutions: Vec<Solution>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Solution {
    utc: Option<String>,
    epoch_gps: Option<GpsStamp>,
    completed_utc: Option<String>,
    completed_gps: Option<GpsStamp>,
    available_utc: Option<String>,
    available_gps: Option<GpsStamp>,
    spatial_rank: Option<u32>,
    spatial_condition_number: Option<f64>,
    position_ecef_m: Option<Vector>,
    covariance_ecef_m2: Option<Matrix3>,
    observation_ids: Option<Vec<String>>,
    rinex_observations: Option<RinexObservations>,
}

pub(super) struct TimedSolution {
    pub(super) epoch: Time,
    pub(super) completed: Option<Time>,
    pub(super) available: Option<Time>,
    pub(super) spatial_rank: Option<u32>,
    pub(super) spatial_condition_number: Option<f64>,
    pub(super) position_ecef_m: Option<Vector>,
    pub(super) covariance_ecef_m2: Option<Matrix3>,
    observation_ids: Option<Vec<String>>,
    rinex_observations: Option<RinexObservations>,
}

impl TimedSolution {
    pub(super) fn observation_support(&self) -> ObservationSupport<'_> {
        ObservationSupport {
            ids: self.observation_ids.as_deref(),
            rinex: self.rinex_observations.as_ref(),
        }
    }
}

impl TrackInput {
    pub(super) fn timed(&self) -> Result<Vec<TimedSolution>> {
        if [
            &self.source,
            &self.time_sync_source,
            &self.uncertainty_source,
            &self.reference_point,
        ]
        .into_iter()
        .any(|name| name.trim().is_empty())
            || !self.relative_clock_bound_ms.is_finite()
            || self.relative_clock_bound_ms < 0.0
        {
            return Err(invalid(
                "position track requires position, timing and covariance provenance",
            ));
        }
        let mut previous = None;
        self.solutions.iter().map(|sample| {
            let epoch = Time::read(sample.utc.as_deref(), sample.epoch_gps.as_ref())?
                .ok_or_else(|| invalid("position solution requires its observation epoch"))?;
            let completed = Time::read(sample.completed_utc.as_deref(), sample.completed_gps.as_ref())?;
            let available = Time::read(sample.available_utc.as_deref(), sample.available_gps.as_ref())?;
            if previous.is_some_and(|last| epoch <= last)
                || completed.is_some_and(|time| time < epoch)
                || available.is_some_and(|time| time < completed.unwrap_or(epoch))
            {
                return Err(invalid("position epochs must increase and timestamps must follow observation, solver completion, then receipt"));
            }
            ObservationSupport {
                ids: sample.observation_ids.as_deref(),
                rinex: sample.rinex_observations.as_ref(),
            }
            .validate()?;
            previous = Some(epoch);
            Ok(TimedSolution {
                epoch, completed, available, spatial_rank: sample.spatial_rank,
                spatial_condition_number: sample.spatial_condition_number.filter(|n| n.is_finite() && *n >= 1.0),
                position_ecef_m: sample.position_ecef_m,
                covariance_ecef_m2: sample.covariance_ecef_m2,
                observation_ids: sample.observation_ids.clone(),
                rinex_observations: sample.rinex_observations.clone(),
            })
        }).collect()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Fix {
    pub(super) position: Vector,
    pub(super) covariance: Matrix3,
    pub(super) attitude_jacobian: Matrix3,
    pub(super) available: Time,
}

fn inverse(covariance: Matrix3) -> Option<Matrix3> {
    let lower = cholesky(covariance)?;
    let columns: Matrix3 = std::array::from_fn(|i| {
        solve(
            &lower,
            std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }),
        )
    });
    Some(matrix(|i, j| columns[j][i] * 0.5 + columns[i][j] * 0.5))
}

pub(super) fn distance_squared(delta: Vector, covariance: Matrix3) -> Option<f64> {
    let value = dot(delta, solve(&cholesky(covariance)?, delta));
    (value.is_finite() && value >= 0.0).then_some(value)
}

pub(super) fn combine(
    a: Fix,
    b: Fix,
    limit: f64,
    attitude_covariance: Option<Matrix3>,
) -> Check<Fix> {
    // 2(Ra + Rb) bounds the covariance of the difference for any cross-correlation.
    let delta = sub(b.position, a.position);
    let attitude_difference = matrix(|i, j| b.attitude_jacobian[i][j] - a.attitude_jacobian[i][j]);
    let attitude_effect = attitude_covariance.map_or([[0.0; 3]; 3], |covariance| {
        product(
            &product(&attitude_difference, &covariance),
            &transpose(&attitude_difference),
        )
    });
    let upper =
        matrix(|i, j| 2.0 * (a.covariance[i][j] + b.covariance[i][j]) + attitude_effect[i][j]);
    if distance_squared(delta, upper).ok_or("source_difference_covariance_invalid")? > limit {
        return Err("gnss_ku_disagreement");
    }
    // Equal-weight covariance intersection. Work about a.position to retain
    // small relative differences when the ECEF origin is millions of metres away.
    let compute = || {
        let info_a = inverse(a.covariance)?;
        let info_b = inverse(b.covariance)?;
        let info = matrix(|i, j| 0.5 * info_a[i][j] + 0.5 * info_b[i][j]);
        let covariance = position_covariance(inverse(info)?)?;
        let info_delta = info_b.map(|r| 0.5 * dot(r, delta));
        let position = add(a.position, covariance.map(|row| dot(row, info_delta)));
        let jacobian_a = product(&info_a, &a.attitude_jacobian);
        let jacobian_b = product(&info_b, &b.attitude_jacobian);
        let attitude_jacobian = product(
            &covariance,
            &matrix(|i, j| 0.5 * jacobian_a[i][j] + 0.5 * jacobian_b[i][j]),
        );
        checked_ecef(position).then_some(Fix {
            position,
            covariance,
            attitude_jacobian,
            available: a.available.max(b.available),
        })
    };
    compute().ok_or("combined_fix_unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_gps_events_keep_order_without_rounding_absolute_epochs() {
        let ns = "1480493329000000000".to_owned();
        let stamp = |fraction_ns| GpsStamp {
            gps_ns: ns.clone(),
            fraction_ns,
        };
        let early = Time::read(None, Some(&stamp(0.125))).unwrap().unwrap();
        let late = Time::read(None, Some(&stamp(0.875))).unwrap().unwrap();
        assert!(late > early);
        assert_eq!(late.since(early), 0.75);
        assert_eq!(Time::from(late.ns + 1).since(late), 0.125);
        let negative_zero = Time::read(None, Some(&stamp(-0.0))).unwrap().unwrap();
        assert_eq!(negative_zero.cmp(&Time::from(early.ns)), Ordering::Equal);
        assert!(Time::read(None, Some(&stamp(1.0))).is_err());
        assert!(Time::read(Some("2026-12-05T08:08:31.0000000001Z"), None).is_err());
        assert!(Time::read(Some("2026-12-05T08:08:31Z"), Some(&stamp(0.0))).is_err());
    }
}
