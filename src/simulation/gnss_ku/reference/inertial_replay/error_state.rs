//! ECEF left attitude error and FRD sensor-bias error propagation.
use super::{
    checked_ecef, invalid, json, normalize, product as quaternion_product, rotate, rotation,
    Deserialize, Gravity, ImuInterval, Midpoint, Result, State, Value, EARTH_ROTATION_RAD_S,
};
use crate::navigation::inertial::{
    cholesky, matrix, position_covariance, product, solve, transpose, Covariance,
};
use crate::simulation::numerics::{add, dot, norm, scale, sub, Vector};

const DIM: usize = 15;
const POSITION: usize = 0;
const VELOCITY: usize = 3;
const ANGLE: usize = 6;
const GYRO: usize = 9;
const ACCEL: usize = 12;
pub(super) const MODEL: &str = "ecef_position_velocity_attitude_and_frd_imu_bias";
type Matrix = [[f64; DIM]; DIM];
pub(super) type Matrix3 = [[f64; 3]; 3];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    pub(super) source: String,
    gyro_bias_frd_rad_s: Vector,
    accelerometer_bias_frd_m_s2: Vector,
    initial_covariance: Matrix,
    gyro_white_psd_frd_rad2_per_s: Vector,
    accelerometer_white_psd_frd_m2_per_s3: Vector,
    gyro_bias_walk_psd_frd_rad2_per_s3: Vector,
    accelerometer_bias_walk_psd_frd_m2_per_s5: Vector,
}

impl Input {
    pub(super) fn initialize(&self) -> Result<Estimate> {
        let bias = [self.gyro_bias_frd_rad_s, self.accelerometer_bias_frd_m_s2];
        let density = [
            self.gyro_white_psd_frd_rad2_per_s,
            self.accelerometer_white_psd_frd_m2_per_s3,
            self.gyro_bias_walk_psd_frd_rad2_per_s3,
            self.accelerometer_bias_walk_psd_frd_m2_per_s5,
        ];
        if self.source.trim().is_empty()
            || bias.iter().flatten().any(|value| !value.is_finite())
            || density
                .iter()
                .flatten()
                .any(|&value| !value.is_finite() || value < 0.0)
        {
            return Err(invalid(
                "inertial error state requires calibrated biases, noise densities and a source",
            ));
        }
        let a = &self.initial_covariance;
        if !a.iter().flatten().all(|v| v.is_finite())
            || a.iter().enumerate().any(|(i, row)| {
                row.iter().enumerate().any(|(j, &value)| {
                    let other = a[j][i];
                    (value - other).abs() > 128.0 * f64::EPSILON * value.abs().max(other.abs())
                })
            })
        {
            return Err(invalid(
                "initial inertial error covariance must be finite and symmetric",
            ));
        }
        let covariance = symmetric(a);
        if cholesky(covariance).is_none() {
            return Err(invalid(
                "initial inertial error covariance must be positive definite",
            ));
        }
        Ok(Estimate {
            bias,
            density,
            covariance: Box::new(covariance),
        })
    }

    pub(super) fn report(&self) -> Value {
        json!({
            "source":self.source,"model":MODEL,"provenance":"derived",
            "error_state_order":[
                "position_x","position_y","position_z","velocity_x","velocity_y","velocity_z",
                "attitude_x","attitude_y","attitude_z","gyro_bias_f","gyro_bias_r","gyro_bias_d",
                "accelerometer_bias_f","accelerometer_bias_r","accelerometer_bias_d"
            ],
            "error_state_units":["m","m","m","m/s","m/s","m/s","rad","rad","rad",
                "rad/s","rad/s","rad/s","m/s^2","m/s^2","m/s^2"],
            "attitude_error_frame":"ecef_left_multiplicative"
        })
    }
}

#[derive(Clone)]
pub(super) struct Estimate {
    bias: [Vector; 2],
    density: [Vector; 4],
    pub(super) covariance: Box<Matrix>,
}

pub(super) fn skew([x, y, z]: Vector) -> Matrix3 {
    [[0.0, -z, y], [z, 0.0, -x], [-y, x, 0.0]]
}

pub(super) fn project<const N: usize, const M: usize>(
    transform: &[[f64; M]; N],
    covariance: &[[f64; M]; M],
) -> [[f64; N]; N] {
    product(&product(transform, covariance), &transpose(transform))
}

fn symmetric(value: &Matrix) -> Matrix {
    matrix(|i, j| 0.5 * value[i][j] + 0.5 * value[j][i])
}

fn identity() -> Matrix {
    matrix(|i, j| if i == j { 1.0 } else { 0.0 })
}

fn put_block(destination: &mut Matrix, row: usize, column: usize, block: Matrix3) {
    for (i, values) in block.into_iter().enumerate() {
        destination[row + i][column..column + 3].copy_from_slice(&values);
    }
}

fn dynamics(mid: &Midpoint, gravity: &Gravity, body_to_ecef: Matrix3) -> Matrix {
    let mut dynamics = [[0.0; DIM]; DIM];
    for axis in 0..3 {
        dynamics[POSITION + axis][VELOCITY + axis] = 1.0;
    }
    let earth_rate = [0.0, 0.0, -EARTH_ROTATION_RAD_S];
    put_block(
        &mut dynamics,
        VELOCITY,
        VELOCITY,
        skew(scale(earth_rate, 2.0)),
    );
    put_block(&mut dynamics, ANGLE, ANGLE, skew(earth_rate));
    put_block(
        &mut dynamics,
        VELOCITY,
        ANGLE,
        skew(scale(mid.force_ecef, -1.0)),
    );
    let negative_rotation = body_to_ecef.map(|row| scale(row, -1.0));
    put_block(&mut dynamics, ANGLE, GYRO, negative_rotation);
    put_block(&mut dynamics, VELOCITY, ACCEL, negative_rotation);
    let position_gradient = std::array::from_fn(|axis| {
        let mut before = mid.position;
        let mut after = mid.position;
        before[axis] -= 1.0;
        after[axis] += 1.0;
        scale(
            sub(
                gravity.earth_fixed_acceleration(after, [0.0; 3]),
                gravity.earth_fixed_acceleration(before, [0.0; 3]),
            ),
            0.5,
        )
    });
    put_block(
        &mut dynamics,
        VELOCITY,
        POSITION,
        transpose(&position_gradient),
    );
    dynamics
}

fn diffusion(body_to_ecef: &Matrix3, [gyro, accel, gyro_walk, accel_walk]: [Vector; 4]) -> Matrix {
    let diagonal = |values: Vector| matrix(|i, j| if i == j { values[i] } else { 0.0 });
    let mut noise = [[0.0; DIM]; DIM];
    put_block(
        &mut noise,
        ANGLE,
        ANGLE,
        project(body_to_ecef, &diagonal(gyro)),
    );
    put_block(
        &mut noise,
        VELOCITY,
        VELOCITY,
        project(body_to_ecef, &diagonal(accel)),
    );
    put_block(&mut noise, GYRO, GYRO, diagonal(gyro_walk));
    put_block(&mut noise, ACCEL, ACCEL, diagonal(accel_walk));
    noise
}

fn discrete(dynamics: &Matrix, diffusion: &Matrix, dt: f64) -> Option<(Matrix, Matrix)> {
    let strength = dynamics
        .iter()
        .map(|row| row.iter().map(|v| v.abs()).sum::<f64>())
        .fold(0.0, f64::max)
        * dt;
    if !strength.is_finite() {
        return None;
    }
    // Scale the exponential argument to a row-sum norm of at most 1/4.
    // Integrate process noise at three positive Gauss-Legendre weights.
    let squarings = (strength.log2() + 2.0).ceil().max(0.0) as i32;
    let span = dt * 2.0_f64.powi(-squarings);
    let generator = dynamics.map(|row| row.map(|v| v * span));
    let offset = 0.5 * 0.6_f64.sqrt();
    let fractions = [1.0, 0.5 - offset, 0.5, 0.5 + offset];
    let mut exponentials = [identity(); 4];
    let mut term = identity();
    let mut powers = [1.0; 4];
    for order in 1..=10 {
        term = product(&term, &generator).map(|row| row.map(|v| v / f64::from(order)));
        for (node, exponential) in exponentials.iter_mut().enumerate() {
            powers[node] *= fractions[node];
            for (row, increment) in exponential.iter_mut().zip(term) {
                for (value, delta) in row.iter_mut().zip(increment) {
                    *value += powers[node] * delta;
                }
            }
        }
    }
    let [mut transition, lower, middle, upper] = exponentials;
    let [a, b, c] = [lower, middle, upper].map(|mapping| project(&mapping, diffusion));
    let mut noise =
        matrix(|i, j| span * ((5.0 / 18.0) * (a[i][j] + c[i][j]) + (4.0 / 9.0) * b[i][j]));
    for _ in 0..squarings {
        let moved = project(&transition, &noise);
        noise = matrix(|i, j| noise[i][j] + moved[i][j]);
        transition = product(&transition, &transition);
    }
    Some((transition, noise))
}

fn measurement(attitude: Matrix3) -> [[f64; DIM]; 3] {
    matrix(|i, j| match j {
        POSITION..VELOCITY if i == j => 1.0,
        ANGLE..GYRO => attitude[i][j - ANGLE],
        _ => 0.0,
    })
}

fn reset(angle: Vector) -> Matrix {
    let magnitude = norm(angle);
    let square = magnitude * magnitude;
    let cross = skew(angle);
    let cross_squared = product(&cross, &cross);
    let (first, second) = if magnitude < 1e-4 {
        (0.5 - square / 24.0, 1.0 / 6.0 - square / 120.0)
    } else {
        (
            (1.0 - magnitude.cos()) / square,
            (magnitude - magnitude.sin()) / (square * magnitude),
        )
    };
    let jacobian = matrix(|i, j| {
        (if i == j { 1.0 } else { 0.0 }) + first * cross[i][j] + second * cross_squared[i][j]
    });
    let mut reset = identity();
    put_block(&mut reset, ANGLE, ANGLE, jacobian);
    reset
}

impl Estimate {
    fn valid(covariance: &Matrix) -> bool {
        covariance.iter().flatten().all(|v| v.is_finite())
            && covariance.iter().enumerate().all(|(i, row)| row[i] >= 0.0)
    }

    pub(super) fn predict(
        &self,
        span: &ImuInterval,
        state: &State,
        gravity: &Gravity,
        offsets_ns: [f64; 2],
        duration_ns: f64,
    ) -> Option<(State, Self)> {
        if duration_ns == 0.0 {
            return Some((state.clone(), self.clone()));
        }
        let (state, mid) = span.advance(state, gravity, offsets_ns, duration_ns, self.bias)?;
        let body_to_ecef = transpose(&[
            rotate(mid.attitude, [1.0, 0.0, 0.0]),
            rotate(mid.attitude, [0.0, 1.0, 0.0]),
            rotate(mid.attitude, [0.0, 0.0, 1.0]),
        ]);
        let (transition, noise) = discrete(
            &dynamics(&mid, gravity, body_to_ecef),
            &diffusion(&body_to_ecef, self.density),
            duration_ns * 1e-9,
        )?;
        let carried = project(&transition, &self.covariance);
        let covariance = symmetric(&matrix(|i, j| carried[i][j] + noise[i][j]));
        Self::valid(&covariance).then(|| {
            (
                state,
                Self {
                    covariance: Box::new(covariance),
                    bias: self.bias,
                    density: self.density,
                },
            )
        })
    }

    pub(super) fn innovation_covariance(&self, attitude: Matrix3, noise: Matrix3) -> Matrix3 {
        self.projected_innovation_covariance(&measurement(attitude), noise)
    }

    fn velocity_measurement() -> [[f64; DIM]; 3] {
        matrix(|i, j| if j == VELOCITY + i { 1.0 } else { 0.0 })
    }

    pub(super) fn velocity_innovation_covariance(&self, noise: Matrix3) -> Matrix3 {
        self.projected_innovation_covariance(&Self::velocity_measurement(), noise)
    }

    fn projected_innovation_covariance(&self, h: &[[f64; DIM]; 3], noise: Matrix3) -> Matrix3 {
        let projected = project(h, &self.covariance);
        matrix(|i, j| (0.5 * projected[i][j] + 0.5 * projected[j][i]) + noise[i][j])
    }

    pub(super) fn condition(
        &self,
        state: &State,
        innovation: Vector,
        attitude: Matrix3,
        noise: Matrix3,
    ) -> Option<(State, Self)> {
        self.condition_with_measurement(state, innovation, &measurement(attitude), noise)
    }

    pub(super) fn condition_velocity(
        &self,
        state: &State,
        innovation: Vector,
        noise: Matrix3,
    ) -> Option<(State, Self)> {
        self.condition_with_measurement(state, innovation, &Self::velocity_measurement(), noise)
    }

    fn condition_with_measurement(
        &self,
        state: &State,
        innovation: Vector,
        h: &[[f64; DIM]; 3],
        noise: Matrix3,
    ) -> Option<(State, Self)> {
        let lower = cholesky(self.projected_innovation_covariance(h, noise))?;
        let gain = product(&self.covariance, &transpose(h)).map(|row| solve(&lower, row));
        let delta = gain.map(|axis| dot(axis, innovation));
        let block = |offset: usize| [delta[offset], delta[offset + 1], delta[offset + 2]];
        let angle = block(ANGLE);
        let attitude = normalize(quaternion_product(rotation(angle, 1.0), state.attitude)).ok()?;
        let position = add(state.position, block(POSITION));
        let velocity = add(state.velocity, block(VELOCITY));
        let bias = [
            add(self.bias[0], block(GYRO)),
            add(self.bias[1], block(ACCEL)),
        ];
        if !checked_ecef(position)
            || !velocity
                .iter()
                .chain(bias.iter().flatten())
                .all(|v| v.is_finite())
        {
            return None;
        }
        // Joseph conditioning, then recenter the left angular error about the corrected attitude.
        let kh = product(&gain, h);
        let identity = identity();
        let a: Matrix = matrix(|i, j| identity[i][j] - kh[i][j]);
        let carried = project(&a, &self.covariance);
        let injected = project(&gain, &noise);
        let posterior = matrix(|i, j| carried[i][j] + injected[i][j]);
        let covariance = symmetric(&project(&reset(angle), &posterior));
        Self::valid(&covariance).then(|| {
            (
                State {
                    position,
                    velocity,
                    attitude,
                },
                Self {
                    covariance: Box::new(covariance),
                    bias,
                    density: self.density,
                },
            )
        })
    }

    pub(super) fn pv_covariance(&self) -> Covariance {
        matrix(|i, j| self.covariance[i][j])
    }

    pub(super) fn position_at_antenna_covariance(&self, lever_ecef: Vector) -> Option<Matrix3> {
        let jacobian = measurement(skew(scale(lever_ecef, -1.0)));
        let projected = project(&jacobian, &self.covariance);
        position_covariance(matrix(|i, j| 0.5 * projected[i][j] + 0.5 * projected[j][i]))
    }

    pub(super) fn attitude_covariance(&self) -> Matrix3 {
        matrix(|i, j| self.covariance[ANGLE + i][ANGLE + j])
    }

    pub(super) fn bias_report(&self, provenance: &'static str) -> Value {
        json!({
            "gyro_frd_rad_s":self.bias[0],"accelerometer_frd_m_s2":self.bias[1],
            "provenance":provenance
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrates_correlated_position_velocity_and_bias_diffusion() {
        let mut dynamics = [[0.0; DIM]; DIM];
        dynamics[POSITION][VELOCITY] = 1.0;
        dynamics[VELOCITY][ACCEL] = -1.0;
        let mut noise = [[0.0; DIM]; DIM];
        let (accel, bias) = (0.25, 0.36);
        noise[VELOCITY][VELOCITY] = accel;
        noise[ACCEL][ACCEL] = bias;
        let span = 0.4;
        let (transition, q) = discrete(&dynamics, &noise, span).unwrap();
        for (actual, expected) in [
            (transition[POSITION][ACCEL], -span.powi(2) / 2.0),
            (transition[VELOCITY][ACCEL], -span),
            (
                q[POSITION][POSITION],
                accel * span.powi(3) / 3.0 + bias * span.powi(5) / 20.0,
            ),
            (
                q[VELOCITY][VELOCITY],
                accel * span + bias * span.powi(3) / 3.0,
            ),
            (
                q[POSITION][VELOCITY],
                accel * span.powi(2) / 2.0 + bias * span.powi(4) / 8.0,
            ),
            (q[POSITION][ACCEL], -bias * span.powi(3) / 6.0),
            (q[ACCEL][ACCEL], bias * span),
        ] {
            assert!(
                (actual - expected).abs() < 1e-14,
                "{actual} versus {expected}"
            );
        }
    }

    #[test]
    fn left_attitude_reset_matches_quaternion_composition() {
        let angle = [0.4, -0.2, 0.3];
        let inverse = rotation(scale(angle, -1.0), 1.0);
        let jacobian = reset(angle);
        let step = 1e-5;
        for axis in 0..3 {
            let mut lower = angle;
            let mut upper = angle;
            lower[axis] -= step;
            upper[axis] += step;
            let [_, bx, by, bz] = quaternion_product(rotation(lower, 1.0), inverse);
            let [_, ax, ay, az] = quaternion_product(rotation(upper, 1.0), inverse);
            let derivative = scale(sub([ax, ay, az], [bx, by, bz]), step.recip());
            for row in 0..3 {
                assert!((derivative[row] - jacobian[ANGLE + row][ANGLE + axis]).abs() < 1e-10);
            }
        }
    }
}
