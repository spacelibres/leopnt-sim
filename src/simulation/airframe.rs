//! Six-degree-of-freedom diagnostic multirotor model in ENU.
//! Body axes are forward, right and down, with the axes expressed in ENU.

use serde::{Deserialize, Serialize};

use super::numerics::{add, cross, dot, norm, scale, unit, Axes, Vector};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Controls {
    hub_kg: f64,
    hub_side_m: f64,
    arm_kg: f64,
    arm_m: f64,
    motor_kg: f64,
    max_thrust_n: f64,
    yaw_moment_m: f64,
    position_rate: f64,
    attitude_rate: f64,
    gust_start_s: f64,
    gust_duration_s: f64,
    gust_peak_n: f64,
}

#[derive(Deserialize, Serialize)]
pub struct Body {
    pub params: Controls,
    pub mass: f64,
    inertia: Vector,
    rotors: [Vector; 4],
}

pub fn assemble(params: Controls) -> Body {
    let a = params.arm_m / std::f64::consts::SQRT_2;
    let rotors = [[a, a, 1.0], [-a, a, -1.0], [-a, -a, 1.0], [a, -a, -1.0]];
    let tip = params.motor_kg + params.arm_kg / 3.0;
    let mass = params.hub_kg + 4.0 * (params.arm_kg + params.motor_kg);
    let mut inertia = [params.hub_kg * params.hub_side_m.powi(2) / 6.0; 3];
    for [x, y, _] in rotors {
        inertia[0] += tip * y * y;
        inertia[1] += tip * x * x;
        inertia[2] += tip * (x * x + y * y);
    }
    Body {
        params,
        mass,
        inertia,
        rotors,
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub position: Vector,
    pub velocity: Vector,
    pub nav_position: Vector,
    pub nav_velocity: Vector,
    pub basis: Axes,
    pub omega: Vector,
}

#[derive(Clone, Copy, Deserialize)]
pub struct Command {
    position: Vector,
    velocity: Vector,
    acceleration: Vector,
    yaw: f64,
}

#[derive(Deserialize)]
pub struct Step {
    time: f64,
    duration: f64,
    command: Command,
    midpoint: Command,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Loads {
    acceleration: Vector,
    alpha: Vector,
    rotor_thrust_n: [f64; 4],
    east_force_n: f64,
    roll: f64,
    pitch: f64,
    yaw: f64,
}

fn rotate(axes: Axes, omega: Vector, dt: f64) -> Axes {
    let angle = norm(omega) * dt;
    if angle == 0.0 {
        return axes;
    }
    let w = scale(omega, dt);
    let sinc = if angle.abs() < 1e-5 {
        1.0 - angle * angle / 6.0
    } else {
        angle.sin() / angle
    };
    let cosc = 2.0 * ((angle / 2.0).sin() / angle).powi(2);
    let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    eye.map(|axis| {
        let first = cross(w, axis);
        let second = cross(w, first);
        let c: Vector = std::array::from_fn(|i| axis[i] + sinc * first[i] + cosc * second[i]);
        std::array::from_fn(|i| (0..3).map(|j| axes[j][i] * c[j]).sum())
    })
}

pub fn loads(
    body: &Body,
    gravity: f64,
    t: f64,
    state: State,
    desired: Command,
) -> Result<Loads, &'static str> {
    let p = body.params;
    let accel: Vector = std::array::from_fn(|i| {
        desired.acceleration[i]
            + p.position_rate.powi(2) * (desired.position[i] - state.nav_position[i])
            + 2.0 * p.position_rate * (desired.velocity[i] - state.nav_velocity[i])
            + if i == 2 { gravity } else { 0.0 }
    });
    let down = unit(scale(accel, -1.0)).ok_or("方向向量未定义")?;
    let heading = desired.yaw * std::f64::consts::PI / 180.0;
    let right = unit(cross(down, [heading.sin(), heading.cos(), 0.0])).ok_or("方向向量未定义")?;
    let wanted = [cross(right, down), right, down];
    let errors: Axes = std::array::from_fn(|i| cross(state.basis[i], wanted[i]));
    let error: Vector = std::array::from_fn(|i| errors.iter().map(|e| e[i] / 2.0).sum());
    let gyroscopic = cross(
        state.omega,
        std::array::from_fn(|i| state.omega[i] * body.inertia[i]),
    );
    let torque: Vector = std::array::from_fn(|i| {
        body.inertia[i]
            * (p.attitude_rate.powi(2) * dot(state.basis[i], error)
                - 2.0 * p.attitude_rate * state.omega[i])
            + gyroscopic[i]
    });
    let collective = -body.mass * dot(accel, state.basis[2]);
    let a2 = p.arm_m.powi(2) / 2.0;
    let rotor_thrust_n = body.rotors.map(|[x, y, spin]| {
        ((collective - (y * torque[0]) / a2
            + (x * torque[1]) / a2
            + (spin * torque[2]) / p.yaw_moment_m)
            / 4.0)
            .clamp(0.0, p.max_thrust_n)
    });
    let total: f64 = rotor_thrust_n.iter().sum();
    let mut actual_torque = [0.0; 3];
    for ([x, y, spin], thrust) in body.rotors.into_iter().zip(rotor_thrust_n) {
        actual_torque[0] -= y * thrust;
        actual_torque[1] += x * thrust;
        actual_torque[2] += spin * p.yaw_moment_m * thrust;
    }
    let u = (t - p.gust_start_s) / p.gust_duration_s;
    let east_force_n = if u > 0.0 && u < 1.0 {
        p.gust_peak_n * (std::f64::consts::PI * u).sin().powi(2)
    } else {
        0.0
    };
    let [forward, right, down] = state.basis;
    let mut acceleration = std::array::from_fn(|i| {
        -down[i] * total / body.mass
            + if i == 0 {
                east_force_n / body.mass
            } else {
                0.0
            }
            - if i == 2 { gravity } else { 0.0 }
    });
    if state.position[2] <= 0.0 && state.velocity[2] <= 0.0 {
        acceleration[2] = acceleration[2].max(0.0);
    }
    let deg = 180.0 / std::f64::consts::PI;
    Ok(Loads {
        acceleration,
        alpha: std::array::from_fn(|i| (actual_torque[i] - gyroscopic[i]) / body.inertia[i]),
        rotor_thrust_n,
        east_force_n,
        roll: deg * (-right[2]).atan2(-down[2]),
        pitch: deg * forward[2].clamp(-1.0, 1.0).asin(),
        yaw: (360.0 + deg * forward[0].atan2(forward[1])) % 360.0,
    })
}

fn stage(start: State, at: State, rate: Loads, dt: f64, gravity: f64) -> State {
    let mut force = rate.acceleration;
    force[2] += gravity;
    let measured = at.basis.map(|axis| dot(axis, force));
    let nav_acceleration = std::array::from_fn(|i| {
        (0..3).map(|j| at.basis[j][i] * measured[j]).sum::<f64>()
            - if i == 2 { gravity } else { 0.0 }
    });
    State {
        position: add(start.position, scale(at.velocity, dt)),
        velocity: add(start.velocity, scale(rate.acceleration, dt)),
        nav_position: add(start.nav_position, scale(at.nav_velocity, dt)),
        nav_velocity: add(start.nav_velocity, scale(nav_acceleration, dt)),
        basis: rotate(start.basis, at.omega, dt),
        omega: add(start.omega, scale(rate.alpha, dt)),
    }
}

/// Midpoint integration. Each step is already split at navigation deliveries
/// by the browser timeline, which owns the cached states and replay cursor.
pub fn integrate(
    body: &Body,
    gravity: f64,
    mut state: State,
    steps: &[Step],
) -> Result<Vec<State>, &'static str> {
    let mut output = Vec::with_capacity(steps.len());
    for step in steps {
        state = step_state(body, gravity, state, step)?;
        output.push(state);
    }
    Ok(output)
}

fn step_state(body: &Body, gravity: f64, state: State, step: &Step) -> Result<State, &'static str> {
    let first = loads(body, gravity, step.time, state, step.command)?;
    let mid = stage(state, state, first, step.duration / 2.0, gravity);
    let mid_rate = loads(
        body,
        gravity,
        step.time + step.duration / 2.0,
        mid,
        step.midpoint,
    )?;
    let mut next = stage(state, mid, mid_rate, step.duration, gravity);
    if next.position[2] < 0.0 {
        next.position[2] = 0.0;
        next.nav_velocity[2] += 0.0_f64.max(-next.velocity[2]);
        next.velocity[2] = 0.0_f64.max(next.velocity[2]);
    }
    if !next
        .position
        .iter()
        .chain(&next.velocity)
        .chain(&next.nav_position)
        .chain(&next.nav_velocity)
        .chain(&next.omega)
        .all(|v| v.is_finite())
    {
        return Err("虚拟飞行动力学积分失效");
    }
    Ok(next)
}

// Fixed-size bridge for hot single-step and load queries. The order is the
// controls, gravity/time/interval, state, command, and midpoint command.
// The batch integrator and this bridge use exactly the same Rust equations.
fn unpack(input: &[f64; 59]) -> (Body, f64, State, Step) {
    let p = Controls {
        hub_kg: input[0],
        hub_side_m: input[1],
        arm_kg: input[2],
        arm_m: input[3],
        motor_kg: input[4],
        max_thrust_n: input[5],
        yaw_moment_m: input[6],
        position_rate: input[7],
        attitude_rate: input[8],
        gust_start_s: input[9],
        gust_duration_s: input[10],
        gust_peak_n: input[11],
    };
    let vector = |i| [input[i], input[i + 1], input[i + 2]];
    let command = |i| Command {
        position: vector(i),
        velocity: vector(i + 3),
        acceleration: vector(i + 6),
        yaw: input[i + 9],
    };
    let state = State {
        position: vector(15),
        velocity: vector(18),
        nav_position: vector(21),
        nav_velocity: vector(24),
        basis: [vector(27), vector(30), vector(33)],
        omega: vector(36),
    };
    let step = Step {
        time: input[13],
        duration: input[14],
        command: command(39),
        midpoint: command(49),
    };
    (assemble(p), input[12], state, step)
}

pub fn packed_step(input: &[f64; 59]) -> Result<[f64; 24], &'static str> {
    let (body, gravity, state, step) = unpack(input);
    let state = step_state(&body, gravity, state, &step)?;
    let rows = [
        state.position,
        state.velocity,
        state.nav_position,
        state.nav_velocity,
        state.basis[0],
        state.basis[1],
        state.basis[2],
        state.omega,
    ];
    Ok(std::array::from_fn(|i| rows[i / 3][i % 3]))
}

pub fn packed_loads(input: &[f64; 59]) -> Result<[f64; 14], &'static str> {
    let (body, gravity, state, step) = unpack(input);
    let value = loads(&body, gravity, step.time, state, step.command)?;
    let [a, b, c] = value.acceleration;
    let [x, y, z] = value.alpha;
    let [r0, r1, r2, r3] = value.rotor_thrust_n;
    Ok([
        a,
        b,
        c,
        x,
        y,
        z,
        r0,
        r1,
        r2,
        r3,
        value.east_force_n,
        value.roll,
        value.pitch,
        value.yaw,
    ])
}
