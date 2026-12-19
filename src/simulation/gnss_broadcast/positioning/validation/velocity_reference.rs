//! Pair measured Doppler solutions with independently supplied instantaneous velocities.
use super::{
    super::{checked_ecef, norm, rtk_reference::Epoch, Fix, Vector, C},
    rigid_reference::{BodyState, LeverArm},
    trajectory_pairing, PositionErrors,
};
use crate::{bits::sha256_hex, geodesy::ecef_vector_to_enu};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    schema: String,
    source: String,
    coordinate_frame: String,
    reference_point: String,
    reference_point_alignment_source: String,
    time_alignment_source: String,
    shares_raw_observations: bool,
    error_bound: Option<ErrorBound>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timing_budget: Option<TimingBudget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    antenna_lever_arm: Option<LeverArm>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ErrorBound {
    source: String,
    spatial_upper_m_s: f64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TimingBudget {
    pairing_tolerance_picoseconds: u64,
    relative_clock_bound_picoseconds: u64,
    relative_clock_bound_source: String,
    reference_acceleration_bound_m_s2: f64,
    acceleration_bound_source: String,
}

impl TimingBudget {
    fn added_speed_bound(&self, separation_picoseconds: u64) -> f64 {
        let maximum_ps =
            u128::from(self.relative_clock_bound_picoseconds) + u128::from(separation_picoseconds);
        maximum_ps as f64 * 1e-12 * self.reference_acceleration_bound_m_s2
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    gps_seconds: i64,
    gps_picoseconds: u64,
    position_ecef_m: Vector,
    velocity_ecef_m_s: Vector,
    body_state: Option<BodyState>,
}

struct Track {
    metadata: Metadata,
    epochs: BTreeMap<Epoch, Option<Sample>>,
    alignment_rejections: Option<usize>,
}

impl Track {
    fn read(text: &str) -> Result<Self, &'static str> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            metadata: Metadata,
            epochs: Vec<Sample>,
        }
        let Record { metadata, epochs } =
            serde_json::from_str(text).map_err(|_| "独立速度参考 JSON 格式无效")?;
        if metadata.schema != "leopnt.gnss-velocity-reference/v1"
            || metadata.coordinate_frame != "WGS84_ECEF"
            || metadata.reference_point != "rinex_antenna_phase_centre"
            || [
                &metadata.source,
                &metadata.reference_point_alignment_source,
                &metadata.time_alignment_source,
            ]
            .iter()
            .any(|value| value.trim().is_empty())
        {
            return Err("独立速度参考缺少有效的坐标框架、参考点或时标来源");
        }
        if metadata.error_bound.as_ref().is_some_and(|bound| {
            bound.source.trim().is_empty()
                || !bound.spatial_upper_m_s.is_finite()
                || bound.spatial_upper_m_s < 0.0
        }) {
            return Err("独立速度总误差上界或其来源无效");
        }
        if let Some(timing) = &metadata.timing_budget {
            let base = metadata
                .error_bound
                .as_ref()
                .ok_or("速度参考容差配对缺少参考速度误差上界")?;
            let worst_case = base.spatial_upper_m_s
                + timing.added_speed_bound(timing.pairing_tolerance_picoseconds);
            if timing.pairing_tolerance_picoseconds == 0
                || timing.relative_clock_bound_source.trim().is_empty()
                || timing.acceleration_bound_source.trim().is_empty()
                || timing.reference_acceleration_bound_m_s2 < 0.0
                || !worst_case.is_finite()
            {
                return Err("速度参考容差配对缺少有效的相对时标或加速度上界");
            }
        }
        if metadata
            .antenna_lever_arm
            .as_ref()
            .is_some_and(|lever| !lever.valid())
        {
            return Err("独立速度参考的天线杆臂、来源或原始参考点无效");
        }
        let mut by_epoch = BTreeMap::new();
        let mut rejected = 0;
        for sample in epochs {
            if sample.gps_seconds < 0
                || sample.gps_picoseconds >= 1_000_000_000_000
                || !checked_ecef(sample.position_ecef_m)
                || !(norm(sample.velocity_ecef_m_s) < C)
            {
                return Err("独立速度参考包含无效的 GPST、位置或速度样本");
            }
            if metadata.antenna_lever_arm.is_none() && sample.body_state.is_some() {
                return Err("独立速度参考含机体姿态，须声明天线杆臂");
            }
            let epoch = (sample.gps_seconds, sample.gps_picoseconds);
            let aligned = if let Some(lever) = &metadata.antenna_lever_arm {
                lever
                    .position(sample.position_ecef_m, sample.body_state.as_ref())
                    .zip(lever.velocity(sample.velocity_ecef_m_s, sample.body_state.as_ref()))
                    .filter(|(_, velocity)| norm(*velocity) < C)
                    .map(|(position_ecef_m, velocity_ecef_m_s)| Sample {
                        position_ecef_m,
                        velocity_ecef_m_s,
                        ..sample
                    })
            } else {
                Some(sample)
            };
            rejected += usize::from(aligned.is_none());
            if by_epoch.insert(epoch, aligned).is_some() {
                return Err("独立速度参考存在重复的 GPST 历元");
            }
        }
        Ok(Self {
            alignment_rejections: metadata.antenna_lever_arm.as_ref().map(|_| rejected),
            metadata,
            epochs: by_epoch,
        })
    }
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct EpochScore {
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_sample_epoch: Option<trajectory_pairing::Timing>,
    reference_position_ecef_m: Vector,
    reference_velocity_ecef_m_s: Vector,
    error_horizontal_signed_up_spatial_m_s: Vector,
    before_atmosphere_error_horizontal_signed_up_spatial_m_s: Option<Vector>,
    paired_rate_satellites: Option<usize>,
    corrected_rate_satellites: Option<usize>,
}

impl EpochScore {
    pub(in crate::simulation::gnss_broadcast::positioning) fn reference_velocity(&self) -> Vector {
        self.reference_velocity_ecef_m_s
    }
}

#[derive(Serialize)]
struct Scores {
    axis_order: [&'static str; 3],
    epochs: usize,
    p50_m_s: Option<Vector>,
    p95_m_s: Option<Vector>,
    rmse_m_s: Option<Vector>,
}

impl Scores {
    fn from_samples(samples: Vec<Vector>) -> Self {
        let errors = PositionErrors::from_samples(samples);
        Self {
            axis_order: ["horizontal", "absolute_up", "spatial"],
            epochs: errors.epochs,
            p50_m_s: errors.p50_m,
            p95_m_s: errors.p95_m,
            rmse_m_s: errors.rmse_m,
        }
    }
}

#[derive(Serialize)]
struct GainInterval {
    lower_m_s: f64,
    upper_m_s: f64,
    status: &'static str,
}

impl GainInterval {
    fn from_p95(before: f64, after: f64, bound: f64) -> Option<Self> {
        let lower_m_s = (before - bound).max(0.0) - (after + bound);
        let upper_m_s = before + bound - (after - bound).max(0.0);
        let status = if lower_m_s > 0.0 {
            "improvement_exceeds_reference_bound"
        } else if upper_m_s < 0.0 {
            "degradation_exceeds_reference_bound"
        } else {
            "unresolved_within_reference_bound"
        };
        (lower_m_s.is_finite() && upper_m_s.is_finite()).then_some(Self {
            lower_m_s,
            upper_m_s,
            status,
        })
    }
}

#[derive(Serialize)]
struct AtmosphereComparison {
    paired_epochs: usize,
    epochs_with_all_used_rates_corrected: usize,
    corrected_satellite_epochs: usize,
    before: Scores,
    after: Scores,
    spatial_p95_gain_m_s: Option<f64>,
    spatial_p95_gain_interval: Option<GainInterval>,
}

#[derive(Serialize)]
struct AppliedTimingBudget {
    maximum_scored_separation_picoseconds: u64,
    added_speed_bound_m_s: f64,
    combined_spatial_speed_bound_m_s: f64,
    spatial_speed_error_p95_interval_m_s: [f64; 2],
}

#[derive(Default, Serialize)]
struct Coverage {
    reference_samples: usize,
    observation_epochs: usize,
    observation_epochs_without_reference_clock: usize,
    matched_reference_epochs: usize,
    scored_velocity_epochs: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_samples_without_antenna_alignment: Option<usize>,
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Report {
    status: &'static str,
    reason: &'static str,
    reference_sha256: Option<String>,
    metadata: Option<Metadata>,
    coverage: Option<Coverage>,
    errors: Option<Scores>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trajectory_pairing: Option<trajectory_pairing::Coverage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    applied_timing_budget: Option<AppliedTimingBudget>,
    atmosphere_comparison: Option<AtmosphereComparison>,
}

pub(in crate::simulation::gnss_broadcast::positioning) struct MatchedEpoch {
    sample: Sample,
    reference_time: Option<trajectory_pairing::Timing>,
    baseline: Option<(Vector, Vec<usize>, bool)>,
}

pub(in crate::simulation::gnss_broadcast::positioning) struct Evaluation {
    reference_sha256: Option<String>,
    track: Result<Track, &'static str>,
    compare_atmosphere: bool,
    coverage: Coverage,
    pairing: Option<trajectory_pairing::Pairing>,
    maximum_scored_separation_picoseconds: Option<u64>,
    errors: Vec<Vector>,
    before: Vec<Vector>,
    after: Vec<Vector>,
    fully_corrected_epochs: usize,
    corrected_satellite_epochs: usize,
}

impl Evaluation {
    pub(in crate::simulation::gnss_broadcast::positioning) fn new(
        text: &str,
        compare_atmosphere: bool,
        observation_epochs: impl Iterator<Item = Option<Epoch>>,
    ) -> Self {
        let track = Track::read(text);
        let pairing = track.as_ref().ok().and_then(|track| {
            if track.metadata.shares_raw_observations {
                return None;
            }
            let timing = track.metadata.timing_budget.as_ref()?;
            Some(trajectory_pairing::Pairing::new(
                observation_epochs,
                track
                    .epochs
                    .iter()
                    .map(|(&epoch, sample)| (epoch, sample.is_some())),
                timing.pairing_tolerance_picoseconds,
                timing.relative_clock_bound_picoseconds,
            ))
        });
        Self {
            reference_sha256: sha256_hex(text.as_bytes()),
            coverage: Coverage {
                reference_samples: track.as_ref().map_or(0, |track| track.epochs.len()),
                reference_samples_without_antenna_alignment: track
                    .as_ref()
                    .ok()
                    .and_then(|track| track.alignment_rejections),
                ..Coverage::default()
            },
            track,
            compare_atmosphere,
            pairing,
            maximum_scored_separation_picoseconds: None,
            errors: Vec::new(),
            before: Vec::new(),
            after: Vec::new(),
            fully_corrected_epochs: 0,
            corrected_satellite_epochs: 0,
        }
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn before(
        &mut self,
        index: usize,
        fix: &Fix,
    ) -> Option<MatchedEpoch> {
        let track = self.track.as_ref().ok()?;
        if track.metadata.shares_raw_observations {
            return None;
        }
        self.coverage.observation_epochs += 1;
        self.coverage.observation_epochs_without_reference_clock +=
            usize::from(fix.reference_epoch.is_none());
        let time = fix.reference_epoch?;
        let (epoch, reference_time) = if let Some(pairing) = &self.pairing {
            let paired = pairing.at(index)?;
            (paired.epoch(), Some(paired))
        } else {
            ((time.gps_seconds, time.gps_picoseconds), None)
        };
        let sample = *track.epochs.get(&epoch)?.as_ref()?;
        self.coverage.matched_reference_epochs += 1;
        let baseline = fix
            .velocity
            .ecef_m_s
            .filter(|_| self.compare_atmosphere)
            .map(|velocity| {
                (
                    velocity,
                    used_rates(fix).collect(),
                    fix.velocity.uses_cn0_weights,
                )
            });
        Some(MatchedEpoch {
            sample,
            reference_time,
            baseline,
        })
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn observe(
        &mut self,
        matched: MatchedEpoch,
        fix: &Fix,
    ) -> Option<EpochScore> {
        let error = error_components(matched.sample, fix.velocity.ecef_m_s?)?;
        self.coverage.scored_velocity_epochs += 1;
        self.errors.push(error);
        self.maximum_scored_separation_picoseconds =
            self.maximum_scored_separation_picoseconds.max(
                matched
                    .reference_time
                    .map(trajectory_pairing::Timing::separation_picoseconds),
            );
        let paired = matched.baseline.and_then(|(velocity, used, cn0_weighted)| {
            if cn0_weighted != fix.velocity.uses_cn0_weights
                || !used_rates(fix).eq(used.iter().copied())
            {
                return None;
            }
            let corrected = used
                .iter()
                .filter(|&&index| fix.ranges[index].atmospheric_range_rate_m_s.is_some())
                .count();
            if corrected == 0 {
                return None;
            }
            Some((
                error_components(matched.sample, velocity)?,
                used.len(),
                corrected,
            ))
        });
        if let Some((before, used, corrected)) = paired {
            self.before.push(before);
            self.after.push(error);
            self.fully_corrected_epochs += usize::from(used == corrected);
            self.corrected_satellite_epochs += corrected;
        }
        Some(EpochScore {
            reference_sample_epoch: matched.reference_time,
            reference_position_ecef_m: matched.sample.position_ecef_m,
            reference_velocity_ecef_m_s: matched.sample.velocity_ecef_m_s,
            error_horizontal_signed_up_spatial_m_s: error,
            before_atmosphere_error_horizontal_signed_up_spatial_m_s: paired
                .map(|(before, _, _)| before),
            paired_rate_satellites: paired.map(|(_, used, _)| used),
            corrected_rate_satellites: paired.map(|(_, _, corrected)| corrected),
        })
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn report(self) -> Report {
        let mut report = Report {
            status: "unavailable",
            reason: "缺少可用的独立速度参考",
            reference_sha256: self.reference_sha256,
            metadata: None,
            coverage: None,
            errors: None,
            trajectory_pairing: None,
            applied_timing_budget: None,
            atmosphere_comparison: None,
        };
        let track = match self.track {
            Ok(track) => track,
            Err(reason) => {
                report.reason = reason;
                return report;
            }
        };
        let shares_raw_observations = track.metadata.shares_raw_observations;
        let base_bound = track
            .metadata
            .error_bound
            .as_ref()
            .map(|bound| bound.spatial_upper_m_s);
        if shares_raw_observations {
            report.reason = "速度参考声明共用原始观测，缺少独立评分依据";
            report.metadata = Some(track.metadata);
            return report;
        }
        (report.status, report.reason) = if self.coverage.scored_velocity_epochs > 0 {
            (
                "available",
                if self.pairing.is_some() {
                    "按有界 GPST 历元配对评分独立瞬时速度"
                } else {
                    "使用同一相位中心和 GPST 历元的独立瞬时速度评分"
                },
            )
        } else {
            (
                "insufficient_for_score",
                "缺少同时具备独立参考和有效多普勒速度解的历元",
            )
        };
        report.coverage = Some(self.coverage);
        let scores = Scores::from_samples(self.errors);
        let timing = track.metadata.timing_budget.as_ref();
        report.trajectory_pairing = self.pairing.map(|pairing| pairing.coverage);
        report.applied_timing_budget = base_bound
            .zip(timing)
            .zip(self.maximum_scored_separation_picoseconds)
            .zip(scores.p95_m_s)
            .map(|(((base, timing), separation), p95)| {
                let added = timing.added_speed_bound(separation);
                let combined = base + added;
                AppliedTimingBudget {
                    maximum_scored_separation_picoseconds: separation,
                    added_speed_bound_m_s: added,
                    combined_spatial_speed_bound_m_s: combined,
                    spatial_speed_error_p95_interval_m_s: [
                        (p95[2] - combined).max(0.0),
                        p95[2] + combined,
                    ],
                }
            });
        let bound = if timing.is_some() {
            report
                .applied_timing_budget
                .as_ref()
                .map(|budget| budget.combined_spatial_speed_bound_m_s)
        } else {
            base_bound
        };
        report.errors = Some(scores);
        report.metadata = Some(track.metadata);
        if self.compare_atmosphere {
            let before = Scores::from_samples(self.before);
            let after = Scores::from_samples(self.after);
            let p95 = before.p95_m_s.zip(after.p95_m_s);
            report.atmosphere_comparison = Some(AtmosphereComparison {
                paired_epochs: before.epochs,
                epochs_with_all_used_rates_corrected: self.fully_corrected_epochs,
                corrected_satellite_epochs: self.corrected_satellite_epochs,
                spatial_p95_gain_m_s: p95
                    .map(|(uncorrected, corrected)| uncorrected[2] - corrected[2]),
                spatial_p95_gain_interval: p95.zip(bound).and_then(|((before, after), bound)| {
                    GainInterval::from_p95(before[2], after[2], bound)
                }),
                before,
                after,
            });
        }
        report
    }
}

fn used_rates(fix: &Fix) -> impl Iterator<Item = usize> + '_ {
    fix.ranges
        .iter()
        .enumerate()
        .filter_map(|(index, range)| range.doppler_used.then_some(index))
}

fn error_components(sample: Sample, estimate: Vector) -> Option<Vector> {
    let delta = std::array::from_fn(|i| estimate[i] - sample.velocity_ecef_m_s[i]);
    let [east, north, up] = ecef_vector_to_enu(sample.position_ecef_m, delta);
    let errors = [east.hypot(north), up, norm(delta)];
    errors
        .iter()
        .all(|value| value.is_finite())
        .then_some(errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_exact_gpst_vectors_and_rejects_duplicate_or_ambiguous_reference_inputs() {
        let position = [crate::geodesy::WGS84_A, 0.0, 0.0];
        let mut data = json!({"metadata":{
            "schema":"leopnt.gnss-velocity-reference/v1", "source":"synthetic independent velocity",
            "coordinate_frame":"WGS84_ECEF", "reference_point":"rinex_antenna_phase_centre",
            "reference_point_alignment_source":"synthetic common point", "time_alignment_source":"synthetic GPST",
            "shares_raw_observations":false,
        }, "epochs":[{"gps_seconds":100, "gps_picoseconds":20,
            "position_ecef_m":position,"velocity_ecef_m_s":[2.0, 3.0, 4.0]}]});
        let track = Track::read(&data.to_string()).unwrap();
        assert!(track.epochs.get(&(100, 19)).is_none());
        let error = error_components(track.epochs[&(100, 20)].unwrap(), [0.0, 6.0, 8.0]).unwrap();
        assert_eq!(error, [5.0, -2.0, 29.0_f64.sqrt()]);
        data["metadata"]["reference_point"] = json!("different antenna");
        assert!(Track::read(&data.to_string()).is_err());
        data["metadata"]["reference_point"] = json!("rinex_antenna_phase_centre");
        let duplicate = data["epochs"][0].clone();
        data["epochs"].as_array_mut().unwrap().push(duplicate);
        assert!(Track::read(&data.to_string()).is_err());
    }

    #[test]
    fn declares_gain_only_when_reference_error_cannot_explain_the_change() {
        for (before, after, status) in [
            (2.0, 1.0, "improvement_exceeds_reference_bound"),
            (1.0, 2.0, "degradation_exceeds_reference_bound"),
            (0.0, 0.1, "unresolved_within_reference_bound"),
        ] {
            assert_eq!(
                GainInterval::from_p95(before, after, 0.2).unwrap().status,
                status
            );
        }
    }

    #[test]
    fn bounded_velocity_pairs_require_error_clock_and_acceleration_evidence() {
        let mut text = json!({"metadata":{
            "schema":"leopnt.gnss-velocity-reference/v1", "source":"synthetic velocity",
            "coordinate_frame":"WGS84_ECEF", "reference_point":"rinex_antenna_phase_centre",
            "reference_point_alignment_source":"synthetic common point", "time_alignment_source":"synthetic GPST",
            "shares_raw_observations":false,
            "timing_budget":{
                "pairing_tolerance_picoseconds":20_000_000_000_u64,
                "relative_clock_bound_picoseconds":5_000_000_000_u64,
                "relative_clock_bound_source":"synthetic synchronization",
                "reference_acceleration_bound_m_s2":1,
                "acceleration_bound_source":"synthetic acceleration bound",
            }
        }, "epochs":[]});
        assert!(Track::read(&text.to_string()).is_err());
        text["metadata"]["error_bound"] =
            json!({"source":"synthetic reference accuracy","spatial_upper_m_s":0.01});
        let track = Track::read(&text.to_string()).unwrap();
        let timing = track.metadata.timing_budget.unwrap();
        assert!((timing.added_speed_bound(20_000_000_000) - 0.025).abs() < 1e-12);
        text["metadata"]["antenna_lever_arm"] = json!({
            "source":"synthetic surveyed lever arm", "source_reference_point":"synthetic IMU",
            "source_to_antenna_frd_m":[1.0, 0.0, 0.0]
        });
        let position = [crate::geodesy::WGS84_A, 0.0, 0.0];
        text["epochs"] = json!([
            {"gps_seconds":100, "gps_picoseconds":0, "position_ecef_m":position,
                "velocity_ecef_m_s":[0.0, 0.0, 0.0]},
            {"gps_seconds":100, "gps_picoseconds":10_000_000_000_u64, "position_ecef_m":position,
                "velocity_ecef_m_s":[0.0, 0.0, 0.0], "body_state":{
                    "frd_to_ecef_quaternion_wxyz":[1.0, 0.0, 0.0, 0.0],
                    "angular_velocity_relative_to_ecef_frd_rad_s":[0.0, 0.0, 0.0]}}
        ]);
        let evaluation = Evaluation::new(&text.to_string(), false, [Some((100, 0))].into_iter());
        let pairing = evaluation.pairing.unwrap();
        assert!(pairing.at(0).is_none());
        assert_eq!(json!(pairing.coverage)["ambiguous_observation_epochs"], 1);
        text["epochs"].as_array_mut().unwrap().remove(0);
        let evaluation = Evaluation::new(&text.to_string(), false, [Some((100, 0))].into_iter());
        assert!(evaluation.pairing.unwrap().at(0).is_some());

        text["metadata"]["timing_budget"]["acceleration_bound_source"] = json!(" ");
        assert!(Track::read(&text.to_string()).is_err());
    }
}
