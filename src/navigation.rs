//! Numerical core of the browser's corrected-pseudorange navigation.
//! The caller validates measurement identity, clocks, and independent height
//! bounds. Candidate roots and numerical fits are intermediates; only the
//! caller may publish a fix after applying those evidence requirements.

pub mod cadence;
pub(crate) mod endpoint;
pub mod imu_calibration;
pub mod inertial;
pub(crate) mod paced;
pub(crate) mod rates;
pub(crate) mod range_quality;
pub(crate) mod stationary;

use crate::doppler::SPEED_OF_LIGHT_M_S;
use crate::simulation::propagation::{rotate_to_receive as in_receive_frame, stationary_range};
use serde::{Deserialize, Serialize};

type Vector3 = [f64; 3];
type Vector4 = [f64; 4];
type Matrix3 = [[f64; 3]; 3];

fn dot<const N: usize>(a: &[f64; N], b: &[f64; N]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(values: impl Iterator<Item = f64> + Clone) -> f64 {
    let scale = values.clone().map(f64::abs).fold(0.0, f64::max);
    if scale == 0.0 || !scale.is_finite() {
        return scale;
    }
    let (mut sum, mut error) = (0.0, 0.0);
    for value in values {
        let square = (value / scale).powi(2) - error;
        let next = sum + square;
        error = (next - sum) - square;
        sum = next;
    }
    sum.sqrt() * scale
}

fn position(state: Vector4) -> Vector3 {
    [state[0], state[1], state[2]]
}

fn distance(a: Vector3, b: Vector3) -> f64 {
    norm(a.into_iter().zip(b).map(|(x, y)| x - y))
}

pub(crate) fn vertical_sigma_m(point: Vector3, covariance: Matrix3) -> f64 {
    let geo = crate::geodesy::ecef_to_geodetic(point);
    let (sin_lat, cos_lat) = geo.latitude_deg.to_radians().sin_cos();
    let (sin_lon, cos_lon) = geo.longitude_deg.to_radians().sin_cos();
    let up = [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat];
    let projected = covariance.map(|row| dot(&row, &up));
    dot(&up, &projected).max(0.0).sqrt()
}

/// Empirical per-range sigma from the post-fit residuals (variance-component
/// calibration). The fixed ADC quantisation prior (≈21 m) overstates the
/// observed scatter by roughly two orders of magnitude; this recovers the
/// scatter actually measured by the accepted ranges so the reported
/// covariance axes reflect the data rather than the prior.
pub(crate) fn empirical_range_sigma_m(residuals_m: &[f64], fitted: usize) -> Option<f64> {
    let dof = residuals_m.len().saturating_sub(fitted);
    if dof == 0 {
        return None;
    }
    let rss: f64 = residuals_m.iter().map(|r| r * r).sum();
    let sigma = (rss / dof as f64).sqrt();
    (sigma.is_finite() && sigma > 0.0).then_some(sigma)
}

struct Jacobi<const N: usize> {
    columns: Vec<[f64; N]>,
    vectors: [[f64; N]; N],
    values: [f64; N],
    resolved: [bool; N],
    rank: usize,
    observable_condition: Option<f64>,
}

impl<const N: usize> Jacobi<N> {
    // One-sided Jacobi SVD. Work on the whitened design directly so rank
    // and the solve do not square its condition number.
    fn new(mut columns: Vec<[f64; N]>) -> Self {
        let mut vectors =
            std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }));
        for _ in 0..48 {
            let mut changed = false;
            for p in 0..N {
                for q in p + 1..N {
                    let (mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0);
                    for row in &columns {
                        aa += row[p] * row[p];
                        bb += row[q] * row[q];
                        ab += row[p] * row[q];
                    }
                    if ab.abs() <= f64::EPSILON * 8.0 * (aa * bb).sqrt() {
                        continue;
                    }
                    let z = (bb - aa) / (2.0 * ab);
                    let t = (if z < 0.0 { -1.0 } else { 1.0 }) / (z.abs() + 1.0_f64.hypot(z));
                    let c = 1.0 / 1.0_f64.hypot(t);
                    let s = t * c;
                    for row in columns.iter_mut().chain(vectors.iter_mut()) {
                        let (x, y) = (row[p], row[q]);
                        row[p] = c * x - s * y;
                        row[q] = s * x + c * y;
                    }
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        let values = std::array::from_fn(|i| norm(columns.iter().map(|row| row[i])));
        let largest = values.iter().copied().fold(0.0, f64::max);
        let cutoff = largest * columns.len().max(N) as f64 * f64::EPSILON * 16.0;
        let resolved = values.map(|value| value > cutoff);
        let rank = resolved.iter().filter(|&&ok| ok).count();
        let smallest = values
            .iter()
            .zip(resolved)
            .filter_map(|(&value, ok)| ok.then_some(value))
            .fold(f64::INFINITY, f64::min);
        Self {
            columns,
            vectors,
            values,
            resolved,
            rank,
            observable_condition: (rank > 0).then(|| largest / smallest),
        }
    }

    fn direction(&self, i: usize) -> [f64; N] {
        self.vectors.map(|r| r[i])
    }

    fn step(&self, residuals: &[f64]) -> [f64; N] {
        let projected = std::array::from_fn(|j| {
            if self.resolved[j] {
                self.columns
                    .iter()
                    .zip(residuals)
                    .map(|(row, r)| row[j] * r)
                    .sum::<f64>()
                    / self.values[j].powi(2)
            } else {
                0.0
            }
        });
        self.vectors.map(|row| dot(&row, &projected))
    }

    fn descending(&self) -> [usize; N] {
        let mut order = std::array::from_fn(|i| i);
        order.sort_by(|&a, &b| self.values[b].total_cmp(&self.values[a]));
        order
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct RangeObservation {
    pub satellite_m: Vector3,
    pub pseudorange_m: f64,
    pub sigma_m: f64,
}

fn valid_ranges(observations: &[RangeObservation]) -> bool {
    observations.iter().all(|o| {
        o.satellite_m.iter().all(|v| v.is_finite())
            && o.pseudorange_m.is_finite()
            && o.pseudorange_m > 0.0
            && o.sigma_m.is_finite()
            && o.sigma_m > 0.0
    })
}

/// Derive the positive-distance roots of the differenced squared-range
/// equations. H3 provides only the numerical starting point for refinement.
pub fn range_candidates(observations: &[RangeObservation], rotating: bool) -> Option<Vec<Vector4>> {
    if observations.len() < 4 || !valid_ranges(observations) {
        return None;
    }
    let satellite = |o: &RangeObservation| {
        if rotating {
            in_receive_frame(o.satellite_m, o.pseudorange_m / SPEED_OF_LIGHT_M_S)
        } else {
            o.satellite_m
        }
    };
    let first = observations.first()?;
    let sat = satellite(first);
    let (rows, rhs): (Vec<_>, Vec<_>) = observations[1..]
        .iter()
        .map(|o| {
            let s = satellite(o);
            let d: Vector3 = std::array::from_fn(|i| s[i] - sat[i]);
            let delta = o.pseudorange_m - first.pseudorange_m;
            (
                [d[0], d[1], d[2], delta],
                (dot(&d, &d) - delta * delta) / 2.0,
            )
        })
        .unzip();
    let svd = Jacobi::new(rows);
    if svd.rank < 3 {
        return None;
    }
    let base = svd.step(&rhs);
    let candidates = if svd.rank == 3 {
        let v = svd.direction(svd.resolved.iter().position(|&ok| !ok)?);
        let lorentz = |p: Vector4, q: Vector4| dot(&position(p), &position(q)) - p[3] * q[3];
        let (a, b, c) = (lorentz(v, v), 2.0 * lorentz(base, v), lorentz(base, base));
        let discriminant = b * b - 4.0 * a * c;
        if discriminant < 0.0 {
            return Some(Vec::new());
        }
        if a.abs() < 64.0 * f64::EPSILON {
            return None;
        }
        let roots = if discriminant == 0.0 {
            vec![-b / (2.0 * a)]
        } else {
            let numerator = -0.5
                * (b + if b < 0.0 {
                    -discriminant.sqrt()
                } else {
                    discriminant.sqrt()
                });
            vec![numerator / a, c / numerator]
        };
        roots
            .into_iter()
            .map(|t| std::array::from_fn(|i| base[i] + t * v[i]))
            .collect()
    } else {
        vec![base]
    };
    Some(
        candidates
            .into_iter()
            .filter(|p| {
                p.iter().all(|v| v.is_finite())
                    && observations
                        .iter()
                        .all(|o| p[3] + (o.pseudorange_m - first.pseudorange_m) > 0.0)
            })
            .map(|p| {
                let point = std::array::from_fn(|i| sat[i] + p[i]);
                let bias = first.pseudorange_m - p[3];
                let [x, y, z] = if rotating {
                    in_receive_frame(point, -bias / SPEED_OF_LIGHT_M_S)
                } else {
                    point
                };
                [x, y, z, bias]
            })
            .collect(),
    )
}

#[derive(Serialize)]
pub struct ObservableMode {
    direction_clock: Vector4,
    sigma_m: f64,
}

#[derive(Serialize)]
pub struct RangeGeometry {
    pub rank: usize,
    pub condition_number: Option<f64>,
    pub observable_condition_number: Option<f64>,
    pub observable_modes: Vec<ObservableMode>,
}

#[derive(Serialize)]
pub struct RangeFit {
    pub point_m: Vector3,
    pub clock_bias_m: f64,
    pub normalized_residuals: Vec<f64>,
    pub covariance_m2: Matrix3,
    pub axes: Vector3,
    pub directions: Matrix3,
    // Displacements in the supplied Cartesian frame due to +1 sigma per range.
    pub range_responses_m: Vec<Vector3>,
}

#[derive(Serialize)]
#[serde(tag = "kind", content = "fit", rename_all = "snake_case")]
pub enum RangeOutcome {
    InvalidLineOfSight,
    Withheld,
    InvalidStep,
    NotConverged,
    Converged(Box<RangeFit>),
}

#[derive(Serialize)]
pub struct RangeRefinement {
    pub geometry: Option<RangeGeometry>,
    pub outcome: RangeOutcome,
}

/// Linearize and, when evidence permits, refine one four-state range fit.
/// The caller evaluates residual and height acceptance before publishing it.
pub fn refine_ranges(
    observations: &[RangeObservation],
    rotating: bool,
    initial: Vector4,
    search_center: Option<Vector3>,
    allow_refinement: bool,
) -> RangeRefinement {
    use RangeOutcome::*;
    let mut result = RangeRefinement {
        geometry: None,
        outcome: InvalidLineOfSight,
    };
    if !valid_ranges(observations) {
        return result;
    }
    let mut state = if let (Some([x, y, z]), Some(first)) = (search_center, observations.first()) {
        [
            x,
            y,
            z,
            first.pseudorange_m - distance([x, y, z], first.satellite_m),
        ]
    } else {
        initial
    };
    for _ in 0..20 {
        let mut rows = Vec::with_capacity(observations.len());
        let mut residuals = Vec::with_capacity(observations.len());
        for obs in observations {
            let Some((range, [x, y, z])) =
                stationary_range(obs.satellite_m, position(state), rotating)
            else {
                result.outcome = InvalidLineOfSight;
                return result;
            };
            rows.push([x, y, z, 1.0].map(|v| v / obs.sigma_m));
            residuals.push((obs.pseudorange_m - range - state[3]) / obs.sigma_m);
        }
        let svd = Jacobi::new(rows);
        let condition = if svd.rank == 4 {
            svd.observable_condition
        } else {
            None
        };
        let can_solve = allow_refinement && condition.is_some_and(|c| c <= 1e8);
        let mut geometry = RangeGeometry {
            rank: svd.rank,
            condition_number: condition,
            observable_condition_number: svd.observable_condition,
            observable_modes: Vec::new(),
        };
        if !can_solve {
            for i in 0..4 {
                if svd.resolved[i] {
                    geometry.observable_modes.push(ObservableMode {
                        direction_clock: svd.direction(i),
                        sigma_m: 1.0 / svd.values[i],
                    });
                }
            }
            result.geometry = Some(geometry);
            result.outcome = Withheld;
            return result;
        }
        result.geometry = Some(geometry);
        let delta = svd.step(&residuals);
        if delta.iter().any(|v| !v.is_finite()) {
            result.outcome = InvalidStep;
            return result;
        }
        if norm(delta.into_iter()) < 1e-6 {
            let covariance_m2 = std::array::from_fn(|i| {
                std::array::from_fn(|j| {
                    (0..4)
                        .map(|k| svd.vectors[i][k] * svd.vectors[j][k] / svd.values[k].powi(2))
                        .sum()
                })
            });
            let factor: [Vector3; 4] =
                std::array::from_fn(|k| std::array::from_fn(|i| svd.vectors[i][k] / svd.values[k]));
            let principal = Jacobi::new(factor.to_vec());
            let order = principal.descending();
            let range_responses_m = svd
                .columns
                .iter()
                .map(|row| {
                    std::array::from_fn(|j| {
                        (0..4).map(|k| row[k] / svd.values[k] * factor[k][j]).sum()
                    })
                })
                .collect();
            result.outcome = Converged(Box::new(RangeFit {
                point_m: position(state),
                clock_bias_m: state[3],
                normalized_residuals: residuals,
                covariance_m2,
                axes: order.map(|i| principal.values[i]),
                directions: order.map(|i| principal.direction(i)),
                range_responses_m,
            }));
            return result;
        }
        for i in 0..4 {
            state[i] += delta[i];
        }
    }
    result.outcome = NotConverged;
    result
}

#[derive(Serialize)]
pub struct PositionEllipsoid {
    pub axes: Vector3,
    pub principal_directions_enu: Matrix3,
}

/// Principal axes of a symmetric positive semidefinite position covariance.
pub fn position_ellipsoid(covariance: Matrix3) -> Option<PositionEllipsoid> {
    if !covariance.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let scale = covariance
        .iter()
        .flatten()
        .map(|v| v.abs())
        .fold(0.0, f64::max);
    if scale == 0.0 {
        return Some(PositionEllipsoid {
            axes: [0.0; 3],
            principal_directions_enu: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        });
    }
    let principal = Jacobi::new(covariance.map(|row| row.map(|x| x / scale)).to_vec());
    let order = principal.descending();
    Some(PositionEllipsoid {
        axes: order.map(|i| principal.values[i].sqrt() * scale.sqrt()),
        principal_directions_enu: order.map(|i| principal.direction(i)),
    })
}

#[derive(Serialize)]
pub struct LocalRangeProjection {
    pub horizontal_semiaxes_m: [f64; 2],
    pub ellipsoidal_height_sigma_m: f64,
    pub basis_vectors_ecef_m: Matrix3,
    pub components: Vec<Vector3>,
}

/// Project the covariance square root onto the display ENU axes at the fix.
pub fn local_range_projection(
    responses: &[Vector3],
    axes: Matrix3,
) -> Option<LocalRangeProjection> {
    let components: Vec<_> = responses
        .iter()
        .map(|v| axes.map(|axis| dot(&axis, v)))
        .collect();
    if !components.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let largest = components
        .iter()
        .flat_map(|v| [v[0].abs(), v[1].abs()])
        .fold(0.0, f64::max);
    if largest <= 0.0 {
        return None;
    }
    let principal = Jacobi::new(
        components
            .iter()
            .map(|v| [v[0] / largest, v[1] / largest])
            .collect(),
    );
    let order = principal.descending();
    let horizontal = order.map(|i| principal.values[i] * largest);
    let vertical = norm(components.iter().map(|v| v[2]));
    if horizontal
        .into_iter()
        .chain([vertical])
        .any(|v| !v.is_finite() || v <= 0.0)
    {
        return None;
    }
    let [east, north, up] = axes;
    let basis = std::array::from_fn(|j| {
        if j == 2 {
            up.map(|u| u * vertical)
        } else {
            let [e, n] = principal.direction(order[j]);
            std::array::from_fn(|i| (e * east[i] + n * north[i]) * horizontal[j])
        }
    });
    Some(LocalRangeProjection {
        horizontal_semiaxes_m: horizontal,
        ellipsoidal_height_sigma_m: vertical,
        basis_vectors_ecef_m: basis,
        components,
    })
}
