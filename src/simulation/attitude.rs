//! Relative USB attitude in the flight model's forward-right-down convention.
use super::antenna;
use super::numerics::{add, cross, dot, norm, scale, Axes, Vector};
use serde::{Deserialize, Serialize};

type Quaternion = [f64; 4];

#[derive(Deserialize)]
pub(super) struct Input {
    reference: Quaternion,
    before: Quaternion,
    after: Quaternion,
    fraction: f64,
    interval_s: Option<f64>,
    reference_basis: Axes,
    mount: Option<Mount>,
}

#[derive(Deserialize)]
struct Mount {
    position: Vector,
    velocity: Option<Vector>,
    axes: Axes,
    height: f64,
    span: f64,
}

#[derive(Serialize)]
pub(super) struct Attitude {
    basis: Axes,
    roll: f64,
    pitch: f64,
    yaw: f64,
    mount: Option<antenna::Pose>,
}

pub(super) fn normalize(q: Quaternion) -> Result<Quaternion, &'static str> {
    let length = q[0].hypot(q[1]).hypot(q[2]).hypot(q[3]);
    if !(0.98..=1.02).contains(&length) {
        return Err("USB 四元数模长无效");
    }
    Ok(q.map(|v| v / length))
}

fn conjugate([w, x, y, z]: Quaternion) -> Quaternion {
    [w, -x, -y, -z]
}

pub(super) fn product([w, x, y, z]: Quaternion, [s, u, v, r]: Quaternion) -> Quaternion {
    let a = [x, y, z];
    let b = [u, v, r];
    let [x, y, z] = add(add(scale(b, w), scale(a, s)), cross(a, b));
    [w * s - dot(a, b), x, y, z]
}

pub(super) fn rotate([w, x, y, z]: Quaternion, v: Vector) -> Vector {
    let axis = [x, y, z];
    let t = scale(cross(axis, v), 2.0);
    add(add(v, scale(t, w)), cross(axis, t))
}

fn project(axes: Axes, vector: Vector) -> Vector {
    std::array::from_fn(|i| (0..3).map(|j| axes[j][i] * vector[j]).sum())
}

pub(super) fn pose(input: Input) -> Result<Attitude, &'static str> {
    let reference = normalize(input.reference)?;
    let before = normalize(input.before)?;
    let after = normalize(input.after)?;
    if !(0.0..=1.0).contains(&input.fraction)
        || input.interval_s.is_some_and(|v| !(0.0 < v && v <= 0.15))
        || input.interval_s.is_none() && input.fraction != 0.0
    {
        return Err("缺少连续、有效的 USB 姿态样本");
    }
    let left = product(conjugate(reference), before);
    let delta = product(conjugate(before), after);
    let [w, x, y, z] = if delta[0] < 0.0 {
        delta.map(|v| -v)
    } else {
        delta
    };
    let axis = [x, y, z];
    let sine = norm(axis);
    // Between received samples this is the virtual rigid body's motion model.
    // It does not create or timestamp a new sensor measurement.
    let (rotation, omega) = if let Some(dt) = input.interval_s.filter(|_| sine > 1e-12) {
        let theta = sine.atan2(w);
        let axis = scale(axis, sine.recip());
        let (s, c) = (theta * input.fraction).sin_cos();
        let [x, y, z] = scale(axis, s);
        (
            product(left, [c, x, y, z]),
            scale(rotate(left, axis), 2.0 * theta / dt),
        )
    } else {
        (left, [0.0; 3])
    };
    let basis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .map(|v| project(input.reference_basis, rotate(rotation, v)));
    let [forward, right, down] = basis;
    let mount = input
        .mount
        .map(|m| {
            antenna::rigid_attitude_mount(
                m.position,
                m.velocity,
                basis,
                m.axes,
                m.height,
                m.span,
                project(input.reference_basis, omega),
            )
        })
        .transpose()?;
    Ok(Attitude {
        basis,
        roll: (-right[2]).atan2(-down[2]).to_degrees(),
        pitch: forward[2].clamp(-1.0, 1.0).asin().to_degrees(),
        yaw: forward[0].atan2(forward[1]).to_degrees().rem_euclid(360.0),
        mount,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_short_arc_and_rejects_missing_span() {
        let reference = [1.0, 0.0, 0.0, 0.0];
        let mut input = Input {
            reference,
            before: reference,
            after: [-0.5_f64.sqrt(), 0.0, 0.0, -0.5_f64.sqrt()],
            fraction: 0.5,
            interval_s: Some(0.05),
            reference_basis: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            mount: None,
        };
        assert!(
            (pose(Input {
                mount: None,
                ..input
            })
            .unwrap()
            .yaw - 45.0)
                .abs()
                < 1e-10
        );
        input.interval_s = Some(0.16);
        assert!(pose(input).is_err());
    }
}
