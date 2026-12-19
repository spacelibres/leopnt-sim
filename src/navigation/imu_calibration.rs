//! Estimate a sensor-count to body-axis map and check it on independent observations.

use super::{distance, dot, norm, Jacobi, Vector3};
use serde::Deserialize;
use serde_json::{json, Value};

pub struct Observation {
    pub counts: [f64; 3],
    pub reference_frd: [f64; 3],
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    maximum_condition_number: f64,
    maximum_holdout_error: f64,
    holdout_reference_bound: f64,
}

fn design<'a>(
    observations: &'a [Observation],
    vector: impl Fn(&'a Observation) -> Vector3,
) -> (Jacobi<4>, Vector3, f64) {
    let count = observations.len().max(1) as f64;
    let center = observations.iter().map(&vector).fold([0.0; 3], |sum, v| {
        std::array::from_fn(|i| sum[i] + v[i] / count)
    });
    let mut rows: Vec<_> = observations
        .iter()
        .map(vector)
        .map(|v| std::array::from_fn::<_, 3, _>(|i| v[i] - center[i]))
        .collect();
    let scale = norm(rows.iter().flatten().copied()) / count.sqrt();
    // A constant axis set retains only its offset column.
    let divisor = if scale > 0.0 { scale } else { 1.0 };
    let svd = Jacobi::new(
        rows.drain(..)
            .map(|[x, y, z]| [x / divisor, y / divisor, z / divisor, 1.0])
            .collect(),
    );
    (svd, center, divisor)
}

fn geometry<const N: usize>(fit: &Jacobi<N>, condition_limit: f64) -> (Value, bool) {
    let good = fit.rank == N
        && fit
            .observable_condition
            .is_some_and(|condition| condition <= condition_limit);
    (
        json!({"rank":fit.rank,"normalized_condition_number":fit.observable_condition}),
        good,
    )
}

/// Each training row is a mean of a stable capture window paired to an
/// independent signed reference vector. Holdout windows never affect the fit.
pub fn assess(training: &[Observation], holdout: &[Observation], limits: Limits) -> Value {
    let mut report = json!({
        "status":"unavailable", "reason":null, "training_windows":training.len(), "holdout_windows":holdout.len(),
        "training_count_geometry":null, "training_reference_geometry":null, "holdout_reference_geometry":null,
        "transform":null, "coefficient_covariance_by_frd_axis":null, "holdout":null,
    });
    if let Err(reason) = fit(training, holdout, limits, &mut report) {
        report["reason"] = json!(reason);
    }
    report
}

fn fit(
    training: &[Observation],
    holdout: &[Observation],
    limits: Limits,
    report: &mut Value,
) -> Result<(), &'static str> {
    if [
        limits.maximum_condition_number,
        limits.maximum_holdout_error,
        limits.holdout_reference_bound,
    ]
    .iter()
    .any(|n| !n.is_finite() || *n < 0.0)
        || limits.maximum_condition_number < 1.0
        || training.iter().chain(holdout).any(|o| {
            o.counts
                .iter()
                .chain(&o.reference_frd)
                .any(|x| !x.is_finite())
        })
    {
        return Err("invalid_calibration_limits_or_observations");
    }
    let (svd, center, scale) = design(training, |o| o.counts);
    let (ref_fit, _, _) = design(training, |o| o.reference_frd);
    let (ref_hold, _, _) = design(holdout, |o| o.reference_frd);
    let (counts, good_counts) = geometry(&svd, limits.maximum_condition_number);
    let (train_ref, good_ref) = geometry(&ref_fit, limits.maximum_condition_number);
    let (held_ref, good_holdout) = geometry(&ref_hold, limits.maximum_condition_number);
    report["training_count_geometry"] = counts;
    report["training_reference_geometry"] = train_ref;
    report["holdout_reference_geometry"] = held_ref;
    if !good_ref || !good_counts {
        return Err("requires_well_conditioned_three_axis_reference_and_count_excitation");
    }
    if !good_holdout {
        return Err("requires_well_conditioned_independent_holdout_across_three_axes");
    }
    // Translate the normalized fit to coefficients [offset, x, y, z].
    let back_transform = |v: [f64; 4]| {
        let row = [v[0] / scale, v[1] / scale, v[2] / scale];
        [v[3] - dot(&row, &center), row[0], row[1], row[2]]
    };
    let coeff: [[f64; 4]; 3] = std::array::from_fn(|axis| {
        let samples: Vec<_> = training.iter().map(|o| o.reference_frd[axis]).collect();
        back_transform(svd.step(&samples))
    });
    let matrix = coeff.map(|c| [c[1], c[2], c[3]]);
    let inverse = Jacobi::new(matrix.to_vec());
    if !geometry(&inverse, limits.maximum_condition_number).1 {
        return Err("calibration_transform_is_singular_or_ill_conditioned");
    }
    let predict =
        |o: &Observation| coeff.map(|row| dot(&row, &[1.0, o.counts[0], o.counts[1], o.counts[2]]));
    let mut errors: Vec<_> = holdout
        .iter()
        .map(|o| distance(predict(o), o.reference_frd))
        .collect();
    errors.sort_by(f64::total_cmp);
    let maximum = *errors.last().unwrap();
    let upper = maximum + limits.holdout_reference_bound;
    if !upper.is_finite() {
        return Err("invalid_calibration_residual");
    }
    report["holdout"] = json!({
        "maximum_vector_residual":maximum, "p95_vector_residual":errors[(95 * errors.len()).div_ceil(100)-1],
        "reference_error_bound":limits.holdout_reference_bound,"maximum_error_upper_bound":upper,
        "maximum_accepted_error":limits.maximum_holdout_error,
    });
    if upper > limits.maximum_holdout_error {
        return Err("independent_imu_calibration_holdout_failed");
    }
    let offset = coeff.map(|row| row[0]);
    report["transform"] = json!({"provenance":"fitted_nuisance", "matrix_frd_per_count":matrix,
        "offset_frd":offset, "bias_counts":inverse.step(&offset.map(|value| -value)),
        "coefficient_order":["offset","sensor_x","sensor_y","sensor_z"]});
    let training_count_ranges: [[f64; 2]; 3] = std::array::from_fn(|axis| {
        training.iter().fold(
            [training[0].counts[axis]; 2],
            |[lower, upper], observation| {
                let count = observation.counts[axis];
                [lower.min(count), upper.max(count)]
            },
        )
    });
    report["training_count_ranges"] = json!(training_count_ranges);
    let dof = training.len() - 4;
    if dof > 0 {
        let directions = std::array::from_fn::<_, 4, _>(|i| back_transform(svd.direction(i)));
        let unscaled: [[f64; 4]; 4] = std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                (0..4)
                    .map(|i| directions[i][r] * directions[i][c] / svd.values[i].powi(2))
                    .sum()
            })
        });
        let covariance: [[[f64; 4]; 4]; 3] = std::array::from_fn(|axis| {
            let variance = training
                .iter()
                .map(|o| (o.reference_frd[axis] - predict(o)[axis]).powi(2))
                .sum::<f64>()
                / dof as f64;
            unscaled.map(|row| row.map(|value| value * variance))
        });
        if covariance.iter().flatten().flatten().all(|n| n.is_finite()) {
            report["coefficient_covariance_by_frd_axis"] = json!(covariance);
        }
    }
    report["status"] = json!("available");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        maximum_condition_number: 20.0,
        maximum_holdout_error: 0.05,
        holdout_reference_bound: 0.01,
    };

    fn fixture(vectors: &[[f64; 3]]) -> Vec<Observation> {
        vectors
            .iter()
            .map(|&counts| Observation {
                counts,
                reference_frd: [
                    1.0 + 0.02 * counts[1] - 0.001 * counts[2],
                    2.0 - 0.03 * counts[0],
                    3.0 + 0.01 * counts[2],
                ],
            })
            .collect()
    }

    #[test]
    fn recovers_an_installed_axis_map_and_withholds_a_failed_holdout() {
        let train = fixture(&[
            [100., 0., 0.],
            [-100., 0., 0.],
            [0., 100., 0.],
            [0., -100., 0.],
            [0., 0., 100.],
            [0., 0., -100.],
        ]);
        let mut hold = fixture(&[
            [40., 0., 0.],
            [0., 40., 0.],
            [0., 0., 40.],
            [-20., -20., -20.],
        ]);
        let fit = assess(&train, &hold, LIMITS);
        assert_eq!(fit["status"], "available");
        assert_eq!(fit["training_count_geometry"]["rank"], 4);
        assert!(
            (fit["transform"]["matrix_frd_per_count"][0][1]
                .as_f64()
                .unwrap()
                - 0.02)
                .abs()
                < 1e-12
        );
        assert!((fit["transform"]["bias_counts"][2].as_f64().unwrap() + 300.0).abs() < 1e-10);
        assert!(fit["coefficient_covariance_by_frd_axis"].is_array());
        assert!(
            fit["holdout"]["maximum_error_upper_bound"]
                .as_f64()
                .unwrap()
                < 0.011
        );

        hold[2].reference_frd[2] += 0.1;
        let rejected = assess(&train, &hold, LIMITS);
        assert_eq!(
            rejected["reason"],
            "independent_imu_calibration_holdout_failed"
        );
        assert!(rejected["transform"].is_null());
        let stationary: Vec<_> = train
            .into_iter()
            .map(|o| Observation {
                reference_frd: [0.0; 3],
                ..o
            })
            .collect();
        let rejected = assess(&stationary, &hold, LIMITS);
        assert_eq!(rejected["training_reference_geometry"]["rank"], 1);
        assert!(rejected["transform"].is_null());
    }
}
