//! Standalone GNSS, Ku, and position-level joint replay on a declared schedule.

use super::{
    dynamic_comparison, inertial_replay, invalid, json,
    position_tracks::{combine, Check, Fix, GpsStamp, Matrix3, Time, TimedSolution, TrackInput},
    Deserialize, PositionInput, Result, Value,
};
use crate::{
    navigation::{
        inertial::position_covariance,
        paced::reference::{quantiles, score_fixes, Bands, Limits, Score, AXES},
    },
    simulation::{checked_ecef, numerics::Vector, rtk_reference},
};
use std::collections::BTreeMap;

const NAMES: [&str; 3] = ["gnss", "ku", "gnss_ku"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    schedule: Schedule,
    reference_point: String,
    coordinate_alignment_source: String,
    max_difference_squared: f64,
    motion_bound: Option<MotionBound>,
    gnss: Option<TrackInput>,
    ku: Option<TrackInput>,
    reference: Option<ReferenceInput>,
    pub(super) inertial_comparison: Option<super::dynamic_comparison::Input>,
}

impl Input {
    pub(super) fn shared_tracks(&self) -> Result<Check<SharedTracks<'_>>> {
        let [Some(gnss), Some(ku)] = [self.gnss.as_ref(), self.ku.as_ref()] else {
            return Ok(Err("both_satellite_tracks_required"));
        };
        if [gnss, ku]
            .into_iter()
            .any(|track| track.reference_point != self.reference_point || track.lever_arm.is_some())
        {
            return Ok(Err("satellite_tracks_require_alignment_to_common_point"));
        }
        Ok(Ok(SharedTracks {
            tracks: [gnss, ku],
            plan: self.schedule.plan()?,
            reference_point: &self.reference_point,
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct SharedTracks<'a> {
    pub(super) tracks: [&'a TrackInput; 2],
    pub(super) plan: Plan,
    pub(super) reference_point: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schedule {
    source: String,
    first_utc: Option<String>,
    first_epoch_gps: Option<GpsStamp>,
    period_ns: u64,
    period_count: u32,
    deadline_after_window_ms: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    first: Time,
    end: Time,
    pub(super) period_ns: u64,
    pub(super) count: u32,
    pub(super) wait_ms: f64,
}

impl Schedule {
    fn plan(&self) -> Result<Plan> {
        let first = Time::read(self.first_utc.as_deref(), self.first_epoch_gps.as_ref())?
            .ok_or_else(|| invalid("satellite replay requires the first planned epoch"))?;
        let end = self
            .period_ns
            .checked_mul(u64::from(self.period_count))
            .and_then(|duration| first.checked_add_ns(duration))
            .filter(|&end| end > first);
        if self.source.trim().is_empty()
            || !self.deadline_after_window_ms.is_finite()
            || self.deadline_after_window_ms < 0.0
        {
            return Err(invalid(
                "invalid satellite replay schedule source or deadline",
            ));
        }
        Ok(Plan {
            first,
            end: end.ok_or_else(|| invalid("invalid satellite replay schedule duration"))?,
            period_ns: self.period_ns,
            count: self.period_count,
            wait_ms: self.deadline_after_window_ms,
        })
    }
}

impl Plan {
    pub(super) fn period(&self, time: Time) -> Option<u32> {
        (time < self.end).then_some(())?;
        u32::try_from(time.elapsed_whole_ns(self.first)? / self.period_ns).ok()
    }

    pub(super) fn begin(&self, period: u32) -> Time {
        // Each indexed window lies inside the checked schedule duration.
        self.first
            .checked_add_ns(u64::from(period) * self.period_ns)
            .unwrap()
    }

    pub(super) fn close(&self, period: u32) -> Time {
        self.begin(period + 1)
    }

    pub(super) fn admit_input(
        &self,
        period: u32,
        available: Time,
        clock_bound_ms: f64,
    ) -> Check<()> {
        let age_ms = available.since(self.close(period)) * 1e-6;
        if age_ms - clock_bound_ms > self.wait_ms {
            Err("solution_arrived_after_deadline")
        } else if age_ms + clock_bound_ms > self.wait_ms {
            Err("solution_deadline_uncertain")
        } else {
            Ok(())
        }
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MotionBound {
    source: String,
    pub(super) max_skew_ms: f64,
    pub(super) speed_upper_m_s: f64,
}

impl MotionBound {
    pub(super) fn valid(&self) -> bool {
        !self.source.trim().is_empty()
            && self.max_skew_ms.is_finite()
            && self.max_skew_ms >= 0.0
            && (0.0..crate::doppler::SPEED_OF_LIGHT_M_S).contains(&self.speed_upper_m_s)
            && (self.speed_upper_m_s * self.max_skew_ms * 1e-3)
                .powi(2)
                .is_finite()
    }

    fn allowance(&self, target: Time, fix: Position) -> f64 {
        self.speed_upper_m_s * (target.since(fix.epoch) * 1e-9 + fix.clock_bound_ms * 1e-3)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceInput {
    source: Option<String>,
    reference_point: String,
    alignment_source: String,
    independent_of_solutions: bool,
    rtk_text: Option<String>,
    limits: Limits,
}

pub(super) struct Reference {
    source: String,
    alignment_source: String,
    rtk_sha256: Option<String>,
    nonfixed_rows: Option<usize>,
    conflicting_quality_epochs: Option<usize>,
    limits: Limits,
    samples: BTreeMap<Time, Option<Vector>>,
}

impl Reference {
    fn prepare(
        input: ReferenceInput,
        point: &str,
        fallback: Option<&PositionInput>,
    ) -> Result<Check<Self>> {
        if input.alignment_source.trim().is_empty() || !input.limits.valid() {
            return Err(invalid(
                "invalid satellite reference alignment source or bounds",
            ));
        }
        if input.reference_point != point {
            return Ok(Err("reference_point_mismatch"));
        }
        if !input.independent_of_solutions {
            return Ok(Err("reference_independence_not_declared"));
        }
        let (samples, source, rtk_sha256, nonfixed_rows, conflicting_quality_epochs) =
            if let Some(text) = &input.rtk_text {
                let source = input
                    .source
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| invalid("satellite RTK reference requires a source"))?;
                let track = rtk_reference::read(text).map_err(invalid)?;
                let samples = track
                    .samples()
                    .map(|(epoch, position)| {
                        let time = Time::from_rtk(epoch).ok_or_else(|| {
                            invalid("satellite RTK time is outside supported GPS nanoseconds")
                        })?;
                        Ok((time, position))
                    })
                    .collect::<Result<_>>()?;
                (
                    samples,
                    source,
                    crate::bits::sha256_hex(text.as_bytes()),
                    Some(track.nonfixed_rows),
                    Some(track.conflicting_quality_epochs),
                )
            } else {
                let Some(reference) = fallback else {
                    return Ok(Err("independent_position_track_missing"));
                };
                if reference.reference_point.as_deref() != Some(point) {
                    return Ok(Err("reference_point_mismatch"));
                }
                let fixes = reference
                    .samples
                    .iter()
                    .map(|sample| {
                        let time = Time::read(Some(&sample.utc), None)?.unwrap();
                        Ok((time, Some(sample.position_ecef_m)))
                    })
                    .collect::<Result<_>>()?;
                (fixes, reference.source.clone(), None, None, None)
            };
        Ok(Ok(Self {
            samples,
            source,
            alignment_source: input.alignment_source,
            limits: input.limits,
            rtk_sha256,
            nonfixed_rows,
            conflicting_quality_epochs,
        }))
    }

    pub(super) fn score(&self, epoch: Time, position: Vector) -> Check<Score> {
        score_fixes(
            position,
            epoch,
            rtk_reference::surrounding_fixes(&self.samples, epoch)?,
            &self.limits,
            |a, b| a.since(b).abs() * 1e-6,
            Time::json,
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct Position {
    pub(super) epoch: Time,
    completed: Option<Time>,
    ready: Time,
    pub(super) point: Vector,
    covariance: Matrix3,
    pub(super) clock_bound_ms: f64,
    spatial_condition_number: Option<f64>,
}

#[derive(Default)]
struct TrackWindow {
    candidates: Vec<Position>,
    rejected_reasons: BTreeMap<&'static str, usize>,
    last_record: Option<TimedSolution>,
    last_rejection: Option<&'static str>,
}

impl TrackWindow {
    fn add(
        &mut self,
        record: TimedSolution,
        track: &TrackInput,
        point: &str,
        plan: Plan,
        period: u32,
    ) {
        let qualify = || {
            if track.reference_point != point {
                return Err("position_reference_point_mismatch");
            }
            if track.lever_arm.is_some() {
                return Err("position_lever_arm_requires_pre_alignment");
            }
            if record.spatial_rank != Some(3) {
                return Err("spatial_rank_below_three_or_missing");
            }
            let point = record
                .position_ecef_m
                .filter(|&pos| checked_ecef(pos))
                .ok_or("position_unavailable_or_invalid")?;
            let covariance = record
                .covariance_ecef_m2
                .and_then(position_covariance)
                .ok_or("position_covariance_missing_or_invalid")?;
            let ready = record.available.ok_or("solution_receipt_time_missing")?;
            let bound = track.relative_clock_bound_ms;
            plan.admit_input(period, ready, bound)?;
            Ok(Position {
                epoch: record.epoch,
                completed: record.completed,
                ready,
                point,
                clock_bound_ms: bound,
                covariance,
                spatial_condition_number: record.spatial_condition_number,
            })
        };
        match qualify() {
            Ok(position) => self.candidates.push(position),
            Err(reason) => {
                self.last_rejection = Some(reason);
                *self.rejected_reasons.entry(reason).or_default() += 1;
            }
        }
        self.last_record = Some(record);
    }

    fn latest(&self) -> Check<Position> {
        self.candidates
            .last()
            .copied()
            .ok_or(self.last_rejection.unwrap_or("no_solution_in_window"))
    }
}

struct Joint {
    position: Position,
    source_positions: [Position; 2],
    allowance_m: [f64; 2],
    skew_ms: f64,
}

fn jointly_admissible(
    tracks: &[TrackWindow; 2],
    motion: Option<&MotionBound>,
) -> Check<[Position; 2]> {
    let [mut gnss, mut ku] = tracks
        .each_ref()
        .map(|track| track.candidates.iter().rev().peekable());
    if gnss.peek().is_none() || ku.peek().is_none() {
        return Err("both_satellite_fixes_required");
    }
    while let (Some(&a), Some(&b)) = (gnss.peek().copied(), ku.peek().copied()) {
        let skew = a.epoch.since(b.epoch).abs() * 1e-6;
        if motion.map_or(a.epoch == b.epoch, |motion| {
            skew + a.clock_bound_ms + b.clock_bound_ms <= motion.max_skew_ms
        }) {
            return Ok([a, b]);
        }
        // The newer candidate cannot match a still older epoch on the other link.
        if a.epoch > b.epoch {
            gnss.next();
        } else {
            ku.next();
        }
    }
    Err("no_time_compatible_satellite_pair")
}

fn joint(tracks: &[TrackWindow; 2], limit: f64, motion: Option<&MotionBound>) -> Check<Joint> {
    let [a, b] = jointly_admissible(tracks, motion)?;
    let epoch = a.epoch.max(b.epoch);
    let allowance_m = [a, b].map(|fix| motion.map_or(0.0, |motion| motion.allowance(epoch, fix)));
    let as_fix = |fix: Position, allowance: f64| -> Check<Fix> {
        let mut covariance = fix.covariance;
        if allowance > 0.0 {
            // For any direction, (e + d)^2 <= 2e^2 + 2d^2. This bounds the
            // second moment at the joint epoch without assuming independent motion and error.
            for (axis, row) in covariance.iter_mut().enumerate() {
                row[axis] += allowance.powi(2);
                row.iter_mut().for_each(|value| *value *= 2.0);
            }
        }
        let covariance =
            position_covariance(covariance).ok_or("motion_adjusted_covariance_invalid")?;
        Ok(Fix {
            position: fix.point,
            covariance,
            attitude_jacobian: [[0.0; 3]; 3],
            available: fix.ready,
        })
    };
    let fused = combine(
        as_fix(a, allowance_m[0])?,
        as_fix(b, allowance_m[1])?,
        limit,
        None,
    )?;
    Ok(Joint {
        position: Position {
            epoch,
            completed: None,
            ready: fused.available,
            point: fused.position,
            covariance: fused.covariance,
            clock_bound_ms: a.clock_bound_ms.max(b.clock_bound_ms),
            spatial_condition_number: None,
        },
        source_positions: [a, b],
        allowance_m,
        skew_ms: a.epoch.since(b.epoch).abs() * 1e-6,
    })
}

#[derive(Default)]
pub(super) struct Totals {
    fixes: u32,
    next_gap: u32,
    longest_gap: u32,
    bands: Vec<Bands>,
}

impl Totals {
    pub(super) fn add(&mut self, period: u32, admitted: bool, score: Option<Bands>) {
        if admitted {
            self.fixes += 1;
            self.longest_gap = self.longest_gap.max(period - self.next_gap);
            self.next_gap = period + 1;
        }
        self.bands.extend(score);
    }

    pub(super) fn summary(&self, count: u32, period_ns: u64) -> Value {
        let longest = self.longest_gap.max(count - self.next_gap);
        json!({
            "admitted_fixes":self.fixes,"admitted_fraction":f64::from(self.fixes) / f64::from(count),
            "scored_fixes":self.bands.len(),"longest_run_without_admitted_fix_windows":longest,
            "longest_run_without_admitted_fix_ms":f64::from(longest) * period_ns as f64 * 1e-6,
            "position_error_bands":quantiles(self.bands.iter().copied()),
        })
    }
}

fn result(
    fix: Check<Position>,
    score: &Check<Score>,
    last_record: Option<&TimedSolution>,
    joint: Option<&Joint>,
) -> Value {
    let point = fix.ok();
    let covariance = point.map(|fix| fix.covariance);
    let (rank, condition, epoch, completion, ready) = if let Some(fix) = point {
        (
            Some(3),
            fix.spatial_condition_number,
            Some(fix.epoch),
            fix.completed,
            Some(fix.ready),
        )
    } else if let Some(sample) = last_record {
        (
            sample.spatial_rank,
            sample.spatial_condition_number,
            Some(sample.epoch),
            sample.completed,
            sample.available,
        )
    } else {
        (None, None, None, None, None)
    };
    let reason = fix.err();
    let status = match (reason, rank) {
        (None, _) => "available",
        (Some("spatial_rank_below_three_or_missing"), Some(0..=2)) => "underdetermined",
        _ => "unavailable",
    };
    let score_reason = score.as_ref().err();
    let evidence = score.as_ref().ok().map(|score| json!({
        "position_error_bands_m":score.bands,"reference_samples":score.references,"enu_origin_epoch":score.enu_origin,
    }));
    let uncertainty = covariance.map(|covariance| {
        let axes_m = std::array::from_fn::<_, 3, _>(|i| covariance[i][i].sqrt());
        let kind = if joint.is_some_and(|joint| joint.allowance_m.iter().any(|&bound| bound > 0.0))
        {
            "conditional_second_moment_bound"
        } else {
            "position_covariance"
        };
        json!({"kind":kind,"matrix_ecef_m2":covariance,"axis_order":["x","y","z"],"axes_m":axes_m})
    });
    json!({
        "status":status,"reason":reason,"rank":rank,"spatial_condition_number":condition,
        "identifiable_2d":point.is_some(),
        "missing_inputs":reason.into_iter().collect::<Vec<_>>(),
        "position_ecef_m":point.map(|fix| fix.point),"uncertainty":uncertainty,
        "observation_epoch":epoch.map(Time::json),"solver_completed_epoch":completion.map(Time::json),
        "inputs_ready_epoch":ready.map(Time::json),
        "hardware_publication":null,
        "provenance":if point.is_some() {"derived"} else {"unavailable"},
        "position_origin":point.map(|_| if joint.is_some() {"covariance_intersection"} else {"supplied_position_solution"}),
        "joint_inputs":joint.map(|joint| json!({
            "gnss_observation_epoch":joint.source_positions[0].epoch.json(),
            "ku_observation_epoch":joint.source_positions[1].epoch.json(),
            "gnss_inputs_ready_epoch":joint.source_positions[0].ready.json(),
            "ku_inputs_ready_epoch":joint.source_positions[1].ready.json(),
            "nominal_epoch_skew_ms":joint.skew_ms,"source_motion_allowance_m":joint.allowance_m,
        })),
        "reference_score":evidence,"reference_reason":score_reason,
    })
}

pub(super) fn p95_gain(
    baseline: Option<Bands>,
    candidate: Option<Bands>,
) -> (Option<Bands>, Option<[&'static str; 3]>) {
    let gain = baseline.zip(candidate).map(|(a, b)| {
        std::array::from_fn(|axis| [a[axis][0] - b[axis][1], a[axis][1] - b[axis][0]])
    });
    let outcome = gain.map(|axes| {
        axes.map(|[lower, upper]| {
            if lower > 0.0 {
                "improvement_exceeds_reference_bounds"
            } else if upper < 0.0 {
                "degradation_exceeds_reference_bounds"
            } else if lower == 0.0 && upper == 0.0 {
                "no_improvement"
            } else {
                "inconclusive_within_reference_bounds"
            }
        })
    });
    (gain, outcome)
}

fn paired_summary(common: [Vec<Bands>; 3]) -> Value {
    let count = common[2].len();
    let paired = common.map(quantiles);
    let joint = paired[2].p95_position_error_bands_m;
    let [(gnss_gain, gnss_outcome), (ku_gain, ku_outcome)] =
        [0, 1].map(|source| p95_gain(paired[source].p95_position_error_bands_m, joint));
    json!({
        "common_same_epoch_scored_windows":count,
        "status":if count > 0 {"conditional_paired_comparison"} else {"unavailable"},
        "reason":(count == 0).then_some("no_common_same_epoch_fixes_with_independent_reference"),
        "same_epoch_errors":{"gnss":paired[0],"ku":paired[1],"gnss_ku":paired[2]},
        "p95_gain_vs_gnss_bands_m":gnss_gain,"p95_gain_vs_ku_bands_m":ku_gain,
        "p95_gain_vs_gnss_outcome":gnss_outcome,"p95_gain_vs_ku_outcome":ku_outcome,
    })
}

pub(super) fn assess(
    input: Input,
    independent: Option<&PositionInput>,
    inertial: Check<&inertial_replay::Output>,
) -> Result<Value> {
    let plan = input.schedule.plan()?;
    if input.reference_point.trim().is_empty()
        || input.coordinate_alignment_source.trim().is_empty()
        || (input.gnss.is_none() && input.ku.is_none())
        || !input.max_difference_squared.is_finite()
        || input.max_difference_squared <= 0.0
        || input
            .motion_bound
            .as_ref()
            .is_some_and(|motion| !motion.valid())
    {
        return Err(invalid("invalid satellite replay reference point, coordinate alignment, sources, agreement limit, or motion bound"));
    }
    let reference = input
        .reference
        .map(|reference| Reference::prepare(reference, &input.reference_point, independent))
        .transpose()?
        .unwrap_or(Err("independent_reference_not_supplied"));
    let score = |position: Check<Position>| {
        let fix = position?;
        reference
            .as_ref()
            .map_err(|&reason| reason)?
            .score(fix.epoch, fix.point)
    };
    let mut windows = BTreeMap::<u32, [TrackWindow; 2]>::new();
    let mut outside = [0usize; 2];
    let tracks = [input.gnss.as_ref(), input.ku.as_ref()];
    for (index, track) in tracks.iter().enumerate() {
        let Some(track) = track else { continue };
        for solution in track.timed()? {
            if let Some(period) = plan.period(solution.epoch) {
                windows.entry(period).or_default()[index].add(
                    solution,
                    track,
                    &input.reference_point,
                    plan,
                    period,
                );
            } else {
                outside[index] += 1;
            }
        }
    }
    let empty = plan.count - windows.len() as u32;
    let mut totals: [Totals; 3] = std::array::from_fn(|_| Totals::default());
    let mut common = [Vec::new(), Vec::new(), Vec::new()];
    let mut rows = Vec::with_capacity(windows.len());
    let mut satellite_fixes = BTreeMap::new();
    for (period, sources) in windows {
        let [gnss, ku] = sources.each_ref().map(TrackWindow::latest);
        let joint = joint(
            &sources,
            input.max_difference_squared,
            input.motion_bound.as_ref(),
        );
        let joint_position = joint
            .as_ref()
            .map(|fix| fix.position)
            .map_err(|&reason| reason);
        let fixes = [gnss, ku, joint_position];
        let scored = fixes.map(score);
        for (index, fix) in fixes.into_iter().enumerate() {
            totals[index].add(
                period,
                fix.is_ok(),
                scored[index].as_ref().ok().map(|score| score.bands),
            );
        }
        if input.inertial_comparison.is_some() {
            satellite_fixes.insert(period, joint_position);
        }
        // Compare the actual inputs to a same-epoch joint result, including when
        // the latest standalone fix in a window came from a different epoch.
        if let (Ok(joint), Ok(joint_score)) = (&joint, &scored[2]) {
            let [a, b] = joint.source_positions;
            if a.epoch == b.epoch {
                if let (Ok(a_score), Ok(b_score)) = (score(Ok(a)), score(Ok(b))) {
                    common[0].push(a_score.bands);
                    common[1].push(b_score.bands);
                    common[2].push(joint_score.bands);
                }
            }
        }
        let close = plan.close(period);
        rows.push(json!({
            "period":period,"window_close_epoch":close.json(),
            "gnss":result(gnss, &scored[0], sources[0].last_record.as_ref(), None),
            "ku":result(ku, &scored[1], sources[1].last_record.as_ref(), None),
            "gnss_ku":result(joint_position, &scored[2], None, joint.as_ref().ok()),
            "rejected_samples":{"gnss":sources[0].rejected_reasons,"ku":sources[1].rejected_reasons},
        }));
    }
    let track_summary = |index: usize| {
        tracks[index].map(|track| json!({
        "source":track.source,"time_sync_source":track.time_sync_source,
        "uncertainty_source":track.uncertainty_source,"reference_point":track.reference_point,
        "relative_clock_bound_ms":track.relative_clock_bound_ms,"outside_planned_windows":outside[index],
    }))
    };
    let branches: BTreeMap<_, _> = NAMES
        .into_iter()
        .zip(
            totals
                .iter()
                .map(|stats| stats.summary(plan.count, plan.period_ns)),
        )
        .collect();
    let any_fix = totals.iter().any(|stats| stats.fixes > 0);
    let comparison = input
        .inertial_comparison
        .as_ref()
        .map(|comparison| {
            dynamic_comparison::assess(
                comparison,
                plan,
                reference.as_ref().map_err(|&reason| reason),
                &satellite_fixes,
                inertial,
            )
        })
        .transpose()?;
    Ok(json!({
        "schema":"leopnt.satellite-position-replay/v1","diagnostic":true,
        "status":if any_fix {"available"} else {"unavailable"},
        "reason":(!any_fix).then_some("no_admissible_position_in_planned_windows"),
        "timing_scope":"offline_solution_availability","hardware_publication":null,
        "schedule":{"source":input.schedule.source,"first_epoch":plan.first.json(),
            "period_ns":plan.period_ns.to_string(),"period_count":plan.count,"deadline_after_window_ms":plan.wait_ms,
            "windows_without_input_records":empty},
        "reference_point":input.reference_point,"coordinate_frame":"WGS84_ECEF",
        "coordinate_alignment_source":input.coordinate_alignment_source,"position_error_axis_order":AXES,
        "max_difference_squared":input.max_difference_squared,"motion_bound":input.motion_bound,
        "reference":reference.as_ref().ok().map(|track| json!({
            "source":track.source,"alignment_source":track.alignment_source,"rtk_text_sha256":track.rtk_sha256,
            "nonfixed_rtk_rows":track.nonfixed_rows,"conflicting_rtk_quality_epochs":track.conflicting_quality_epochs,
            "position_records":track.samples.values().filter(|sample| sample.is_some()).count(),"limits":track.limits,
        })),
        "reference_reason":reference.as_ref().err(),
        "sources":{"gnss":track_summary(0),"ku":track_summary(1)},
        "covariance_fusion":"equal_weight_covariance_intersection",
        "branches":branches,"paired_comparison":paired_summary(common),"inertial_comparison":comparison,"rows":rows,
    }))
}
