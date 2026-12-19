//! Verify a recorded GNSS evaluation agreement before issuing threshold results.
mod schedule;

use super::{super::Request, Fix, Validation};
use crate::bits::sha256_hex;
use schedule::{Coverage, Schedule};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Submission {
    plan_json: Option<String>,
    expected_plan_sha256: Option<String>,
    prior_record_source: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    schema: String,
    scenario: String,
    inputs: InputIdentity,
    limits: Limits,
    schedule: Option<Schedule>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    minimum_fix_fraction: f64,
    minimum_scored_reference_fraction: f64,
    minimum_scored_epochs: usize,
    maximum_position_p95_m: [f64; 3],
    maximum_no_fix_gap_s: Option<f64>,
}

impl Limits {
    fn valid(self) -> bool {
        let fraction = |value: f64| value > 0.0 && value <= 1.0;
        let bound = |value: f64| value.is_finite() && value >= 0.0;
        fraction(self.minimum_fix_fraction)
            && fraction(self.minimum_scored_reference_fraction)
            && self.minimum_scored_epochs > 0
            && self.maximum_position_p95_m.into_iter().all(bound)
            && self.maximum_no_fix_gap_s.map_or(true, bound)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct InputIdentity {
    schema: String,
    package_version: String,
    runtime_wasm_sha256: Option<String>,
    observation_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_observation_sha256: Option<String>,
    navigation_sha256: Vec<String>,
    rtk_reference_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position_reference_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    velocity_reference_sha256: Option<String>,
    settings_sha256: String,
}

impl InputIdentity {
    fn differences(&self, planned: &Self) -> Vec<&'static str> {
        [
            ("input_schema", self.schema != planned.schema),
            (
                "package_version",
                self.package_version != planned.package_version,
            ),
            (
                "runtime_wasm_sha256",
                self.runtime_wasm_sha256 != planned.runtime_wasm_sha256,
            ),
            (
                "observation_sha256",
                self.observation_sha256 != planned.observation_sha256,
            ),
            (
                "original_observation_sha256",
                self.original_observation_sha256 != planned.original_observation_sha256,
            ),
            (
                "navigation_sha256",
                self.navigation_sha256 != planned.navigation_sha256,
            ),
            (
                "rtk_reference_sha256",
                self.rtk_reference_sha256 != planned.rtk_reference_sha256,
            ),
            (
                "velocity_reference_sha256",
                self.velocity_reference_sha256 != planned.velocity_reference_sha256,
            ),
            (
                "position_reference_sha256",
                self.position_reference_sha256 != planned.position_reference_sha256,
            ),
            (
                "settings_sha256",
                self.settings_sha256 != planned.settings_sha256,
            ),
        ]
        .into_iter()
        .filter_map(|(key, differs)| differs.then_some(key))
        .collect()
    }
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct InputSnapshot {
    identity: InputIdentity,
    settings: serde_json::Value,
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl InputSnapshot {
    pub(in crate::simulation::gnss_broadcast::positioning) fn capture(
        input: &Request,
        engine_wasm_sha256: Option<&str>,
    ) -> Result<Self, String> {
        let digest = |bytes: &[u8]| {
            sha256_hex(bytes).ok_or_else(|| "无法核对本次解算输入的 SHA-256".to_string())
        };
        // Request serialization excludes the large data files and the
        // acceptance agreement itself. The files get independent digests.
        let settings = serde_json::to_value(input).map_err(|error| error.to_string())?;
        let settings_json = serde_json::to_vec(&settings).map_err(|error| error.to_string())?;
        let identity = InputIdentity {
            schema: "leopnt.gnss-acceptance-inputs/v1".into(),
            package_version: env!("CARGO_PKG_VERSION").into(),
            runtime_wasm_sha256: engine_wasm_sha256
                .filter(|value| valid_sha256(value))
                .map(str::to_ascii_lowercase),
            observation_sha256: digest(input.observation.as_bytes())?,
            original_observation_sha256: input
                .original_observation
                .as_deref()
                .map(|file| digest(file.as_bytes()))
                .transpose()?,
            navigation_sha256: input
                .navigation
                .iter()
                .map(|file| digest(file.as_bytes()))
                .collect::<Result<_, _>>()?,
            rtk_reference_sha256: input
                .rtk_reference
                .as_ref()
                .map(|file| digest(file.as_bytes()))
                .transpose()?,
            position_reference_sha256: input
                .position_reference
                .as_ref()
                .map(|file| digest(file.as_bytes()))
                .transpose()?,
            velocity_reference_sha256: input
                .velocity_reference
                .as_ref()
                .map(|file| digest(file.as_bytes()))
                .transpose()?,
            settings_sha256: digest(&settings_json)?,
        };
        Ok(Self { identity, settings })
    }
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Assessment {
    status: &'static str,
    reason: &'static str,
    scenario: Option<String>,
    plan_sha256: Option<String>,
    recorded_plan_sha256: Option<String>,
    prior_record_source: Option<String>,
    record_timestamp_verified: bool,
    plan_digest_matches: Option<bool>,
    differing_inputs: Vec<&'static str>,
    actual_inputs: InputSnapshot,
    limits: Option<Limits>,
    coverage_basis: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_coverage: Option<Coverage>,
    criteria: Vec<Criterion>,
}

#[derive(Serialize)]
struct Criterion {
    metric: &'static str,
    comparison: &'static str,
    limit: f64,
    lower: Option<f64>,
    upper: Option<f64>,
    status: &'static str,
}

impl Criterion {
    fn minimum(metric: &'static str, limit: f64, observed: Option<f64>) -> Self {
        Self {
            metric,
            comparison: "at_least",
            limit,
            lower: observed,
            upper: observed,
            status: match observed {
                Some(value) if value >= limit => "met",
                Some(_) => "not_met",
                None => "unavailable",
            },
        }
    }

    fn maximum(metric: &'static str, limit: f64, lower: Option<f64>, upper: Option<f64>) -> Self {
        Self {
            metric,
            comparison: "at_most",
            limit,
            lower,
            upper,
            status: if lower.is_some_and(|value| value > limit) {
                "not_met"
            } else if upper.is_some_and(|value| value <= limit) {
                "met"
            } else if lower.is_some() {
                "undetermined"
            } else {
                "unavailable"
            },
        }
    }
}

impl Assessment {
    pub(in crate::simulation::gnss_broadcast::positioning) fn evaluate(
        submission: &Submission,
        actual_inputs: InputSnapshot,
        validation: Option<&Validation>,
        epochs: &[Fix],
    ) -> Self {
        let plan_sha256 = submission
            .plan_json
            .as_deref()
            .and_then(|plan| sha256_hex(plan.as_bytes()));
        let mut assessment = Self {
            status: "unavailable",
            reason: "",
            scenario: None,
            plan_sha256,
            recorded_plan_sha256: submission.expected_plan_sha256.clone(),
            prior_record_source: submission.prior_record_source.clone(),
            record_timestamp_verified: false,
            plan_digest_matches: None,
            differing_inputs: Vec::new(),
            actual_inputs,
            limits: None,
            coverage_basis: None,
            scheduled_coverage: None,
            criteria: Vec::new(),
        };
        let Some(plan_json) = submission.plan_json.as_deref() else {
            return assessment.unavailable("验收约定必须是可读取的 UTF-8 文件");
        };
        let plan: Plan = match serde_json::from_str(plan_json) {
            Ok(plan) => plan,
            Err(_) => return assessment.unavailable("验收约定 JSON 缺少必需字段或格式不正确"),
        };
        assessment.scenario = Some(plan.scenario.clone());
        assessment.limits = Some(plan.limits);
        assessment.differing_inputs = assessment.actual_inputs.identity.differences(&plan.inputs);
        if plan.scenario.trim().is_empty() || !plan.limits.valid() {
            return assessment.unavailable("验收约定需包含有效格式、场景和全部必需门槛");
        }
        assessment.coverage_basis = match (plan.schema.as_str(), plan.schedule) {
            ("leopnt.gnss-acceptance-plan/v1", None) => Some("recorded_epochs"),
            ("leopnt.gnss-acceptance-plan/v2", Some(schedule)) if schedule.valid() => {
                Some("scheduled_epochs")
            }
            ("leopnt.gnss-acceptance-plan/v2", _) => {
                return assessment.unavailable("v2 验收约定需提供有效的 GPST 采样计划");
            }
            _ => return assessment.unavailable("验收约定版本与采样计划字段不匹配"),
        };
        let recorded = submission
            .expected_plan_sha256
            .as_deref()
            .filter(|value| valid_sha256(value));
        assessment.plan_digest_matches = recorded
            .zip(assessment.plan_sha256.as_deref())
            .map(|(declared, actual)| declared.eq_ignore_ascii_case(actual));
        match assessment.plan_digest_matches {
            Some(true) => {}
            Some(false) => return assessment.unavailable("验收约定文件摘要与事先记录不一致"),
            None => return assessment.unavailable("缺少可核对的事先约定文件摘要"),
        }
        if !submission
            .prior_record_source
            .as_ref()
            .is_some_and(|source| !source.trim().is_empty())
        {
            return assessment.unavailable("缺少事先约定摘要的记录来源");
        }
        if assessment
            .actual_inputs
            .identity
            .runtime_wasm_sha256
            .is_none()
        {
            return assessment.unavailable("缺少当前运行的解算模块摘要");
        }
        if !assessment.differing_inputs.is_empty() {
            return assessment.unavailable("当前观测、参考、星历、解算设置或模块与约定不一致");
        }
        let Some(validation) = validation else {
            return assessment.unavailable("缺少本次解算的验收统计");
        };
        assessment.scheduled_coverage = plan.schedule.map(|schedule| schedule.summarize(epochs));
        assessment.score(plan.limits, validation);
        assessment
    }

    fn unavailable(mut self, reason: &'static str) -> Self {
        self.reason = reason;
        self
    }

    fn score(&mut self, limits: Limits, validation: &Validation) {
        let (fix, reference, errors) = match &self.scheduled_coverage {
            Some(schedule) => (
                ("scheduled_fix_fraction", Some(schedule.fix_fraction)),
                (
                    "scheduled_scored_reference_fraction",
                    Some(schedule.scored_reference_fraction),
                ),
                &schedule.position_errors,
            ),
            None => (
                (
                    "recorded_fix_fraction",
                    validation.availability.position_fix_fraction,
                ),
                (
                    "scored_reference_fraction",
                    validation.scored_reference_fraction,
                ),
                &validation.position_errors,
            ),
        };
        self.criteria = vec![
            Criterion::minimum(fix.0, limits.minimum_fix_fraction, fix.1),
            Criterion::minimum(
                reference.0,
                limits.minimum_scored_reference_fraction,
                reference.1,
            ),
            Criterion::minimum(
                "scored_epochs",
                limits.minimum_scored_epochs as f64,
                Some(errors.epochs as f64),
            ),
        ];
        if self
            .criteria
            .iter()
            .any(|criterion| criterion.status != "met")
        {
            self.status = "insufficient_coverage";
            self.reason = "出解覆盖、参考评分覆盖或有效评分历元数量未满足约定";
            return;
        }
        let bounds = validation
            .reference_budget
            .as_ref()
            .filter(|budget| budget.raw_observations_declared_distinct())
            .and_then(|budget| budget.p95_limits(errors));
        for (i, metric) in ["horizontal_p95_m", "absolute_up_p95_m", "spatial_p95_m"]
            .into_iter()
            .enumerate()
        {
            self.criteria.push(Criterion::maximum(
                metric,
                limits.maximum_position_p95_m[i],
                bounds.map(|(lower, _)| lower[i]),
                bounds.map(|(_, upper)| upper[i]),
            ));
        }
        if let Some(limit) = limits.maximum_no_fix_gap_s {
            let (metric, lower, upper) = match &self.scheduled_coverage {
                Some(schedule) => (
                    "longest_unserved_schedule_s",
                    Some(schedule.longest_unserved_s),
                    Some(schedule.longest_unserved_s),
                ),
                None => {
                    let (lower, upper) = validation.availability.no_fix_gap_bounds_s();
                    ("longest_no_fix_gap_s", lower, upper)
                }
            };
            self.criteria
                .push(Criterion::maximum(metric, limit, lower, upper));
        }
        (self.status, self.reason) = if self
            .criteria
            .iter()
            .any(|criterion| criterion.status == "not_met")
        {
            ("criteria_not_met", "至少一项已核对指标超出约定门槛")
        } else if self
            .criteria
            .iter()
            .all(|criterion| criterion.status == "met")
        {
            ("criteria_met", "本批数据满足已核对约定中的指标门槛")
        } else if bounds.is_none() {
            (
                "indeterminate",
                "缺少与本次参考匹配的误差上界或原始观测独立性声明",
            )
        } else {
            (
                "indeterminate",
                "误差范围跨门槛，或记录缺口使断解上界无法确定",
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn input_snapshot_binds_ordered_files_configuration_and_loaded_engine() {
        let base = json!({ "observation": "obs", "navigation": ["first", "second"], "rtk_reference": "rtk" });
        let module = "ab".repeat(32);
        let snapshot = |json| {
            InputSnapshot::capture(&serde_json::from_value(json).unwrap(), Some(&module)).unwrap()
        };
        let original = snapshot(base.clone());
        let encoded = serde_json::to_value(&original).unwrap();
        assert_eq!(encoded["identity"]["runtime_wasm_sha256"], module);
        assert_eq!(
            encoded["identity"]["observation_sha256"],
            sha256_hex(b"obs").unwrap()
        );
        for key in [
            "observation",
            "navigation",
            "rtk_reference",
            "position_reference",
            "velocity_reference",
            "field_acceptance_plan",
        ] {
            assert!(encoded["settings"].get(key).is_none());
        }
        for (key, value, expected) in [
            ("observation", json!("obs2"), "observation_sha256"),
            (
                "navigation",
                json!(["second", "first"]),
                "navigation_sha256",
            ),
            ("rtk_reference", json!("rtk2"), "rtk_reference_sha256"),
            (
                "position_reference",
                json!("independent positions"),
                "position_reference_sha256",
            ),
            (
                "velocity_reference",
                json!("independent rates"),
                "velocity_reference_sha256",
            ),
            ("gps_ionosphere", json!(true), "settings_sha256"),
        ] {
            let mut changed = base.clone();
            changed[key] = value;
            assert_eq!(
                snapshot(changed).identity.differences(&original.identity),
                [expected]
            );
        }
        let changed = InputSnapshot::capture(&serde_json::from_value(base).unwrap(), None).unwrap();
        assert_eq!(
            changed.identity.differences(&original.identity),
            ["runtime_wasm_sha256"]
        );
    }

    #[test]
    fn maximum_threshold_requires_an_upper_bound_to_pass() {
        for (lower, upper, status) in [
            (Some(3.0), Some(4.0), "met"),
            (Some(4.0), Some(5.0), "undetermined"),
            (Some(5.0), Some(6.0), "not_met"),
            (Some(3.0), None, "undetermined"),
            (Some(5.0), None, "not_met"),
            (None, None, "unavailable"),
        ] {
            assert_eq!(
                Criterion::maximum("metric", 4.0, lower, upper).status,
                status
            );
        }
    }
}
