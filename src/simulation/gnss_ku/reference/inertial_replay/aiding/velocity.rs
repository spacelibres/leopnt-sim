//! Admit calibrated instantaneous velocities at the IMU reference point.
use super::super::super::position_tracks::{Check, GpsStamp, Matrix3, ObservationSupport, Time};
use super::super::super::satellite_replay::Plan;
use super::{admit_aiding_time, invalid, json, Deserialize, ImuInterval, Result, TimedImu, Value};
use crate::{
    navigation::inertial::position_covariance,
    simulation::{numerics::Vector, rinex_observations::RinexObservations},
};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Input {
    pub(super) max_innovation_squared: f64,
    pub(super) gnss: Option<TrackInput>,
    pub(super) ku: Option<TrackInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TrackInput {
    source: String,
    time_sync_source: String,
    uncertainty_source: String,
    independence_source: String,
    reference_point: String,
    coordinate_frame: String,
    measurement_kind: String,
    relative_clock_bound_ms: f64,
    solutions: Vec<InputSample>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputSample {
    utc: Option<String>,
    epoch_gps: Option<GpsStamp>,
    available_utc: Option<String>,
    available_gps: Option<GpsStamp>,
    spatial_rank: Option<u32>,
    velocity_ecef_m_s: Option<Vector>,
    calibrated_covariance_ecef_m2_s2: Option<Matrix3>,
    observation_ids: Option<Vec<String>>,
    rinex_observations: Option<RinexObservations>,
}

impl InputSample {
    fn support(&self) -> ObservationSupport<'_> {
        ObservationSupport {
            ids: self.observation_ids.as_deref(),
            rinex: self.rinex_observations.as_ref(),
        }
    }
}

struct Sample {
    input: InputSample,
    available: Option<Time>,
}

pub(super) struct Track {
    source: String,
    time_sync_source: String,
    uncertainty_source: String,
    independence_source: String,
    measurement_kind: String,
    pub(super) clock_bound_ms: f64,
    aligned: bool,
    schedule: Option<Plan>,
    samples: BTreeMap<Time, Sample>,
    off_grid: usize,
    outside_epoch_span: usize,
}

pub(super) struct Fix<'a> {
    pub(super) velocity: Vector,
    pub(super) covariance: Matrix3,
    pub(super) available: Time,
    pub(super) support: ObservationSupport<'a>,
}

impl Track {
    pub(super) fn prepare(
        input: TrackInput,
        imu_point: &str,
        samples: &[TimedImu<'_>],
        asynchronous: bool,
        schedule: Option<Plan>,
    ) -> Result<Self> {
        if !matches!(
            input.measurement_kind.as_str(),
            "instantaneous_doppler" | "instantaneous_velocity"
        ) || input.coordinate_frame != "WGS84_ECEF"
        {
            return Err(invalid(
                "velocity aiding requires an instantaneous WGS84 ECEF measurement",
            ));
        }
        if [
            &input.source,
            &input.time_sync_source,
            &input.uncertainty_source,
            &input.independence_source,
            &input.reference_point,
        ]
        .into_iter()
        .any(|value| value.trim().is_empty())
            || !input.relative_clock_bound_ms.is_finite()
            || input.relative_clock_bound_ms < 0.0
        {
            return Err(invalid("velocity track requires timing, reference point, covariance and independence provenance"));
        }
        let mut track = Self {
            source: input.source,
            time_sync_source: input.time_sync_source,
            uncertainty_source: input.uncertainty_source,
            measurement_kind: input.measurement_kind,
            independence_source: input.independence_source,
            clock_bound_ms: input.relative_clock_bound_ms,
            aligned: input.reference_point == imu_point,
            samples: BTreeMap::new(),
            schedule,
            off_grid: 0,
            outside_epoch_span: 0,
        };
        let mut previous = None;
        for sample in input.solutions {
            let epoch = Time::read(sample.utc.as_deref(), sample.epoch_gps.as_ref())?
                .ok_or_else(|| invalid("velocity solution requires its observation epoch"))?;
            let available = Time::read(
                sample.available_utc.as_deref(),
                sample.available_gps.as_ref(),
            )?;
            if previous.is_some_and(|last| epoch <= last)
                || available.is_some_and(|time| time < epoch)
            {
                return Err(invalid(
                    "velocity epochs must increase and receipt must follow observation",
                ));
            }
            sample.support().validate()?;
            previous = Some(epoch);
            match samples.binary_search_by_key(&epoch, |sample| Time::from(sample.epoch)) {
                Ok(i) if i > 0 => {
                    track.samples.insert(
                        epoch,
                        Sample {
                            input: sample,
                            available,
                        },
                    );
                }
                Err(i) => {
                    track.off_grid += 1;
                    if i == 0 || i == samples.len() {
                        track.outside_epoch_span += 1;
                    } else if asynchronous {
                        track.samples.insert(
                            epoch,
                            Sample {
                                input: sample,
                                available,
                            },
                        );
                    }
                }
                Ok(_) => track.outside_epoch_span += 1,
            }
        }
        Ok(track)
    }

    pub(super) fn epochs(&self, start: Time, end: Time) -> impl Iterator<Item = Time> + '_ {
        use std::ops::Bound::{Excluded, Included};
        self.samples
            .range((Excluded(start), Included(end)))
            .map(|(&epoch, _)| epoch)
    }

    pub(super) fn has_sample(&self, epoch: Time) -> bool {
        self.samples.contains_key(&epoch)
    }

    pub(super) fn fix(&self, epoch: Time, span: &ImuInterval, deadline_ms: f64) -> Check<Fix<'_>> {
        let sample = self.samples.get(&epoch).ok_or("no_velocity_at_imu_epoch")?;
        let available = sample
            .available
            .ok_or("velocity_availability_time_missing")?;
        admit_aiding_time(
            epoch,
            available,
            span,
            deadline_ms,
            self.clock_bound_ms,
            self.schedule,
        )
        .map_err(|reason| match reason {
            "fix_arrived_after_deadline" => "velocity_arrived_after_deadline",
            "fix_time_uncertainty_crosses_imu_boundary" => {
                "velocity_time_uncertainty_crosses_imu_boundary"
            }
            "fix_outside_shared_schedule" => "velocity_outside_shared_schedule",
            _ => reason,
        })?;
        if !self.aligned {
            return Err("velocity_reference_point_alignment_missing");
        }
        if sample.input.spatial_rank != Some(3) {
            return Err("velocity_spatial_rank_below_three_or_missing");
        }
        let velocity = sample
            .input
            .velocity_ecef_m_s
            .filter(|v| {
                v.iter().all(|value| value.is_finite())
                    && crate::simulation::numerics::norm(*v) < crate::doppler::SPEED_OF_LIGHT_M_S
            })
            .ok_or("velocity_unavailable_or_invalid")?;
        let covariance = sample
            .input
            .calibrated_covariance_ecef_m2_s2
            .and_then(position_covariance)
            .ok_or("calibrated_velocity_covariance_unavailable_or_invalid")?;
        let support = sample.input.support();
        if !support.known() {
            return Err("velocity_observation_lineage_missing");
        }
        Ok(Fix {
            velocity,
            covariance,
            available,
            support,
        })
    }

    pub(super) fn summary(&self) -> Value {
        json!({"source":self.source,"time_sync_source":self.time_sync_source,"uncertainty_source":self.uncertainty_source,
            "independence_source":self.independence_source,
            "measurement_kind":self.measurement_kind,"relative_clock_bound_ms":self.clock_bound_ms,
            "aligned_to_imu_reference_point":self.aligned,"off_grid_solutions":self.off_grid,
            "outside_imu_epoch_span_solutions":self.outside_epoch_span,"retained_solutions":self.samples.len()})
    }
}
