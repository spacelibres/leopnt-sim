//! Check formal covariance ellipsoids against a nominal surveyed static antenna position.
use super::{percentile, Fix, Vector};
use crate::{
    navigation::inertial::{cholesky, solve, POSITION_95_THRESHOLD},
    simulation::numerics::{dot, sub},
};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Audit {
    provenance: &'static str,
    reference_scope: &'static str,
    reason: &'static str,
    position_reference_epochs: usize,
    missing_covariance_epochs: usize,
    invalid_normalized_error_epochs: usize,
    scored_epochs: usize,
    nominal_95_percent_threshold: f64,
    inside_nominal_95_percent_ellipsoid: usize,
    nominal_95_percent_coverage: Option<f64>,
    normalized_squared_error_p95: Option<f64>,
    mean_normalized_squared_error: Option<f64>,
}

impl Audit {
    pub(super) fn summarize(epochs: &[Fix]) -> Self {
        let mut scores = Vec::new();
        let mut position_reference_epochs = 0;
        let mut missing_covariance_epochs = 0;
        let mut invalid_normalized_error_epochs = 0;
        for row in epochs {
            let Some((position, reference)) = row.position_ecef_m.zip(row.reference_error.as_ref())
            else {
                continue;
            };
            position_reference_epochs += 1;
            let Some(covariance) = row.uncertainty.formal_position_covariance_ecef_m2 else {
                missing_covariance_epochs += 1;
                continue;
            };
            match squared_normalized_error(sub(position, reference.reference_ecef_m), covariance) {
                Some(score) => scores.push(score),
                None => invalid_normalized_error_epochs += 1,
            }
        }
        scores.sort_unstable_by(f64::total_cmp);
        let inside = scores.partition_point(|&score| score <= POSITION_95_THRESHOLD);
        let count = scores.len();
        Self {
            provenance: "derived",
            reference_scope: "nominal_surveyed_static_point_reference_covariance_unavailable",
            reason: if count == 0 {
                "缺少同时具备静止参考、定位及可评分形式协方差的历元"
            } else {
                "按标称静止参考点统计形式协方差椭球覆盖"
            },
            position_reference_epochs,
            missing_covariance_epochs,
            invalid_normalized_error_epochs,
            scored_epochs: count,
            nominal_95_percent_threshold: POSITION_95_THRESHOLD,
            inside_nominal_95_percent_ellipsoid: inside,
            nominal_95_percent_coverage: (count > 0).then(|| inside as f64 / count as f64),
            normalized_squared_error_p95: percentile(&scores, 95),
            mean_normalized_squared_error: (count > 0)
                .then(|| scores.iter().map(|score| score / count as f64).sum::<f64>())
                .filter(|value| value.is_finite()),
        }
    }
}

fn squared_normalized_error(error: Vector, covariance: [[f64; 3]; 3]) -> Option<f64> {
    // Formal position covariance has already passed the solver's symmetry check.
    let lower = cholesky(covariance)?;
    let score = dot(error, solve(&lower, error));
    (score.is_finite() && score >= 0.0).then_some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_correlated_ecef_error_and_withholds_singular_covariance() {
        let covariance = [[4.0, 2.0, 0.0], [2.0, 2.0, 0.0], [0.0, 0.0, 9.0]];
        assert_eq!(
            squared_normalized_error([2.0, 2.0, 3.0], covariance),
            Some(3.0)
        );
        assert_eq!(squared_normalized_error([0.0; 3], covariance), Some(0.0));
        assert!(squared_normalized_error([2.0; 3], [[0.0; 3]; 3]).is_none());
        assert!(squared_normalized_error([f64::NAN, 0.0, 0.0], covariance).is_none());
        let empty = Audit::summarize(&[]);
        assert_eq!(empty.scored_epochs, 0);
        assert!(empty.nominal_95_percent_coverage.is_none());
        assert!(empty.normalized_squared_error_p95.is_none());
    }
}
