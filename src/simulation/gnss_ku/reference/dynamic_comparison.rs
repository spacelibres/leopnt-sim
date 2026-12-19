//! Compare a calibrated inertial replay and its satellite-only control.

use super::{
    fusion_delivery,
    inertial_replay::{ComparisonEndpoint, Output as InertialOutput},
    invalid, json,
    position_tracks::{Check, Time},
    satellite_replay::{p95_gain, MotionBound, Plan, Position, Reference, Totals},
    Deserialize, Result, Value,
};
use crate::navigation::paced::reference::{quantiles, Bands, Score};
use serde::Serialize;
use std::{collections::BTreeMap, ops::Range};

const SOURCES: [&str; 2] = ["gnss", "ku"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    epoch_alignment: Option<MotionBound>,
    #[serde(default)]
    reference_independent_of_inertial_inputs: bool,
    #[serde(default)]
    segments: Vec<Segment>,
    pub(super) delivery_trace: Option<fusion_delivery::Input>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Straight,
    Turn,
    SatelliteOutage,
    Recovery,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Segment {
    label: String,
    source: String,
    phase: Phase,
    first_period: u32,
    period_count: u32,
}

impl Input {
    fn segment_ranges(&self, plan: Plan) -> Result<Vec<Range<u32>>> {
        if self
            .epoch_alignment
            .as_ref()
            .is_some_and(|bound| !bound.valid())
        {
            return Err(invalid("invalid dynamic comparison epoch alignment bound"));
        }
        let mut ranges = Vec::with_capacity(self.segments.len());
        for segment in &self.segments {
            let start = segment.first_period;
            let end = start
                .checked_add(segment.period_count)
                .filter(|&end| end <= plan.count && end > start)
                .ok_or_else(|| {
                    invalid("dynamic comparison segment is outside the schedule or empty")
                })?;
            if segment.label.trim().is_empty() || segment.source.trim().is_empty() {
                return Err(invalid(
                    "dynamic comparison segments require a label and source",
                ));
            }
            ranges.push(start..end);
        }
        let mut ordered: Vec<_> = ranges.iter().collect();
        ordered.sort_unstable_by_key(|range| range.start);
        if ordered.windows(2).any(|pair| pair[0].end > pair[1].start) {
            return Err(invalid("dynamic comparison segments overlap"));
        }
        Ok(ranges)
    }
}

struct Pair<'a> {
    endpoint: &'a ComparisonEndpoint,
    position_error_bands: [Bands; 2],
    nominal_skew_ms: f64,
    motion_allowance_m: f64,
    enu_origin_epoch: Value,
}

#[derive(Default)]
struct Window<'a> {
    satellite: Option<Check<Position>>,
    admitted_inertial: Vec<&'a ComparisonEndpoint>,
    rejected_inertial: BTreeMap<&'static str, usize>,
}

impl<'a> Window<'a> {
    fn add(&mut self, endpoint: &'a ComparisonEndpoint, plan: Plan, period: u32) {
        match admit_endpoint(endpoint, plan, period) {
            Ok(()) => self.admitted_inertial.push(endpoint),
            Err(reason) => *self.rejected_inertial.entry(reason).or_default() += 1,
        }
    }

    fn satellite(&self) -> Check<Position> {
        self.satellite
            .unwrap_or(Err("no_satellite_input_in_window"))
    }

    fn pair(
        &self,
        reference: Check<&Reference>,
        satellite_score: Check<&Score>,
        alignment: Option<&MotionBound>,
    ) -> Check<Pair<'a>> {
        let satellite = self.satellite()?;
        let satellite_score = satellite_score?;
        let reference = reference?;
        let (endpoint, nominal_skew_ms, motion_allowance_m) = self
            .admitted_inertial
            .iter()
            .filter_map(|&endpoint| {
                // The inertial control may use earlier fixes from the same tracks,
                // but cannot use a newer satellite event in an older error comparison.
                if endpoint
                    .latest_satellite_epochs
                    .iter()
                    .flatten()
                    .any(|&t| t > satellite.epoch)
                {
                    return None;
                }
                let signed_skew = endpoint.epoch.since(satellite.epoch) * 1e-6;
                let allowance = if let Some(bound) = alignment {
                    let clock = endpoint.estimate_clock_bound_ms;
                    let skew_upper = signed_skew.abs() + clock + satellite.clock_bound_ms;
                    (skew_upper <= bound.max_skew_ms)
                        .then_some(bound.speed_upper_m_s * skew_upper * 1e-3)?
                } else {
                    (endpoint.epoch == satellite.epoch).then_some(0.0)?
                };
                Some((endpoint, signed_skew, allowance))
            })
            .min_by(|a, b| {
                a.1.abs()
                    .total_cmp(&b.1.abs())
                    .then_with(|| a.0.epoch.cmp(&b.0.epoch))
            })
            .ok_or("no_time_compatible_causal_inertial_endpoint")?;
        let inertial_score = reference.score(satellite.epoch, endpoint.point)?;
        let inertial_bands = inertial_score.bands.map(|[low, high]| {
            [
                (low - motion_allowance_m).max(0.0),
                high + motion_allowance_m,
            ]
        });
        Ok(Pair {
            endpoint,
            position_error_bands: [satellite_score.bands, inertial_bands],
            nominal_skew_ms,
            motion_allowance_m,
            enu_origin_epoch: satellite_score.enu_origin.clone(),
        })
    }
}

pub(super) fn admit_endpoint(endpoint: &ComparisonEndpoint, plan: Plan, period: u32) -> Check<()> {
    if endpoint.latest_satellite_epochs.iter().any(Option::is_none) {
        return Err("required_aiding_has_not_contributed");
    }
    for receipt in endpoint.input_receipts {
        let (time, clock_bound_ms) = receipt.ok_or("inertial_input_availability_missing")?;
        plan.admit_input(period, time, clock_bound_ms)?;
    }
    Ok(())
}

struct ScoredWindow<'a> {
    input: Window<'a>,
    satellite_score: Check<Score>,
    inertial_score: Check<Score>,
}

impl<'a> ScoredWindow<'a> {
    fn score(
        input: Window<'a>,
        satellite_reference: Check<&Reference>,
        inertial_reference: Check<&Reference>,
    ) -> Self {
        let satellite_score = input
            .satellite()
            .and_then(|fix| satellite_reference?.score(fix.epoch, fix.point));
        let inertial_score = input
            .admitted_inertial
            .last()
            .ok_or("no_admitted_inertial_endpoint_in_window")
            .and_then(|fix| inertial_reference?.score(fix.epoch, fix.point));
        Self {
            input,
            satellite_score,
            inertial_score,
        }
    }

    fn pair<'s>(
        &'s self,
        reference: Check<&Reference>,
        alignment: Option<&MotionBound>,
    ) -> Check<Pair<'s>> {
        self.input.pair(
            reference,
            self.satellite_score.as_ref().map_err(|&reason| reason),
            alignment,
        )
    }

    fn report(&self, period: u32, pair: &Check<Pair<'_>>) -> Value {
        let latest = self.input.admitted_inertial.last().copied();
        json!({
            "period":period,"satellite_reason":self.input.satellite().err(),
            "satellite_position_error_bands_m":self.satellite_score.as_ref().ok().map(|score| score.bands),
            "satellite_scoring_reason":self.satellite_score.as_ref().err(),
            "inertial":latest.map(inertial_report),
            "inertial_rejected_endpoints":self.input.rejected_inertial,
            "inertial_position_error_bands_m":self.inertial_score.as_ref().ok().map(|score| score.bands),
            "inertial_scoring_reason":self.inertial_score.as_ref().err(),
            "paired_reason":pair.as_ref().err(),
            "paired":pair.as_ref().ok().map(|pair| json!({
                "anchor_epoch":self.input.satellite().ok().map(|pos| pos.epoch.json()),
                "inertial_epoch":pair.endpoint.epoch.json(),
                "inertial_last_applied_satellite_epochs":{
                    "gnss":pair.endpoint.latest_satellite_epochs[0].map(Time::json),
                    "ku":pair.endpoint.latest_satellite_epochs[1].map(Time::json),
                },
                "inertial_minus_satellite_epoch_ms":pair.nominal_skew_ms,
                "motion_allowance_m":pair.motion_allowance_m,
                "enu_origin_epoch":pair.enu_origin_epoch,
                "satellite_position_error_bands_m":pair.position_error_bands[0],
                "inertial_position_error_bands_m":pair.position_error_bands[1],
            })),
        })
    }
}

fn inertial_report(endpoint: &ComparisonEndpoint) -> Value {
    let latest = endpoint.latest_satellite_epochs;
    let age = latest.map(|epoch| epoch.map(|time| endpoint.epoch.since(time) * 1e-6));
    let ready = endpoint
        .input_receipts
        .iter()
        .flatten()
        .map(|&(time, _)| time)
        .max();
    json!({
        "status":"available","reason":null,"rank":3,"rank_basis":"modeled_position_with_prior","identifiable_2d":true,
        "provenance":"derived","missing_inputs":[],
        "position_source":if endpoint.updated_with_satellite {"imu_propagation_with_satellite_update"} else {"imu_propagation"},
        "estimate_epoch":endpoint.epoch.json(),"inputs_ready_epoch":ready.map(Time::json),
        "solver_completed_epoch":null,"hardware_publication":null,
        "position_ecef_m":endpoint.point,
        "uncertainty":{"kind":"modeled_covariance_given_calibrated_lever_arm",
            "matrix_ecef_m2":endpoint.covariance, "axis_order":["x","y","z"],
            "axes_m":position_sigma(endpoint)},
        "last_applied_satellite_epochs":{"gnss":latest[0].map(Time::json),"ku":latest[1].map(Time::json)},
        "satellite_aiding_age_ms":{"gnss":age[0],"ku":age[1]},
    })
}

fn position_sigma(endpoint: &ComparisonEndpoint) -> [f64; 3] {
    std::array::from_fn(|axis| endpoint.covariance[axis][axis].sqrt())
}

#[derive(Default)]
struct Summary<'a> {
    satellite: Totals,
    inertial: Totals,
    common: [Vec<Bands>; 2],
    exact_pairs: usize,
    inertial_only: usize,
    first_satellite: Option<Time>,
    first_inertial: Option<&'a ComparisonEndpoint>,
    last_inertial: Option<&'a ComparisonEndpoint>,
    longest_aiding_age_ms: Option<f64>,
    first_reacquisition: [Option<(&'a ComparisonEndpoint, Time)>; 2],
}

impl<'a> Summary<'a> {
    fn add(
        &mut self,
        offset: u32,
        window: &ScoredWindow<'a>,
        pair: &Check<Pair<'_>>,
        first_epoch: Time,
    ) {
        let satellite = window.input.satellite();
        let inertial = &window.input.admitted_inertial;
        self.satellite.add(
            offset,
            satellite.is_ok(),
            window
                .satellite_score
                .as_ref()
                .ok()
                .map(|score| score.bands),
        );
        self.inertial.add(
            offset,
            !inertial.is_empty(),
            window.inertial_score.as_ref().ok().map(|score| score.bands),
        );
        if let Ok(pair) = pair {
            for (target, bands) in self.common.iter_mut().zip(pair.position_error_bands) {
                target.push(bands);
            }
            self.exact_pairs += usize::from(pair.nominal_skew_ms == 0.0);
        }
        if let Ok(satellite) = satellite {
            self.first_satellite.get_or_insert(satellite.epoch);
        } else if !inertial.is_empty() {
            self.inertial_only += 1;
        }
        for &endpoint in inertial {
            self.first_inertial.get_or_insert(endpoint);
            self.last_inertial = Some(endpoint);
            if let Some(latest) = endpoint.latest_satellite_epochs.into_iter().flatten().max() {
                let age_ms = endpoint.epoch.since(latest) * 1e-6;
                self.longest_aiding_age_ms = Some(
                    self.longest_aiding_age_ms
                        .map_or(age_ms, |last| last.max(age_ms)),
                );
            }
            for (first, last_used) in self
                .first_reacquisition
                .iter_mut()
                .zip(endpoint.latest_satellite_epochs)
            {
                if let Some(epoch) = last_used.filter(|&epoch| epoch >= first_epoch) {
                    first.get_or_insert((endpoint, epoch));
                }
            }
        }
    }

    fn report(self, plan: Plan, periods: Range<u32>, recovery: bool) -> Value {
        let count = periods.end - periods.start;
        let first_epoch = plan.begin(periods.start);
        let pair_count = self.common[0].len();
        let [satellite, inertial] = self.common.map(quantiles);
        let (gain, outcome) = p95_gain(
            satellite.p95_position_error_bands_m,
            inertial.p95_position_error_bands_m,
        );
        let sigma = |endpoint: &ComparisonEndpoint| json!({"epoch":endpoint.epoch.json(),"modeled_sigma_ecef_m":position_sigma(endpoint)});
        let sigma_change = self
            .first_inertial
            .zip(self.last_inertial)
            .filter(|(first, last)| first.epoch < last.epoch)
            .map(|(first, last)| {
                let start = position_sigma(first);
                let end = position_sigma(last);
                std::array::from_fn::<_, 3, _>(|axis| end[axis] - start[axis])
            });
        let recovery = recovery.then(|| {
            let offset_ms = |time: Time| time.since(first_epoch) * 1e-6;
            let by_source: BTreeMap<_, _> = SOURCES.into_iter().zip(self.first_reacquisition.map(|value| {
                value.map(|(endpoint, observed)| {
                    json!({"first_position_epoch":endpoint.epoch.json(),"last_applied_observation_epoch_at_that_position":observed.json(),
                        "observation_epoch_from_segment_start_ms":offset_ms(observed),"position_epoch_from_segment_start_ms":offset_ms(endpoint.epoch)})
                })
            })).collect();
            json!({"segment_start_epoch":first_epoch.json(),
                "first_satellite_joint_epoch":self.first_satellite.map(Time::json),
                "first_satellite_joint_epoch_from_segment_start_ms":self.first_satellite.map(offset_ms),
                "first_inertial_position_with_new_aiding_by_source":by_source,
            })
        });
        json!({
            "planned_windows":count,
            "satellite_joint":self.satellite.summary(count, plan.period_ns),
            "inertial_aided":self.inertial.summary(count, plan.period_ns),
            "inertial_fixes_without_satellite_joint":self.inertial_only,
            "inertial_continuity":{"first":self.first_inertial.map(sigma),"last":self.last_inertial.map(sigma),
                "modeled_sigma_change_ecef_m":sigma_change,"longest_age_since_satellite_update_ms":self.longest_aiding_age_ms},
            "paired":{"common_scored_windows":pair_count,"exact_nominal_epoch_windows":self.exact_pairs,
                "reason":(pair_count == 0).then_some("no_common_causal_fixes_with_independent_reference"),
                "p95_improvement_bands_m":gain,"p95_improvement_outcome":outcome,
                "same_window_errors":{"satellite_joint":satellite,"inertial_aided":inertial}},
            "recovery":recovery,
        })
    }
}

pub(super) fn assess(
    config: &Input,
    plan: Plan,
    reference: Check<&Reference>,
    satellite: &BTreeMap<u32, Check<Position>>,
    inertial: Check<&InertialOutput>,
) -> Result<Value> {
    let ranges = config.segment_ranges(plan)?;
    let mut windows = BTreeMap::<u32, Window<'_>>::new();
    for (&period, &fix) in satellite {
        windows.entry(period).or_default().satellite = Some(fix);
    }
    for endpoint in inertial
        .map(|replay| replay.endpoints.as_slice())
        .unwrap_or_default()
    {
        if let Some(period) = plan.period(endpoint.epoch) {
            windows
                .entry(period)
                .or_default()
                .add(endpoint, plan, period);
        }
    }
    let inertial_reference = reference.and_then(|track| {
        config
            .reference_independent_of_inertial_inputs
            .then_some(track)
            .ok_or("inertial_reference_independence_not_declared")
    });
    let windows: BTreeMap<_, _> = windows
        .into_iter()
        .map(|(period, input)| {
            (
                period,
                ScoredWindow::score(input, reference, inertial_reference),
            )
        })
        .collect();
    let delivery = config
        .delivery_trace
        .as_ref()
        .map(|trace| {
            trace.assess(plan, |period, epoch| {
                windows
                    .get(&period)?
                    .input
                    .admitted_inertial
                    .iter()
                    .copied()
                    .find(|candidate| candidate.epoch == epoch)
            })
        })
        .transpose()?;
    let alignment = config.epoch_alignment.as_ref();
    let mut overall = Summary::default();
    let mut sections: Vec<_> = (0..ranges.len()).map(|_| Summary::default()).collect();
    let first_epoch = plan.begin(0);
    let mut rows = Vec::with_capacity(windows.len());
    // Windows are sparse. Segment membership is resolved independently of any solver outcome.
    let segment_order: BTreeMap<_, _> = ranges
        .iter()
        .enumerate()
        .map(|(i, range)| (range.start, i))
        .collect();
    for (&period, window) in &windows {
        let pair = window.pair(inertial_reference, alignment);
        overall.add(period, window, &pair, first_epoch);
        let segment = segment_order.range(..=period).next_back().map(|(_, &i)| i);
        if let Some(index) = segment.filter(|&index| ranges[index].contains(&period)) {
            let start = ranges[index].start;
            sections[index].add(period - start, window, &pair, plan.begin(start));
        }
        rows.push(window.report(period, &pair));
    }
    let available = overall.first_inertial.is_some();
    let reason = inertial
        .err()
        .or_else(|| (!available).then_some("no_admissible_inertial_endpoint_in_planned_windows"));
    let segments: Vec<_> = config.segments.iter().zip(ranges).zip(sections)
        .map(|((segment, range), stats)| json!({
            "scenario":segment,"metrics":stats.report(plan, range, matches!(segment.phase, Phase::Recovery)),
        }))
        .collect();
    let mut report = json!({
        "schema":"leopnt.inertial-satellite-comparison/v1","diagnostic":true,
        "status":if available {"available"} else {"unavailable"},"reason":reason,
        "timing_scope":"offline_solution_availability","hardware_publication":null,
        "delivery_trace":delivery,"delivery_trace_reason":delivery.is_none().then_some("fusion_delivery_trace_missing"),
        "satellite_input_binding":if inertial.is_ok() {Some("same_tracks_and_declared_window_deadlines")} else {None},
        "inertial_observation_reuse":inertial.ok().map(|replay| &replay.report["position_aiding"]["observation_reuse"]["branches"]["imu_gnss_ku"]),
        "epoch_alignment":config.epoch_alignment,"reference_reason":inertial_reference.err(),
        "reference_independent_of_inertial_inputs":config.reference_independent_of_inertial_inputs,
        "overview":overall.report(plan, 0..plan.count, false),
        "segments":segments,"rows":rows,
    });
    if let Some(replay) = inertial.ok() {
        if let Some(reinitializations) = replay.report.get("reinitializations") {
            report["inertial_reinitializations"] = reinitializations.clone();
        }
        if let Some(unused) = replay.report.get("unused_reinitializations") {
            report["unused_inertial_reinitializations"] = unused.clone();
        }
        if let Some(velocity) = replay.report["position_aiding"].get("velocity_aiding") {
            report["inertial_velocity_aiding"] = velocity.clone();
        }
    }
    Ok(report)
}
