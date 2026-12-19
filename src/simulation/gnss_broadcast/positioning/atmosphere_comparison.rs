//! Compare four propagation configurations on the same RINEX and reference.
use super::validation::reference_budget::{BudgetReport, ErrorIntervals, GainInterval};
use super::validation::{self, Availability, PositionErrors, ResidualBand, ResidualSamples};
use super::{solve_config, PreparedRinex, Report, Request, SolveMode};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Comparison {
    total_epochs: usize,
    common_corrected_reference_epochs: usize,
    runs: [Run; 4],
}

#[derive(Serialize)]
struct Run {
    mode: &'static str,
    available_epochs: usize,
    reference_epochs: usize,
    ionosphere_applied_epochs: usize,
    troposphere_applied_epochs: usize,
    ionosphere_applied_satellite_epochs: usize,
    troposphere_applied_satellite_epochs: usize,
    wet_applied_satellite_epochs: usize,
    common_horizontal_p95_m: Option<f64>,
    common_vertical_p95_m: Option<f64>,
    common_3d_p95_m: Option<f64>,
    common_position_errors: PositionErrors,
    #[serde(skip_serializing_if = "Option::is_none")]
    common_position_intervals: Option<ErrorIntervals>,
    #[serde(skip_serializing_if = "Option::is_none")]
    p95_gain_vs_baseline: Option<GainInterval>,
    availability: Availability,
    common_postfit_code_residual_bands: [ResidualBand; 3],
}

struct UsedRange {
    id: String,
    nav_record_index: Option<usize>,
    reference_elevation_deg: Option<f64>,
    residual_m: Option<f64>,
}

impl UsedRange {
    fn geometry(&self) -> (&str, Option<usize>) {
        (self.id.as_str(), self.nav_record_index)
    }
}

struct Epoch {
    time: (i64, u64),
    has_fix: bool,
    used: Vec<UsedRange>,
    reference_error: Option<[f64; 3]>,
    ionosphere: usize,
    troposphere: usize,
    wet: usize,
}

fn capture(report: &Report, baseline: bool) -> Vec<Epoch> {
    report
        .epochs
        .iter()
        .map(|row| Epoch {
            time: (row.gps_seconds, row.gps_picoseconds),
            has_fix: row.position_ecef_m.is_some(),
            used: row
                .ranges
                .iter()
                .filter(|range| range.used)
                .map(|range| UsedRange {
                    id: range.id.clone(),
                    nav_record_index: range.nav_record_index,
                    reference_elevation_deg: row
                        .reference_error
                        .as_ref()
                        .filter(|_| baseline)
                        .and_then(|error| validation::elevation_at(range, error.reference_ecef_m)),
                    residual_m: row
                        .residual_degrees_of_freedom
                        .filter(|&dof| dof > 0)
                        .and(range.residual_m)
                        .filter(|value| value.is_finite()),
                })
                .collect(),
            reference_error: row
                .reference_error
                .as_ref()
                .map(validation::error_components),
            ionosphere: row
                .ranges
                .iter()
                .filter(|range| range.used && range.ionospheric_delay_m.is_some())
                .count(),
            troposphere: row
                .ranges
                .iter()
                .filter(|range| range.used && range.tropospheric_delay.is_some())
                .count(),
            wet: row
                .ranges
                .iter()
                .filter(|range| {
                    range.used
                        && range
                            .tropospheric_delay
                            .is_some_and(|delay| delay.wet_m.is_some())
                })
                .count(),
        })
        .collect()
}

pub(super) fn compare(
    input: &Request,
    prepared: &PreparedRinex,
    selected: &Report,
) -> Comparison {
    let weather = input.troposphere.as_deref().unwrap_or_default();
    let modes = [
        ("baseline", false, false),
        ("ionosphere", true, false),
        ("troposphere", false, true),
        ("both", true, true),
    ];
    let mut epochs: [Vec<Epoch>; 4] = std::array::from_fn(|_| Vec::new());
    for (slot, (_, ionosphere, troposphere)) in epochs.iter_mut().zip(modes) {
        let baseline = !ionosphere && !troposphere;
        *slot = if [ionosphere; 2] == [input.gps_ionosphere, input.bds_ionosphere]
            && troposphere == input.troposphere.is_some()
        {
            capture(selected, baseline)
        } else {
            capture(
                &solve_config(
                    input,
                    prepared,
                    [ionosphere; 2],
                    troposphere.then_some(weather),
                    SolveMode::PropagationComparison,
                ),
                baseline,
            )
        };
    }
    summarize(
        modes.map(|(name, _, _)| name),
        epochs,
        selected
            .field_validation
            .as_ref()
            .and_then(validation::Validation::declared_interval_s),
        selected
            .field_validation
            .as_ref()
            .and_then(|validation| validation.reference_budget.as_ref()),
    )
}

fn summarize(
    modes: [&'static str; 4],
    epochs: [Vec<Epoch>; 4],
    interval_s: Option<f64>,
    budget: Option<&BudgetReport>,
) -> Comparison {
    let total_epochs = epochs[0].len();
    let common: Vec<_> = (0..total_epochs)
        .filter(|&i| {
            epochs.iter().all(|run| {
                run[i].reference_error.is_some()
                    && run[i]
                        .used
                        .iter()
                        .map(UsedRange::geometry)
                        .eq(epochs[0][i].used.iter().map(UsedRange::geometry))
            }) && epochs[1][i].ionosphere > 0
                && epochs[2][i].troposphere > 0
                && epochs[3][i].ionosphere > 0
                && epochs[3][i].troposphere > 0
        })
        .collect();
    let mut residual_bands: [ResidualSamples; 4] =
        std::array::from_fn(|_| ResidualSamples::default());
    for &i in &common {
        let common_ranges: Vec<_> = epochs[0][i]
            .used
            .iter()
            .enumerate()
            .filter_map(|(satellite, row)| {
                Some((
                    row.reference_elevation_deg?,
                    [
                        row.residual_m?,
                        epochs[1][i].used[satellite].residual_m?,
                        epochs[2][i].used[satellite].residual_m?,
                        epochs[3][i].used[satellite].residual_m?,
                    ],
                ))
            })
            .collect();
        for (mode, output) in residual_bands.iter_mut().enumerate() {
            output.add_epoch(
                common_ranges
                    .iter()
                    .map(|(elevation, residuals)| (*elevation, residuals[mode])),
            );
        }
    }
    let mut runs: [Run; 4] = std::array::from_fn(|index| {
        let residuals = std::mem::take(&mut residual_bands[index]);
        let run = &epochs[index];
        let mode = modes[index];
        let errors =
            PositionErrors::from_samples(common.iter().filter_map(|&i| run[i].reference_error));
        let p95 = errors.p95_m;
        let common_position_intervals = budget.and_then(|budget| budget.intervals(&errors));
        Run {
            mode,
            available_epochs: run.iter().filter(|epoch| epoch.has_fix).count(),
            reference_epochs: run
                .iter()
                .filter(|epoch| epoch.reference_error.is_some())
                .count(),
            ionosphere_applied_epochs: run.iter().filter(|epoch| epoch.ionosphere > 0).count(),
            troposphere_applied_epochs: run.iter().filter(|epoch| epoch.troposphere > 0).count(),
            ionosphere_applied_satellite_epochs: run.iter().map(|epoch| epoch.ionosphere).sum(),
            troposphere_applied_satellite_epochs: run.iter().map(|epoch| epoch.troposphere).sum(),
            wet_applied_satellite_epochs: run.iter().map(|epoch| epoch.wet).sum(),
            common_horizontal_p95_m: p95.map(|value| value[0]),
            common_vertical_p95_m: p95.map(|value| value[1]),
            common_3d_p95_m: p95.map(|value| value[2]),
            common_position_errors: errors,
            common_position_intervals,
            p95_gain_vs_baseline: None,
            availability: Availability::from_epochs(
                run.iter().map(|epoch| (epoch.time, epoch.has_fix)),
                interval_s,
            ),
            common_postfit_code_residual_bands: residuals.finish(),
        }
    });
    let [baseline, candidates @ ..] = &mut runs;
    if let Some(baseline_intervals) = &baseline.common_position_intervals {
        for run in candidates {
            run.p95_gain_vs_baseline = run
                .common_position_intervals
                .as_ref()
                .map(|candidate| baseline_intervals.p95_m.gain_over(&candidate.p95_m));
        }
    }
    Comparison {
        total_epochs,
        common_corrected_reference_epochs: common.len(),
        runs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_only_equal_satellites_and_applied_models_but_counts_all_epochs() {
        let epochs = std::array::from_fn(|run| {
            (0..4)
                .map(|i| Epoch {
                    time: (i, 0),
                    has_fix: true,
                    used: vec![UsedRange {
                        id: if run == 2 && i == 1 { "C02" } else { "G01" }.into(),
                        nav_record_index: Some(usize::from(run == 3 && i == 3)),
                        reference_elevation_deg: (run == 0).then_some(7.0),
                        residual_m: Some(run as f64 + 1.0),
                    }],
                    reference_error: Some([run as f64 + 1.0, -2.0, 3.0]),
                    ionosphere: usize::from((run == 1 || run == 3) && i != 2),
                    troposphere: usize::from(run == 2 || run == 3),
                    wet: usize::from(run == 3 && i == 0),
                })
                .collect()
        });
        let report = summarize(
            ["baseline", "ionosphere", "troposphere", "both"],
            epochs,
            Some(1.0),
            None,
        );
        assert_eq!(report.common_corrected_reference_epochs, 1);
        assert_eq!(report.runs[3].common_horizontal_p95_m, Some(4.0));
        assert_eq!(
            report.runs[3].common_position_errors.p50_m,
            Some([4.0, 2.0, 3.0])
        );
        assert_eq!(report.runs[3].available_epochs, 4);
        assert_eq!(report.runs[3].ionosphere_applied_epochs, 3);
        assert_eq!(report.runs[3].wet_applied_satellite_epochs, 1);
        let run = serde_json::to_value(&report.runs[3]).unwrap();
        assert_eq!(
            run["common_postfit_code_residual_bands"][0]["p95_abs_m"],
            4.0
        );
        assert_eq!(
            run["common_postfit_code_residual_bands"][0]["satellite_epochs"],
            1
        );
    }
}
