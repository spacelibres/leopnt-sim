//! Offline, causal short-arc inertial propagation at observed IMU epochs.
mod aiding;
mod consistency;
mod error_state;
pub(super) use consistency::Input as CovarianceAuditInput;

use super::{gps_ns, invalid, json, utc_at, Deserialize, ImuInput, PositionInput, PreparedImu, Result, TimedImu, Value};
use super::{
    position_tracks::{Check, LeverArm, Matrix3, ObservationSupport, Time},
    satellite_replay::SharedTracks,
};
use crate::geodesy::EARTH_ROTATION_RAD_S;
use crate::simulation::{
    attitude::{normalize, product, rotate},
    checked_ecef,
    numerics::{add, norm, scale, sub, Vector},
    orbit_display::Gravity,
    rinex_observations::RinexObservations,
};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    initialization_source: String,
    reference_point: String,
    max_arc_ms: f64,
    max_output_latency_ms: f64,
    reference_lever_arm: Option<LeverArm>,
    position_aiding: Option<aiding::Input>,
    error_state: Option<error_state::Input>,
    initial: Initial,
    #[serde(default)]
    reinitializations: Vec<Reinitialization>,
}

impl Input {
    pub(super) fn supports_shared_tracks(&self, tracks: SharedTracks<'_>) -> Check<()> {
        let aiding = self
            .position_aiding
            .as_ref()
            .ok_or("position_aiding_configuration_missing")?;
        if aiding.has_local_tracks() {
            return Err("remove_duplicate_inertial_position_tracks");
        }
        if self.error_state.is_none() {
            return Err("calibrated_inertial_error_state_missing");
        }
        let comparison_point = self
            .reference_lever_arm
            .as_ref()
            .map_or(self.reference_point.as_str(), |lever| {
                lever.target_reference_point.as_str()
            });
        if comparison_point != tracks.reference_point {
            return Err("inertial_and_satellite_reference_points_differ");
        }
        Ok(())
    }

    pub(super) fn discard_unbound_aiding(&mut self) {
        if self
            .position_aiding
            .as_ref()
            .is_some_and(|aiding| !aiding.has_local_tracks() && !aiding.has_velocity_tracks())
        {
            self.position_aiding = None;
        }
    }
}

pub(super) struct ComparisonEndpoint {
    pub(super) epoch: Time,
    pub(super) estimate_clock_bound_ms: f64,
    pub(super) point: Vector,
    pub(super) covariance: Matrix3,
    pub(super) latest_satellite_epochs: [Option<Time>; 2],
    pub(super) input_receipts: [Option<(Time, f64)>; 4],
    pub(super) updated_with_satellite: bool,
}

pub(super) trait PacedReplayObserver {
    fn wait_for_inputs(&mut self, end: Time, receipts: &[(Time, f64)]) -> Result<()>;
    fn submit(&mut self, endpoint: &ComparisonEndpoint) -> Result<()>;
}

pub(super) struct Output {
    pub(super) report: Value,
    pub(super) endpoints: Vec<ComparisonEndpoint>,
    pub(super) reason: Option<&'static str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Initial {
    utc: String,
    available_utc: String,
    position_ecef_m: Vector,
    velocity_ecef_m_s: Vector,
    body_to_ecef_wxyz: [f64; 4],
    observation_ids: Option<Vec<String>>,
    rinex_observations: Option<RinexObservations>,
    #[serde(default)]
    independent_of_velocity_observations: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reinitialization {
    initialization_source: String,
    relative_clock_bound_ms: f64,
    initial: Initial,
    error_state: error_state::Input,
}

impl Initial {
    fn observation_support(&self) -> ObservationSupport<'_> {
        ObservationSupport {
            ids: self.observation_ids.as_deref(),
            rinex: self.rinex_observations.as_ref(),
        }
    }

    fn validate_state(&self, source: &str) -> Result<(State, u64, u64)> {
        self.observation_support().validate()?;
        let epoch = gps_ns(&self.utc)?;
        let available = gps_ns(&self.available_utc)?;
        if source.trim().is_empty()
            || !checked_ecef(self.position_ecef_m)
            || !self.velocity_ecef_m_s.iter().all(|value| value.is_finite())
            || available < epoch
        {
            return Err(invalid("invalid inertial replay initial state, provenance or availability"));
        }
        let attitude = normalize(self.body_to_ecef_wxyz)
            .map_err(|_| invalid("inertial replay requires a unit body-to-ECEF quaternion"))?;
        Ok((
            State {
                position: self.position_ecef_m,
                velocity: self.velocity_ecef_m_s,
                attitude,
            },
            epoch,
            available,
        ))
    }
}

#[derive(Clone)]
struct State {
    position: Vector,
    velocity: Vector,
    attitude: [f64; 4],
}

struct Midpoint {
    position: Vector,
    attitude: [f64; 4],
    force_ecef: Vector,
}

fn rotation(rate_rad_s: Vector, dt: f64) -> [f64; 4] {
    let half = scale(rate_rad_s, 0.5 * dt);
    let angle = norm(half);
    let sinc = if angle == 0.0 {
        1.0
    } else {
        angle.sin() / angle
    };
    let [x, y, z] = scale(half, sinc);
    [angle.cos(), x, y, z]
}

impl State {
    fn advance(
        &self,
        gravity: &Gravity,
        dt: f64,
        body_rate: [Vector; 2],
        specific_force: [Vector; 2],
    ) -> Option<(Self, Midpoint)> {
        let rate = scale(add(body_rate[0], body_rate[1]), 0.5);
        let earth_rate = [0.0, 0.0, -EARTH_ROTATION_RAD_S];
        let attitude = |dt| {
            product(
                product(rotation(earth_rate, dt), self.attitude),
                rotation(rate, dt),
            )
        };
        let start_accel = add(
            gravity.earth_fixed_acceleration(self.position, self.velocity),
            rotate(self.attitude, specific_force[0]),
        );
        let mid_velocity = add(self.velocity, scale(start_accel, 0.5 * dt));
        let mid_position = add(
            add(self.position, scale(self.velocity, 0.5 * dt)),
            scale(start_accel, dt * dt / 8.0),
        );
        let mid_attitude = attitude(0.5 * dt);
        let mid_force = rotate(
            mid_attitude,
            scale(add(specific_force[0], specific_force[1]), 0.5),
        );
        let mid_accel = add(
            gravity.earth_fixed_acceleration(mid_position, mid_velocity),
            mid_force,
        );
        let velocity = add(self.velocity, scale(mid_accel, dt));
        let position = add(self.position, scale(add(self.velocity, velocity), 0.5 * dt));
        let attitude = normalize(attitude(dt)).ok()?;
        (checked_ecef(position) && velocity.iter().all(|value| value.is_finite())).then_some((
            Self {
                position,
                velocity,
                attitude,
            },
            Midpoint {
                position: mid_position,
                attitude: mid_attitude,
                force_ecef: mid_force,
            },
        ))
    }
}

fn initial_state(input: &Input) -> Result<(State, u64, u64)> {
    if input.reference_point.trim().is_empty()
        || !input.max_arc_ms.is_finite()
        || input.max_arc_ms <= 0.0
        || !input.max_output_latency_ms.is_finite()
        || input.max_output_latency_ms < 0.0
        || input.reference_lever_arm.as_ref().is_some_and(|lever| {
            lever.source.trim().is_empty()
                || lever.target_reference_point.trim().is_empty()
                || lever.target_reference_point == input.reference_point
                || !norm(lever.imu_to_reference_frd_m).is_finite()
        })
    {
        return Err(invalid(
            "invalid inertial replay initial state, provenance, timing limits or reference lever arm",
        ));
    }
    input.initial.validate_state(&input.initialization_source)
}

struct PreparedReinitialization<'a> {
    initial: &'a Reinitialization,
    state: State,
    epoch: u64,
    available: u64,
    error: error_state::Estimate,
}

fn prepare_reinitializations<'a>(
    input: &'a [Reinitialization],
    first_epoch: u64,
    samples: &[TimedImu<'_>],
) -> Result<Vec<PreparedReinitialization<'a>>> {
    let mut previous = first_epoch;
    input
        .iter()
        .map(|initial| {
            let (state, epoch, available) =
                initial.initial.validate_state(&initial.initialization_source)?;
            if !initial.relative_clock_bound_ms.is_finite() || initial.relative_clock_bound_ms < 0.0 {
                return Err(invalid("inertial reinitialization requires a finite nonnegative relative clock bound"));
            }
            if epoch <= previous {
                return Err(invalid("inertial reinitializations must have strictly increasing epochs after the initial state"));
            }
            if samples.binary_search_by_key(&epoch, |sample| sample.epoch).is_err() {
                return Err(invalid("inertial reinitialization epoch must match a recorded IMU sample"));
            }
            previous = epoch;
            Ok(PreparedReinitialization {
                initial,
                state,
                epoch,
                available,
                error: initial.error_state.initialize()?,
            })
        })
        .collect()
}

fn unavailable(reason: &'static str, comparison_reason: &'static str) -> Output {
    Output {
        report: json!({
            "status":"unavailable","reason":reason,"diagnostic":true,
            "rows":[],"reference_displacement_p95_m":null,"modeled_state_uncertainty":null,
            "position_aiding":null,
        }),
        endpoints: Vec::new(),
        reason: Some(comparison_reason),
    }
}

pub(super) struct ImuInterval {
    start: u64,
    end: u64,
    latest_available: u64,
    clock_bound_ms: f64,
    rate: [Vector; 2],
    force: [Vector; 2],
}

impl ImuInterval {
    pub(super) fn from_samples(
        imu: &ImuInput,
        clock_bound_ms: f64,
        before: &TimedImu<'_>,
        after: &TimedImu<'_>,
    ) -> std::result::Result<Self, &'static str> {
        if before.clock_segment != after.clock_segment {
            return Err("imu_clock_segment_discontinuity");
        }
        if before.sample.capture_segment != after.sample.capture_segment {
            return Err("imu_capture_segment_discontinuity");
        }
        let gap_ms = (after.epoch - before.epoch) as f64 * 1e-6;
        if gap_ms + 2.0 * clock_bound_ms > imu.max_sample_gap_ms {
            return Err("imu_sample_gap_exceeds_bound");
        }
        let pair = |a: Option<Vector>, b: Option<Vector>| a.zip(b).map(|(a, b)| [a, b]);
        let rate = pair(before.sample.gyro_rad_s, after.sample.gyro_rad_s)
            .ok_or("imu_axis_data_missing")?;
        let force = pair(
            before.sample.specific_force_m_s2,
            after.sample.specific_force_m_s2,
        )
        .ok_or("imu_axis_data_missing")?;
        let latest_available = before
            .available
            .zip(after.available)
            .map(|(a, b)| a.max(b))
            .ok_or("imu_availability_time_missing")?;
        Ok(Self {
            start: before.epoch,
            end: after.epoch,
            latest_available,
            clock_bound_ms,
            rate,
            force,
        })
    }

    fn predict(
        &self,
        state: &State,
        gravity: &Gravity,
        offsets_ns: [f64; 2],
        duration_ns: f64,
    ) -> Option<State> {
        if duration_ns == 0.0 {
            return Some(state.clone());
        }
        self.advance(state, gravity, offsets_ns, duration_ns, [[0.0; 3]; 2])
            .map(|(next, _)| next)
    }

    fn advance(
        &self,
        state: &State,
        gravity: &Gravity,
        offsets_ns: [f64; 2],
        duration_ns: f64,
        [gyro_bias, accel_bias]: [Vector; 2],
    ) -> Option<(State, Midpoint)> {
        let span = (self.end - self.start) as f64;
        // Evaluate the same within-interval model on either side of a solver event.
        // These quadrature inputs are never exported as sensor samples.
        let inputs = |values: [Vector; 2], bias| {
            offsets_ns.map(|offset| {
                let fraction = offset / span;
                sub(
                    add(scale(values[0], 1.0 - fraction), scale(values[1], fraction)),
                    bias,
                )
            })
        };
        state.advance(
            gravity,
            duration_ns * 1e-9,
            inputs(self.rate, gyro_bias),
            inputs(self.force, accel_bias),
        )
    }
}

pub(super) fn assess(
    mut input: Input,
    raw: Option<&PreparedImu<'_>>,
    independent: Option<&PositionInput>,
    shared: Option<SharedTracks<'_>>,
    detailed_report: bool,
    mut observer: Option<&mut dyn PacedReplayObserver>,
) -> Result<Output> {
    let (mut state, initial_epoch, initial_available) = initial_state(&input)?;
    let Some(PreparedImu { input: imu, samples, clock_bound_ms }) = raw else {
        return Ok(unavailable(
            "synchronized calibrated IMU measurements are missing",
            "synchronized_imu_measurements_missing",
        ));
    };
    if imu.body_frame != "FRD"
        || imu.reference_point.as_deref() != Some(input.reference_point.as_str())
    {
        return Ok(unavailable(
            "IMU must declare FRD axes and the same reference point as the initial state",
            "imu_axes_or_initial_reference_point_mismatch",
        ));
    }
    let Ok(start) = samples.binary_search_by_key(&initial_epoch, |sample| sample.epoch) else {
        return Ok(unavailable(
            "the initial epoch has no exact IMU sample",
            "initial_imu_epoch_missing",
        ));
    };
    if !input.reinitializations.is_empty() && input.error_state.is_none() {
        return Err(invalid("inertial reinitializations require a calibrated error state for the first arc"));
    }
    let mut arc_epoch = initial_epoch;
    let mut seed_available = (initial_available, *clock_bound_ms);
    let mut latest_imu = initial_epoch;
    let mut initial_position = state.position;
    let mut initial_attitude = state.attitude;
    let mut reinitializations = prepare_reinitializations(&input.reinitializations, initial_epoch, samples)?
        .into_iter().peekable();
    let mut inertial_error = input
        .error_state
        .as_ref()
        .map(error_state::Input::initialize)
        .transpose()?;
    let mut aiding_trial = input
        .position_aiding
        .take()
        .map(|aiding| {
            aiding::Trial::new(
                aiding,
                (&state, input.initial.observation_support(), input.initial.independent_of_velocity_observations),
                &input.reference_point,
                &samples[start..],
                independent.filter(|_| detailed_report),
                input.error_state.as_ref().zip(inertial_error.as_ref()),
                shared.map(|tracks| (tracks, input.reference_lever_arm.as_ref())),
            )
        })
        .transpose()?;
    let lever = input.reference_lever_arm.as_ref();
    let comparison_point = lever.map_or(input.reference_point.as_str(), |lever| {
        lever.target_reference_point.as_str()
    });
    let independent = independent
        .filter(|reference| reference.reference_point.as_deref() == Some(comparison_point));
    let reference: BTreeMap<u64, Vector> = independent
        .filter(|_| detailed_report)
        .into_iter()
        .flat_map(|track| &track.samples)
        .map(|sample| Ok((gps_ns(&sample.utc)?, sample.position_ecef_m)))
        .collect::<Result<_>>()?;
    let mut reference_start = reference.get(&initial_epoch);
    let mut have_reference_origin = reference_start.is_some();
    let gravity = Gravity::egm96();
    let mut rows = Vec::new();
    let mut endpoints = Vec::new();
    let mut errors = Vec::new();
    let mut ready = 0usize;
    let mut stopped = false;
    let mut reset_events = Vec::new();
    for interval in samples[start..].windows(2) {
        let (before, after) = (&interval[0], &interval[1]);
        if let Some(reset) = reinitializations.next_if(|reset| reset.epoch == before.epoch) {
            arc_epoch = reset.epoch;
            state = reset.state;
            seed_available = (reset.available, reset.initial.relative_clock_bound_ms);
            latest_imu = arc_epoch;
            initial_position = state.position;
            initial_attitude = state.attitude;
            reference_start = reference.get(&arc_epoch);
            have_reference_origin |= reference_start.is_some();
            if let Some(trial) = &mut aiding_trial {
                trial.reinitialize(
                    &state,
                    &reset.error,
                    reset.initial.initial.observation_support(),
                    reset.initial.initial.independent_of_velocity_observations,
                );
            }
            inertial_error = Some(reset.error);
            stopped = false;
            reset_events.push(json!({
                "epoch":Time::from(arc_epoch).json(),
                "available_epoch":Time::from(seed_available.0).json(),
                "relative_clock_bound_ms":seed_available.1,
                "initialization_source":reset.initial.initialization_source,
                "modeled_state_uncertainty":reset.initial.error_state.report(),
            }));
        }
        let elapsed_ms = (after.epoch - arc_epoch) as f64 * 1e-6;
        let ends_at_new_anchor = reinitializations.peek().is_some_and(|reset| reset.epoch == after.epoch);
        let supported_interval = if ends_at_new_anchor {
            ImuInterval::from_samples(imu, *clock_bound_ms, before, after)
                .and(Err("independent_reinitialization_epoch"))
        } else if elapsed_ms > input.max_arc_ms {
            Err("outside_declared_arc")
        } else if stopped {
            Err("requires_new_initial_state_after_discontinuity")
        } else {
            ImuInterval::from_samples(imu, *clock_bound_ms, before, after)
        };
        let outcome = supported_interval
            .as_ref()
            .map_err(|&reason| reason)
            .and_then(|interval| {
                let span = (interval.end - interval.start) as f64;
                let next = match &inertial_error {
                    Some(model) => model
                        .predict(interval, &state, &gravity, [0.0, span], span)
                        .map(|(next, model)| (next, Some(model))),
                    None => interval
                        .predict(&state, &gravity, [0.0, span], span)
                        .map(|next| (next, None)),
                };
                next.map(|(next, model)| (next, model, interval.latest_available))
                    .ok_or("propagation_outside_model_support")
            });
        let (reason, latency_ms) = match outcome {
            Ok((next, model, observed_available)) => {
                state = next;
                inertial_error = model;
                latest_imu = latest_imu.max(observed_available);
                let epoch = Time::from(after.epoch);
                let imu_latency =
                    Time::from(latest_imu).since(epoch) * 1e-6 + clock_bound_ms;
                let seed_latency =
                    Time::from(seed_available.0).since(epoch) * 1e-6 + seed_available.1;
                let latency = imu_latency.max(seed_latency);
                (
                    (latency > input.max_output_latency_ms)
                        .then_some("input_arrived_after_deadline"),
                    Some(latency),
                )
            }
            Err(reason) => {
                stopped = true;
                (Some(reason), None)
            }
        };
        let motion = reason
            .is_none()
            .then(|| sub(state.position, initial_position));
        ready += usize::from(motion.is_some());
        let lever_delta = lever.map_or([0.0; 3], |lever| {
            lever.displacement(initial_attitude, state.attitude)
        });
        let reference_displacement = reference_start
            .zip(reference.get(&after.epoch))
            .map(|(&start, &end)| sub(end, start));
        let error = motion
            .zip(reference_displacement)
            .map(|(motion, reference)| norm(sub(add(motion, lever_delta), reference)))
            .filter(|error| error.is_finite());
        errors.extend(error);
        let readiness = [
            (Time::from(latest_imu), *clock_bound_ms),
            (Time::from(seed_available.0), seed_available.1),
        ];
        let aided = aiding_trial
            .as_mut()
            .zip(supported_interval.as_ref().ok())
            .filter(|_| latency_ms.is_some())
            .map(|(trial, span)| -> Result<Value> {
                let comparison =
                    reference_displacement
                        .zip(error)
                        .map(|(displacement, baseline_error)| aiding::Comparison {
                            displacement,
                            lever,
                            baseline_error,
                        });
                let aided = trial.step(
                    span,
                    &gravity,
                    input.max_output_latency_ms,
                    motion.is_some(),
                    comparison,
                    detailed_report,
                    (&mut observer, readiness),
                )?;
                if shared.is_some() && motion.is_some() {
                    if let Some(endpoint) =
                        trial.comparison_endpoint(span, readiness, lever)
                    {
                        if let Some(observer) = observer.as_mut() {
                            observer.submit(&endpoint)?;
                        }
                        endpoints.push(endpoint);
                    }
                }
                Ok(aided)
            })
            .transpose()?;
        if detailed_report {
            let error_model = inertial_error.as_ref().filter(|_| motion.is_some());
            rows.push(json!({
            "utc":after.sample.utc.clone().or_else(|| utc_at(after.epoch).ok()),
            "epoch_gps_ns":after.epoch.to_string(),
            "source_byte_offset":after.sample.source_byte_offset,
            "status":if motion.is_some() {"available"} else {"unavailable"},
            "reason":reason,
            "latest_input_available_gps_ns":latency_ms.map(|_| latest_imu.max(seed_available.0).to_string()),
            "input_latency_upper_bound_ms":latency_ms,
            "position_source":motion.map(|_| "imu_propagation"),
            "displacement_ecef_m":motion,
            "velocity_ecef_m_s":motion.map(|_| state.velocity),
            "body_to_ecef_wxyz":motion.map(|_| state.attitude),
            "modeled_error_covariance":error_model.map(|model| &model.covariance),
            "modeled_imu_bias_frd":error_model.map(|model| model.bias_report("derived")),
            "reference_displacement_error_m":error,
            "position_aiding":aided,
            }));
        }
    }
    errors.sort_by(f64::total_cmp);
    let p95 = (95 * errors.len())
        .div_ceil(100)
        .checked_sub(1)
        .and_then(|index| errors.get(index));
    let reference_reason = if independent.is_none() {
        Some("no independent position track at the requested comparison point")
    } else if !have_reference_origin {
        Some("no independent position at the initial epoch")
    } else if p95.is_none() {
        Some("no exact independent position matches an available inertial endpoint")
    } else {
        None
    };
    let uncertainty_reason = if input.error_state.is_none() {
        Some("no calibrated inertial error state supplied")
    } else if ready == 0 {
        Some("no modeled covariance at an available inertial endpoint")
    } else {
        None
    };
    let mut report = json!({
        "status":if ready > 0 {"available"} else {"unavailable"},
        "reason":(ready == 0).then_some("no supported inertial endpoint by the declared deadlines"),
        "diagnostic":true,"provenance":"derived",
        "initialization_source":input.initialization_source,"imu_source":imu.source,
        "imu_relative_clock_bound_ms":clock_bound_ms,
        "reference_point":input.reference_point,"body_frame":imu.body_frame,
        "initial_gps_ns":initial_epoch.to_string(),
        "model":"ecef_midpoint_egm96_degree_6",
        "modeled_state_uncertainty":input.error_state.as_ref().filter(|_| ready > 0).map(error_state::Input::report),
        "modeled_state_uncertainty_reason":uncertainty_reason,
        "scheduled_endpoints":rows.len(),"available_endpoints":ready,
        "reference_source":independent.map(|track| &track.source),
        "reference_comparison_point":comparison_point,
        "reference_lever_arm_source":lever.map(|lever| &lever.source),
        "reference_comparison_reason":reference_reason,
        "scored_endpoints":errors.len(),"reference_displacement_p95_m":p95,
        "position_aiding":aiding_trial.map(|trial| trial.summary(detailed_report)),
        "rows":rows,
    });
    if !input.reinitializations.is_empty() {
        report["reinitializations"] = json!(reset_events);
        report["unused_reinitializations"] = json!(reinitializations
            .map(|reset| json!({
                "epoch":Time::from(reset.epoch).json(),
                "initialization_source":reset.initial.initialization_source,
                "reason":"no_following_imu_sample",
            }))
            .collect::<Vec<_>>());
    }
    Ok(Output {
        report,
        endpoints,
        reason: (ready == 0).then_some("no_supported_inertial_endpoint_by_deadline"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_project_motion_to_a_calibrated_antenna_point() {
        let lever = LeverArm {
            source: "test lever arm".to_owned(),
            target_reference_point: "test antenna".to_owned(),
            imu_to_reference_frd_m: [2.0, 0.0, 1.0],
        };
        let root = 0.5_f64.sqrt();
        let delta = lever.displacement([1.0, 0.0, 0.0, 0.0], [root, 0.0, 0.0, root]);
        assert!(norm(sub(delta, [-2.0, 2.0, 0.0])) < 1e-12);
    }

    #[test]
    fn stationary_earth_fixed_motion_and_body_turn_apply_earth_rotation() {
        let gravity = Gravity::egm96();
        let state = State {
            position: [6_378_137.0, 0.0, 0.0],
            velocity: [0.0; 3],
            attitude: [1.0, 0.0, 0.0, 0.0],
        };
        let force = gravity
            .earth_fixed_acceleration(state.position, state.velocity)
            .map(|axis| -axis);
        let stationary = state
            .advance(
                &gravity,
                0.05,
                [[0.0, 0.0, EARTH_ROTATION_RAD_S]; 2],
                [force; 2],
            )
            .unwrap()
            .0;
        assert!(norm(sub(stationary.position, state.position)) < 1e-9);
        assert!(norm(stationary.velocity) < 1e-12);
        assert_eq!(stationary.attitude, state.attitude);

        let dt = 0.05;
        let turn = state
            .advance(&gravity, dt, [[0.6, 0.0, 0.0]; 2], [force; 2])
            .unwrap()
            .0;
        let (sin_x, cos_x) = (0.6 * dt / 2.0).sin_cos();
        let (sin_z, cos_z) = (-EARTH_ROTATION_RAD_S * dt / 2.0).sin_cos();
        let expected = [cos_z * cos_x, cos_z * sin_x, sin_z * sin_x, sin_z * cos_x];
        for (actual, expected) in turn.attitude.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-14);
        }
        assert!(norm(turn.velocity) > 1e-8);
    }
}
