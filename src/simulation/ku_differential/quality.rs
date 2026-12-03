use crate::simulation::numerics::{add, cross, dot, scale, sub, Vector};

pub(super) const MAX_LINKS: usize = 8;

pub(super) fn group_sigma(
    directions: &[Vector],
    weights: &[f64],
    selected: &[usize],
) -> Option<f64> {
    if selected.len() < 4 {
        return None;
    }
    let weight_sum: f64 = selected.iter().map(|&i| weights[i]).sum();
    let mean = scale(
        selected.iter().fold([0.0; 3], |sum, &i| {
            add(sum, scale(directions[i], weights[i]))
        }),
        weight_sum.recip(),
    );
    let mut information = [[0.0; 3]; 3];
    for &i in selected {
        let x = sub(directions[i], mean);
        let weight = weights[i];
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

/// Extend the four-ray seed by the strongest additional information.
pub(super) fn extend(directions: &[Vector], weights: &[f64], selected: &mut [usize]) {
    for slot in 4..selected.len() {
        let mut best = None;
        let mut best_score = f64::INFINITY;
        for candidate in 0..directions.len() {
            if selected[..slot].contains(&candidate) {
                continue;
            }
            selected[slot] = candidate;
            let score =
                group_sigma(directions, weights, &selected[..=slot]).unwrap_or(f64::INFINITY);
            if best.is_none() || score < best_score {
                best = Some(candidate);
                best_score = score;
            }
        }
        selected[slot] = best.expect("selection size is bounded by candidate count");
    }
}

/// Refine the seed by swaps after removing the common clock column.
pub(super) fn refine(
    directions: &[Vector],
    weights: &[f64],
    selected: &mut [usize],
) -> Option<f64> {
    let mut score = group_sigma(directions, weights, selected);
    let mut trial = [0; MAX_LINKS];
    let trial = &mut trial[..selected.len()];
    for _ in 0..2 {
        let mut best = None;
        let mut best_score = score;
        trial.copy_from_slice(selected);
        for candidate in 0..directions.len() {
            if selected.contains(&candidate) {
                continue;
            }
            for slot in 0..selected.len() {
                trial[slot] = candidate;
                if let Some(sigma) = group_sigma(directions, weights, trial) {
                    if best_score.is_none_or(|old| sigma < old) {
                        best = Some((slot, candidate));
                        best_score = Some(sigma);
                    }
                }
                trial[slot] = selected[slot];
            }
        }
        let Some((slot, candidate)) = best else {
            break;
        };
        selected[slot] = candidate;
        score = best_score;
    }
    score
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
        let weights = [1.0, 1.0, 1.0, 0.01, 1.0];
        let mut selected = [0, 1, 2, 3];
        let old = group_sigma(&rays, &weights, &selected).unwrap();
        let score = refine(&rays, &weights, &mut selected);
        assert_eq!(selected, [0, 1, 2, 4]);
        assert!(score.unwrap() < old);
        assert!(group_sigma(&[[0.0, 0.0, 1.0]; 4], &[1.0; 4], &[0, 1, 2, 3]).is_none());
    }
}
