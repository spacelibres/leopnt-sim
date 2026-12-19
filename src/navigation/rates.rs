//! Range-rate fit with a separate offset in each group.
use super::{dot, inertial::position_covariance, Jacobi, Vector3};

pub(crate) type Covariance3 = [[f64; 3]; 3];

#[derive(Clone, Copy)]
pub(crate) struct Observation {
    pub(crate) projection: Vector3,
    pub(crate) corrected_rate_m_s: f64,
    pub(crate) weight: f64,
}

pub(crate) struct Fit {
    pub(crate) velocity_m_s: Option<Vector3>,
    pub(crate) rank: usize,
    pub(crate) condition: Option<f64>,
    pub(crate) unit_axes: Option<Vector3>,
    pub(crate) unit_covariance: Option<Covariance3>,
    pub(crate) biases_m_s: Vec<Option<f64>>,
}

impl Fit {
    pub(crate) fn covariance(&self, residual_sigma_m_s: f64) -> Option<Covariance3> {
        let variance = residual_sigma_m_s.powi(2);
        position_covariance(
            self.unit_covariance?
                .map(|row| row.map(|element| element * variance)),
        )
    }
}

pub(crate) fn fit(groups: &[Vec<Observation>]) -> Fit {
    let means: Vec<_> = groups
        .iter()
        .map(|group| {
            (group.len() > 1).then(|| {
                let weight: f64 = group.iter().map(|row| row.weight).sum();
                let projection: Vector3 = std::array::from_fn(|i| {
                    group
                        .iter()
                        .map(|row| row.weight * row.projection[i])
                        .sum::<f64>()
                        / weight
                });
                let rate = group
                    .iter()
                    .map(|row| row.weight * row.corrected_rate_m_s)
                    .sum::<f64>()
                    / weight;
                (projection, rate)
            })
        })
        .collect();
    let (rows, residuals): (Vec<_>, Vec<_>) = groups
        .iter()
        .zip(&means)
        .filter_map(|(group, mean)| mean.map(|mean| (group, mean)))
        .flat_map(|(group, (projection, rate))| {
            group.iter().map(move |row| {
                let scale = row.weight.sqrt();
                (
                    std::array::from_fn(|i| scale * (row.projection[i] - projection[i])),
                    scale * (row.corrected_rate_m_s - rate),
                )
            })
        })
        .unzip();
    let sky = Jacobi::<3>::new(rows);
    let full_rank = sky.rank == 3 && sky.observable_condition.is_some_and(|c| c <= 1e8);
    let axes = full_rank.then(|| {
        let mut order = sky.descending();
        order.reverse();
        order.map(|i| sky.values[i].recip())
    });
    let unit_covariance = full_rank.then(|| {
        std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                (0..3)
                    .map(|i| sky.vectors[row][i] * sky.vectors[column][i] / sky.values[i].powi(2))
                    .sum()
            })
        })
    });
    let velocity = full_rank
        .then(|| sky.step(&residuals))
        .filter(|v| v.iter().all(|x| x.is_finite()));
    let biases_m_s = means
        .iter()
        .map(|mean| {
            velocity
                .zip(*mean)
                .map(|(velocity, (projection, rate))| rate - dot(&projection, &velocity))
        })
        .collect();
    Fit {
        velocity_m_s: velocity,
        rank: sky.rank,
        condition: sky.observable_condition,
        unit_axes: axes,
        unit_covariance,
        biases_m_s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covariance_respects_weighted_geometry_after_fitting_the_clock() {
        let mut observations = Vec::new();
        for (axis, weight) in [1.0, 2.0, 4.0].into_iter().enumerate() {
            for sign in [-1.0, 1.0] {
                let mut projection = [0.0; 3];
                projection[axis] = sign;
                observations.push(Observation {
                    projection,
                    corrected_rate_m_s: 10.0 + sign,
                    weight,
                });
            }
        }
        let fit = fit(&[observations.clone()]);
        assert!(fit
            .velocity_m_s
            .unwrap()
            .iter()
            .all(|v| (v - 1.0).abs() < 1e-12));
        let covariance = fit.covariance(2.0).unwrap();
        for (axis, expected) in [2.0, 1.0, 0.5].into_iter().enumerate() {
            assert!((covariance[axis][axis] - expected).abs() < 1e-12);
            assert!(covariance[axis]
                .iter()
                .enumerate()
                .all(|(i, value)| i == axis || value.abs() < 1e-12));
        }
        assert!(fit.covariance(0.0).is_none());
        assert!(super::fit(&[observations[..4].to_vec()])
            .covariance(2.0)
            .is_none());
    }
}
