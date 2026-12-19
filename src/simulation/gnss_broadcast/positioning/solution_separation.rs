//! Single-satellite removal sensitivity on the corrected code inputs.
use super::{
    checked_ecef, fit_code_epoch, local_enu, pdop, RangeObservation, Vector, MAX_GEOMETRY_DOP,
};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Epoch {
    status: &'static str,
    reason: Option<&'static str>,
    candidate_satellites: usize,
    evaluated_satellites: usize,
    blocked_constellation_clock: Vec<String>,
    blocked_geometry: Vec<String>,
    largest_tested_horizontal_m: Option<f64>,
    largest_tested_vertical_m: Option<f64>,
    largest_tested_3d_m: Option<f64>,
    largest_tested_3d_satellite: Option<String>,
}

impl Epoch {
    pub(super) fn unavailable(reason: &'static str) -> Self {
        Self {
            status: "unavailable",
            reason: Some(reason),
            candidate_satellites: 0,
            evaluated_satellites: 0,
            blocked_constellation_clock: Vec::new(),
            blocked_geometry: Vec::new(),
            largest_tested_horizontal_m: None,
            largest_tested_vertical_m: None,
            largest_tested_3d_m: None,
            largest_tested_3d_satellite: None,
        }
    }
}

pub(super) fn assess(
    groups: &[Vec<RangeObservation>; 2],
    names: [&[&str]; 2],
    point: Vector,
) -> Epoch {
    let mut audit = Epoch::unavailable("no_supported_single_satellite_removal");
    let mut subset = groups.clone();
    for (group, (ranges, names)) in groups.iter().zip(names).enumerate() {
        if ranges.len() < 2 {
            continue;
        }
        audit.candidate_satellites += ranges.len();
        for (index, (range, name)) in ranges.iter().zip(names).enumerate() {
            // The receiver clock set must match the full solution's clock set.
            if ranges.len() == 2 {
                audit.blocked_constellation_clock.push((*name).into());
                continue;
            }
            subset[group].remove(index);
            let fit = fit_code_epoch(&subset, point);
            subset[group].insert(index, *range);
            let Some(reduced) = fit.position.filter(|&position| {
                fit.spatial_rank == 3
                    && checked_ecef(position)
                    && pdop(&fit).is_some_and(|value| value <= MAX_GEOMETRY_DOP)
            }) else {
                audit.blocked_geometry.push((*name).into());
                continue;
            };
            let change = local_enu(point, reduced);
            audit.evaluated_satellites += 1;
            for (largest, value) in [
                (&mut audit.largest_tested_horizontal_m, change.horizontal_m),
                (&mut audit.largest_tested_vertical_m, change.up_m.abs()),
            ] {
                *largest = Some(largest.map_or(value, |prior| prior.max(value)));
            }
            if audit
                .largest_tested_3d_m
                .is_none_or(|distance| change.range_m > distance)
            {
                audit.largest_tested_3d_m = Some(change.range_m);
                audit.largest_tested_3d_satellite = Some((*name).into());
            }
        }
    }
    if audit.evaluated_satellites > 0 {
        if audit.evaluated_satellites == audit.candidate_satellites {
            audit.status = "available";
            audit.reason = None;
        } else {
            audit.status = "partial";
            audit.reason = Some("some_single_satellite_removals_lack_geometry_or_clock_support");
        }
    }
    audit
}

#[derive(Serialize)]
pub(super) struct Summary {
    provenance: &'static str,
    scope: &'static str,
    complete_epochs: usize,
    partial_epochs: usize,
    unavailable_epochs: usize,
    complete_epoch_max_3d_p95_m: Option<f64>,
}

pub(super) fn summarize<'a>(epochs: impl Iterator<Item = &'a Epoch>) -> Summary {
    let mut separations = Vec::new();
    let mut partial_epochs = 0;
    let mut unavailable_epochs = 0;
    for row in epochs {
        if let Some(value) = row
            .largest_tested_3d_m
            .filter(|_| row.status == "available")
        {
            separations.push(value);
        } else if row.status == "partial" {
            partial_epochs += 1;
        } else {
            unavailable_epochs += 1;
        }
    }
    separations.sort_by(f64::total_cmp);
    let complete_epochs = separations.len();
    let p95 = (complete_epochs * 95).div_ceil(100).checked_sub(1);
    Summary {
        provenance: "derived",
        scope: "single_frequency_corrected_code_before_residual_exclusion",
        complete_epochs,
        partial_epochs,
        unavailable_epochs,
        complete_epoch_max_3d_p95_m: p95.map(|i| separations[i]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::propagation::stationary_range;

    #[test]
    fn removing_a_biased_code_moves_the_solution_and_unsupported_subsets_stay_unavailable() {
        let receiver = [6_378_237., 0., 0.];
        let make = |angles: &[(f64, f64)], bias| {
            angles
                .iter()
                .map(|&(az, el)| {
                    let (sin_az, cos_az) = az.to_radians().sin_cos();
                    let (sin_el, cos_el) = el.to_radians().sin_cos();
                    let direction = [sin_el, cos_el * sin_az, cos_el * cos_az];
                    let satellite_m = std::array::from_fn(|i| receiver[i] + 23e6 * direction[i]);
                    let distance = stationary_range(satellite_m, receiver, true).unwrap().0;
                    RangeObservation {
                        satellite_m,
                        pseudorange_m: distance + bias,
                        sigma_m: 1.0,
                    }
                })
                .collect::<Vec<_>>()
        };
        let mut gps = make(
            &[
                (0., 25.),
                (60., 35.),
                (120., 55.),
                (180., 25.),
                (240., 70.),
                (300., 45.),
            ],
            30.,
        );
        gps[2].pseudorange_m += 15.;
        let bds = make(&[(85., 50.), (265., 52.)], -10.);
        let names = ["G01", "G02", "G03", "G04", "G05", "G06"];
        let groups = [gps, bds];
        let full = fit_code_epoch(&groups, receiver).position.unwrap();
        let partial = assess(&groups, [&names, &["C09", "C12"]], full);
        assert_eq!(partial.status, "partial");
        assert_eq!(partial.evaluated_satellites, 6);
        assert_eq!(partial.blocked_constellation_clock, ["C09", "C12"]);
        assert!(partial.largest_tested_3d_m.unwrap() > 1.);
        let summary = summarize([&partial].into_iter());
        assert_eq!(summary.complete_epoch_max_3d_p95_m, None);
        let insufficient = [groups[0][..4].to_vec(), Vec::new()];
        let full = fit_code_epoch(&insufficient, receiver).position.unwrap();
        let absent = assess(&insufficient, [&names[..4], &[]], full);
        assert_eq!(absent.status, "unavailable");
        assert_eq!(absent.largest_tested_3d_m, None);
        assert_eq!(absent.blocked_geometry, ["G01", "G02", "G03", "G04"]);
    }
}
