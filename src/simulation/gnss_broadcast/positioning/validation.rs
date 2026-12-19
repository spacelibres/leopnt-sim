//! Field-report diagnostics for recorded coverage and reference-aligned errors.
pub(super) mod acceptance;
mod covariance;
pub(super) mod position_reference;
pub(super) mod reference_budget;
mod rigid_reference;
pub(super) mod trajectory_pairing;
pub(super) mod velocity_reference;

use super::{local_enu, norm, propagation, Fix, Range, ReferenceError, Vector, C};
use serde::Serialize;

type Stamp = (i64, u64);

fn elapsed_s(first: Stamp, last: Stamp) -> f64 {
    (last.0 - first.0) as f64 + (last.1 as f64 - first.1 as f64) * 1e-12
}

pub(super) fn percentile(sorted: &[f64], percent: usize) -> Option<f64> {
    let index = (percent * sorted.len()).div_ceil(100).checked_sub(1)?;
    sorted.get(index).copied()
}

#[derive(Serialize)]
pub(super) struct Availability {
    recorded_epochs: usize,
    position_fixes: usize,
    position_fix_fraction: Option<f64>,
    longest_failed_run_epochs: usize,
    declared_interval_s: Option<f64>,
    continuity_reason: &'static str,
    recorded_gap_count: Option<usize>,
    longest_recorded_gap_s: Option<f64>,
    longest_closed_no_fix_gap_s: Option<f64>,
    unclosed_failed_runs: Option<usize>,
}

impl Availability {
    pub(super) fn from_epochs(
        epochs: impl IntoIterator<Item = (Stamp, bool)>,
        interval_s: Option<f64>,
    ) -> Self {
        let mut recorded_epochs = 0;
        let mut position_fixes = 0;
        let mut longest_failed_run_epochs = 0;
        let mut gap_count = 0;
        let mut longest_recorded_gap_s: Option<f64> = None;
        let mut longest_closed_no_fix_gap_s: Option<f64> = None;
        let mut unclosed_failed_runs = 0;
        let mut previous = None;
        let mut last_fix = None;
        let mut failed_run = 0;
        for (time, has_fix) in epochs {
            recorded_epochs += 1;
            if let Some((prior, nominal)) = previous.zip(interval_s) {
                let separation_s = elapsed_s(prior, time);
                if separation_s > 1.5 * nominal {
                    gap_count += 1;
                    longest_recorded_gap_s = Some(
                        longest_recorded_gap_s.map_or(separation_s, |old| old.max(separation_s)),
                    );
                    unclosed_failed_runs += usize::from(failed_run > 0);
                    last_fix = None;
                    failed_run = 0;
                }
            }
            previous = Some(time);
            if has_fix {
                position_fixes += 1;
                if failed_run > 0 {
                    if let Some(prior_fix) = last_fix {
                        let gap_s = elapsed_s(prior_fix, time);
                        longest_closed_no_fix_gap_s =
                            Some(longest_closed_no_fix_gap_s.map_or(gap_s, |old| old.max(gap_s)));
                    } else {
                        unclosed_failed_runs += 1;
                    }
                }
                last_fix = Some(time);
                failed_run = 0;
            } else {
                failed_run += 1;
                longest_failed_run_epochs = longest_failed_run_epochs.max(failed_run);
            }
        }
        unclosed_failed_runs += usize::from(failed_run > 0);
        Self {
            recorded_epochs,
            position_fixes,
            position_fix_fraction: (recorded_epochs > 0)
                .then(|| position_fixes as f64 / recorded_epochs as f64),
            longest_failed_run_epochs,
            declared_interval_s: interval_s,
            continuity_reason: match (interval_s, longest_closed_no_fix_gap_s) {
                (None, _) => "OBS 缺少标称采样间隔，仅按记录顺序计数",
                (Some(_), None) => "连续采样段内无前后均有位置解的断解区间",
                (Some(_), Some(_)) => "断解时长由连续采样段内前后有效解的时间差计算",
            },
            recorded_gap_count: interval_s.map(|_| gap_count),
            longest_recorded_gap_s,
            longest_closed_no_fix_gap_s: interval_s.and(longest_closed_no_fix_gap_s),
            unclosed_failed_runs: interval_s.map(|_| unclosed_failed_runs),
        }
    }

    fn no_fix_gap_bounds_s(&self) -> (Option<f64>, Option<f64>) {
        let complete = self.recorded_epochs > 1
            && self.recorded_gap_count == Some(0)
            && self.unclosed_failed_runs == Some(0);
        let lower = self.longest_closed_no_fix_gap_s.or_else(|| {
            (complete && self.longest_failed_run_epochs == 0).then_some(0.0)
        });
        (lower, lower.filter(|_| complete))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_recording_gaps_and_open_failure_runs_out_of_closed_outages() {
        let entries = [
            ((0, 0), true),
            ((1, 0), false),
            ((2, 0), false),
            ((3, 0), true),
            ((4, 0), false),
            ((8, 0), false),
            ((9, 0), true),
            ((10, 0), false),
            ((11, 0), false),
        ];
        let measured = Availability::from_epochs(entries, Some(1.0));
        assert_eq!(measured.recorded_epochs, 9);
        assert_eq!(measured.position_fixes, 3);
        assert_eq!(measured.longest_failed_run_epochs, 2);
        assert_eq!(measured.longest_closed_no_fix_gap_s, Some(3.0));
        assert_eq!(measured.recorded_gap_count, Some(1));
        assert_eq!(measured.longest_recorded_gap_s, Some(4.0));
        assert_eq!(measured.unclosed_failed_runs, Some(3));
        assert_eq!(measured.no_fix_gap_bounds_s(), (Some(3.0), None));

        let unscheduled = Availability::from_epochs(entries, None);
        assert_eq!(unscheduled.longest_failed_run_epochs, 2);
        assert_eq!(unscheduled.longest_closed_no_fix_gap_s, None);
        assert_eq!(unscheduled.recorded_gap_count, None);
        assert_eq!(unscheduled.unclosed_failed_runs, None);
        assert_eq!(unscheduled.no_fix_gap_bounds_s(), (None, None));

        let closed = Availability::from_epochs(entries[..4].iter().copied(), Some(1.0));
        assert_eq!(closed.no_fix_gap_bounds_s(), (Some(3.0), Some(3.0)));
        let uninterrupted = Availability::from_epochs([((0, 0), true), ((1, 0), true)], Some(1.0));
        assert_eq!(uninterrupted.no_fix_gap_bounds_s(), (Some(0.0), Some(0.0)));
    }

    #[test]
    fn preserves_median_tail_and_signed_up_bias_and_counts_each_residual_epoch_once() {
        let errors =
            PositionErrors::from_samples([[1.0, -4.0, 5.0], [3.0, 2.0, 6.0], [2.0, 5.0, 7.0]]);
        assert_eq!(errors.p50_m, Some([2.0, 4.0, 6.0]));
        assert_eq!(errors.p95_m, Some([3.0, 5.0, 7.0]));
        assert_eq!(errors.mean_signed_up_m, Some(1.0));
        assert_eq!(PositionErrors::from_samples([]).p50_m, None);

        let mut residuals = ResidualSamples::default();
        residuals.add_epoch([
            (4.0, -2.0),
            (14.0, 4.0),
            (15.0, 5.0),
            (90.0, 7.0),
            (-1.0, 999.0),
        ]);
        residuals.add_epoch([(4.0, 1.0)]);
        let bands = residuals.finish();
        assert_eq!(bands[0].satellite_epochs, 3);
        assert_eq!(bands[0].contributing_epochs, 2);
        assert_eq!(bands[0].p50_abs_m, Some(2.0));
        assert_eq!(bands[0].mean_signed_m, Some(1.0));
        assert_eq!(bands[1].p95_abs_m, Some(5.0));
        assert_eq!(bands[2].p95_abs_m, Some(7.0));
    }
}

#[derive(Serialize)]
pub(super) struct PositionErrors {
    pub(super) epochs: usize,
    axis_order: [&'static str; 3],
    pub(super) p50_m: Option<[f64; 3]>,
    pub(super) p95_m: Option<[f64; 3]>,
    pub(super) p99_m: Option<[f64; 3]>,
    pub(super) rmse_m: Option<[f64; 3]>,
    mean_signed_up_m: Option<f64>,
}

impl PositionErrors {
    pub(super) fn from_samples(samples: impl IntoIterator<Item = [f64; 3]>) -> Self {
        let mut values = [Vec::new(), Vec::new(), Vec::new()];
        let mut signed_up_sum = 0.0;
        for [horizontal, up, spatial] in samples {
            if [horizontal, up, spatial]
                .iter()
                .all(|value| value.is_finite())
            {
                signed_up_sum += up;
                for (axis, value) in values.iter_mut().zip([horizontal, up.abs(), spatial]) {
                    axis.push(value);
                }
            }
        }
        let epochs = values[0].len();
        for axis in &mut values {
            axis.sort_unstable_by(f64::total_cmp);
        }
        let rank = |percent| {
            Some([
                percentile(&values[0], percent)?,
                percentile(&values[1], percent)?,
                percentile(&values[2], percent)?,
            ])
        };
        Self {
            epochs,
            axis_order: ["horizontal", "absolute_up", "spatial"],
            p50_m: rank(50),
            p95_m: rank(95),
            p99_m: rank(99),
            rmse_m: (epochs > 0).then(|| {
                std::array::from_fn(|axis| {
                    (values[axis].iter().map(|value| value.powi(2)).sum::<f64>() / epochs as f64)
                        .sqrt()
                })
            }),
            mean_signed_up_m: (epochs > 0).then(|| signed_up_sum / epochs as f64),
        }
    }
}

pub(super) fn error_components(error: &ReferenceError) -> [f64; 3] {
    [error.horizontal_m, error.up_m, error.spatial_m]
}

pub(super) fn elevation_at(range: &Range, point: Vector) -> Option<f64> {
    let satellite = range.satellite_ecef_at_emission_m?;
    let (distance, _) = propagation::stationary_range(satellite, point, true)?;
    let received = propagation::rotate_to_receive(satellite, distance / C);
    Some(local_enu(point, received).elevation_deg)
}

const BAND_EDGES_DEG: [f64; 4] = [0.0, 15.0, 30.0, 90.0];

#[derive(Default)]
pub(super) struct ResidualSamples {
    bands: [Vec<f64>; 3],
    epochs: [usize; 3],
}

#[derive(Serialize)]
pub(super) struct ResidualBand {
    elevation_range_deg: [f64; 2],
    satellite_epochs: usize,
    contributing_epochs: usize,
    p50_abs_m: Option<f64>,
    p95_abs_m: Option<f64>,
    mean_signed_m: Option<f64>,
}

impl ResidualSamples {
    pub(super) fn add_epoch(&mut self, samples: impl IntoIterator<Item = (f64, f64)>) {
        let mut contributed = [false; 3];
        for (elevation, residual) in samples {
            if !residual.is_finite() || !(0.0..=90.0).contains(&elevation) {
                continue;
            }
            let band = BAND_EDGES_DEG[1..3].partition_point(|edge| elevation >= *edge);
            self.bands[band].push(residual);
            contributed[band] = true;
        }
        for (count, value) in self.epochs.iter_mut().zip(contributed) {
            *count += usize::from(value);
        }
    }

    pub(super) fn finish(mut self) -> [ResidualBand; 3] {
        std::array::from_fn(|band| {
            let values = &mut self.bands[band];
            let count = values.len();
            let average = (count > 0).then(|| values.iter().sum::<f64>() / count as f64);
            for value in values.iter_mut() {
                *value = value.abs();
            }
            values.sort_unstable_by(f64::total_cmp);
            ResidualBand {
                elevation_range_deg: [BAND_EDGES_DEG[band], BAND_EDGES_DEG[band + 1]],
                satellite_epochs: count,
                contributing_epochs: self.epochs[band],
                p50_abs_m: percentile(values, 50),
                p95_abs_m: percentile(values, 95),
                mean_signed_m: average,
            }
        })
    }
}

#[derive(Serialize)]
pub(super) struct Validation {
    provenance: &'static str,
    availability: Availability,
    reference_source: &'static str,
    reference_reason: &'static str,
    reference_binding: Option<reference_budget::Binding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reference_budget: Option<reference_budget::BudgetReport>,
    matched_reference_epochs: usize,
    matched_reference_fraction: Option<f64>,
    scored_reference_fraction: Option<f64>,
    position_errors: PositionErrors,
    #[serde(skip_serializing_if = "Option::is_none")]
    static_covariance_audit: Option<covariance::Audit>,
    postfit_code_residual_bands: [ResidualBand; 3],
    doppler_static_reference_epochs: usize,
    doppler_static_reference_speed_p95_m_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) doppler_dynamic_reference: Option<velocity_reference::Report>,
}

impl Validation {
    pub(super) fn declared_interval_s(&self) -> Option<f64> {
        self.availability.declared_interval_s
    }

    pub(super) fn summarize(
        epochs: &[Fix],
        interval_s: Option<f64>,
        reference_source: &'static str,
        position_errors: PositionErrors,
        reference_binding: Option<reference_budget::Binding>,
        budget: Option<&reference_budget::Budget>,
        reference_separation_picoseconds: u64,
    ) -> Self {
        let availability = Availability::from_epochs(
            epochs.iter().map(|row| {
                (
                    (row.gps_seconds, row.gps_picoseconds),
                    row.position_ecef_m.is_some(),
                )
            }),
            interval_s,
        );
        let mut residuals = ResidualSamples::default();
        let mut static_speed = Vec::new();
        let mut matched = 0;
        for row in epochs {
            matched += usize::from(row.reference_epoch_matched);
            if reference_source == "surveyed_static" && row.reference_epoch_matched {
                if let Some(velocity) = row.velocity.ecef_m_s {
                    static_speed.push(norm(velocity));
                }
            }
            if let Some(point) = row
                .position_ecef_m
                .filter(|_| row.residual_degrees_of_freedom.is_some_and(|dof| dof > 0))
            {
                let samples = row
                    .ranges
                    .iter()
                    .filter(|range| range.used)
                    .filter_map(|range| Some((elevation_at(range, point)?, range.residual_m?)));
                residuals.add_epoch(samples);
            }
        }
        static_speed.sort_unstable_by(f64::total_cmp);
        let reference_budget = budget.map(|budget| {
            reference_budget::BudgetReport::evaluate(
                budget,
                reference_binding.as_ref(),
                &position_errors,
                reference_separation_picoseconds,
            )
        });
        Self {
            provenance: "derived",
            availability,
            reference_source,
            reference_reason: match (reference_source, matched, position_errors.epochs) {
                ("unavailable", _, _) => "缺少独立参考输入",
                (_, 0, _) => "参考未与记录历元配对",
                (_, _, 0) => "有参考历元但未取得可评分位置解",
                _ => "位置误差按已配对的参考计算",
            },
            reference_binding,
            reference_budget,
            matched_reference_epochs: matched,
            matched_reference_fraction: (reference_source != "unavailable" && !epochs.is_empty())
                .then(|| matched as f64 / epochs.len() as f64),
            scored_reference_fraction: (reference_source != "unavailable" && !epochs.is_empty())
                .then(|| position_errors.epochs as f64 / epochs.len() as f64),
            position_errors,
            static_covariance_audit: (reference_source == "surveyed_static")
                .then(|| covariance::Audit::summarize(epochs)),
            postfit_code_residual_bands: residuals.finish(),
            doppler_static_reference_epochs: static_speed.len(),
            doppler_static_reference_speed_p95_m_s: percentile(&static_speed, 95),
            doppler_dynamic_reference: None,
        }
    }
}
