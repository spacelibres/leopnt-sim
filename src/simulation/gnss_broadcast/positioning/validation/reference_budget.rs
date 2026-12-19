//! Deterministic scoring intervals from declared bounds on the reference.
use super::{super::Coordinates, PositionErrors};
use crate::bits::sha256_hex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::simulation::gnss_broadcast::positioning) enum Binding {
    SurveyedStatic { coordinates: Coordinates },
    RtkFixedGpstEcef { sha256: String },
    IndependentTrajectoryGpstEcef { sha256: String },
}

impl Binding {
    pub(in crate::simulation::gnss_broadcast::positioning) fn independent_trajectory(
        text: &str,
    ) -> Option<Self> {
        sha256_hex(text.as_bytes()).map(|sha256| Self::IndependentTrajectoryGpstEcef { sha256 })
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn for_input(
        station: Option<Coordinates>,
        rtk_text: Option<&str>,
    ) -> Option<Self> {
        rtk_text
            .and_then(|text| sha256_hex(text.as_bytes()))
            .map(|sha256| Self::RtkFixedGpstEcef { sha256 })
            .or_else(|| station.map(|coordinates| Self::SurveyedStatic { coordinates }))
    }

    fn matches(&self, active: &Self) -> bool {
        match (self, active) {
            (
                Self::SurveyedStatic {
                    coordinates: planned,
                },
                Self::SurveyedStatic {
                    coordinates: actual,
                },
            ) => planned == actual,
            (
                Self::RtkFixedGpstEcef { sha256: planned },
                Self::RtkFixedGpstEcef { sha256: actual },
            )
            | (
                Self::IndependentTrajectoryGpstEcef { sha256: planned },
                Self::IndependentTrajectoryGpstEcef { sha256: actual },
            ) => planned.eq_ignore_ascii_case(actual),
            _ => false,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Component {
    source: String,
    horizontal_m: f64,
    up_m: f64,
}

impl Component {
    fn bound(&self) -> Option<[f64; 2]> {
        let values = [self.horizontal_m, self.up_m];
        (!self.source.trim().is_empty() && values.iter().all(|&value| nonnegative(value)))
            .then_some(values)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClockAlignment {
    source: String,
    relative_clock_bound_ms: f64,
    reference_speed_bound_m_s: Option<f64>,
    speed_bound_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_pairing_tolerance_picoseconds: Option<u64>,
}

impl ClockAlignment {
    fn displacement_bound_m(&self, separation_picoseconds: u64) -> Option<f64> {
        if self.source.trim().is_empty() || !nonnegative(self.relative_clock_bound_ms) {
            return None;
        }
        if self.relative_clock_bound_ms == 0.0 && separation_picoseconds == 0 {
            return Some(0.0);
        }
        let speed = self
            .reference_speed_bound_m_s
            .filter(|&value| nonnegative(value))?;
        self.speed_bound_source
            .as_deref()
            .filter(|source| !source.trim().is_empty())?;
        Some((self.relative_clock_bound_ms * 1e-3 + separation_picoseconds as f64 * 1e-12) * speed)
    }
}

fn nonnegative(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SharedInputs {
    raw_observations: Option<bool>,
    reference_station: Option<bool>,
    time_source: Option<bool>,
}

impl SharedInputs {
    fn status(&self) -> &'static str {
        let links = [
            self.raw_observations,
            self.reference_station,
            self.time_source,
        ];
        if links.contains(&Some(true)) {
            "declared_shared"
        } else if links.contains(&None) {
            "unconfirmed"
        } else {
            "declared_distinct"
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Budget {
    schema: String,
    source: String,
    coordinate_frame: String,
    antenna_reference_point: String,
    reference: Binding,
    position: Option<Component>,
    frame_alignment: Option<Component>,
    antenna_alignment: Option<Component>,
    clock_alignment: Option<ClockAlignment>,
    #[serde(default)]
    shared_inputs: SharedInputs,
}

impl Budget {
    pub(in crate::simulation::gnss_broadcast::positioning) fn pairing_bounds(
        &self,
        active: Option<&Binding>,
    ) -> Result<Option<(u64, u64)>, &'static str> {
        let Some(clock) = self.clock_alignment.as_ref() else {
            return Ok(None);
        };
        let Some(tolerance) = clock
            .reference_pairing_tolerance_picoseconds
            .filter(|&tolerance| tolerance > 0)
        else {
            return Ok(None);
        };
        let reference = active
            .filter(|active| self.reference.matches(active))
            .filter(|reference| !matches!(reference, Binding::SurveyedStatic { .. }))
            .ok_or("参考历元容差需要绑定本次独立轨迹的误差预算")?;
        if self.shared_inputs.raw_observations != Some(false) {
            return Err("参考历元容差需要声明两路原始观测独立");
        }
        self.declared_position_bound(reference, tolerance)?;
        let uncertainty = (clock.relative_clock_bound_ms * 1e9).ceil();
        if uncertainty >= u64::MAX as f64 {
            return Err("相对时标上界超出参考历元配对的可表示范围");
        }
        Ok(Some((tolerance, uncertainty as u64)))
    }

    fn declared_position_bound(
        &self,
        reference: &Binding,
        separation_picoseconds: u64,
    ) -> Result<[f64; 3], &'static str> {
        if self.schema != "leopnt.gnss-reference-budget/v1" {
            return Err("参考预算格式需为 leopnt.gnss-reference-budget/v1");
        }
        if [
            &self.source,
            &self.coordinate_frame,
            &self.antenna_reference_point,
        ]
        .iter()
        .any(|value| value.trim().is_empty())
        {
            return Err("参考预算需注明来源、坐标框架和已对齐的天线参考点");
        }
        let position = self
            .position
            .as_ref()
            .and_then(Component::bound)
            .ok_or("缺少有来源的参考位置水平和垂直误差上界")?;
        let frame = self
            .frame_alignment
            .as_ref()
            .and_then(Component::bound)
            .ok_or("缺少有来源的坐标框架对齐误差上界")?;
        let antenna = self
            .antenna_alignment
            .as_ref()
            .and_then(Component::bound)
            .ok_or("缺少有来源的天线参考点对齐误差上界")?;
        let time_m = match reference {
            Binding::SurveyedStatic { .. } => 0.0,
            Binding::RtkFixedGpstEcef { .. } | Binding::IndependentTrajectoryGpstEcef { .. } => {
                self.clock_alignment
                    .as_ref()
                    .and_then(|alignment| alignment.displacement_bound_m(separation_picoseconds))
                    .ok_or("动态参考缺少有来源的相对时标上界，或缺少独立的参考速度上界")?
            }
        };
        let horizontal = position[0] + frame[0] + antenna[0] + time_m;
        let up = position[1] + frame[1] + antenna[1] + time_m;
        // The timing allowance is a spatial distance bound, applied only once.
        let spatial = position[0].hypot(position[1])
            + frame[0].hypot(frame[1])
            + antenna[0].hypot(antenna[1])
            + time_m;
        let bounds = [horizontal, up, spatial];
        bounds
            .iter()
            .all(|&value| nonnegative(value))
            .then_some(bounds)
            .ok_or("参考误差上界之和超出有限范围")
    }
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct BudgetReport {
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    reference_binding_matches: Option<bool>,
    dependence: &'static str,
    declared_budget: Budget,
    combined_position_upper_bounds_m: Option<[f64; 3]>,
    position_error_intervals: Option<ErrorIntervals>,
}

impl BudgetReport {
    pub(in crate::simulation::gnss_broadcast::positioning) fn raw_observations_declared_distinct(
        &self,
    ) -> bool {
        self.declared_budget.shared_inputs.raw_observations == Some(false)
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn p95_limits(
        &self,
        errors: &PositionErrors,
    ) -> Option<([f64; 3], [f64; 3])> {
        let p95 = self.intervals(errors)?.p95_m;
        Some((p95.lower_m, p95.upper_m))
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn evaluate(
        budget: &Budget,
        active: Option<&Binding>,
        errors: &PositionErrors,
        separation_picoseconds: u64,
    ) -> Self {
        let matched = active.map(|reference| budget.reference.matches(reference));
        let bounds = match (matched, active) {
            (Some(true), Some(reference)) => {
                budget.declared_position_bound(reference, separation_picoseconds)
            }
            (Some(false), _) => Err("预算所绑定的参考与本次解算不一致"),
            _ => Err("缺少可与预算核对的当前参考"),
        };
        let mut report = Self {
            status: if bounds.is_ok() {
                "available"
            } else {
                "unavailable"
            },
            reason: bounds
                .as_ref()
                .err()
                .copied()
                .unwrap_or("已应用与本次参考匹配的用户声明误差上界"),
            provenance: "derived_from_declared_upper_bounds",
            reference_binding_matches: matched,
            dependence: budget.shared_inputs.status(),
            declared_budget: budget.clone(),
            combined_position_upper_bounds_m: bounds.ok(),
            position_error_intervals: None,
        };
        report.position_error_intervals = report.intervals(errors);
        report
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn intervals(
        &self,
        errors: &PositionErrors,
    ) -> Option<ErrorIntervals> {
        let bounds = self.combined_position_upper_bounds_m?;
        let interval = |error: [f64; 3]| AxisInterval::with_bound(error, bounds);
        Some(ErrorIntervals {
            axis_order: ["horizontal", "absolute_up", "spatial"],
            p50_m: interval(errors.p50_m?)?,
            p95_m: interval(errors.p95_m?)?,
        })
    }
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct ErrorIntervals {
    axis_order: [&'static str; 3],
    p50_m: AxisInterval,
    pub(in crate::simulation::gnss_broadcast::positioning) p95_m: AxisInterval,
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct AxisInterval {
    lower_m: [f64; 3],
    upper_m: [f64; 3],
}

impl AxisInterval {
    fn with_bound(error: [f64; 3], bound: [f64; 3]) -> Option<Self> {
        let upper_m = std::array::from_fn(|i| error[i] + bound[i]);
        upper_m.iter().all(|value| value.is_finite()).then(|| Self {
            lower_m: std::array::from_fn(|i| (error[i] - bound[i]).max(0.0)),
            upper_m,
        })
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn gain_over(
        &self,
        candidate: &Self,
    ) -> GainInterval {
        let lower_m = std::array::from_fn(|i| self.lower_m[i] - candidate.upper_m[i]);
        let upper_m = std::array::from_fn(|i| self.upper_m[i] - candidate.lower_m[i]);
        let conclusion = std::array::from_fn(|i| {
            if lower_m[i] > 0.0 {
                "improvement_exceeds_bound"
            } else if upper_m[i] < 0.0 {
                "degradation_exceeds_bound"
            } else {
                "unresolved_within_bound"
            }
        });
        GainInterval {
            lower_m,
            upper_m,
            conclusion,
        }
    }
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct GainInterval {
    lower_m: [f64; 3],
    upper_m: [f64; 3],
    conclusion: [&'static str; 3],
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn budget(reference: &Binding) -> Budget {
        serde_json::from_value(json!({
            "schema":"leopnt.gnss-reference-budget/v1",
            "source":"synthetic budget",
            "coordinate_frame":"aligned Earth-fixed test frame",
            "antenna_reference_point":"same test phase center",
            "reference":reference,
            "position":{"source":"test survey", "horizontal_m":0.3, "up_m":0.4},
            "frame_alignment":{"source":"test frame tie", "horizontal_m":0.03, "up_m":0.04},
            "antenna_alignment":{"source":"same synthetic point", "horizontal_m":0, "up_m":0},
        }))
        .unwrap()
    }

    #[test]
    fn bounded_pairing_requires_a_bound_reference_and_independent_speed() {
        let rtk = Binding::for_input(None, Some("test reference track")).unwrap();
        let wrong = Binding::for_input(None, Some("different track")).unwrap();
        let mut declared = budget(&rtk);
        assert_eq!(declared.pairing_bounds(Some(&rtk)), Ok(None));
        declared.clock_alignment = Some(ClockAlignment {
            source: "synthetic alignment".into(),
            relative_clock_bound_ms: 5.0,
            reference_speed_bound_m_s: None,
            speed_bound_source: None,
            reference_pairing_tolerance_picoseconds: Some(10_000_000_000),
        });
        assert!(declared.pairing_bounds(Some(&rtk)).is_err());
        declared.shared_inputs.raw_observations = Some(false);
        assert!(declared.pairing_bounds(Some(&rtk)).is_err());
        let alignment = declared.clock_alignment.as_mut().unwrap();
        alignment.reference_speed_bound_m_s = Some(4.0);
        alignment.speed_bound_source = Some("synthetic maximum speed".into());
        assert!(declared.pairing_bounds(Some(&wrong)).is_err());
        assert_eq!(
            declared.pairing_bounds(Some(&rtk)),
            Ok(Some((10_000_000_000, 5_000_000_000)))
        );
        let bound = declared
            .declared_position_bound(&rtk, 10_000_000_000)
            .unwrap();
        assert!((bound[2] - 0.61).abs() < 1e-12);
    }

    #[test]
    fn requires_matching_reference_and_bounds_clock_displacement_without_assuming_independence() {
        let rtk = Binding::for_input(None, Some("test reference track")).unwrap();
        let replacement = Binding::for_input(None, Some("different test reference track")).unwrap();
        let mut declared = budget(&rtk);
        let errors = PositionErrors::from_samples([[0.2, -1.0, 1.1]]);
        let missing = BudgetReport::evaluate(&declared, Some(&rtk), &errors, 0);
        assert!(missing.combined_position_upper_bounds_m.is_none());
        declared.clock_alignment = Some(ClockAlignment {
            source: "test synchronization".into(),
            relative_clock_bound_ms: 25.0,
            reference_speed_bound_m_s: Some(4.0),
            speed_bound_source: Some("test trajectory speed bound".into()),
            reference_pairing_tolerance_picoseconds: None,
        });
        declared.shared_inputs.time_source = Some(true);
        let measured = BudgetReport::evaluate(&declared, Some(&rtk), &errors, 0);
        assert_eq!(measured.dependence, "declared_shared");
        assert_eq!(measured.reference_binding_matches, Some(true));
        for (bound, expected) in measured
            .combined_position_upper_bounds_m
            .unwrap()
            .into_iter()
            .zip([0.43, 0.54, 0.65])
        {
            assert!((bound - expected).abs() < 1e-12);
        }
        let p95 = measured.position_error_intervals.unwrap().p95_m;
        assert_eq!(p95.lower_m[0], 0.0);
        assert!((p95.upper_m[2] - 1.75).abs() < 1e-12);
        let mismatch = BudgetReport::evaluate(&declared, Some(&replacement), &errors, 0);
        assert_eq!(mismatch.reference_binding_matches, Some(false));
        assert!(mismatch.position_error_intervals.is_none());
        let station = Binding::for_input(
            Some(Coordinates {
                longitude_deg: 0.0,
                latitude_deg: 0.0,
                ellipsoid_height_m: 140.0,
            }),
            None,
        )
        .unwrap();
        let surveyed = BudgetReport::evaluate(&budget(&station), Some(&station), &errors, 0);
        assert!((surveyed.combined_position_upper_bounds_m.unwrap()[2] - 0.55).abs() < 1e-12);
    }

    #[test]
    fn only_calls_a_paired_gain_or_degradation_when_the_signed_interval_excludes_zero() {
        let baseline = AxisInterval::with_bound([1.0; 3], [0.1; 3]).unwrap();
        let candidate = AxisInterval::with_bound([0.3, 0.95, 1.4], [0.1; 3]).unwrap();
        let gains = baseline.gain_over(&candidate);
        assert_eq!(
            gains.conclusion,
            [
                "improvement_exceeds_bound",
                "unresolved_within_bound",
                "degradation_exceeds_bound",
            ]
        );
        assert!((gains.lower_m[0] - 0.5).abs() < 1e-12);
        assert!((gains.upper_m[2] + 0.2).abs() < 1e-12);
    }
}
