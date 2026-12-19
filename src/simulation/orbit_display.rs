//! Short-arc orbital rendering from verified Earth-fixed position and velocity.
//! These model states are for the globe. They never enter the receiver.

use crate::geodesy::EARTH_ROTATION_RAD_S as OMEGA;

pub const MAX_ARC_SECONDS: f64 = 60.0;
const STEP_SECONDS: f64 = 5.0;
const DEGREE: usize = 6;
const GM: f64 = 3.986_004_418e14;
const REFERENCE_RADIUS: f64 = 6_378_137.0;
type State = [f64; 6];
type Vector = [f64; 3];

// Fully normalized WGS84_EGM96.grv, degree/order 2 through 6. See the
// release notes for the STK source file and digest.
const COEFFICIENTS: [&[(f64, f64)]; 5] = [
    &[
        (-4.841653717360e-4, 0.0),
        (-1.869876359550e-10, 1.195280120310e-9),
        (2.439143523980e-6, -1.400166836540e-6),
    ],
    &[
        (9.572541737920e-7, 0.0),
        (2.029988821840e-6, 2.485131587160e-7),
        (9.046277686050e-7, -6.190259442050e-7),
        (7.210726570570e-7, 1.414356269580e-6),
    ],
    &[
        (5.398738637890e-7, 0.0),
        (-5.363216169710e-7, -4.734402658530e-7),
        (3.506941057850e-7, 6.626715725400e-7),
        (9.907718038290e-7, -2.009283691770e-7),
        (-1.885608027350e-7, 3.088531693330e-7),
    ],
    &[
        (6.853234756300e-8, 0.0),
        (-6.210121285280e-8, -9.442261275250e-8),
        (6.524382976120e-7, -3.233496126680e-7),
        (-4.519554060710e-7, -2.148471906240e-7),
        (-2.953016476540e-7, 4.966588767690e-8),
        (1.749719832030e-7, -6.693842782190e-7),
    ],
    &[
        (-1.499579947140e-7, 0.0),
        (-7.608793849470e-8, 2.628905455010e-8),
        (4.817324428320e-8, -3.737282013470e-7),
        (5.717309905160e-8, 9.026945171630e-9),
        (-8.621426601090e-8, -4.714081542670e-7),
        (-2.671333254900e-7, -5.364884324830e-7),
        (9.676161210920e-9, -2.371920069350e-7),
    ],
];

pub(super) struct Gravity([[(f64, f64); DEGREE + 1]; DEGREE + 1]);

impl Gravity {
    pub(super) fn egm96() -> Self {
        let mut coefficients = [[(0.0, 0.0); DEGREE + 1]; DEGREE + 1];
        for (degree, terms) in COEFFICIENTS.into_iter().enumerate() {
            let n = degree + 2;
            let mut ratio = 1.0;
            for (m, &(c, s)) in terms.iter().enumerate() {
                if m > 0 {
                    ratio /= ((n - m + 1) * (n + m)) as f64;
                }
                let longitude_terms = if m == 0 { 1.0 } else { 2.0 };
                let normal = (longitude_terms * (2 * n + 1) as f64 * ratio).sqrt();
                coefficients[n][m] = (normal * c, normal * s);
            }
        }
        Self(coefficients)
    }

    fn acceleration(&self, position: Vector) -> Vector {
        let [px, py, pz] = position;
        let radius = (px * px + py * py + pz * pz).sqrt();
        let q = position.map(|p| p / radius);
        let [x, y, z] = q;
        let mut longitude = [(1.0, 0.0); DEGREE + 1];
        let mut radial_power = [1.0; DEGREE + 1];
        let radius_ratio = REFERENCE_RADIUS / radius;
        for m in 1..=DEGREE {
            let (a, b) = longitude[m - 1];
            longitude[m] = (a * x - b * y, a * y + b * x);
            radial_power[m] = radial_power[m - 1] * radius_ratio;
        }

        // Factor cos(latitude)^m out of the associated Legendre polynomials
        // and combine it with the Cartesian longitude powers. The potential's
        // gradient is then defined at the poles as well.
        let mut radial = 1.0;
        let mut angular = [0.0; 3];
        let mut diagonal = 1.0;
        for (m, &(real, imaginary)) in longitude.iter().enumerate() {
            if m > 0 {
                diagonal *= (2 * m - 1) as f64;
            }
            let mut prev = (0.0, 0.0);
            let mut polynomial = (diagonal, 0.0);
            for (n, power) in radial_power.iter().copied().enumerate().skip(m) {
                let (p, dp) = polynomial;
                if n >= 2 {
                    let (c, s) = self.0[n][m];
                    let phase = c * real + s * imaginary;
                    radial += (n + 1) as f64 * power * p * phase;
                    angular[2] += power * dp * phase;
                    if m > 0 {
                        let (a, b) = longitude[m - 1];
                        let scale = m as f64 * power * p;
                        angular[0] += scale * (c * a + s * b);
                        angular[1] += scale * (s * a - c * b);
                    }
                }
                let forward = (2 * n + 1) as f64;
                let backward = (n + m) as f64;
                let div = (n + 1 - m) as f64;
                polynomial = (
                    (forward * z * p - backward * prev.0) / div,
                    (forward * (p + z * dp) - backward * prev.1) / div,
                );
                prev = (p, dp);
            }
        }
        let radial = radial + x * angular[0] + y * angular[1] + z * angular[2];
        let scale = GM / (radius * radius);
        std::array::from_fn(|i| scale * (angular[i] - radial * q[i]))
    }

    pub(super) fn earth_fixed_acceleration(
        &self,
        [x, y, z]: Vector,
        [vx, vy, _]: Vector,
    ) -> Vector {
        let [ax, ay, az] = self.acceleration([x, y, z]);
        [
            ax + 2.0 * OMEGA * vy + OMEGA * OMEGA * x,
            ay - 2.0 * OMEGA * vx + OMEGA * OMEGA * y,
            az,
        ]
    }

    fn derivative(&self, [x, y, z, vx, vy, vz]: State) -> State {
        let [ax, ay, az] = self.earth_fixed_acceleration([x, y, z], [vx, vy, vz]);
        [vx, vy, vz, ax, ay, az]
    }

    fn step(&self, state: State, h: f64) -> State {
        let stage = |delta: State, factor: f64| {
            self.derivative(std::array::from_fn(|i| state[i] + factor * delta[i]))
        };
        let k1 = self.derivative(state);
        let k2 = stage(k1, 0.5 * h);
        let k3 = stage(k2, 0.5 * h);
        let k4 = stage(k3, h);
        std::array::from_fn(|i| state[i] + h / 6.0 * (k1[i] + 2.0 * (k2[i] + k3[i]) + k4[i]))
    }
}

fn step_count(span: f64) -> Option<usize> {
    (span.is_finite() && span > 0.0 && span <= MAX_ARC_SECONDS)
        .then(|| (span / STEP_SECONDS).ceil() as usize)
}

/// Input rows contain six ITRF2000 state components at the first OCM anchor,
/// followed by the six at the next anchor when present. Output is knot-major.
pub fn build_track(input: &[f64], span: f64, anchored_end: bool) -> Option<Vec<f64>> {
    let steps = step_count(span)?;
    let width = if anchored_end { 12 } else { 6 };
    if input.is_empty() || input.len() % width != 0 || !input.iter().all(|v| v.is_finite()) {
        return None;
    }
    let rows = input.len() / width;
    let stride = rows * 6;
    let step = span / steps as f64;
    let gravity = Gravity::egm96();
    let mut knots = vec![0.0; (steps + 1) * stride];
    for (row, values) in input.chunks_exact(width).enumerate() {
        let mut state: State = values[..6].try_into().ok()?;
        if super::numerics::norm([state[0], state[1], state[2]]) < REFERENCE_RADIUS * 0.9 {
            return None;
        }
        for k in 0..=steps {
            let offset = k * stride + row * 6;
            knots[offset..offset + 6].copy_from_slice(&state);
            if k < steps {
                state = gravity.step(state, step);
            }
        }
        if !state.iter().all(|v| v.is_finite()) {
            return None;
        }
        if !anchored_end {
            continue;
        }
        // Remove the display seam with the cubic residual that is zero in
        // position and velocity at the left. The right exactly matches the
        // archived state. This endpoint correction is for rendering only.
        let discrepancy: State = std::array::from_fn(|i| values[i + 6] - state[i]);
        for k in 1..steps {
            let u = k as f64 / steps as f64;
            let (p, v) = (u * u * (3.0 - 2.0 * u), u * u * (u - 1.0));
            let (dp, dv) = (6.0 * u * (1.0 - u) / span, u * (3.0 * u - 2.0));
            let offset = k * stride + row * 6;
            for axis in 0..3 {
                knots[offset + axis] += p * discrepancy[axis] + span * v * discrepancy[axis + 3];
                knots[offset + 3 + axis] += dp * discrepancy[axis] + dv * discrepancy[axis + 3];
            }
        }
        let last = steps * stride + row * 6;
        knots[last..last + 6].copy_from_slice(&values[6..]);
    }
    Some(knots)
}

/// Cubic dense output evaluates the rendering trajectory at the animation time.
pub fn positions_at(knots: &[f64], span: f64, elapsed: f64, output: &mut Vec<f64>) -> bool {
    sample_track(knots, span, elapsed, false, output)
}

pub fn states_at(knots: &[f64], span: f64, elapsed: f64, output: &mut Vec<f64>) -> bool {
    sample_track(knots, span, elapsed, true, output)
}

fn sample_track(
    knots: &[f64],
    span: f64,
    elapsed: f64,
    velocity: bool,
    output: &mut Vec<f64>,
) -> bool {
    let Some(steps) = step_count(span) else {
        return false;
    };
    if !elapsed.is_finite()
        || elapsed < 0.0
        || elapsed > span
        || knots.is_empty()
        || knots.len() % ((steps + 1) * 6) != 0
    {
        return false;
    }
    let stride = knots.len() / (steps + 1);
    let step = span / steps as f64;
    let t = elapsed / step;
    let k = (t.floor() as usize).min(steps - 1);
    let u = (t - k as f64).clamp(0.0, 1.0);
    let weight = u * u * (3.0 - 2.0 * u);
    let left_slope = step * u * (1.0 - u).powi(2);
    let right_slope = step * u * u * (u - 1.0);
    let start = &knots[k * stride..(k + 1) * stride];
    let finish = &knots[(k + 1) * stride..(k + 2) * stride];
    output.clear();
    output.reserve(if velocity { stride } else { stride / 2 });
    for (a, b) in start.chunks_exact(6).zip(finish.chunks_exact(6)) {
        for axis in 0..3 {
            output.push(
                (1.0 - weight) * a[axis]
                    + weight * b[axis]
                    + left_slope * a[axis + 3]
                    + right_slope * b[axis + 3],
            );
        }
        if velocity {
            let rate = 6.0 * u * (1.0 - u) / step;
            let left_rate = (1.0 - u) * (1.0 - 3.0 * u);
            let right_rate = u * (3.0 * u - 2.0);
            for axis in 0..3 {
                output.push(
                    rate * (b[axis] - a[axis]) + left_rate * a[axis + 3] + right_rate * b[axis + 3],
                );
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_frame_has_central_gravity_coriolis_and_centrifugal_terms() {
        let gravity = Gravity([[(0.0, 0.0); DEGREE + 1]; DEGREE + 1]);
        let radius = 6_930_000.0;
        let speed = 7450.0;
        let derivative = gravity.derivative([radius, 0.0, 0.0, 0.0, speed, 0.0]);
        assert!(
            (derivative[3] - (-GM / radius.powi(2) + 2.0 * OMEGA * speed + OMEGA.powi(2) * radius))
                .abs()
                < 1e-13
        );
        assert_eq!(derivative[4..], [0.0, 0.0]);
        assert!(Gravity::egm96()
            .acceleration([0.0, 0.0, radius])
            .iter()
            .all(|v| v.is_finite()));
    }

    #[test]
    fn model_motion_passes_through_both_archive_anchors() {
        let first = [6_930_000.0, 0.0, 0.0, 0.0, 7450.0, 0.0];
        let forward = build_track(&first, 60.0, false).unwrap();
        let mut end: State = forward[forward.len() - 6..].try_into().unwrap();
        end[0] += 10.0;
        end[4] -= 0.2;
        let data = [first, end].concat();
        let knots = build_track(&data, 60.0, true).unwrap();
        assert_eq!(&knots[..6], &first);
        assert_eq!(&knots[knots.len() - 6..], &end);
        let mut xyz = Vec::new();
        assert!(positions_at(&knots, 60.0, 30.0, &mut xyz));
        assert!((220_000.0..225_000.0).contains(&xyz[1]));
        assert!(positions_at(&knots, 60.0, 60.0, &mut xyz));
        assert_eq!(xyz, end[..3]);
        assert!(!positions_at(&knots, 60.0, 60.001, &mut xyz));
        assert!(build_track(&data, 61.0, true).is_none());
        assert!(build_track(&data[..11], 60.0, true).is_none());
    }
}
