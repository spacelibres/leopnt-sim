//! Six-state ENU position and velocity covariance for the modeled ideal IMU.
//! State ordering is [E, N, U, vE, vN, vU]. No process noise is introduced.

use serde::{Deserialize, Serialize};

use super::{dot, norm, Matrix3, Vector3};

pub type Covariance = [[f64; 6]; 6];

// NIST/SEMATECH chi-square table, 3 degrees of freedom at 0.95 cumulative probability.
pub(crate) const POSITION_95_THRESHOLD: f64 = 7.815;

pub(crate) fn matrix<const N: usize, const M: usize>(
    entry: impl Fn(usize, usize) -> f64,
) -> [[f64; M]; N] {
    std::array::from_fn(|i| std::array::from_fn(|j| entry(i, j)))
}

pub fn initial_covariance(horizontal: f64, vertical: f64, velocity: f64) -> Option<Covariance> {
    diagonal_covariance([
        horizontal, horizontal, vertical, velocity, velocity, velocity,
    ])
}

pub(crate) fn diagonal_covariance(sigmas: [f64; 6]) -> Option<Covariance> {
    if sigmas
        .iter()
        .any(|s| !s.is_finite() || *s < 0.0 || !s.powi(2).is_finite())
    {
        return None;
    }
    Some(matrix(|i, j| if i == j { sigmas[i].powi(2) } else { 0.0 }))
}

/// Propagate F P Fᵀ, where F carries constant velocity error over dt seconds.
pub fn propagate_covariance(prior: &Covariance, dt: f64) -> Option<Covariance> {
    if !dt.is_finite() || dt < 0.0 {
        return None;
    }
    let next: Covariance = matrix(|i, j| {
        let row = if i < 3 { dt * prior[i + 3][j] } else { 0.0 };
        let column = if j < 3 { dt * prior[i][j + 3] } else { 0.0 };
        let rate = if i < 3 && j < 3 {
            dt * dt * prior[i + 3][j + 3]
        } else {
            0.0
        };
        prior[i][j] + row + column + rate
    });
    next.iter().flatten().all(|v| v.is_finite()).then_some(next)
}

pub(crate) fn cholesky<const N: usize>(a: [[f64; N]; N]) -> Option<[[f64; N]; N]> {
    let mut lower = [[0.0; N]; N];
    for i in 0..N {
        for j in 0..=i {
            let mut value = a[i][j];
            for k in 0..j {
                value -= lower[i][k] * lower[j][k];
            }
            if i == j {
                if !(value > 0.0 && value.is_finite()) {
                    return None;
                }
                lower[i][j] = value.sqrt();
            } else {
                lower[i][j] = value / lower[j][j];
            }
        }
    }
    Some(lower)
}

pub(crate) fn solve(lower: &Matrix3, mut x: Vector3) -> Vector3 {
    for i in 0..3 {
        for k in 0..i {
            x[i] -= lower[i][k] * x[k];
        }
        x[i] /= lower[i][i];
    }
    for i in (0..3).rev() {
        for k in i + 1..3 {
            x[i] -= lower[k][i] * x[k];
        }
        x[i] /= lower[i][i];
    }
    x
}

pub(crate) fn product<const N: usize, const K: usize, const M: usize>(
    a: &[[f64; K]; N],
    b: &[[f64; M]; K],
) -> [[f64; M]; N] {
    matrix(|i, j| (0..K).map(|k| a[i][k] * b[k][j]).sum())
}

pub(crate) fn transpose<const N: usize, const M: usize>(a: &[[f64; M]; N]) -> [[f64; N]; M] {
    matrix(|i, j| a[j][i])
}

#[derive(Serialize)]
pub struct PositionUpdate {
    pub delta: [f64; 6],
    pub covariance: Covariance,
}

/// Condition on a simultaneous independent position fix using its full R.
/// A missing or invalid uncertainty leaves this joint update unavailable.
pub fn condition_on_position(
    prior: &Covariance,
    innovation: Vector3,
    measurement_covariance: Matrix3,
) -> Option<PositionUpdate> {
    condition_on_pv_component(prior, innovation, measurement_covariance, 0)
}

pub(crate) fn condition_on_velocity(
    prior: &Covariance,
    innovation: Vector3,
    measurement_covariance: Matrix3,
) -> Option<PositionUpdate> {
    condition_on_pv_component(prior, innovation, measurement_covariance, 3)
}

fn condition_on_pv_component(
    prior: &Covariance,
    innovation: Vector3,
    measurement_covariance: Matrix3,
    component: usize,
) -> Option<PositionUpdate> {
    if !prior
        .iter()
        .flatten()
        .chain(&innovation)
        .all(|v| v.is_finite())
    {
        return None;
    }
    let noise = position_covariance(measurement_covariance)?;
    let lower = cholesky(matrix(|i, j| prior[component + i][component + j] + noise[i][j]))?;
    let gain = prior.map(|row| solve(&lower, std::array::from_fn(|i| row[component + i])));
    let delta = gain.map(|row| dot(&row, &innovation));
    // Joseph form retains the covariance symmetry and positive semidefiniteness.
    let a: Covariance = matrix(|i, j| {
        let kh = if (component..component + 3).contains(&j) { gain[i][j - component] } else { 0.0 };
        (if i == j { 1.0 } else { 0.0 }) - kh
    });
    let prediction = product(&product(&a, prior), &transpose(&a));
    let measurement = product(&product(&gain, &noise), &transpose(&gain));
    let covariance: Covariance = matrix(|i, j| {
        (prediction[i][j] + prediction[j][i] + measurement[i][j] + measurement[j][i]) / 2.0
    });
    covariance
        .iter()
        .flatten()
        .chain(&delta)
        .all(|v| v.is_finite())
        .then_some(PositionUpdate { delta, covariance })
}

pub(crate) fn position_covariance(r: Matrix3) -> Option<Matrix3> {
    if !r.iter().flatten().all(|value| value.is_finite()) {
        return None;
    }
    let tolerance = 128.0 * f64::EPSILON * r.iter().flatten().map(|v| v.abs()).fold(0.0, f64::max);
    if r.iter().enumerate().any(|(i, row)| {
        row.iter()
            .enumerate()
            .any(|(j, &value)| (value - r[j][i]).abs() > tolerance)
    }) {
        return None;
    }
    let noise = matrix(|i, j| r[i][j] * 0.5 + r[j][i] * 0.5);
    cholesky(noise).map(|_| noise)
}

#[derive(Deserialize)]
pub struct RecentUpdate {
    pub observed_s: f64,
    pub position: Vector3,
    pub velocity: Option<Vector3>,
}

#[derive(Deserialize)]
pub struct CorrectionInput {
    pub observed_s: f64,
    pub applied_s: f64,
    pub measurement: Vector3,
    pub prior_position: Vector3,
    pub closing_position: Vector3,
    pub closing_velocity: Vector3,
    pub prior_covariance: Option<Covariance>,
    pub measurement_covariance: Option<Matrix3>,
    pub recent_updates: Vec<RecentUpdate>,
}

#[derive(Serialize)]
pub struct Correction {
    pub delivered_position: Vector3,
    pub delivered_velocity: Option<Vector3>,
    pub delivered_covariance: Option<Covariance>,
    pub observed_delta: Vector3,
    pub velocity_delta: Option<Vector3>,
    pub observed_covariance: Option<Covariance>,
    pub position_change_m: f64,
}

/// Compute the navigation correction at delivery without changing flown states.
/// The ideal inertial model transports the position and velocity innovations
/// across the observation-to-delivery interval.
pub fn receiver_correction(input: CorrectionInput) -> Option<Correction> {
    let dt = input.applied_s - input.observed_s;
    if !dt.is_finite() || dt < 0.0 || input.observed_s < 0.0 {
        return None;
    }
    let mut prior = input.prior_position;
    for earlier in input.recent_updates {
        let elapsed = input.observed_s - earlier.observed_s;
        if !elapsed.is_finite() || elapsed < 0.0 {
            return None;
        }
        for (i, value) in prior.iter_mut().enumerate() {
            *value += earlier.position[i] + elapsed * earlier.velocity.map_or(0.0, |v| v[i]);
        }
    }
    let residual = std::array::from_fn(|i| input.measurement[i] - prior[i]);
    let update = input
        .prior_covariance
        .as_ref()
        .zip(input.measurement_covariance)
        .and_then(|(p, r)| condition_on_position(p, residual, r));
    let (observed_delta, velocity_delta, observed_covariance) = if let Some(update) = update {
        let [e, n, u, ve, vn, vu] = update.delta;
        ([e, n, u], Some([ve, vn, vu]), Some(update.covariance))
    } else {
        (residual, None, None)
    };
    let delivered_covariance = observed_covariance
        .as_ref()
        .and_then(|p| propagate_covariance(p, dt));
    let shift: Vector3 =
        std::array::from_fn(|i| observed_delta[i] + dt * velocity_delta.map_or(0.0, |v| v[i]));
    let delivered_position: Vector3 = std::array::from_fn(|i| input.closing_position[i] + shift[i]);
    let delivered_velocity: Option<Vector3> =
        velocity_delta.map(|delta| std::array::from_fn(|i| input.closing_velocity[i] + delta[i]));
    let position_change_m = norm(shift.into_iter());
    if !position_change_m.is_finite()
        || !delivered_position
            .iter()
            .chain(delivered_velocity.iter().flatten())
            .all(|v| v.is_finite())
    {
        return None;
    }
    Some(Correction {
        delivered_position,
        delivered_velocity,
        delivered_covariance,
        observed_delta,
        velocity_delta,
        observed_covariance,
        position_change_m,
    })
}
