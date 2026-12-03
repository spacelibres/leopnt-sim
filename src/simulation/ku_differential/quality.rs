use crate::simulation::numerics::{add, cross, dot, scale, sub, Vector};

pub(super) fn position_sigma(directions: &[Vector; 4], sigmas: &[f64; 4]) -> Option<f64> {
    let weights = sigmas.map(|s| s.recip().powi(2));
    let weight_sum: f64 = weights.iter().sum();
    let mean = scale(
        directions
            .iter()
            .zip(weights)
            .fold([0.0; 3], |sum, (&ray, w)| add(sum, scale(ray, w))),
        weight_sum.recip(),
    );
    let mut information = [[0.0; 3]; 3];
    for (&direction, weight) in directions.iter().zip(weights) {
        let x = sub(direction, mean);
        for (i, row) in information.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                *value += weight * x[i] * x[j];
            }
        }
    }
    let [a, b, c] = information;
    let cofactor = cross(b, c);
    let determinant = dot(a, cofactor);
    let trace = cofactor[0] + cross(c, a)[1] + cross(a, b)[2];
    let sigma = (trace / determinant).sqrt();
    (determinant > 0.0 && sigma.is_finite() && sigma > 0.0).then_some(sigma)
}

pub(super) fn group_sigma(
    directions: &[Vector],
    sigmas: &[f64],
    selected: [usize; 4],
) -> Option<f64> {
    position_sigma(
        &selected.map(|i| directions[i]),
        &selected.map(|i| sigmas[i]),
    )
}

/// Start at the geometry seed and evaluate swaps using the weighted
/// position covariance after removing the common clock column.
pub(super) fn refine(directions: &[Vector], sigmas: &[f64]) -> ([usize; 4], Option<f64>) {
    let mut selected = [0, 1, 2, 3];
    let mut score = group_sigma(directions, sigmas, selected);
    for _ in 0..2 {
        let mut best = selected;
        let mut best_score = score;
        for candidate in 0..directions.len() {
            if selected.contains(&candidate) {
                continue;
            }
            for slot in 0..selected.len() {
                let mut trial = selected;
                trial[slot] = candidate;
                if let Some(sigma) = group_sigma(directions, sigmas, trial) {
                    if best_score.is_none_or(|old| sigma < old) {
                        best = trial;
                        best_score = Some(sigma);
                    }
                }
            }
        }
        if best == selected {
            break;
        }
        selected = best;
        score = best_score;
    }
    (selected, score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_noisy_ray_improves_weighted_position_information() {
        let rays = [
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let sigmas = [1.0, 1.0, 1.0, 10.0, 1.0];
        let old = group_sigma(&rays, &sigmas, [0, 1, 2, 3]).unwrap();
        let (selected, score) = refine(&rays, &sigmas);
        assert_eq!(selected, [0, 1, 2, 4]);
        assert!(score.unwrap() < old);
        assert!(position_sigma(&[[0.0, 0.0, 1.0]; 4], &[1.0; 4]).is_none());
    }
}
