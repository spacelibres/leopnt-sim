//! Current-epoch GNSS fault exclusion using a receiver-only motion prediction.
use super::{checked_ecef, quality_fit_with_recovery, receiver::CorrectedRange, Vector, Window};
use crate::{
    navigation::stationary::{QualityFit, WindowOptions, WindowSolution},
    simulation::propagation::stationary_range,
};
use serde::{Deserialize, Serialize};

const PERIOD_S: f64 = 0.2;
const MIN_RETAINED_RANGES: usize = 5;
const MIN_INNOVATION_M: f64 = 3.0;
const MAX_TESTED_SATELLITES: usize = 2;

#[derive(Clone, Copy, Deserialize)]
pub(in crate::simulation) struct PreviousFix {
    step: u32,
    pub(super) position_ecef_m: Vector,
    pub(super) velocity_ecef_m_s: Vector,
}

impl PreviousFix {
    pub(super) fn from_solution(step: u32, fit: &WindowSolution) -> Option<Self> {
        Some(Self {
            step,
            position_ecef_m: fit.position()?,
            velocity_ecef_m_s: fit.velocity()?,
        })
    }

    pub(super) fn predict(self, step: u32) -> Option<Vector> {
        if self.step.checked_add(1) != Some(step) || !checked_ecef(self.position_ecef_m) {
            return None;
        }
        let point =
            std::array::from_fn(|i| self.position_ecef_m[i] + PERIOD_S * self.velocity_ecef_m_s[i]);
        checked_ecef(point).then_some(point)
    }
}

#[derive(Serialize)]
pub(in crate::simulation) struct ResultWithIsolation {
    #[serde(flatten)]
    pub(super) fit: QualityFit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) isolated_satellite: Option<Isolation>,
}

/// Derived range diagnostics in meters from virtual IQ and a fitted position.
#[derive(Serialize)]
pub(super) struct Isolation {
    pub(super) id: String,
    predicted_innovation_m: f64,
    held_out_residual_m: f64,
    retained_rms_before_m: f64,
    retained_rms_after_m: f64,
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    (sorted[(sorted.len() - 1) / 2] + sorted[middle]) * 0.5
}

fn residuals(ranges: &[CorrectedRange], point: Vector) -> Option<Vec<f64>> {
    ranges
        .iter()
        .map(|range| {
            let obs = range.observation;
            let (distance, _) = stationary_range(obs.satellite_m, point, true)?;
            let residual = obs.pseudorange_m - distance;
            residual.is_finite().then_some(residual)
        })
        .collect()
}

fn centered_rms(retained: &[f64], clock: f64) -> f64 {
    let sum = retained
        .iter()
        .map(|range| (range - clock).powi(2))
        .sum::<f64>();
    (sum / retained.len() as f64).sqrt()
}

pub(in crate::simulation) fn fit(
    origin: Vector,
    history: &[Window],
    step: u32,
    options: WindowOptions,
    recover_short: bool,
    previous: Option<PreviousFix>,
) -> Result<ResultWithIsolation, &'static str> {
    let nominal = quality_fit_with_recovery(origin, history, step, options, recover_short)?;
    let isolated = if options.fixed_position {
        None
    } else if let Some(point) = previous.and_then(|fix| fix.predict(step)) {
        isolate(
            origin,
            history,
            step,
            options,
            recover_short,
            &nominal,
            point,
        )?
    } else {
        None
    };
    Ok(match isolated {
        Some((fit, report)) => ResultWithIsolation {
            fit,
            isolated_satellite: Some(report),
        },
        None => ResultWithIsolation {
            fit: nominal,
            isolated_satellite: None,
        },
    })
}

fn isolate(
    origin: Vector,
    history: &[Window],
    step: u32,
    options: WindowOptions,
    recover_short: bool,
    nominal: &QualityFit,
    prediction: Vector,
) -> Result<Option<(QualityFit, Isolation)>, &'static str> {
    let Some((current, earlier)) = history.split_last() else {
        return Ok(None);
    };
    let (Some(point), Some(vertical)) = (
        nominal.joint_fit.position(),
        nominal.joint_fit.vertical_sigma(),
    ) else {
        return Ok(None);
    };
    if current.step != step || current.ranges.len() <= MIN_RETAINED_RANGES {
        return Ok(None);
    }
    let Some(mut innovations) = residuals(&current.ranges, prediction) else {
        return Ok(None);
    };
    // The previous motion predicts geometry, while the current clock is free.
    let clock = median(&innovations);
    innovations.iter_mut().for_each(|value| *value -= clock);
    let absolute: Vec<_> = innovations.iter().map(|value| value.abs()).collect();
    let limit = MIN_INNOVATION_M.max(4.5 * median(&absolute));
    let mut candidates: Vec<_> = current
        .ranges
        .iter()
        .zip(&absolute)
        .enumerate()
        .filter(|(_, (range, magnitude))| {
            **magnitude > limit
                && (range.quality.is_some_and(|quality| quality.peak < 0.9)
                    || **magnitude > 2.0 * limit)
        })
        .map(|(index, (_, magnitude))| (index, *magnitude))
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));

    for (index, _) in candidates.into_iter().take(MAX_TESTED_SATELLITES) {
        let mut filtered = current.clone();
        let candidate = filtered.ranges.remove(index);
        let mut trial = earlier.to_vec();
        trial.push(filtered);
        let fit = quality_fit_with_recovery(origin, &trial, step, options, recover_short)?;
        let (Some(new_point), Some(new_vertical)) =
            (fit.joint_fit.position(), fit.joint_fit.vertical_sigma())
        else {
            continue;
        };
        if new_vertical > 1.5 * vertical {
            continue;
        }
        let (Some(mut before), Some(mut after)) = (
            residuals(&current.ranges, point),
            residuals(&current.ranges, new_point),
        ) else {
            continue;
        };
        before.remove(index);
        let held_out = after.remove(index);
        let new_clock = median(&after);
        let held_out_residual = held_out - new_clock;
        let before_rms = centered_rms(&before, median(&before));
        let after_rms = centered_rms(&after, new_clock);
        if held_out_residual.abs() >= MIN_INNOVATION_M
            && before_rms - after_rms >= 0.10
            && after_rms <= 0.8 * before_rms
        {
            let report = Isolation {
                id: candidate.id,
                predicted_innovation_m: innovations[index],
                held_out_residual_m: held_out_residual,
                retained_rms_before_m: before_rms,
                retained_rms_after_m: after_rms,
            };
            return Ok(Some((fit, report)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geodesy::WGS84_A,
        navigation::{range_quality, RangeObservation},
    };

    #[test]
    fn isolates_a_single_bad_range_only_with_a_fresh_motion_fit() {
        let origin = [WGS84_A, 0.0, 0.0];
        let directions = [
            [21.0, 2.0, 2.0],
            [18.0, -10.0, 5.0],
            [16.0, 8.0, -8.0],
            [9.0, -18.0, 11.0],
            [4.0, 21.0, 5.0],
            [5.0, -1.0, -23.0],
            [22.0, -4.0, 2.0],
            [5.0, -18.0, -9.0],
        ];
        let point = |step| [WGS84_A + 9.0 * f64::from(step) * PERIOD_S, 0.0, 0.0];
        let build = |step, fault| Window {
            step,
            ranges: directions
                .iter()
                .enumerate()
                .map(|(index, direction)| {
                    let satellite_m =
                        std::array::from_fn(|axis| origin[axis] + direction[axis] * 1e6);
                    let distance = stationary_range(satellite_m, point(step), true).unwrap().0;
                    let bad = fault && index == 0;
                    let id = format!("G{:02}", index + 1);
                    let quality = range_quality::weight(
                        &id,
                        origin,
                        satellite_m,
                        if index == 0 { 2.0 } else { 8.0 },
                        Some(8.0),
                        f64::from(step) * PERIOD_S,
                        &[],
                    );
                    CorrectedRange {
                        id,
                        observation: RangeObservation {
                            satellite_m,
                            pseudorange_m: distance + 20.0 + f64::from(step)
                                - if bad { 7.0 } else { 0.0 },
                            sigma_m: 1.0,
                        },
                        single_residual_m: None,
                        quality: Some(quality),
                        quality_sigma_m: Some(quality.applied.sqrt().recip()),
                    }
                })
                .collect(),
        };
        let options = WindowOptions {
            robust: true,
            ..WindowOptions::default()
        };
        let mut windows: Vec<_> = (0..5).map(|step| build(step, false)).collect();
        let earlier = super::fit(origin, &windows, 4, options, false, None).unwrap();
        let previous = PreviousFix::from_solution(4, &earlier.fit.joint_fit).unwrap();
        windows.remove(0);
        windows.push(build(5, true));

        let result = super::fit(origin, &windows, 5, options, false, Some(previous)).unwrap();
        assert_eq!(result.isolated_satellite.unwrap().id, "G01");
        assert!((result.fit.joint_fit.position().unwrap()[0] - point(5)[0]).abs() < 0.01);

        let stale = PreviousFix {
            step: 3,
            ..previous
        };
        let result = super::fit(origin, &windows, 5, options, false, Some(stale)).unwrap();
        assert!(result.isolated_satellite.is_none());

        windows[4] = build(5, false);
        let result = super::fit(origin, &windows, 5, options, false, Some(previous)).unwrap();
        assert!(result.isolated_satellite.is_none());
    }
}
