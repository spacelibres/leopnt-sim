//! Bounded measurement weights from receiver data available at the observation epoch.
use super::Vector3;
use crate::geodesy::local_enu;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub(crate) struct PreviousEpoch {
    pub(crate) elapsed_s: f64,
    pub(crate) residuals: Vec<PreviousResidual>,
}

#[derive(Deserialize)]
pub(crate) struct PreviousResidual {
    pub(crate) id: String,
    pub(crate) single_residual_m: Option<f64>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(crate) struct Factors {
    elevation: f64,
    pub(crate) peak: f64,
    recent_residual: f64,
    pub(crate) applied: f64,
}

pub(crate) fn peak_reference(mut peaks: Vec<f64>) -> Option<f64> {
    peaks.retain(|peak| peak.is_finite() && *peak > 0.0);
    (peaks.len() >= 3).then(|| median(&mut peaks))
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let mid = values.len() / 2;
    (values[(values.len() - 1) / 2] + values[mid]) / 2.0
}

pub(crate) fn weight(
    id: &str,
    coarse_ecef_m: Vector3,
    satellite_ecef_m: Vector3,
    peak: f64,
    peak_reference: Option<f64>,
    elapsed_s: f64,
    preceding: &[PreviousEpoch],
) -> Factors {
    let sin_elevation = local_enu(coarse_ecef_m, satellite_ecef_m)
        .elevation_deg
        .max(0.0)
        .to_radians()
        .sin();
    let elevation_weight = 0.6 + 0.4 * sin_elevation.powi(2);
    let peak_weight = peak_reference
        .filter(|_| peak.is_finite() && peak > 0.0)
        .map_or(1.0, |reference| 0.8 + 0.2 * (peak / reference).min(1.0));
    let mut recent: Vec<_> = preceding
        .iter()
        .filter(|epoch| {
            let age = elapsed_s - epoch.elapsed_s;
            age > 0.0 && age <= 0.8 + 1e-8
        })
        .rev()
        .take(4)
        .filter_map(|epoch| {
            epoch
                .residuals
                .iter()
                .find(|observation| observation.id == id)?
                .single_residual_m
                .filter(|value| value.is_finite())
                .map(f64::abs)
        })
        .collect();
    let history_weight = if recent.len() >= 2 {
        0.65 + 0.35 / (1.0 + (median(&mut recent) / 0.45).powi(2))
    } else {
        1.0
    };
    Factors {
        elevation: elevation_weight,
        peak: peak_weight,
        recent_residual: history_weight,
        applied: (elevation_weight * peak_weight * history_weight).clamp(0.45, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geodesy::WGS84_A;

    #[test]
    fn quality_weights_use_only_recent_earlier_estimates_for_the_same_satellite() {
        let coarse = [WGS84_A, 0.0, 0.0];
        let high = [26e6, 0.0, 0.0];
        let low = [14e6, 22e6, 0.0];
        let row = |id: &str, time, residual| PreviousEpoch {
            elapsed_s: time,
            residuals: vec![PreviousResidual {
                id: id.into(),
                single_residual_m: Some(residual),
            }],
        };
        let valid = [row("G01", 0.6, 1.2), row("G01", 0.8, 0.9)];
        let ignored = [
            row("G01", 0.0, 40.0),
            row("G01", 1.0, 40.0),
            row("G01", 1.2, 40.0),
            row("C01", 0.8, 40.0),
        ];
        let factor = |position, peak, history| {
            weight("G01", coarse, position, peak, Some(8.0), 1.0, history).applied
        };
        assert_eq!(factor(high, 8.0, &ignored), 1.0);
        assert!(factor(high, 8.0, &valid) < 1.0);
        assert!(factor(low, 8.0, &[]) < factor(high, 8.0, &[]));
        assert!(factor(high, 2.0, &[]) < factor(high, 8.0, &[]));
        assert!(factor(low, 2.0, &valid) >= 0.45);
        assert_eq!(peak_reference(vec![2.0, 6.0]), None);
        assert_eq!(peak_reference(vec![2.0, 6.0, 9.0]), Some(6.0));
    }
}
