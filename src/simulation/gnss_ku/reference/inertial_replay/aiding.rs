//! Satellite aiding under declared short-arc uncertainty and causal IMU deadlines.
mod velocity;

use super::super::{
    position_tracks::{
        combine, distance_squared, Check, Fix, Matrix3, ObservationSupport, Time, TimedSolution,
        TrackInput,
    },
    satellite_replay::{Plan, SharedTracks},
};
use super::{
    consistency, error_state, invalid, json, ComparisonEndpoint, Deserialize, Gravity, ImuInterval,
    LeverArm, PacedReplayObserver, PositionInput, Result, State, TimedImu, Value,
};
use crate::navigation::inertial::{
    condition_on_position, condition_on_velocity, diagonal_covariance, matrix, position_covariance,
    propagate_covariance, Covariance, PositionUpdate,
};
use crate::simulation::{
    attitude::rotate,
    checked_ecef,
    numerics::{add, norm, scale, sub, Vector},
    rinex_observations::RinexObservationHistory,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound::{Excluded, Included},
};

pub(super) const BRANCHES: [&str; 3] = ["imu_gnss", "imu_ku", "imu_gnss_ku"];
const SOURCES: [&str; 2] = ["gnss", "ku"];
const OBSERVATION_REUSED: &str = "fix_reuses_applied_observations";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    covariance_model_source: Option<String>,
    initial_position_sigma_ecef_m: Option<Vector>,
    initial_velocity_sigma_ecef_m_s: Option<Vector>,
    acceleration_noise_power_ecef_m2_s3: Option<Vector>,
    max_innovation_squared: f64,
    #[serde(default)]
    allow_asynchronous_updates: bool,
    gnss: Option<TrackInput>,
    ku: Option<TrackInput>,
    velocity_aiding: Option<velocity::Input>,
}

impl Input {
    pub(super) fn has_local_tracks(&self) -> bool {
        self.gnss.is_some() || self.ku.is_some()
    }

    pub(super) fn has_velocity_tracks(&self) -> bool {
        self.velocity_aiding.is_some()
    }
}

struct Track {
    source: String,
    time_sync_source: String,
    uncertainty_source: String,
    arm: Option<LeverArm>,
    relative_clock_bound_ms: f64,
    geometrically_aligned: bool,
    data: BTreeMap<Time, TimedSolution>,
    off_grid: usize,
    bracketed: usize,
    outside_epoch_span: usize,
    shared_schedule: Option<Plan>,
}

impl Track {
    fn prepare(
        input: &TrackInput,
        imu_point: &str,
        samples: &[TimedImu<'_>],
        asynchronous: bool,
        shared: Option<(Plan, Option<&LeverArm>)>,
    ) -> Result<Self> {
        let arm = shared.map_or(input.lever_arm.as_ref(), |(_, arm)| arm);
        let geometrically_aligned = match arm {
            None => input.reference_point == imu_point,
            Some(arm) => {
                input.reference_point != imu_point
                    && arm.target_reference_point == input.reference_point
                    && !arm.source.trim().is_empty()
                    && norm(arm.imu_to_reference_frd_m).is_finite()
            }
        };
        let mut data = BTreeMap::new();
        let mut off_grid = 0;
        let mut bracketed = 0;
        let mut outside_epoch_span = 0;
        for solution in input.timed()? {
            let epoch = solution.epoch;
            match samples.binary_search_by_key(&epoch, |sample| Time::from(sample.epoch)) {
                Ok(i) if i > 0 => {
                    data.insert(epoch, solution);
                }
                Err(i) => {
                    off_grid += 1;
                    if i == 0 || i == samples.len() {
                        outside_epoch_span += 1;
                    } else if asynchronous {
                        data.insert(epoch, solution);
                        bracketed += 1;
                    }
                }
                Ok(_) => outside_epoch_span += 1,
            }
        }
        Ok(Self {
            source: input.source.clone(),
            time_sync_source: input.time_sync_source.clone(),
            uncertainty_source: input.uncertainty_source.clone(),
            arm: arm.cloned(),
            relative_clock_bound_ms: input.relative_clock_bound_ms,
            geometrically_aligned,
            data,
            off_grid,
            bracketed,
            outside_epoch_span,
            shared_schedule: shared.map(|(schedule, _)| schedule),
        })
    }

    fn timely_sample(
        &self,
        epoch: Time,
        span: &ImuInterval,
        deadline_ms: f64,
    ) -> Check<(&TimedSolution, Time)> {
        let sample = self.data.get(&epoch).ok_or("no_fix_at_exact_imu_epoch")?;
        let available = sample.available.ok_or("fix_availability_time_missing")?;
        admit_aiding_time(
            epoch,
            available,
            span,
            deadline_ms,
            self.relative_clock_bound_ms,
            self.shared_schedule,
        )?;
        Ok((sample, available))
    }

    fn fix(
        &self,
        epoch: Time,
        span: &ImuInterval,
        deadline_ms: f64,
        attitude: [f64; 4],
    ) -> Check<(Fix, ObservationSupport<'_>)> {
        let (sample, available) = self.timely_sample(epoch, span, deadline_ms)?;
        if sample.spatial_rank != Some(3) {
            return Err("fix_spatial_rank_below_three_or_missing");
        }
        if !self.geometrically_aligned {
            return Err("aiding_reference_point_alignment_missing");
        }
        let antenna = sample
            .position_ecef_m
            .filter(|&point| checked_ecef(point))
            .ok_or("fix_position_unavailable")?;
        let covariance = sample
            .covariance_ecef_m2
            .and_then(position_covariance)
            .ok_or("fix_covariance_unavailable_or_invalid")?;
        let lever_ecef = self
            .arm
            .as_ref()
            .map_or([0.0; 3], |arm| rotate(attitude, arm.imu_to_reference_frd_m));
        let position = sub(antenna, lever_ecef);
        if !checked_ecef(position) {
            return Err("lever_arm_projection_outside_model_support");
        }
        Ok((
            Fix {
                position,
                covariance,
                attitude_jacobian: error_state::skew(scale(lever_ecef, -1.0)),
                available,
            },
            sample.observation_support(),
        ))
    }
}

fn admit_aiding_time(
    epoch: Time,
    available: Time,
    span: &ImuInterval,
    deadline_ms: f64,
    clock_bound_ms: f64,
    shared_schedule: Option<Plan>,
) -> Check<()> {
    if let Some(plan) = shared_schedule {
        let window = plan.period(epoch).ok_or("fix_outside_shared_schedule")?;
        plan.admit_input(window, available, clock_bound_ms)?;
    }
    let end = Time::from(span.end);
    if available.since(end) * 1e-6 + clock_bound_ms > deadline_ms {
        return Err("fix_arrived_after_deadline");
    }
    if epoch != end {
        let nearest_ms = end.since(epoch).min(epoch.since(span.start.into())) * 1e-6;
        if nearest_ms < clock_bound_ms + span.clock_bound_ms {
            return Err("fix_time_uncertainty_crosses_imu_boundary");
        }
    }
    Ok(())
}

fn propagate(prior: &Covariance, dt: f64, power: Vector) -> Option<Covariance> {
    let mut next = propagate_covariance(prior, dt)?;
    for (i, power) in power.into_iter().enumerate() {
        let cross = power * dt * dt / 2.0;
        next[i][i] += power * dt.powi(3) / 3.0;
        next[i][i + 3] += cross;
        next[i + 3][i] += cross;
        next[i + 3][i + 3] += power * dt;
    }
    next.iter()
        .flatten()
        .all(|value| value.is_finite())
        .then_some(next)
}

#[derive(Clone)]
enum Filter {
    PositionVelocity {
        covariance: Covariance,
        power: Vector,
    },
    Inertial(error_state::Estimate),
}

impl Filter {
    fn pv_covariance(&self) -> Covariance {
        match self {
            Self::PositionVelocity { covariance, .. } => *covariance,
            Self::Inertial(model) => model.pv_covariance(),
        }
    }

    fn inertial(&self) -> Option<&error_state::Estimate> {
        match self {
            Self::PositionVelocity { .. } => None,
            Self::Inertial(model) => Some(model),
        }
    }

    fn innovation_covariance(&self, fix: Fix) -> Matrix3 {
        match self {
            Self::PositionVelocity { covariance, .. } => {
                matrix(|i, j| covariance[i][j] + fix.covariance[i][j])
            }
            Self::Inertial(model) => {
                model.innovation_covariance(fix.attitude_jacobian, fix.covariance)
            }
        }
    }

    fn condition(&self, state: &State, fix: Fix) -> Check<(State, Self)> {
        let innovation = sub(fix.position, state.position);
        match self {
            Self::PositionVelocity { covariance, power } => {
                let update = condition_on_position(covariance, innovation, fix.covariance)
                    .ok_or("position_update_unavailable")?;
                Self::apply_pv_update(state, update, *power)
                    .ok_or("position_update_outside_model_support")
            }
            Self::Inertial(model) => model
                .condition(state, innovation, fix.attitude_jacobian, fix.covariance)
                .map(|(state, model)| (state, Self::Inertial(model)))
                .ok_or("inertial_error_state_update_unavailable"),
        }
    }

    fn apply_pv_update(
        state: &State,
        update: PositionUpdate,
        power: Vector,
    ) -> Option<(State, Self)> {
        let mut state = state.clone();
        state.position = std::array::from_fn(|i| state.position[i] + update.delta[i]);
        state.velocity = std::array::from_fn(|i| state.velocity[i] + update.delta[i + 3]);
        (checked_ecef(state.position) && state.velocity.iter().all(|v| v.is_finite())).then_some((
            state,
            Self::PositionVelocity {
                covariance: update.covariance,
                power,
            },
        ))
    }

    fn condition_velocity(
        &self,
        state: &State,
        fix: &velocity::Fix<'_>,
        limit: f64,
    ) -> Check<(State, Self)> {
        let innovation = sub(fix.velocity, state.velocity);
        let covariance = match self {
            Self::PositionVelocity { covariance, .. } => {
                matrix(|i, j| covariance[i + 3][j + 3] + fix.covariance[i][j])
            }
            Self::Inertial(model) => model.velocity_innovation_covariance(fix.covariance),
        };
        let nis = distance_squared(innovation, covariance)
            .ok_or("velocity_innovation_covariance_invalid")?;
        if nis > limit {
            return Err("velocity_innovation_rejected");
        }
        match self {
            Self::PositionVelocity { covariance, power } => {
                condition_on_velocity(covariance, innovation, fix.covariance)
                    .and_then(|update| Self::apply_pv_update(state, update, *power))
            }
            Self::Inertial(model) => model
                .condition_velocity(state, innovation, fix.covariance)
                .map(|(state, model)| (state, Self::Inertial(model))),
        }
        .ok_or("velocity_update_unavailable")
    }
}

struct Arm {
    state: Option<State>,
    filter: Filter,
    last_applied: [Option<Time>; 2],
    latest_receipts: [Option<Time>; 2],
    input_count: [usize; 2],
    asynchronous_count: [usize; 2],
    applied_observation_ids: BTreeSet<String>,
    applied_rinex_observations: RinexObservationHistory,
    tracked_updates: [usize; 2],
    overlap_rejections: [usize; 2],
    last_velocity: [Option<Time>; 2],
    latest_velocity_receipts: [Option<Time>; 2],
    velocity_updates: [usize; 2],
    velocity_rejections: [BTreeMap<&'static str, usize>; 2],
    velocity_history_complete: bool,
}

struct Branch {
    row: Value,
    motion: Option<Vector>,
}

struct Window<'a> {
    span: &'a ImuInterval,
    gravity: &'a Gravity,
    tracks: &'a [Option<Track>; 2],
    velocity_tracks: &'a [Option<velocity::Track>; 2],
    velocity_limit: Option<f64>,
    position_epochs: BTreeSet<Time>,
    events: BTreeSet<Time>,
    deadline_ms: f64,
    limit: f64,
    publish: bool,
    detailed_report: bool,
    origin: Vector,
}

impl Window<'_> {
    fn propagate(
        &self,
        state: &State,
        filter: &Filter,
        from: Time,
        to: Time,
    ) -> Option<(State, Filter)> {
        let start = Time::from(self.span.start);
        let duration = to.since(from);
        let offsets = [from.since(start), to.since(start)];
        match filter {
            Filter::PositionVelocity { covariance, power } => self
                .span
                .predict(state, self.gravity, offsets, duration)
                .zip(propagate(covariance, duration * 1e-9, *power))
                .map(|(state, covariance)| {
                    (
                        state,
                        Filter::PositionVelocity {
                            covariance,
                            power: *power,
                        },
                    )
                }),
            Filter::Inertial(model) => model
                .predict(self.span, state, self.gravity, offsets, duration)
                .map(|(state, model)| (state, Filter::Inertial(model))),
        }
    }

    fn fixes(&self, epoch: Time, attitude: [f64; 4]) -> [Check<(Fix, ObservationSupport<'_>)>; 2] {
        std::array::from_fn(|i| {
            self.tracks[i].as_ref().ok_or("source_not_supplied")?.fix(
                epoch,
                self.span,
                self.deadline_ms,
                attitude,
            )
        })
    }
}

impl Arm {
    fn probe(filter: &Filter, state: &State, fix: Fix, limit: f64) -> Check<Fix> {
        let nis = distance_squared(
            sub(fix.position, state.position),
            filter.innovation_covariance(fix),
        )
        .ok_or("innovation_covariance_invalid")?;
        (nis <= limit).then_some(fix).ok_or("innovation_rejected")
    }

    fn reuses(&self, observations: ObservationSupport<'_>) -> bool {
        observations.ids.is_some_and(|ids| {
            ids.iter()
                .any(|id| self.applied_observation_ids.contains(id))
        }) || observations
            .rinex
            .is_some_and(|rinex| self.applied_rinex_observations.overlaps(rinex))
    }

    fn remember(&mut self, observations: ObservationSupport<'_>) {
        if let Some(ids) = observations.ids {
            self.applied_observation_ids.extend(ids.iter().cloned());
        }
        if let Some(rinex) = observations.rinex {
            self.applied_rinex_observations.include(rinex);
        }
    }

    fn aiding_epochs(&self) -> [Option<Time>; 2] {
        std::array::from_fn(|i| self.last_applied[i].max(self.last_velocity[i]))
    }

    fn velocity_update<'a>(
        &self,
        track: &'a velocity::Track,
        epoch: Time,
        window: &Window<'_>,
        predicted: (&State, &Filter),
    ) -> Check<(State, Filter, velocity::Fix<'a>)> {
        let fix = track.fix(epoch, window.span, window.deadline_ms)?;
        if !self.velocity_history_complete {
            return Err("position_or_initial_observation_lineage_unconfirmed");
        }
        if self.reuses(fix.support) {
            return Err("velocity_reuses_applied_observations");
        }
        let (state, filter) = predicted;
        let limit = window
            .velocity_limit
            .ok_or("velocity_aiding_not_configured")?;
        let (state, filter) = filter.condition_velocity(state, &fix, limit)?;
        Ok((state, filter, fix))
    }

    fn observation_reuse(&self) -> Value {
        let source = |index: usize| {
            json!({
                "applied_with_ids":self.tracked_updates[index],
                "applied_without_ids":self.input_count[index]-self.tracked_updates[index],
                "overlapping_fixes_rejected":self.overlap_rejections[index],
            })
        };
        json!({"gnss":source(0),"ku":source(1)})
    }

    fn unavailable() -> Branch {
        Branch {
            row: json!({"status":"unavailable","reason":"aided_propagation_unavailable",
                "position_source":null,"satellite_aiding_age":null,
                "displacement_ecef_m":null,"modeled_pv_covariance_ecef":null,
                "modeled_error_covariance":null,"modeled_imu_bias_frd":null}),
            motion: None,
        }
    }

    fn step(&mut self, kind: usize, window: &Window<'_>) -> Branch {
        let Some(mut state) = self.state.take() else {
            return Self::unavailable();
        };
        let mut cursor = Time::from(window.span.start);
        let end = Time::from(window.span.end);
        let mut used_mask = 0;
        let mut latest_fix: Option<Time> = None;
        let mut events = Vec::new();
        let mut velocity_events = Vec::new();
        let mut last_reason = if window.publish {
            "no_admissible_position_update"
        } else {
            "imu_input_arrived_after_deadline"
        };
        let mut last_gates: [_; 2] = std::array::from_fn(|i| {
            Some(if window.tracks[i].is_some() {
                "no_fix_at_exact_imu_epoch"
            } else {
                "source_not_supplied"
            })
        });
        if window.publish {
            for &epoch in &window.events {
                let has_position = window.position_epochs.contains(&epoch);
                let velocity_tracks =
                    window
                        .velocity_tracks
                        .iter()
                        .enumerate()
                        .filter_map(|(i, track)| {
                            track
                                .as_ref()
                                .filter(|track| (kind == i || kind == 2) && track.has_sample(epoch))
                                .map(|track| (i, track))
                        });
                let Some((at_event, prior)) = window.propagate(&state, &self.filter, cursor, epoch)
                else {
                    last_reason = "aided_event_propagation_unavailable";
                    if has_position {
                        events.push(
                            json!({"observation_epoch":epoch.json(),"reason":last_reason,
                            "sources":[],"available":null}),
                        );
                    }
                    for (i, _) in velocity_tracks {
                        *self.velocity_rejections[i].entry(last_reason).or_default() += 1;
                        velocity_events
                            .push(json!({"observation_epoch":epoch.json(),"source":SOURCES[i],
                            "reason":last_reason,"applied":false,"available":null}));
                    }
                    continue;
                };
                if has_position {
                    let fixes = window.fixes(epoch, at_event.attitude);
                    let eligible = std::array::from_fn(|i| {
                        let (fix, observations) = fixes[i]?;
                        // A position built from already applied observations can be
                        // correlated with the prior even if it has a new solve epoch.
                        if self.reuses(observations) {
                            self.overlap_rejections[i] += usize::from(kind == i || kind == 2);
                            return Err(OBSERVATION_REUSED);
                        }
                        if !observations.known() && self.last_velocity.iter().any(Option::is_some) {
                            return Err(
                                "position_observation_lineage_missing_after_velocity_aiding",
                            );
                        }
                        Self::probe(&prior, &at_event, fix, window.limit)
                    });
                    let (candidate, mask) = if kind < 2 {
                        (eligible[kind], 1 << kind)
                    } else {
                        match eligible {
                            [Ok(a), Ok(b)] => (
                                combine(
                                    a,
                                    b,
                                    window.limit,
                                    prior
                                        .inertial()
                                        .map(error_state::Estimate::attitude_covariance),
                                )
                                .and_then(|fix| Self::probe(&prior, &at_event, fix, window.limit)),
                                3,
                            ),
                            [Ok(fix), Err(_)] => (Ok(fix), 1),
                            [Err(_), Ok(fix)] => (Ok(fix), 2),
                            [Err(_), Err(_)] => (Err("no_admissible_position_update"), 0),
                        }
                    };
                    let update = candidate.and_then(|fix| {
                        let (state, filter) = prior.condition(&at_event, fix)?;
                        Ok((state, filter, fix.available))
                    });
                    let (sources, available, reason) = match update {
                        Ok((at_event, filter, available)) => {
                            // A rejected fix must not split the integration or change its covariance.
                            state = at_event;
                            self.filter = filter;
                            cursor = epoch;
                            used_mask |= mask;
                            latest_fix =
                                Some(latest_fix.map_or(available, |last| last.max(available)));
                            for i in 0..2 {
                                if mask & (1 << i) != 0 {
                                    self.last_applied[i] = Some(epoch);
                                    if let Ok((source, observations)) = fixes[i] {
                                        self.latest_receipts[i] = Some(
                                            self.latest_receipts[i]
                                                .map_or(source.available, |time| {
                                                    time.max(source.available)
                                                }),
                                        );
                                        self.remember(observations);
                                        self.tracked_updates[i] +=
                                            usize::from(observations.known());
                                        self.velocity_history_complete &= observations.known();
                                    }
                                    self.input_count[i] += 1;
                                    self.asynchronous_count[i] += usize::from(epoch != end);
                                }
                            }
                            (names(mask), Some(available), None)
                        }
                        Err(reason) => {
                            last_reason = reason;
                            (Vec::new(), None, Some(reason))
                        }
                    };
                    last_gates = eligible.map(|result| result.err());
                    events.push(json!({
                        "observation_epoch":epoch.json(),"sources":sources,
                        "reason":reason,"available":available.map(Time::json),
                        "source_gate_reasons":{"gnss":last_gates[0],"ku":last_gates[1]},
                    }));
                }
                for (i, track) in velocity_tracks {
                    let predicted = if cursor == epoch {
                        (&state, &self.filter)
                    } else {
                        (&at_event, &prior)
                    };
                    let (available, reason) =
                        match self.velocity_update(track, epoch, window, predicted) {
                            Ok((updated, filter, fix)) => {
                                state = updated;
                                self.filter = filter;
                                cursor = epoch;
                                self.remember(fix.support);
                                self.last_velocity[i] = Some(epoch);
                                self.latest_velocity_receipts[i] =
                                    self.latest_velocity_receipts[i].max(Some(fix.available));
                                self.velocity_updates[i] += 1;
                                used_mask |= 1 << i;
                                latest_fix = latest_fix.max(Some(fix.available));
                                (Some(fix.available), None)
                            }
                            Err(reason) => {
                                last_reason = reason;
                                *self.velocity_rejections[i].entry(reason).or_default() += 1;
                                (None, Some(reason))
                            }
                        };
                    if window.detailed_report {
                        velocity_events.push(json!({"observation_epoch":epoch.json(),"source":SOURCES[i],
                            "applied":reason.is_none(),"reason":reason,"available":available.map(Time::json)}));
                    }
                }
            }
        } else {
            events.extend(window.position_epochs.iter().map(|&epoch| json!({
                "observation_epoch":epoch.json(),"reason":last_reason,"sources":[],"available":null,
            })));
            for (i, track) in window.velocity_tracks.iter().enumerate() {
                if let Some(track) = track.as_ref().filter(|_| kind == i || kind == 2) {
                    for epoch in track.epochs(cursor, end) {
                        *self.velocity_rejections[i].entry(last_reason).or_default() += 1;
                        if window.detailed_report {
                            velocity_events
                                .push(json!({"observation_epoch":epoch.json(),"source":SOURCES[i],
                                "applied":false,"reason":last_reason,"available":null}));
                        }
                    }
                }
            }
        }
        let Some((state, filter)) = window.propagate(&state, &self.filter, cursor, end) else {
            return Self::unavailable();
        };
        self.filter = filter;
        let motion = window.publish.then(|| sub(state.position, window.origin));
        if !window.detailed_report {
            self.state = Some(state);
            return Branch {
                row: Value::Null,
                motion,
            };
        }
        let position_source = motion.map(|_| {
            if used_mask == 0 {
                "imu_propagation"
            } else {
                "imu_propagation_with_satellite_update"
            }
        });
        let satellite_aiding_age = motion.map(|_| {
            let age_ms = |epoch| end.since(epoch) * 1e-6;
            let epochs = self.aiding_epochs();
            let [gnss, ku] = epochs.map(|epoch| {
                epoch.map(|epoch| json!({"observation_epoch":epoch.json(),"age_ms":age_ms(epoch)}))
            });
            let latest = epochs.into_iter().flatten().max();
            json!({"latest_age_ms":latest.map(age_ms),"by_source":{"gnss":gnss,"ku":ku},
                "provenance":"derived",
                "reason":latest.is_none().then_some("no_satellite_observation_applied")})
        });
        let error_model = self.filter.inertial().filter(|_| motion.is_some());
        let bias_provenance = if self.aiding_epochs().iter().any(Option::is_some) {
            "fitted_nuisance"
        } else {
            "derived"
        };
        let mut row = json!({
            "status":if motion.is_some() {"available"} else {"unavailable"},
            "position_source":position_source,"satellite_aiding_age":satellite_aiding_age,
            "displacement_ecef_m":motion,"velocity_ecef_m_s":motion.map(|_| state.velocity),
            "modeled_pv_covariance_ecef":motion.map(|_| self.filter.pv_covariance()),
            "body_to_ecef_wxyz":error_model.map(|_| state.attitude),
            "modeled_error_covariance":error_model.map(|model| &model.covariance),
            "modeled_imu_bias_frd":error_model.map(|model| model.bias_report(bias_provenance)),
            "update_sources":names(used_mask),"update_reason":latest_fix.is_none().then_some(last_reason),
            "update_available_gps_ns":latest_fix.map(|time| time.ns.to_string()),
            "update_available":latest_fix.map(Time::json),
            "source_gate_reasons":{"gnss":last_gates[0],"ku":last_gates[1]},
            "update_events":events,
        });
        if window.velocity_limit.is_some() {
            row["velocity_update_events"] = Value::Array(velocity_events);
        }
        self.state = Some(state);
        Branch { row, motion }
    }
}

fn names(mask: usize) -> Vec<&'static str> {
    SOURCES
        .into_iter()
        .enumerate()
        .filter_map(|(i, name)| (mask & (1 << i) != 0).then_some(name))
        .collect()
}

pub(super) struct Comparison<'a> {
    pub(super) displacement: Vector,
    pub(super) lever: Option<&'a LeverArm>,
    pub(super) baseline_error: f64,
}

pub(super) struct Trial {
    origin: Vector,
    initial_attitude: [f64; 4],
    covariance_model: &'static str,
    covariance_model_source: String,
    limit: f64,
    asynchronous: bool,
    tracks: [Option<Track>; 2],
    velocity_tracks: [Option<velocity::Track>; 2],
    velocity_limit: Option<f64>,
    arms: [Arm; 3],
    initial_observation_count: Option<usize>,
    initial_rinex_observations_supplied: bool,
    errors: Vec<[f64; 4]>,
    covariance_audit: consistency::Audit,
}

impl Trial {
    pub(super) fn new(
        input: Input,
        (seed, initial_observations, seed_independent): (&State, ObservationSupport<'_>, bool),
        imu_point: &str,
        epochs: &[TimedImu<'_>],
        independent: Option<&PositionInput>,
        inertial: Option<(&error_state::Input, &error_state::Estimate)>,
        shared: Option<(SharedTracks<'_>, Option<&LeverArm>)>,
    ) -> Result<Self> {
        let Input {
            covariance_model_source,
            initial_position_sigma_ecef_m: p,
            initial_velocity_sigma_ecef_m_s: v,
            acceleration_noise_power_ecef_m2_s3: power,
            max_innovation_squared: limit,
            allow_asynchronous_updates: asynchronous,
            gnss,
            ku,
            velocity_aiding,
        } = input;
        if !limit.is_finite()
            || limit <= 0.0
            || (gnss.is_none() && ku.is_none() && shared.is_none() && velocity_aiding.is_none())
        {
            return Err(invalid(
                "aiding requires an innovation limit and at least one satellite source",
            ));
        }
        let (filter, covariance_model, covariance_model_source) = if let Some((input, model)) =
            inertial
        {
            (
                Filter::Inertial(model.clone()),
                error_state::MODEL,
                input.source.clone(),
            )
        } else {
            let (Some(p), Some(v), Some(power), Some(source)) =
                (p, v, power, covariance_model_source)
            else {
                return Err(invalid(
                    "aiding requires initial uncertainties, process noise and their source",
                ));
            };
            let sigmas = [p[0], p[1], p[2], v[0], v[1], v[2]];
            let covariance = diagonal_covariance(sigmas)
                .filter(|covariance| covariance.iter().enumerate().all(|(i, row)| row[i] > 0.0))
                .ok_or_else(|| {
                    invalid("aiding requires positive initial position and velocity uncertainty")
                })?;
            if source.trim().is_empty()
                || !power.iter().all(|&value| value.is_finite() && value > 0.0)
            {
                return Err(invalid(
                    "aiding requires positive acceleration noise densities and their source",
                ));
            }
            (
                Filter::PositionVelocity { covariance, power },
                "six_state_ecef_position_velocity_white_acceleration",
                source,
            )
        };
        let tracks = shared.map_or([gnss.as_ref(), ku.as_ref()], |(sources, _)| {
            sources.tracks.map(Some)
        });
        let prepare = |track: Option<&TrackInput>| {
            track
                .map(|track| {
                    Track::prepare(
                        track,
                        imu_point,
                        epochs,
                        asynchronous,
                        shared.map(|(sources, lever)| (sources.plan, lever)),
                    )
                })
                .transpose()
        };
        let (velocity_limit, velocity_tracks) = if let Some(velocity) = velocity_aiding {
            let limit = velocity.max_innovation_squared;
            if !limit.is_finite()
                || limit <= 0.0
                || (velocity.gnss.is_none() && velocity.ku.is_none())
            {
                return Err(invalid(
                    "velocity aiding requires a positive innovation limit and at least one source",
                ));
            }
            let prepare = |track: Option<velocity::TrackInput>| {
                track
                    .map(|track| {
                        velocity::Track::prepare(
                            track,
                            imu_point,
                            epochs,
                            asynchronous,
                            shared.map(|(sources, _)| sources.plan),
                        )
                    })
                    .transpose()
            };
            (
                Some(limit),
                [prepare(velocity.gnss)?, prepare(velocity.ku)?],
            )
        } else {
            (None, [None, None])
        };
        let mut initial_rinex_history = RinexObservationHistory::default();
        if let Some(rinex) = initial_observations.rinex {
            initial_rinex_history.include(rinex);
        }
        Ok(Self {
            origin: seed.position,
            initial_attitude: seed.attitude,
            covariance_model,
            covariance_model_source,
            limit,
            asynchronous,
            tracks: [prepare(tracks[0])?, prepare(tracks[1])?],
            velocity_tracks,
            velocity_limit,
            arms: std::array::from_fn(|_| Arm {
                state: Some(seed.clone()),
                filter: filter.clone(),
                last_applied: [None; 2],
                latest_receipts: [None; 2],
                input_count: [0; 2],
                asynchronous_count: [0; 2],
                applied_observation_ids: initial_observations
                    .ids
                    .unwrap_or_default()
                    .iter()
                    .cloned()
                    .collect(),
                applied_rinex_observations: initial_rinex_history.clone(),
                tracked_updates: [0; 2],
                overlap_rejections: [0; 2],
                last_velocity: [None; 2],
                latest_velocity_receipts: [None; 2],
                velocity_updates: [0; 2],
                velocity_rejections: std::array::from_fn(|_| BTreeMap::new()),
                velocity_history_complete: initial_observations.known() || seed_independent,
            }),
            initial_observation_count: initial_observations.ids.map(<[_]>::len),
            initial_rinex_observations_supplied: initial_observations.rinex.is_some(),
            errors: Vec::new(),
            covariance_audit: consistency::Audit::new(independent, imu_point)?,
        })
    }

    pub(super) fn reinitialize(
        &mut self,
        seed: &State,
        error: &error_state::Estimate,
        observations: ObservationSupport<'_>,
        seed_independent: bool,
    ) {
        self.origin = seed.position;
        self.initial_attitude = seed.attitude;
        let mut rinex_history = RinexObservationHistory::default();
        if let Some(rinex) = observations.rinex {
            rinex_history.include(rinex);
        }
        for arm in &mut self.arms {
            arm.state = Some(seed.clone());
            arm.filter = Filter::Inertial(error.clone());
            arm.last_applied = [None; 2];
            arm.latest_receipts = [None; 2];
            arm.last_velocity = [None; 2];
            arm.latest_velocity_receipts = [None; 2];
            arm.velocity_history_complete = observations.known() || seed_independent;
            arm.applied_observation_ids = observations
                .ids
                .unwrap_or_default()
                .iter()
                .cloned()
                .collect();
            arm.applied_rinex_observations = rinex_history.clone();
        }
    }

    pub(super) fn comparison_endpoint(
        &self,
        span: &ImuInterval,
        readiness: [(Time, f64); 2],
        lever: Option<&LeverArm>,
    ) -> Option<ComparisonEndpoint> {
        let arm = &self.arms[2];
        let state = arm.state.as_ref()?;
        let lever_ecef = lever.map_or([0.0; 3], |lever| {
            rotate(state.attitude, lever.imu_to_reference_frd_m)
        });
        let point = add(state.position, lever_ecef);
        let covariance = arm
            .filter
            .inertial()?
            .position_at_antenna_covariance(lever_ecef)?;
        let source_clock = |i: usize| {
            self.tracks[i]
                .as_ref()
                .map(|track| track.relative_clock_bound_ms)
        };
        let received = |i: usize| {
            let position = arm.latest_receipts[i].zip(source_clock(i));
            let velocity = arm.latest_velocity_receipts[i].zip(
                self.velocity_tracks[i]
                    .as_ref()
                    .map(|track| track.clock_bound_ms),
            );
            match (position, velocity) {
                (Some((a, u)), Some((b, v))) => Some((a.max(b), u.max(v))),
                (position, velocity) => position.or(velocity),
            }
        };
        let aiding_epochs = arm.aiding_epochs();
        checked_ecef(point).then_some(ComparisonEndpoint {
            epoch: span.end.into(),
            estimate_clock_bound_ms: span.clock_bound_ms,
            point,
            covariance,
            latest_satellite_epochs: aiding_epochs,
            input_receipts: [
                Some(readiness[0]),
                Some(readiness[1]),
                received(0),
                received(1),
            ],
            updated_with_satellite: aiding_epochs
                .iter()
                .flatten()
                .any(|&t| t > Time::from(span.start)),
        })
    }

    pub(super) fn step(
        &mut self,
        span: &ImuInterval,
        gravity: &Gravity,
        deadline_ms: f64,
        publish: bool,
        comparison: Option<Comparison<'_>>,
        detailed_report: bool,
        pacing: (&mut Option<&mut dyn PacedReplayObserver>, [(Time, f64); 2]),
    ) -> Result<Value> {
        let position_epochs: BTreeSet<_> = self
            .tracks
            .iter()
            .flatten()
            .flat_map(|track| {
                track
                    .data
                    .range((
                        Excluded(Time::from(span.start)),
                        Included(Time::from(span.end)),
                    ))
                    .map(|(&epoch, _)| epoch)
            })
            .collect();
        let mut events = position_epochs.clone();
        events.extend(
            self.velocity_tracks
                .iter()
                .flatten()
                .flat_map(|track| track.epochs(span.start.into(), span.end.into())),
        );
        let window = Window {
            span,
            gravity,
            tracks: &self.tracks,
            velocity_tracks: &self.velocity_tracks,
            velocity_limit: self.velocity_limit,
            position_epochs,
            events,
            deadline_ms,
            limit: self.limit,
            publish,
            detailed_report,
            origin: self.origin,
        };
        if let (Some(observer), readiness) = pacing {
            let mut receipts = Vec::from(readiness);
            if publish {
                for &epoch in &window.events {
                    for track in self.tracks.iter().flatten() {
                        if let Ok((_, time)) = track.timely_sample(epoch, span, deadline_ms) {
                            receipts.push((time, track.relative_clock_bound_ms));
                        }
                    }
                    for track in self.velocity_tracks.iter().flatten() {
                        if let Ok(fix) = track.fix(epoch, span, deadline_ms) {
                            receipts.push((fix.available, track.clock_bound_ms));
                        }
                    }
                }
            }
            observer.wait_for_inputs(span.end.into(), &receipts)?;
        }
        if !detailed_report {
            self.arms[2].step(2, &window);
            return Ok(Value::Null);
        }
        let branches: [Branch; 3] = std::array::from_fn(|i| self.arms[i].step(i, &window));
        let audit = self.covariance_audit.observe(
            [span.start, span.end],
            std::array::from_fn(|i| {
                let arm = &self.arms[i];
                let state = arm
                    .state
                    .as_ref()
                    .ok_or("aided_endpoint_propagation_unavailable")?;
                if branches[i].motion.is_none() {
                    return Err("aided_endpoint_not_available_by_deadline");
                }
                let aiding_epochs = arm.aiding_epochs();
                let has_required_aiding = if i < 2 {
                    aiding_epochs[i].is_some()
                } else {
                    aiding_epochs.iter().all(Option::is_some)
                };
                if !has_required_aiding {
                    return Err("required_aiding_has_not_contributed");
                }
                let pv = arm.filter.pv_covariance();
                let position_covariance = matrix(|row, column| pv[row][column]);
                Ok((state.position, position_covariance))
            }),
        );
        let errors = comparison.and_then(|comparison| {
            let [a, b, c] = std::array::from_fn(|i| {
                let attitude = self.arms[i].state.as_ref()?.attitude;
                let lever_delta = comparison.lever.map_or([0.0; 3], |lever| {
                    lever.displacement(self.initial_attitude, attitude)
                });
                let error = norm(sub(
                    add(branches[i].motion?, lever_delta),
                    comparison.displacement,
                ));
                error.is_finite().then_some(error)
            });
            let both_seen = self.arms[0].aiding_epochs()[0].is_some()
                && self.arms[1].aiding_epochs()[1].is_some()
                && self.arms[2].aiding_epochs().iter().all(Option::is_some);
            if !both_seen {
                return None;
            }
            Some([comparison.baseline_error, a?, b?, c?])
        });
        self.errors.extend(errors);
        Ok(json!({
            "imu_gnss":branches[0].row,"imu_ku":branches[1].row,"imu_gnss_ku":branches[2].row,
            "common_displacement_errors_m":errors,
            "covariance_consistency":audit,
        }))
    }

    pub(super) fn summary(self, detailed_report: bool) -> Value {
        let count = self.errors.len();
        let p95 = |arm: usize| {
            let mut values: Vec<_> = self.errors.iter().map(|sample| sample[arm]).collect();
            values.sort_by(f64::total_cmp);
            (95 * count)
                .div_ceil(100)
                .checked_sub(1)
                .and_then(|i| values.get(i).copied())
        };
        let tracks: [_; 2] = std::array::from_fn(|i| {
            self.tracks[i].as_ref().map(|track| json!({
            "source":track.source,"time_sync_source":track.time_sync_source,
            "uncertainty_source":track.uncertainty_source,"off_grid_solutions":track.off_grid,
            "asynchronous_bracketed_solutions":track.bracketed,
            "outside_imu_epoch_span_solutions":track.outside_epoch_span,
            "lever_arm_source":track.arm.as_ref().map(|arm| &arm.source),
            "aligned_to_imu_reference_point":track.geometrically_aligned,
        }))
        });
        let applied: BTreeMap<_, _> = BRANCHES
            .into_iter()
            .zip(
                self.arms
                    .iter()
                    .map(|arm| json!({"gnss":arm.input_count[0],"ku":arm.input_count[1]})),
            )
            .collect();
        let asynchronous_applied: BTreeMap<_, _> = BRANCHES
            .into_iter()
            .zip(self.arms.iter().map(
                |arm| json!({"gnss":arm.asynchronous_count[0],"ku":arm.asynchronous_count[1]}),
            ))
            .collect();
        let observation_reuse: BTreeMap<_, _> = BRANCHES
            .into_iter()
            .zip(self.arms.iter().map(Arm::observation_reuse))
            .collect();
        let baseline = p95(0);
        let gnss = p95(1);
        let ku = p95(2);
        let joint = p95(3);
        let mut report = json!({
            "diagnostic":true,"provenance":"derived",
            "covariance_model":self.covariance_model,
            "covariance_model_source":self.covariance_model_source,
            "same_epoch_combination":"equal_weight_covariance_intersection",
            "asynchronous_updates_enabled":self.asynchronous,
            "covariance_order":["x","y","z","vx","vy","vz"],
            "gnss":tracks[0],"ku":tracks[1],"applied_updates":applied,
            "asynchronous_applied_updates":asynchronous_applied,
            "observation_reuse":{"policy":"reject_position_if_any_id_used_by_prior",
                "provenance":"derived","initial_observation_count":self.initial_observation_count,
                "initial_rinex_observations_supplied":self.initial_rinex_observations_supplied,
                "branches":observation_reuse},
            "common_reference_endpoints":count,
            "comparison_status":if count > 0 {"available"} else {"unavailable"},
            "comparison_reason":(count == 0).then_some("no common reference endpoints with qualified updates from both sources"),
            "common_displacement_p95_m":{"imu":baseline,"imu_gnss":gnss,"imu_ku":ku,"imu_gnss_ku":joint},
            "joint_minus_imu_p95_m":baseline.zip(joint).map(|(baseline,joint)| joint-baseline),
            "joint_minus_imu_gnss_p95_m":gnss.zip(joint).map(|(gnss,joint)| joint-gnss),
            "joint_minus_imu_ku_p95_m":ku.zip(joint).map(|(ku,joint)| joint-ku),
            "covariance_consistency":self.covariance_audit.report(),
        });
        if let Some(limit) = self.velocity_limit {
            let branches: BTreeMap<_, _> = BRANCHES.into_iter().zip(&self.arms).enumerate()
                .filter(|(index, _)| detailed_report || *index == 2)
                .map(|(_, (name, arm))| {
                    let source = |i| {
                        json!({"applied":arm.velocity_updates[i],"rejections":arm.velocity_rejections[i]})
                    };
                    (name, json!({"gnss":source(0),"ku":source(1)}))
                }).collect();
            report["velocity_aiding"] = json!({
                "provenance":"derived","diagnostic":true,"max_innovation_squared":limit,
                "gnss":self.velocity_tracks[0].as_ref().map(velocity::Track::summary),
                "ku":self.velocity_tracks[1].as_ref().map(velocity::Track::summary),
                "branches":branches,
            });
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covariance_intersection_rejects_disagreement_even_with_unknown_cross_correlation() {
        let a = Fix {
            position: [6_378_137.0, 10.0, 0.0],
            covariance: [[0.1, 0.0, 0.0], [0.0, 0.1, 0.0], [0.0, 0.0, 0.1]],
            attitude_jacobian: [[0.0; 3]; 3],
            available: 2.into(),
        };
        let b = Fix {
            position: [6_378_137.0, -10.0, 0.0],
            available: 3.into(),
            ..a
        };
        assert_eq!(
            combine(a, b, 16.0, None).err(),
            Some("gnss_ku_disagreement")
        );
        let b = Fix {
            position: [6_378_137.0, 9.9, 0.0],
            ..b
        };
        let joint = combine(a, b, 16.0, None).unwrap();
        assert!((joint.position[1] - 9.95).abs() < 1e-12);
        assert!((joint.covariance[1][1] - a.covariance[1][1]).abs() < 1e-12);
        assert_eq!(joint.available, 3.into());
    }
}
