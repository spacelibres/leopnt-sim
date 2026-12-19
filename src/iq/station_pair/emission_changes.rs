//! Within-path changes of independently witnessed PSS time versus message time.
use super::emission_timing::Sample;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    maximum_interval_s: f64,
    alert_absolute_offset_change_ns: Option<f64>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Alert {
    WithinLimit,
    AboveLimit,
    Indeterminate,
    UnavailableWithoutBounds,
}

#[derive(Serialize)]
pub(super) struct Change {
    message_interval_s: f64,
    emission_interval_s: f64,
    emission_interval_bounds_s: Option<[f64; 2]>,
    offset_change_ns: f64,
    offset_change_interval_ns: Option<[f64; 2]>,
    mean_offset_rate_ns_s: f64,
    mean_offset_rate_interval_ns_s: Option<[f64; 2]>,
    alert: Option<Alert>,
}

impl Settings {
    pub(super) fn read(value: Option<Value>) -> Result<Self, &'static str> {
        let settings: Self =
            serde_json::from_value(value.ok_or("emission_change_settings_missing")?)
                .map_err(|_| "invalid_emission_change_settings")?;
        let gap = settings.maximum_interval_s;
        if !gap.is_finite()
            || gap <= 0.0
            || !(gap * 1e9).is_finite()
            || settings
                .alert_absolute_offset_change_ns
                .is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err("invalid_emission_change_settings");
        }
        Ok(settings)
    }

    pub(super) fn compare(
        self,
        previous: Option<&Sample>,
        current: Option<&Sample>,
        message_delta_ns: i128,
        ordered_arrivals: bool,
        calibration_changed: bool,
    ) -> Result<Change, &'static str> {
        let (Some(previous), Some(current)) = (previous, current) else {
            return Err("adjacent_emission_timing_missing");
        };
        let (Some(previous_id), Some(current_id)) =
            (&previous.continuity_id, &current.continuity_id)
        else {
            return Err("emission_continuity_not_declared");
        };
        if previous_id != current_id {
            return Err("emission_continuity_changed");
        }
        if calibration_changed {
            return Err("receiver_calibration_changed");
        }
        let message_ns = message_delta_ns as f64;
        let current_whole = current.emission.whole_gps_ns();
        let previous_whole = previous.emission.whole_gps_ns();
        let whole_delta = i128::from(current_whole) - i128::from(previous_whole);
        let fraction_delta = current.emission.since_epoch_ns(current_whole)
            - previous.emission.since_epoch_ns(previous_whole);
        let emission_ns = whole_delta as f64 + fraction_delta;
        if !ordered_arrivals || message_delta_ns <= 0 || emission_ns <= 0.0 {
            return Err("nonincreasing_emission_comparison_epochs");
        }
        let error_bound = previous
            .offset_bound_ns
            .zip(current.offset_bound_ns)
            .map(|(a, b)| a + b);
        if error_bound.is_some_and(|bound| !bound.is_finite()) {
            return Err("emission_change_outside_numeric_support");
        }
        let maximum_ns = self.maximum_interval_s * 1e9;
        let enclose = |value| error_bound.map(|bound| [value - bound, value + bound]);
        let emission_bounds = enclose(emission_ns);
        let [emission_lower, emission_upper] = emission_bounds.unwrap_or([emission_ns; 2]);
        if message_ns > maximum_ns || emission_lower > maximum_ns {
            return Err("emission_comparison_interval_exceeds_limit");
        }
        if emission_lower <= 0.0 || emission_upper > maximum_ns {
            return Err("emission_comparison_interval_order_or_limit_uncertain");
        }
        let message_interval_s = message_ns * 1e-9;
        let change = (whole_delta - message_delta_ns) as f64 + fraction_delta;
        let change_bounds = enclose(change);
        let mean = change / message_interval_s;
        let rate_bounds =
            change_bounds.map(|interval| interval.map(|value| value / message_interval_s));
        if !mean.is_finite()
            || rate_bounds.is_some_and(|bounds| bounds.iter().any(|v| !v.is_finite()))
        {
            return Err("emission_change_outside_numeric_support");
        }
        let alert = self
            .alert_absolute_offset_change_ns
            .map(|limit| match change_bounds {
                Some([lower, upper]) if lower > limit || upper < -limit => Alert::AboveLimit,
                Some([lower, upper]) if lower >= -limit && upper <= limit => Alert::WithinLimit,
                Some(_) => Alert::Indeterminate,
                None => Alert::UnavailableWithoutBounds,
            });
        Ok(Change {
            message_interval_s,
            emission_interval_s: emission_ns * 1e-9,
            emission_interval_bounds_s: emission_bounds
                .map(|interval| interval.map(|ns| ns * 1e-9)),
            offset_change_ns: change,
            offset_change_interval_ns: change_bounds,
            mean_offset_rate_ns_s: mean,
            mean_offset_rate_interval_ns_s: rate_bounds,
            alert,
        })
    }
}

#[derive(Default)]
pub(super) struct Profile {
    failures: BTreeMap<&'static str, usize>,
    rates: Vec<f64>,
    bounded: usize,
    above_limit: usize,
    within_limit: usize,
    indeterminate: usize,
    no_bounds: usize,
}

impl Profile {
    pub(super) fn has_estimates(&self) -> bool {
        !self.rates.is_empty()
    }

    pub(super) fn observe(&mut self, outcome: &Result<Change, &'static str>) {
        match outcome {
            Ok(change) => {
                self.rates.push(change.mean_offset_rate_ns_s);
                self.bounded += usize::from(change.offset_change_interval_ns.is_some());
                match change.alert {
                    Some(Alert::AboveLimit) => self.above_limit += 1,
                    Some(Alert::WithinLimit) => self.within_limit += 1,
                    Some(Alert::Indeterminate) => self.indeterminate += 1,
                    Some(Alert::UnavailableWithoutBounds) => self.no_bounds += 1,
                    None => {}
                }
            }
            Err(reason) => *self.failures.entry(reason).or_default() += 1,
        }
    }

    pub(super) fn report(mut self, settings: Settings) -> Value {
        let count = self.rates.len();
        self.rates.sort_by(f64::total_cmp);
        json!({"candidate_intervals":count + self.failures.values().sum::<usize>(),
            "reported_intervals":count,"bounded_intervals":self.bounded,"rejection_counts":self.failures,
            "median_offset_rate_ns_s":(count > 0).then(|| super::median(&self.rates)),
            "alert_counts":settings.alert_absolute_offset_change_ns.map(|_| json!({
                "above_limit":self.above_limit,"within_limit":self.within_limit,
                "indeterminate":self.indeterminate,"unavailable_without_bounds":self.no_bounds,
            })),
        })
    }
}
