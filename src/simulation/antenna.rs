//! Diagnostic Hermite beam and TE10 receiving aperture in SI units.
//! Configuration supplies the material, port geometry and RF assumptions.

use super::numerics::{add, dot, norm, scale, sub, Axes, Vector};
use crate::doppler::SPEED_OF_LIGHT_M_S as C;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

type Matrix = Vec<Vec<f64>>;

struct Cholesky(Matrix);

impl Cholesky {
    fn new(a: Matrix) -> Result<Self, &'static str> {
        let n = a.len();
        let mut lower = vec![vec![0.0_f64; n]; n];
        for i in 0..n {
            for j in 0..=i {
                let mut sum = a[i][j];
                for k in 0..j {
                    sum -= lower[i][k] * lower[j][k];
                }
                if i == j {
                    if !(sum > 0.0 && sum.is_finite()) {
                        return Err("有限元矩阵失去正定性");
                    }
                    lower[i][j] = sum.sqrt();
                } else {
                    lower[i][j] = sum / lower[j][j];
                }
            }
        }
        Ok(Self(lower))
    }

    fn solve(&self, mut x: Vec<f64>) -> Vec<f64> {
        let n = x.len();
        for i in 0..n {
            for k in 0..i {
                x[i] -= self.0[i][k] * x[k];
            }
            x[i] /= self.0[i][i];
        }
        for i in (0..n).rev() {
            for k in i + 1..n {
                x[i] -= self.0[k][i] * x[k];
            }
            x[i] /= self.0[i][i];
        }
        x
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct BeamNode {
    x: f64,
    bend: f64,
    slope: f64,
}

#[derive(Serialize)]
pub struct Beam {
    pub omega: f64,
    pub nodes: Vec<BeamNode>,
}

/// Hermite Euler–Bernoulli beam with clamped root and the configured tip mass.
pub fn beam(span: f64, rigidity: f64, mass: f64, elements: usize) -> Result<Beam, &'static str> {
    if !(2..=128).contains(&elements)
        || [span, rigidity, mass]
            .iter()
            .any(|&v| !(v > 0.0 && v.is_finite()))
    {
        return Err("缺少有效的虚拟支架参数");
    }
    let h = span / elements as f64;
    let n = 2 * elements;
    let mut matrix = vec![vec![0.0; n]; n];
    let local = [
        [12.0, 6.0 * h, -12.0, 6.0 * h],
        [6.0 * h, 4.0 * h * h, -6.0 * h, 2.0 * h * h],
        [-12.0, -6.0 * h, 12.0, -6.0 * h],
        [6.0 * h, 2.0 * h * h, -6.0 * h, 4.0 * h * h],
    ];
    let factor = rigidity / h.powi(3);
    for e in 0..elements {
        for (i, row) in local.iter().enumerate() {
            for (j, value) in row.iter().enumerate() {
                let (a, b) = (2 * e + i, 2 * e + j);
                if a >= 2 && b >= 2 {
                    matrix[a - 2][b - 2] += factor * value;
                }
            }
        }
    }
    let mut unit_force = vec![0.0; n];
    unit_force[n - 2] = 1.0;
    let u = Cholesky::new(matrix)?.solve(unit_force);
    let compliance = u[n - 2];
    let omega = (1.0 / (compliance * mass)).sqrt();
    let mut nodes = vec![BeamNode {
        x: 0.0,
        bend: 0.0,
        slope: 0.0,
    }];
    nodes.extend((1..=elements).map(|i| BeamNode {
        x: i as f64 * h,
        bend: u[2 * i - 2] / compliance,
        slope: u[2 * i - 1] / compliance,
    }));
    Ok(Beam { omega, nodes })
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    width_m: f64,
    height_m: f64,
    cutoff_hz: f64,
    second_cutoff_hz: f64,
    field: Vec<f64>,
}

fn vector_dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// PEC rectangular guide, TE10 mode, consistent mass and inverse iteration.
pub fn port(
    width: f64,
    height: f64,
    frequency: f64,
    elements: usize,
) -> Result<Port, &'static str> {
    if !(2..=128).contains(&elements)
        || !(width > height && height > 0.0 && frequency > 0.0)
        || [width, height, frequency].iter().any(|v| !v.is_finite())
    {
        return Err("缺少有效的虚拟波导端口参数");
    }
    let n = elements - 1;
    let h = width / elements as f64;
    let mut k = vec![vec![0.0; n]; n];
    let mut m = vec![vec![0.0; n]; n];
    for i in 0..n {
        k[i][i] = 2.0 / h;
        m[i][i] = 2.0 * h / 3.0;
        if i != 0 {
            k[i][i - 1] = -1.0 / h;
            k[i - 1][i] = k[i][i - 1];
            m[i][i - 1] = h / 6.0;
            m[i - 1][i] = m[i][i - 1];
        }
    }
    let solve = Cholesky::new(k.clone())?;
    let times = |a: &Matrix, v: &[f64]| a.iter().map(|r| vector_dot(r, v)).collect::<Vec<_>>();
    let mut v = vec![1.0; n];
    for i in 0..32 {
        let w = solve.solve(times(&m, &v));
        let scale = w.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let next: Vec<_> = w.iter().map(|x| x / scale).collect();
        let diff = next
            .iter()
            .zip(&v)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        v = next;
        if diff < 1e-13 {
            break;
        }
        if i == 31 {
            return Err("波导端口本征模未收敛");
        }
    }
    let lambda = vector_dot(&v, &times(&k, &v)) / vector_dot(&v, &times(&m, &v));
    let cutoff_hz = C * lambda.sqrt() / TAU;
    let second_cutoff_hz = (C / width).min(C / (2.0 * height));
    if frequency <= cutoff_hz || frequency >= second_cutoff_hz {
        return Err("试验频率超出该截面的 TE₁₀ 单模传播区间");
    }
    let field = std::iter::once(0.0).chain(v).chain([0.0]).collect();
    Ok(Port {
        width_m: width,
        height_m: height,
        cutoff_hz,
        second_cutoff_hz,
        field,
    })
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-8 {
        1.0 - x * x / 6.0
    } else {
        x.sin() / x
    }
}

impl Port {
    fn interior(&self) -> &[f64] {
        self.field
            .get(1..self.field.len().saturating_sub(1))
            .unwrap_or_default()
    }

    /// Normalize the Fourier integral of the piecewise-linear field to broadside.
    pub fn voltage(&self, [x, y, z]: Vector, frequency: f64) -> f64 {
        if z < 0.0 {
            return 0.0;
        }
        let v = self.interior();
        let h = self.width_m / (v.len() + 1) as f64;
        let k = TAU * frequency / C;
        let kx = k * x;
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (i, &value) in v.iter().enumerate() {
            let phase = kx * ((i + 1) as f64 * h - self.width_m / 2.0);
            real += value * phase.cos();
            imaginary += value * phase.sin();
        }
        ((1.0 - x * x).max(0.0).sqrt() * real.hypot(imaginary) / v.iter().sum::<f64>())
            * sinc(kx * h / 2.0).powi(2)
            * sinc(k * y * self.height_m / 2.0).abs()
    }

    /// Conservative cap bounds on the same TE10 field over the front hemisphere.
    pub fn front_bounds(&self, [x, y]: [f64; 2], chord: f64, frequency: f64) -> [f64; 2] {
        let v = self.interior();
        let n = v.len();
        let h = self.width_m / (n + 1) as f64;
        let k = TAU * frequency / C;
        let total: f64 = v.iter().sum();
        let asymmetry: f64 = v
            .iter()
            .zip(v.iter().rev())
            .take(n / 2)
            .map(|(a, b)| (a - b).abs())
            .sum::<f64>()
            / total;
        let cosine = |x: f64| {
            v.iter()
                .enumerate()
                .map(|(i, value)| value * (k * x * ((i + 1) as f64 * h - self.width_m / 2.0)).cos())
                .sum::<f64>()
                / total
        };
        let factor = |a: f64, b: f64| {
            (1.0 - a * a).max(0.0).sqrt()
                * sinc(k * a * h / 2.0).powi(2)
                * sinc(k * b * self.height_m / 2.0)
        };
        let interval = |c: f64| [(c.abs() - chord).max(0.0), (c.abs() + chord).min(1.0)];
        let [x0, x1] = interval(x);
        let [y0, y1] = interval(y);
        let (lo, hi) = (cosine(x1), cosine(x0));
        let slack = 16.0 * (n + 1) as f64 * f64::EPSILON;
        [
            (factor(x1, y1) * 0.0_f64.max(lo).max(-hi) - slack).max(0.0),
            (factor(x0, y0) * lo.abs().max(hi.abs()).hypot(asymmetry) + slack).min(1.0),
        ]
    }
}

pub fn installation_axes(degrees: Vector) -> Axes {
    let [yaw, pitch, roll] = degrees.map(|a| (a % 360.0) * std::f64::consts::PI / 180.0);
    let (cy, cp, cr) = (yaw.cos(), pitch.cos(), roll.cos());
    let (sy, sp, sr) = (yaw.sin(), pitch.sin(), roll.sin());
    [
        [cy * cp, sy * cp, -sp],
        [cy * sp * sr - sy * cr, sy * sp * sr + cy * cr, cp * sr],
        [cy * sp * cr + sy * sr, sy * sp * cr - cy * sr, cp * cr],
    ]
}

fn installed_axes(joint: Axes, mount: Axes) -> Axes {
    mount.map(|col| std::array::from_fn(|i| (0..3).map(|j| col[j] * joint[j][i]).sum()))
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeverMotion {
    forward_rate: Vector,
    down_rate: Vector,
    forward_acceleration_down: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Load {
    motion: LeverMotion,
    spin: f64,
    rotation: f64,
    base: f64,
    normal_lever_speed: f64,
}

pub fn load(
    down: Vector,
    acceleration: Vector,
    gravity: f64,
    span: f64,
    height: f64,
    motion: LeverMotion,
) -> Load {
    let linear = -dot(acceleration, down) - gravity * down[2];
    let spin = dot(motion.down_rate, motion.down_rate);
    let rotation = -span * motion.forward_acceleration_down - height * spin;
    let normal_lever_speed = span * dot(motion.forward_rate, down);
    Load {
        motion,
        spin,
        rotation,
        base: linear + rotation,
        normal_lever_speed,
    }
}

pub fn packed_load(input: &[f64; 59]) -> [f64; 4] {
    let vector = |i| [input[i], input[i + 1], input[i + 2]];
    let value = load(
        vector(0),
        vector(3),
        input[6],
        input[7],
        input[8],
        LeverMotion {
            forward_rate: vector(9),
            down_rate: vector(12),
            forward_acceleration_down: input[15],
        },
    );
    [
        value.spin,
        value.rotation,
        value.base,
        value.normal_lever_speed,
    ]
}

/// Exact damped oscillator update for linearly varying endpoint forcing.
/// None requests a smaller step when the implicit rotation term is too large.
pub fn advance(
    q: f64,
    v: f64,
    prior_base: f64,
    prior_spin: f64,
    next_base: f64,
    next_spin: f64,
    h: f64,
    w: f64,
    z: f64,
) -> Option<[f64; 2]> {
    let phase = w * h;
    let a = z * w;
    let wd = w * (1.0 - z * z).sqrt();
    let decay = (-a * h).exp();
    let g = decay * (wd * h).sin() / wd;
    let velocity_factor = decay * (wd * h).cos() - a * g;
    let (step, ramp) = if phase < 0.01 {
        let a1 = -2.0 * z;
        let a2 = 4.0 * z * z - 1.0;
        let a3 = a1 * (a2 - 1.0);
        let a4 = a1 * a3 - a2;
        (
            h * h
                * (0.5
                    + phase
                        * (a1 / 6.0
                            + phase * (a2 / 24.0 + phase * (a3 / 120.0 + phase * a4 / 720.0)))),
            h * h
                * (1.0 / 6.0
                    + phase
                        * (a1 / 24.0
                            + phase * (a2 / 120.0 + phase * (a3 / 720.0 + phase * a4 / 5040.0)))),
        )
    } else {
        let step = (1.0 - decay * (wd * h).cos() - a * g) / (w * w);
        (step, (1.0 - (g + 2.0 * a * step) / h) / (w * w))
    };
    let denominator = 1.0 - ramp * next_spin;
    if denominator < 0.5 {
        return None;
    }
    let f0 = prior_base + prior_spin * q;
    let drive = f0 - w * w * q;
    let bend = (q + g * v + step * drive + ramp * (next_base - f0)) / denominator;
    let delta_load = next_base + next_spin * bend - f0;
    Some([
        bend,
        velocity_factor * v + g * drive + step / h * delta_load,
    ])
}

#[derive(Deserialize)]
pub struct PoseInput {
    position: Vector,
    basis: Axes,
    mount_axes: Axes,
    height: f64,
    span: f64,
    nodes: Vec<BeamNode>,
    bend: f64,
    bend_rate: f64,
    velocity: Option<Vector>,
    motion: Option<LeverMotion>,
}

pub(super) fn rigid_attitude_mount(
    position: Vector,
    velocity: Option<Vector>,
    basis: Axes,
    mount_axes: Axes,
    height: f64,
    span: f64,
    omega: Vector,
) -> Result<Pose, &'static str> {
    use super::numerics::cross;

    let mut pose = mount_pose(PoseInput {
        position,
        basis,
        mount_axes,
        height,
        span,
        nodes: Vec::new(),
        bend: 0.0,
        bend_rate: 0.0,
        velocity,
        motion: Some(LeverMotion {
            forward_rate: cross(omega, basis[0]),
            down_rate: cross(omega, basis[2]),
            forward_acceleration_down: 0.0,
        }),
    })?;
    pose.points = vec![pose.base, pose.position];
    Ok(pose)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pose {
    position: Vector,
    axes: Axes,
    velocity: Option<Vector>,
    points: Vec<Vector>,
    base: Vector,
    rigid_tip: Vector,
    #[serde(rename = "leverENU")]
    lever_enu: Vector,
    bending_axis: Vector,
    bend_m: f64,
    angle_rad: f64,
}

pub fn mount_pose(input: PoseInput) -> Result<Pose, &'static str> {
    let [forward, right, down] = input.basis;
    let slope = input.bend * input.nodes.last().map_or(0.0, |n| n.slope);
    if !slope.is_finite() || slope.abs() > 0.1 {
        return Err("挠曲斜率超出线性小挠度算例的适用范围");
    }
    let angle = slope.atan();
    let (c, s) = (angle.cos(), angle.sin());
    let base = add(input.position, scale(down, -input.height));
    let rigid_tip = add(base, scale(forward, input.span));
    let points: Vec<_> = input
        .nodes
        .iter()
        .map(|n| {
            add(
                add(base, scale(forward, n.x)),
                scale(down, input.bend * n.bend),
            )
        })
        .collect();
    let axes = installed_axes(
        [
            add(scale(forward, c), scale(down, s)),
            scale(right, -1.0),
            add(scale(forward, s), scale(down, -c)),
        ],
        input.mount_axes,
    );
    let velocity = input.velocity.zip(input.motion).map(|(velocity, motion)| {
        std::array::from_fn(|i| {
            velocity[i]
                + input.span * motion.forward_rate[i]
                + (input.bend - input.height) * motion.down_rate[i]
                + input.bend_rate * down[i]
        })
    });
    Ok(Pose {
        position: points.last().copied().unwrap_or(rigid_tip),
        axes,
        velocity,
        points,
        base,
        rigid_tip,
        lever_enu: add(
            scale(forward, input.span),
            scale(down, input.bend - input.height),
        ),
        bending_axis: down,
        bend_m: input.bend,
        angle_rad: angle,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    eirp_dbm: f64,
    boresight_dbi: f64,
    additional_loss_db: f64,
    template_dbm: f64,
}

#[derive(Deserialize)]
pub struct LinkInput {
    satellite: Vector,
    receiver: Vector,
    axes: Axes,
    port: Port,
    frequency: f64,
    above: Option<bool>,
    relative_velocity: Option<Vector>,
    range_rate: Option<f64>,
    budget: Option<Budget>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    direction: Vector,
    local_direction: Vector,
    above_horizon: Option<bool>,
    front: bool,
    range_m: f64,
    range_rate_mps: Option<f64>,
    model_doppler_hz: Option<f64>,
    path_loss_db: f64,
    received_dbm: Option<f64>,
    boresight_voltage: f64,
    amplitude: Option<f64>,
    power: f64,
}

pub fn aperture_link(input: LinkInput) -> Result<Link, &'static str> {
    let los = sub(input.satellite, input.receiver);
    let range = norm(los);
    if !(range.is_finite() && range > 0.0) {
        return Err("天线和卫星位置不能重合");
    }
    let direction = scale(los, 1.0 / range);
    let local = input.axes.map(|axis| dot(direction, axis));
    let power = input.port.voltage(local, input.frequency).powi(2);
    let front = local[2] > 0.0;
    let path_loss_db = 20.0 * (2.0 * TAU * range * input.frequency / C).log10();
    let (boresight_voltage, received_dbm, amplitude) = if let Some(budget) = input.budget {
        let dbm = budget.eirp_dbm + budget.boresight_dbi - path_loss_db - budget.additional_loss_db;
        let scale = |v: f64| 10.0_f64.powf((v - budget.template_dbm) / 20.0);
        let received =
            (input.above == Some(true) && front && power > 0.0).then(|| dbm + 10.0 * power.log10());
        (
            scale(dbm),
            received,
            input.above.map(|_| received.map(scale).unwrap_or(0.0)),
        )
    } else {
        (1.0, None, Some(power.sqrt()))
    };
    if amplitude.is_some_and(|a| !a.is_finite()) {
        return Err("链路设置超出可表示的 IQ 幅度范围");
    }
    let range_rate = input
        .range_rate
        .or_else(|| input.relative_velocity.map(|v| dot(direction, v)));
    Ok(Link {
        direction,
        local_direction: local,
        above_horizon: input.above,
        front,
        range_m: range,
        range_rate_mps: range_rate,
        model_doppler_hz: range_rate.map(|r| -r * input.frequency / C),
        path_loss_db,
        received_dbm,
        boresight_voltage,
        amplitude,
        power,
    })
}

#[derive(Deserialize)]
pub struct HarmonicGrid {
    first_bin: i32,
    last_bin: i32,
    spacing_hz: f64,
    adc_rate_hz: f64,
}

#[derive(Serialize)]
pub struct Harmonics {
    lower_rf_hz: f64,
    upper_rf_hz: f64,
    center_rf_hz: f64,
    first_bin: i32,
    relative_voltage: Vec<f64>,
}

pub fn harmonics(
    port: Port,
    local: Vector,
    range_rate: f64,
    frequency: f64,
    grid: HarmonicGrid,
    use_hfss: bool,
) -> Result<Harmonics, &'static str> {
    if grid.first_bin >= 0
        || grid.last_bin <= 0
        || grid.last_bin.saturating_sub(grid.first_bin) > 1_000_000
        || !(grid.spacing_hz > 0.0 && grid.adc_rate_hz > 0.0)
    {
        return Err("缺少播发器谐波频率网格");
    }
    if [
        port.width_m,
        port.height_m,
        port.cutoff_hz,
        port.second_cutoff_hz,
    ]
    .iter()
    .any(|&v| !(v > 0.0))
        || port.field.first() != Some(&0.0)
        || port.field.last() != Some(&0.0)
        || port.field.iter().any(|&v| v < 0.0 || !v.is_finite())
        || !port.interior().iter().any(|&v| v > 0.0)
        || (norm(local) - 1.0).abs() > 1e-10
        || !range_rate.is_finite()
        || range_rate.abs() >= C
        || !frequency.is_finite()
    {
        return Err("缺少有效的有限元端口场、天线系来向或视线速度");
    }
    let doppler = 1.0 - range_rate / C;
    let rf = |k: i32| (frequency + k as f64 * grid.spacing_hz) * doppler;
    let (lower, upper) = (rf(grid.first_bin), rf(grid.last_bin));
    if lower < frequency - grid.adc_rate_hz / 2.0 || upper >= frequency + grid.adc_rate_hz / 2.0 {
        return Err("接收谐波超出虚拟 ADC 支持的无混叠频带");
    }
    if lower <= port.cutoff_hz || upper >= port.second_cutoff_hz {
        return Err("接收谐波跨过波导截止频率，当前 TE₁₀ 单模模型不可用");
    }
    let hfss = use_hfss.then(|| super::hfss::directional(local)).transpose()?;
    let relative_voltage = (grid.first_bin..=grid.last_bin)
        .map(|k| match &hfss {
            Some(field) => field.voltage(rf(k)),
            None => Ok(port.voltage(local, rf(k))),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Harmonics {
        lower_rf_hz: lower,
        upper_rf_hz: upper,
        center_rf_hz: rf(0),
        first_bin: grid.first_bin,
        relative_voltage,
    })
}
