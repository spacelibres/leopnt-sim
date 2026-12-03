//! Equal-weight range-rate fit with a separate offset in each group.
use super::{dot, Jacobi, Vector3};

#[derive(Clone, Copy)]
pub(crate) struct Observation {
    pub(crate) projection: Vector3,
    pub(crate) corrected_rate_m_s: f64,
}

pub(crate) struct Fit {
    pub(crate) velocity_m_s: Option<Vector3>,
    pub(crate) rank: usize,
    pub(crate) condition: Option<f64>,
    pub(crate) unit_axes: Option<Vector3>,
    pub(crate) biases_m_s: Vec<Option<f64>>,
}

pub(crate) fn fit(groups: &[Vec<Observation>]) -> Fit {
    let means: Vec<_> = groups
        .iter()
        .map(|group| {
            (group.len() > 1).then(|| {
                let n = group.len() as f64;
                let projection: Vector3 = std::array::from_fn(|i| {
                    group.iter().map(|row| row.projection[i]).sum::<f64>() / n
                });
                let rate = group.iter().map(|row| row.corrected_rate_m_s).sum::<f64>() / n;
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
                (
                    std::array::from_fn(|i| row.projection[i] - projection[i]),
                    row.corrected_rate_m_s - rate,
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
        biases_m_s,
    }
}
