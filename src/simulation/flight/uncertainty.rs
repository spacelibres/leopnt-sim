//! First-order uncertainty propagation, JCGM 102:2011 §6.2.1.
//! The joint state consists of ECEF receiver position and an active,
//! left-applied rotation perturbation resolved in antenna coordinates.
use super::{invalid, rotate, Pose};
use crate::Result;

type Matrix<const N: usize> = [[f64; N]; N];

struct Factors<const N: usize> {
    basis: Matrix<N>,
    weight: [f64; N],
}

/// LDLᵀ factorization with power-of-two axis scaling to preserve the supplied
/// values across disparate position and angle units.
/// Diagonal pivoting permits singular covariances, including exact zero axes.
/// No variance floor, diagonal adjustment, or imputed correlation is applied.
fn factor<const N: usize>(c: Matrix<N>) -> Result<Factors<N>> {
    let invalid_cov = || {
        invalid("could not verify a finite, symmetric, positive semidefinite pose covariance at input precision")
    };
    let mut residual = [[0.0; N]; N];
    let mut scale = [1.0; N];
    for i in 0..N {
        if !c[i][i].is_finite() || c[i][i] < 0.0 {
            return Err(invalid_cov());
        }
        if c[i][i] > 0.0 {
            scale[i] = c[i][i].sqrt().log2().floor().exp2();
            residual[i][i] = c[i][i] / scale[i] / scale[i];
        }
        for j in 0..i {
            let v = c[i][j];
            if !v.is_finite() || v != c[j][i] {
                return Err(invalid_cov());
            }
            if v == 0.0 {
                continue;
            }
            let r = (v / scale[i].min(scale[j])) / scale[i].max(scale[j]);
            if c[i][i] == 0.0 || c[j][j] == 0.0 || !r.is_finite() || r == 0.0 {
                return Err(invalid_cov());
            }
            residual[i][j] = r;
            residual[j][i] = r;
        }
    }
    let mut order: [usize; N] = std::array::from_fn(|i| i);
    let mut lower = [[0.0; N]; N];
    let mut weight = [0.0; N];
    for k in 0..N {
        let pivot = (k..N)
            .max_by(|&a, &b| residual[order[a]][order[a]].total_cmp(&residual[order[b]][order[b]]))
            .expect("nonempty trailing block");
        order.swap(k, pivot);
        let p = order[k];
        if residual[p][p] <= 0.0 {
            if order[k..]
                .iter()
                .any(|&i| order[k..].iter().any(|&j| residual[i][j] != 0.0))
            {
                return Err(invalid_cov());
            }
            break;
        }
        weight[k] = residual[p][p];
        lower[p][k] = 1.0;
        for &i in &order[k + 1..] {
            lower[i][k] = residual[i][p] / weight[k];
        }
        for (slot, &i) in order.iter().enumerate().skip(k + 1) {
            for &j in &order[slot..] {
                let value = residual[i][j] - lower[i][k] * residual[j][p];
                if !value.is_finite() {
                    return Err(invalid_cov());
                }
                residual[i][j] = value;
                residual[j][i] = value;
            }
        }
    }
    Ok(Factors {
        basis: std::array::from_fn(|i| lower[i].map(|v| v * scale[i])),
        weight,
    })
}

/// Linear map from the unit sphere to the supplied ECEF position covariance
/// ellipsoid. Its columns are in metres and B Bᵀ equals the input in m².
pub fn position_ellipsoid_basis(covariance: [[f64; 3]; 3]) -> Result<[[f64; 3]; 3]> {
    let f = factor(covariance)?;
    Ok(f.basis
        .map(|row| std::array::from_fn(|i| row[i] * f.weight[i].sqrt())))
}

fn propagate<const N: usize, const D: usize>(
    jacobian: [[f64; N]; D],
    factor: &Factors<N>,
) -> Option<Matrix<D>> {
    let modes: [[f64; N]; D] = jacobian.map(|row| {
        std::array::from_fn(|j| row.iter().zip(&factor.basis).map(|(x, r)| x * r[j]).sum())
    });
    let covariance = modes.map(|u| {
        modes.map(|v| {
            (0..N)
                .map(|k| (u[k] * v[k]) * factor.weight[k])
                .sum::<f64>()
        })
    });
    covariance
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(covariance)
}

pub(super) struct PoseUncertainty {
    position: Option<Factors<3>>,
    attitude: Option<Factors<3>>,
    joint: Option<Factors<6>>,
    pub cross_forced_zero: bool,
}

#[derive(Default)]
pub(super) struct Pointing {
    pub position: Option<Matrix<3>>,
    pub attitude: Option<Matrix<3>>,
    pub joint: Option<Matrix<3>>,
    pub az_el_rad2: Option<Matrix<2>>,
}

impl PoseUncertainty {
    pub fn from_pose(p: &Pose) -> Result<Self> {
        let position = p.position_covariance_ecef_m2;
        let attitude = p.attitude_covariance_antenna_rad2;
        let cross = p.position_attitude_cross_covariance_m_rad;
        if let Some(c) = cross {
            for (i, row) in c.iter().enumerate() {
                for (j, &v) in row.iter().enumerate() {
                    if !v.is_finite()
                        || (v != 0.0
                            && (position.is_some_and(|x| x[i][i] == 0.0)
                                || attitude.is_some_and(|a| a[j][j] == 0.0)))
                    {
                        return Err(invalid("nonfinite cross covariance or nonzero cross term on a zero-variance axis"));
                    }
                }
            }
        }
        // Cauchy-Schwarz forces every cross term to zero if one entire
        // marginal has explicitly zero variance. Preserve the missing raw input.
        let zero = [[0.0; 3]; 3];
        let cross_forced_zero =
            cross.is_none() && (position == Some(zero) || attitude == Some(zero));
        let joint = match (
            position,
            attitude,
            cross.or(cross_forced_zero.then_some(zero)),
        ) {
            (Some(x), Some(a), Some(c)) => {
                let matrix = std::array::from_fn(|i| {
                    std::array::from_fn(|j| match (i < 3, j < 3) {
                        (true, true) => x[i][j],
                        (true, false) => c[i][j - 3],
                        (false, true) => c[j][i - 3],
                        (false, false) => a[i - 3][j - 3],
                    })
                });
                Some(factor(matrix)?)
            }
            _ => None,
        };
        Ok(Self {
            position: position.map(factor).transpose()?,
            attitude: attitude.map(factor).transpose()?,
            joint,
            cross_forced_zero,
        })
    }

    pub fn range_sigma(&self, los: [f64; 3]) -> Option<f64> {
        Some(propagate([los], self.position.as_ref()?)?[0][0].sqrt())
    }

    pub fn pointing(&self, pose: &Pose, los: [f64; 3], range: f64) -> Pointing {
        let (Some(body), Some(mount)) = (pose.body_from_ecef_wxyz, pose.antenna_from_body_wxyz)
        else {
            return Pointing::default();
        };
        let to_antenna = |v| rotate(mount, rotate(body, v));
        let [x, y, z] = to_antenna(los);
        // For u=(s-r)/|s-r| the position Jacobian is R (u uᵀ - I)/range.
        let columns = [0, 1, 2].map(|i| {
            to_antenna(std::array::from_fn(|j| {
                (los[j] * los[i] - f64::from(i == j)) / range
            }))
        });
        let pos = [0, 1, 2].map(|i| columns.map(|col| col[i]));
        // delta_theta x (R u), with delta_theta in antenna coordinates.
        let att = [[0., z, -y], [-z, 0., x], [y, -x, 0.]];
        let rows = [0, 1, 2].map(|i| {
            [
                pos[i][0], pos[i][1], pos[i][2], att[i][0], att[i][1], att[i][2],
            ]
        });
        let joint = self.joint.as_ref().and_then(|f| propagate(rows, f));
        let az_el_rad2 = self.joint.as_ref().and_then(|f| {
            let h = x.hypot(y);
            if h <= f64::EPSILON {
                return None;
            }
            let norm2 = h * h + z * z;
            let d = [
                [-y / h / h, x / h / h, 0.0],
                [-z * x / h / norm2, -z * y / h / norm2, h / norm2],
            ];
            let angular = d.map(|g| {
                std::array::from_fn(|j| g[0] * rows[0][j] + g[1] * rows[1][j] + g[2] * rows[2][j])
            });
            propagate(angular, f)
        });
        Pointing {
            position: self.position.as_ref().and_then(|f| propagate(pos, f)),
            attitude: self.attitude.as_ref().and_then(|f| propagate(att, f)),
            joint,
            az_el_rad2,
        }
    }
}
