//! Orbit-position contribution to fixed-station differential vacuum geometry.
use super::{finite_magnitude, Pair, Time, Value, C};
use crate::{
    geodesy::{ellipsoid_residual, EARTH_ROTATION_RAD_S},
    simulation::propagation::stationary_range,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PositionEvidence {
    source: String,
    coordinate_frame: String,
    broadcast_position_epoch: Value,
    independent_position_epoch: Value,
    independent_ecef_m: [f64; 3],
    position_error_bound_m: f64,
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Comparison {
    broadcast_minus_independent_ecef_m: [f64; 3],
    orbit_position_difference_m: f64,
    independent_vacuum_transit_ns: [f64; 2],
    independent_vacuum_transit_error_bound_ns: f64,
    independent_geometry_difference_m: f64,
    broadcast_minus_independent_geometry_difference_m: f64,
    broadcast_closure_m: f64,
    independent_orbit_closure_m: f64,
    differential_geometry_error_bound_m: f64,
}

impl Comparison {
    pub(super) fn station_vacuum_path_ns(self, station: usize) -> (f64, f64) {
        (
            self.independent_vacuum_transit_ns[station],
            self.independent_vacuum_transit_error_bound_ns,
        )
    }
}

fn matches_epoch(value: &Value, emission: &Time) -> bool {
    value["gps_ns"].is_string()
        && Time::from_json(value).is_some_and(|epoch| epoch.difference_ns(emission) == 0.0)
}

pub(super) fn compare(
    evidence: &Value,
    physical_emission_epoch: &Time,
    pair: &Pair,
    stations: [[f64; 3]; 2],
) -> Result<(Comparison, Value), &'static str> {
    let input = PositionEvidence::deserialize(evidence)
        .map_err(|_| "invalid_independent_orbit_position_evidence")?;
    if input.coordinate_frame != "WGS84_ECEF" {
        return Err("independent_orbit_position_frame_mismatch");
    }
    if !matches_epoch(&input.broadcast_position_epoch, physical_emission_epoch)
        || !matches_epoch(&input.independent_position_epoch, physical_emission_epoch)
    {
        return Err("orbit_positions_must_share_physical_emission_epoch");
    }
    let reference = input.independent_ecef_m;
    let ellipsoid = ellipsoid_residual(reference);
    if input.source.trim().is_empty()
        || !ellipsoid.is_finite()
        || ellipsoid <= 0.0
        || !input.position_error_bound_m.is_finite()
        || input.position_error_bound_m < 0.0
    {
        return Err("invalid_independent_orbit_position_or_bound");
    }
    let rotation_fraction = EARTH_ROTATION_RAD_S * reference[0].hypot(reference[1]) / C;
    if !(rotation_fraction < 1.0) {
        return Err("independent_orbit_geometry_outside_model_support");
    }
    // The receive-rotation angle varies with light time. Each geometric range
    // changes by at most the position bound divided by (1 - rotation_fraction).
    let path_bound_m = input.position_error_bound_m / (1.0 - rotation_fraction);
    let bound = 2.0 * path_bound_m;
    let path_bound_ns = (path_bound_m / C) * 1e9;
    let [a, b] = stations.map(|site| stationary_range(reference, site, true));
    let (Some((a, _)), Some((b, _))) = (a, b) else {
        return Err("independent_orbit_geometry_outside_model_support");
    };
    let independent_difference = b - a;
    let independent_ns = independent_difference * 1e9 / C;
    let error = std::array::from_fn(|i| pair.satellite_ecef_m[i] - reference[i]);
    let orbit_position_difference =
        finite_magnitude(error).ok_or("independent_orbit_geometry_outside_model_support")?;
    let independent_closure = (pair.observed_ns - independent_ns) * 1e-9 * C;
    if !bound.is_finite()
        || !path_bound_ns.is_finite()
        || !(independent_closure.abs() + bound).is_finite()
    {
        return Err("independent_orbit_geometry_outside_model_support");
    }
    let comparison = Comparison {
        broadcast_minus_independent_ecef_m: error,
        orbit_position_difference_m: orbit_position_difference,
        independent_vacuum_transit_ns: [a, b].map(|range| (range / C) * 1e9),
        independent_vacuum_transit_error_bound_ns: path_bound_ns,
        independent_geometry_difference_m: independent_difference,
        broadcast_minus_independent_geometry_difference_m: (pair.expected_ns - independent_ns)
            * 1e-9
            * C,
        broadcast_closure_m: (pair.observed_ns - pair.expected_ns) * 1e-9 * C,
        independent_orbit_closure_m: independent_closure,
        differential_geometry_error_bound_m: bound,
    };
    Ok((
        comparison,
        json!({
            "status":"available", "reason":null, "provenance":"derived",
            "source":input.source, "coordinate_frame":input.coordinate_frame,
            "physical_emission_epoch":physical_emission_epoch.as_json(),
            "independent_ecef_m":reference, "declared_position_error_bound_m":input.position_error_bound_m,
            "comparison":comparison,
        }),
    ))
}

pub(super) fn unavailable(reason: &str) -> Value {
    json!({"status":"unavailable","reason":reason,"comparison":null})
}

#[derive(Default)]
pub(super) struct Profile {
    corroborated: usize,
    // Broadcast absolute closure, independent absolute closure, then its lower and upper limits.
    absolute_closure_m: [Vec<f64>; 4],
}

impl Profile {
    pub(super) fn observe(&mut self, corroborated: Option<bool>, result: Option<Comparison>) {
        self.corroborated += usize::from(corroborated == Some(true));
        if let Some(result) = result {
            let absolute = result.independent_orbit_closure_m.abs();
            let bound = result.differential_geometry_error_bound_m;
            let values = [
                result.broadcast_closure_m.abs(),
                absolute,
                (absolute - bound).max(0.0),
                absolute + bound,
            ];
            for (series, value) in self.absolute_closure_m.iter_mut().zip(values) {
                series.push(value);
            }
        }
    }

    pub(super) fn report(self) -> Value {
        let count = self.absolute_closure_m[0].len();
        let (status, reason) = if self.corroborated == 0 {
            (
                "unavailable",
                Some("no_corroborated_timing_pair_for_orbit_geometry"),
            )
        } else if count == 0 {
            (
                "unavailable",
                Some("no_corroborated_pair_with_supported_orbit_geometry"),
            )
        } else if count < self.corroborated {
            (
                "partial",
                Some("some_corroborated_pairs_lack_supported_orbit_geometry"),
            )
        } else {
            ("available", None)
        };
        let metrics = (count > 0).then(|| {
            let index = (95 * count).div_ceil(100) - 1;
            let [broadcast, independent, lower, upper] =
                self.absolute_closure_m.map(|mut series| {
                    series.sort_by(f64::total_cmp);
                    series[index]
                });
            let gain = [broadcast - upper, broadcast - lower];
            let outcome = if gain[0] > 0.0 {
                "reduced_within_declared_orbit_bound"
            } else if gain[1] < 0.0 {
                "increased_within_declared_orbit_bound"
            } else {
                "unresolved_within_declared_orbit_bound"
            };
            json!({"broadcast_abs_p95_m":broadcast,"independent_orbit_abs_p95_m":independent,
                "independent_orbit_abs_p95_interval_m":[lower,upper],"p95_gain_interval_m":gain,
                "outcome":outcome})
        });
        json!({"status":status,"reason":reason,"provenance":"derived",
            "corroborated_pairs":self.corroborated,"scored_pairs":count,"paired_closure":metrics})
    }
}
