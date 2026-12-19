//! Independent RF-marker time compared with the decoded Code 5 message stamp.
use super::{orbit_geometry, Pair, Time, Value};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    marker_reference: String,
    uncertainty_source: Option<String>,
    physical_minus_message_bound_ns: Option<f64>,
    arrival_minus_emission_bound_ns: Option<[Option<f64>; 2]>,
    continuity_id: Option<String>,
}

#[derive(Serialize)]
struct StationClosure {
    decoded_stamp_vacuum_residual_ns: f64,
    independent_emission_broadcast_geometry_residual_ns: Option<f64>,
    independent_emission_and_orbit_residual_ns: Option<f64>,
    independent_emission_and_orbit_residual_interval_ns: Option<[f64; 2]>,
    reason: Option<&'static str>,
    interval_reason: Option<&'static str>,
}

pub(super) struct Sample {
    offset_ns: f64,
    pub(super) offset_bound_ns: Option<f64>,
    pub(super) emission: Time,
    pub(super) continuity_id: Option<String>,
    closures: [Option<[f64; 2]>; 2],
}

fn station_closure(
    arrival: &Time,
    emission: &Time,
    message_ns: u64,
    broadcast_transit_ns: f64,
    independent_orbit: Option<(f64, f64)>,
    timing_bound_ns: Option<f64>,
) -> StationClosure {
    let mut result = StationClosure {
        decoded_stamp_vacuum_residual_ns: arrival.since_epoch_ns(message_ns) - broadcast_transit_ns,
        independent_emission_broadcast_geometry_residual_ns: None,
        independent_emission_and_orbit_residual_ns: None,
        independent_emission_and_orbit_residual_interval_ns: None,
        reason: None,
        interval_reason: None,
    };
    let elapsed = arrival.difference_ns(emission);
    let ordering_reason = match timing_bound_ns {
        Some(bound) if elapsed + bound <= 0.0 => Some("physical_emission_not_before_arrival"),
        Some(bound) if elapsed - bound <= 0.0 => Some("emission_arrival_order_uncertain"),
        None if elapsed <= 0.0 => Some("nonpositive_nominal_emission_to_arrival_interval"),
        _ => None,
    };
    if let Some(reason) = ordering_reason {
        result.reason = Some(reason);
        result.interval_reason = Some(reason);
        return result;
    }
    result.independent_emission_broadcast_geometry_residual_ns =
        Some(elapsed - broadcast_transit_ns);
    let Some((orbit_transit_ns, orbit_bound_ns)) = independent_orbit else {
        result.reason = Some("independent_orbit_geometry_required_for_station_closure");
        result.interval_reason = result.reason;
        return result;
    };
    let closure = elapsed - orbit_transit_ns;
    result.independent_emission_and_orbit_residual_ns = Some(closure);
    if let Some(timing_bound) = timing_bound_ns {
        let bound = timing_bound + orbit_bound_ns;
        let interval = [closure - bound, closure + bound];
        if interval.iter().all(|value| value.is_finite()) {
            result.independent_emission_and_orbit_residual_interval_ns = Some(interval);
        } else {
            result.interval_reason =
                Some("station_vacuum_closure_interval_outside_numeric_support");
        }
    } else {
        result.interval_reason = Some("independent_arrival_to_emission_time_bound_missing");
    }
    result
}

pub(super) fn compare(
    evidence: &Value,
    emission: &Time,
    message_ns: u64,
    pair: &Pair,
    independent: Option<orbit_geometry::Comparison>,
) -> Result<(Sample, Value), &'static str> {
    let input = Input::deserialize(evidence).map_err(|_| "invalid_emission_timing_evidence")?;
    if input.marker_reference != "matched_pss_timing_marker" {
        return Err("emission_timing_marker_mismatch");
    }
    let arrival_bounds = input.arrival_minus_emission_bound_ns.unwrap_or([None; 2]);
    let mut bounds = std::iter::once(input.physical_minus_message_bound_ns)
        .chain(arrival_bounds)
        .flatten()
        .peekable();
    if (bounds.peek().is_some()
        && !input
            .uncertainty_source
            .as_ref()
            .is_some_and(|source| !source.trim().is_empty()))
        || bounds.any(|value| !value.is_finite() || value < 0.0)
    {
        return Err("invalid_emission_timing_bound_or_source");
    }
    let offset_ns = emission.since_epoch_ns(message_ns);
    let offset_interval = input
        .physical_minus_message_bound_ns
        .map(|bound| [offset_ns - bound, offset_ns + bound]);
    if offset_interval.is_some_and(|interval| interval.iter().any(|value| !value.is_finite())) {
        return Err("emission_message_offset_interval_outside_numeric_support");
    }
    let arrivals = [&pair.reference_time, &pair.second_time];
    let [reference, second] = std::array::from_fn(|i| {
        station_closure(
            arrivals[i],
            emission,
            message_ns,
            pair.vacuum_ns[i],
            independent.map(|geometry| geometry.station_vacuum_path_ns(i)),
            arrival_bounds[i],
        )
    });
    if [&reference, &second]
        .iter()
        .any(|station| station.reason == Some("physical_emission_not_before_arrival"))
    {
        return Err("physical_emission_not_before_arrival");
    }
    let closures = [&reference, &second].map(|station| {
        station
            .independent_emission_and_orbit_residual_ns
            .map(|residual| [station.decoded_stamp_vacuum_residual_ns, residual])
    });
    let continuity_id = input.continuity_id.filter(|id| !id.trim().is_empty());
    Ok((
        Sample {
            offset_ns,
            offset_bound_ns: input.physical_minus_message_bound_ns,
            emission: *emission,
            continuity_id: continuity_id.clone(),
            closures,
        },
        json!({
            "status":"available","reason":null,"provenance":"derived",
            "marker_reference":input.marker_reference,"physical_emission_epoch":emission.as_json(),
            "continuity_id":continuity_id,
            "physical_minus_message_ns":offset_ns,
            "physical_minus_message_interval_ns":offset_interval,
            "offset_interval_reason":offset_interval.is_none().then_some("physical_to_message_time_bound_missing"),
            "uncertainty_source":input.uncertainty_source,
            "arrival_minus_emission_bound_ns":arrival_bounds,
            "station_vacuum_closure":{"reference":reference,"second_station":second},
        }),
    ))
}

pub(super) fn unavailable(reason: &str) -> Value {
    json!({"status":"unavailable","reason":reason,"physical_minus_message_ns":null,
        "physical_minus_message_interval_ns":null,"station_vacuum_closure":null})
}

#[derive(Default)]
pub(super) struct Profile {
    corroborated: usize,
    offsets: Vec<f64>,
    bounded: usize,
    station_residuals: [Vec<[f64; 2]>; 2],
}

impl Profile {
    pub(super) fn observe(&mut self, corroborated: Option<bool>, sample: Option<&Sample>) {
        self.corroborated += usize::from(corroborated == Some(true));
        if let Some(sample) = sample {
            self.offsets.push(sample.offset_ns);
            self.bounded += usize::from(sample.offset_bound_ns.is_some());
            for (residuals, closure) in self.station_residuals.iter_mut().zip(sample.closures) {
                residuals.extend(closure);
            }
        }
    }

    pub(super) fn report(mut self) -> Value {
        let count = self.offsets.len();
        let (status, reason) = if self.corroborated == 0 {
            (
                "unavailable",
                Some("no_corroborated_timing_pair_for_emission_timing"),
            )
        } else if count == 0 {
            (
                "unavailable",
                Some("no_corroborated_pair_with_independent_emission_timing"),
            )
        } else if count < self.corroborated {
            (
                "partial",
                Some("some_corroborated_pairs_lack_independent_emission_timing"),
            )
        } else {
            ("available", None)
        };
        self.offsets.sort_by(f64::total_cmp);
        let median = (count > 0).then(|| super::median(&self.offsets));
        self.offsets
            .iter_mut()
            .for_each(|value| *value = value.abs());
        let p95 = absolute_p95(self.offsets);
        let [reference, second] = self.station_residuals.map(|rows| {
            let p95 = |i: usize| absolute_p95(rows.iter().map(|x| x[i].abs()).collect());
            json!({"paired_frames":rows.len(),"decoded_stamp_vacuum_residual_abs_p95_ns":p95(0),
                "independent_emission_and_orbit_residual_abs_p95_ns":p95(1)})
        });
        json!({
            "status":status,"reason":reason,"provenance":"derived",
            "corroborated_pairs":self.corroborated,"scored_pairs":count,"pairs_with_offset_interval":self.bounded,
            "physical_minus_message_median_ns":median,"physical_minus_message_abs_p95_ns":p95,
            "station_vacuum_closure":{"reference":reference,"second_station":second},
        })
    }
}

fn absolute_p95(mut magnitudes: Vec<f64>) -> Option<f64> {
    magnitudes.sort_by(f64::total_cmp);
    (!magnitudes.is_empty()).then(|| magnitudes[(95 * magnitudes.len()).div_ceil(100) - 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iq::station_pair::emission_changes::Settings;

    fn sample(
        offset_ns: u64,
        fraction_ns: f64,
        bound: Option<f64>,
        continuity: Option<&str>,
    ) -> Sample {
        let gps_ns = (1_420_000_000_000_000_000 + offset_ns).to_string();
        Sample {
            offset_ns: 0.0,
            offset_bound_ns: bound,
            emission: Time::from_json(&json!({"gps_ns":gps_ns,"fraction_ns":fraction_ns})).unwrap(),
            continuity_id: continuity.map(str::to_owned),
            closures: [None; 2],
        }
    }

    fn settings(maximum_interval_s: f64, limit: f64) -> Settings {
        Settings::read(Some(json!({"maximum_interval_s":maximum_interval_s,
            "alert_absolute_offset_change_ns":limit})))
        .unwrap()
    }

    #[test]
    fn estimates_bounded_pss_offset_changes_at_fractional_epochs() {
        let previous = sample(0, 0.125, Some(1.0), Some("confirmed segment"));
        let mut current = sample(200_000_030, 0.625, Some(2.0), Some("confirmed segment"));
        let compare = |current: &Sample, limit| {
            let result = settings(0.5, limit).compare(
                Some(&previous),
                Some(current),
                200_000_000,
                true,
                false,
            );
            serde_json::to_value(result.unwrap()).unwrap()
        };
        let definite = compare(&current, 25.0);
        assert_eq!(definite["offset_change_ns"], 30.5);
        assert_eq!(definite["offset_change_interval_ns"], json!([27.5, 33.5]));
        assert_eq!(definite["mean_offset_rate_ns_s"], 152.5);
        assert_eq!(
            definite["mean_offset_rate_interval_ns_s"],
            json!([137.5, 167.5])
        );
        assert_eq!(definite["alert"], "above_limit");
        assert_eq!(compare(&current, 33.5)["alert"], "within_limit");
        assert_eq!(compare(&current, 30.0)["alert"], "indeterminate");

        let negative = sample(199_999_970, 0.625, Some(2.0), Some("confirmed segment"));
        let negative = compare(&negative, 25.0);
        assert_eq!(negative["offset_change_interval_ns"], json!([-32.5, -26.5]));
        assert_eq!(negative["alert"], "above_limit");

        current.offset_bound_ns = None;
        let nominal = compare(&current, 25.0);
        assert_eq!(nominal["offset_change_ns"], 30.5);
        assert!(nominal["offset_change_interval_ns"].is_null());
        assert_eq!(nominal["alert"], "unavailable_without_bounds");
    }

    #[test]
    fn excludes_pss_comparisons_across_gaps_or_unconfirmed_continuity() {
        let previous = sample(0, 0.0, Some(1.0), Some("confirmed segment"));
        let current = sample(200_000_000, 0.0, Some(2.0), Some("confirmed segment"));
        let compare = |current: Option<&Sample>| {
            settings(0.25, 25.0)
                .compare(Some(&previous), current, 200_000_000, true, false)
                .err()
        };
        assert_eq!(compare(None), Some("adjacent_emission_timing_missing"));
        assert_eq!(
            compare(Some(&sample(200_000_000, 0.0, Some(2.0), None))),
            Some("emission_continuity_not_declared")
        );
        assert_eq!(
            compare(Some(&sample(
                200_000_000,
                0.0,
                Some(2.0),
                Some("new segment")
            ))),
            Some("emission_continuity_changed")
        );
        assert_eq!(
            compare(Some(&sample(
                300_000_000,
                0.0,
                Some(2.0),
                Some("confirmed segment")
            ))),
            Some("emission_comparison_interval_exceeds_limit")
        );
        assert_eq!(
            settings(0.200000001, 25.0)
                .compare(Some(&previous), Some(&current), 200_000_000, true, false)
                .err(),
            Some("emission_comparison_interval_order_or_limit_uncertain")
        );
        assert_eq!(
            settings(0.25, 25.0)
                .compare(Some(&previous), Some(&current), 200_000_000, false, false)
                .err(),
            Some("nonincreasing_emission_comparison_epochs")
        );
        assert_eq!(
            settings(0.25, 25.0)
                .compare(Some(&previous), Some(&current), 200_000_000, true, true)
                .err(),
            Some("receiver_calibration_changed")
        );
    }
}
