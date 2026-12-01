// Diagnostic local ENU mission. Input parameters describe the virtual aircraft's
// commanded trajectory. They never enter the acquisition or localization report.
export const scenario = Object.freeze({
  height: 18,
  radius: 250,
  speed: 5,
  climb: 4,
  gravity: 9.81,
  horizontalSigma: 0.7,
  verticalSigma: 0.4,
  velocitySigma: 0.025,
});

export const dot = (a, b) => a.reduce((sum, v, i) => sum + v * b[i], 0);

// Metric display samples of a simulated mission. Insert each receiver update
// at its own time so no flight-controller trail segment spans an estimate jump.
export function flightTrailKnots(m, steps, fromLaunch = false) {
  if (!Number.isSafeInteger(steps) || steps < 1)
    throw RangeError("航迹采样段数无效");
  const updates = new Set(m.correctionTimes ?? []);
  const times = new Set([0, ...updates, m.duration]);
  for (let i = 1; i < steps; i++) times.add((m.duration * i) / steps);
  const knots = [];
  let corrected = fromLaunch,
    navSegments = 0;
  for (const t of [...times].sort((a, b) => a - b)) {
    const state = sample(m, t),
      update = updates.has(t);
    const before = corrected
      ? (update ? sample(m, t, true) : state).navPosition
      : null;
    if (knots.at(-1)?.navigation && before) navSegments++;
    if (update) corrected = true;
    knots.push({
      t,
      position: state.position,
      navigation: corrected ? state.navPosition : null,
      navigationBefore: before,
      navSegments,
    });
  }
  return knots;
}

export const cross = ([x, y, z], [u, v, w]) => [
  y * w - z * v,
  z * u - x * w,
  x * v - y * u,
];
export const unit = (v) => {
  const n = Math.hypot(...v);
  if (!Number.isFinite(n) || n === 0) throw new RangeError("方向向量未定义");
  return v.map((x) => x / n);
};

const TAU = 2 * Math.PI;
const PEAK_SLOPE = 1.875;
const HOLD = 2;

export function mission(p) {
  for (const k of ["height", "radius", "speed", "climb", "gravity"]) {
    if (!Number.isFinite(p[k]) || p[k] <= 0)
      throw new RangeError("飞行参数必须是正数");
  }
  // Peak vertical acceleration for the quintic ramp is 10/sqrt(3)*H/T².
  const lift = (PEAK_SLOPE * p.height) / p.climb;
  if (((10 / Math.sqrt(3)) * p.height) / lift ** 2 >= p.gravity)
    throw new RangeError("这一高度和升降速度会要求负推力，请降低升降速度。");
  for (const k of ["horizontalSigma", "verticalSigma", "velocitySigma"]) {
    if (p[k] != null && (!Number.isFinite(p[k]) || p[k] < 0))
      throw new RangeError("不确定度必须是非负数");
  }
  const turn = (PEAK_SLOPE * TAU * p.radius) / p.speed;
  return {
    ...p,
    lift,
    turn,
    turnStart: lift + HOLD,
    descentStart: lift + 2 * HOLD + turn,
    duration: 2 * lift + 2 * HOLD + turn,
  };
}

function ramp(t, length) {
  const u = Math.min(1, Math.max(0, t / length));
  return [
    u ** 3 * (10 + u * (-15 + 6 * u)),
    (30 * u ** 2 * (1 - u) ** 2) / length,
    (60 * u * (1 - u) * (1 - 2 * u)) / length ** 2,
  ];
}

// Axis derivatives in ENU and the forward axis's second derivative along
// body down. The prescribed trajectory has known one-sided rates at its
// turn boundaries. No measured attitude or orbit samples are differenced.
export function leverAxisMotion(m, s, leftLimit = false) {
  const [forward, right, down] = s.basis;
  if (m.stateAt) {
    const valid = (v) =>
      Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
    if (!valid(s.omega)) return null;
    const spin = [0, 1, 2].map((i) =>
      s.basis.reduce((sum, axis, k) => sum + axis[i] * s.omega[k], 0),
    );
    return {
      forwardRate: cross(spin, forward),
      downRate: cross(spin, down),
      forwardAccelerationDown: valid(s.alpha)
        ? s.omega[0] * s.omega[2] - s.alpha[1]
        : null,
    };
  }
  const end = m.turnStart + m.turn;
  if (s.t < m.turnStart || s.t > end || s.t === (leftLimit ? m.turnStart : end))
    return {
      forwardRate: [0, 0, 0],
      downRate: [0, 0, 0],
      forwardAccelerationDown: 0,
    };

  const elapsed = s.t - m.turnStart,
    u = elapsed / m.turn;
  const [angle, w, alpha] = ramp(elapsed, m.turn).map((x) => TAU * x);
  const beta = (TAU * 60 * (1 - 6 * u + 6 * u * u)) / m.turn ** 3;
  const gamma = (TAU * 360 * (2 * u - 1)) / m.turn ** 4;
  const h = Math.sin(angle),
    c = Math.cos(angle);
  const heading = [h, c, 0],
    inward = [c, -h, 0];
  const negativeAccelerationDerivative = (tangent, radial) =>
    heading.map((x, i) => -m.radius * (tangent * x + radial * inward[i]));
  const downVectorRate = negativeAccelerationDerivative(
    beta - w ** 3,
    3 * w * alpha,
  );
  const downVectorAcceleration = negativeAccelerationDerivative(
    gamma - 6 * w * w * alpha,
    4 * w * beta + 3 * alpha ** 2 - w ** 4,
  );
  const length = Math.hypot(...s.acceleration.slice(0, 2), m.gravity);
  function unitRate(axis, norm, derivative) {
    const radial = dot(axis, derivative);
    return derivative.map((x, i) => (x - radial * axis[i]) / norm);
  }
  const downRate = unitRate(down, length, downVectorRate);
  const first = cross(downRate, heading),
    second = cross(
      down,
      inward.map((x) => x * w),
    );
  const rightRate = unitRate(
    right,
    Math.hypot(...cross(down, heading)),
    first.map((x, i) => x + second[i]),
  );
  const turn = cross(right, downRate);
  const forwardRate = cross(rightRate, down).map((x, i) => x + turn[i]);
  // Differentiate forward·down = 0 twice. Only this component of the
  // forward second derivative enters the single bending coordinate.
  const downAccelerationForward =
    (dot(downVectorAcceleration, forward) -
      2 * dot(downVectorRate, down) * dot(downRate, forward)) /
    length;
  return {
    forwardRate,
    downRate,
    forwardAccelerationDown:
      -downAccelerationForward - 2 * dot(forwardRate, downRate),
  };
}

export function leverAxisRates(m, state) {
  const motion = leverAxisMotion(m, state);
  return motion ? [motion.forwardRate, motion.downRate] : null;
}

export function sample(m, time, leftLimit = false) {
  if (m.stateAt) return m.stateAt(time, leftLimit);
  if (!Number.isFinite(time)) throw new RangeError("仿真时间无效");
  const t = Math.min(m.duration, Math.max(0, time));
  let phase,
    position = [0, 0, m.height],
    velocity = [0, 0, 0],
    acceleration = [0, 0, 0],
    heading = 0;
  if (t < m.lift || t >= m.descentStart) {
    const descending = t >= m.descentStart;
    const [s, ds, dds] = ramp(descending ? t - m.descentStart : t, m.lift);
    const sign = descending ? -1 : 1;
    position[2] = t === m.duration ? 0 : m.height * (descending ? 1 - s : s);
    velocity[2] = t === m.duration ? 0 : sign * m.height * ds;
    acceleration[2] = t === m.duration ? 0 : sign * m.height * dds;
    phase = t === m.duration ? "已着陆" : descending ? "降落" : "起飞爬升";
  } else if (t < m.turnStart || t >= m.turnStart + m.turn) {
    phase = t < m.turnStart ? "定点悬停" : "返航悬停";
  } else {
    const [s, ds, dds] = ramp(t - m.turnStart, m.turn);
    heading = TAU * s;
    const w = TAU * ds,
      dw = TAU * dds;
    const h = Math.sin(heading),
      c = Math.cos(heading),
      r = m.radius;
    position = [r * (1 - c), r * h, m.height];
    velocity = [r * h * w, r * c * w, 0];
    acceleration = [r * (c * w * w + h * dw), r * (-h * w * w + c * dw), 0];
    phase = "盘旋返航";
  }
  // Ideal coordinated multirotor flight. Body -Z (thrust) points along a - g.
  const down = unit([
    -acceleration[0],
    -acceleration[1],
    -acceleration[2] - m.gravity,
  ]);
  const right = unit(cross(down, [Math.sin(heading), Math.cos(heading), 0]));
  const forward = cross(right, down);
  const deg = 180 / Math.PI;
  const sigma = [m.horizontalSigma, m.horizontalSigma, m.verticalSigma].map(
    (s) =>
      s == null || m.velocitySigma == null
        ? null
        : Math.hypot(s, t * m.velocitySigma),
  );
  return {
    t,
    phase,
    position,
    velocity,
    acceleration,
    basis: [forward, right, down],
    roll: deg * Math.atan2(-right[2], -down[2]),
    pitch: deg * Math.asin(forward[2]),
    yaw: (360 + deg * Math.atan2(forward[0], forward[1])) % 360,
    sigma,
  };
}
