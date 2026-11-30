// Opt-in virtual hardware. SI throughout. No capture or OCM field supplies
// material properties, antenna dimensions, RF frequency or a detection margin.
import { cross, dot, sample, leverAxisMotion } from "./flight-model.mjs";
import { vacuumPath, arrivalRangeRate } from "./light-time.mjs";
import { localHorizon, flightHorizon } from "./geoid.mjs";

import { factorSPD } from "./matrix.mjs";

const C = 299792458;
const scale = (v, a) => v.map((x) => x * a);
const plus = (a, b) => a.map((v, i) => v + b[i]);
const matrix = (n) => Array.from({ length: n }, () => new Float64Array(n));

// Hermite Euler–Bernoulli beam. A massless elastic support has a single
// inertial coordinate for a translating point mass at its free end. Static
// condensation of the other FE coordinates is exact for this idealization.
function cantilever(p, elements) {
  const h = p.spanM / elements,
    n = 2 * elements,
    k = matrix(n),
    ei = p.rigidityNm2;
  const local = [
    [12, 6 * h, -12, 6 * h],
    [6 * h, 4 * h * h, -6 * h, 2 * h * h],
    [-12, -6 * h, 12, -6 * h],
    [6 * h, 2 * h * h, -6 * h, 4 * h * h],
  ];
  for (let e = 0; e < elements; e++)
    for (let i = 0; i < 4; i++)
      for (let j = 0; j < 4; j++) {
        const a = 2 * e + i - 2,
          b = 2 * e + j - 2;
        if (a >= 0 && b >= 0) k[a][b] += (ei / h ** 3) * local[i][j];
      }
  const unitTipForce = new Float64Array(n);
  unitTipForce[n - 2] = 1;
  const u = factorSPD(k, "有限元矩阵失去正定性")(unitTipForce),
    compliance = u[n - 2],
    omega = Math.sqrt(1 / (compliance * p.tipMassKg));
  return {
    omega,
    nodes: Array.from({ length: elements + 1 }, (_, i) => ({
      x: i * h,
      bend: i ? u[2 * i - 2] / compliance : 0,
      slope: i ? u[2 * i - 1] / compliance : 0,
    })),
  };
}

const sinc = (x) => (Math.abs(x) < 1e-8 ? 1 - (x * x) / 6 : Math.sin(x) / x);

// Fourier integral of the piecewise-linear TE10 aperture field about its
// phase centre. Normalize to broadside voltage under matched polarization.
function modalVoltage(field, width, height) {
  const h = width / (field.length - 1);
  const total = field.reduce((sum, value) => sum + value, 0);
  return ([x, y, z], frequencyHz) => {
    if (z < 0) return 0;
    const k = (2 * Math.PI * frequencyHz) / C,
      kx = k * x;
    let re = 0,
      im = 0;
    for (let i = 1; i < field.length - 1; i++) {
      const phase = kx * (i * h - width / 2);
      re += field[i] * Math.cos(phase);
      im += field[i] * Math.sin(phase);
    }
    return (
      ((Math.sqrt(Math.max(0, 1 - x * x)) * Math.hypot(re, im)) / total) *
      sinc((kx * h) / 2) ** 2 *
      Math.abs(sinc((k * y * height) / 2))
    );
  };
}

// PEC rectangular guide, air, TE10 with Ey uniform in y. First-order FEM
// on 0<x<a with homogeneous Dirichlet ends, consistent mass and inverse iteration.
function aperture(p, elements) {
  const n = elements - 1,
    h = p.widthM / elements,
    K = matrix(n),
    M = matrix(n);
  for (let i = 0; i < n; i++) {
    K[i][i] = 2 / h;
    M[i][i] = (2 * h) / 3;
    if (i) {
      K[i][i - 1] = K[i - 1][i] = -1 / h;
      M[i][i - 1] = M[i - 1][i] = h / 6;
    }
  }
  const solve = factorSPD(K, "有限元矩阵失去正定性");
  const times = (a, v) => a.map((row) => dot(row, v));
  let v = Array(n).fill(1);
  for (let iter = 0; iter < 32; iter++) {
    const w = solve(times(M, v)),
      norm = Math.max(...w);
    const next = Array.from(w, (x) => x / norm);
    const diff = Math.max(...next.map((x, i) => Math.abs(x - v[i])));
    v = next;
    if (diff < 1e-13) break;
    if (iter === 31) throw RangeError("波导端口本征模未收敛");
  }
  const lambda = dot(v, times(K, v)) / dot(v, times(M, v));
  const cutoffHz = (C * Math.sqrt(lambda)) / (2 * Math.PI);
  const secondCutoffHz = Math.min(C / p.widthM, C / (2 * p.heightM));
  if (p.frequencyHz <= cutoffHz || p.frequencyHz >= secondCutoffHz)
    throw RangeError("试验频率超出该截面的 TE₁₀ 单模传播区间");
  // Fourier transform of the piecewise-linear FE field. Each nodal hat
  // contributes h*sinc(kx*h/2)^2; the short side is uniformly illuminated.
  const field = [0, ...v, 0],
    voltage = modalVoltage(field, p.widthM, p.heightM);
  const total = v.reduce((s, x) => s + x, 0),
    k = (2 * Math.PI * p.frequencyHz) / C;
  const relativePower = (direction) => voltage(direction, p.frequencyHz) ** 2;
  // Bound the same aperture on the front hemisphere over a spherical cap.
  // In single-mode operation each nodal phase magnitude is below π. The
  // cosine sum and the positive sinc factors decrease with |x| or |y|.
  // Keep the tiny imaginary part possible in a numerically asymmetric mode.
  const asymmetry =
    v
      .slice(0, Math.floor(n / 2))
      .reduce((sum, value, i) => sum + Math.abs(value - v[n - 1 - i]), 0) /
    total;
  const cosineSum = (x) =>
    v.reduce(
      (sum, value, i) =>
        sum + value * Math.cos(k * x * ((i + 1) * h - p.widthM / 2)),
      0,
    ) / total;
  function frontAmplitudeBounds([x, y], chord) {
    const interval = (component) => [
      Math.max(0, Math.abs(component) - chord),
      Math.min(1, Math.abs(component) + chord),
    ];
    const [x0, x1] = interval(x),
      [y0, y1] = interval(y);
    const lo = cosineSum(x1),
      hi = cosineSum(x0);
    const factor = (a, b) =>
      Math.sqrt(Math.max(0, 1 - a * a)) *
      sinc((k * a * h) / 2) ** 2 *
      sinc((k * b * p.heightM) / 2);
    const slack = 16 * (n + 1) * Number.EPSILON;
    return [
      Math.max(0, factor(x1, y1) * Math.max(0, lo, -hi) - slack),
      Math.min(
        1,
        factor(x0, y0) *
          Math.hypot(Math.max(Math.abs(lo), Math.abs(hi)), asymmetry) +
          slack,
      ),
    ];
  }
  return {
    cutoffHz,
    secondCutoffHz,
    field,
    relativePower,
    frontAmplitudeBounds,
  };
}

export function mountedModel(p, { beamElements = 4, portElements = 32 } = {}) {
  for (const k of [
    "spanM",
    "rigidityNm2",
    "tipMassKg",
    "mountHeightM",
    "widthM",
    "heightM",
    "frequencyHz",
  ]) {
    if (!Number.isFinite(p?.[k]) || p[k] <= 0)
      throw RangeError("缺少有效的虚拟安装参数：" + k);
  }
  if (
    !Number.isFinite(p.dampingRatio) ||
    p.dampingRatio < 0 ||
    p.dampingRatio >= 1
  )
    throw RangeError("欠阻尼算例要求 0 ≤ 阻尼比 < 1");
  if (!p.budget && (!Number.isFinite(p.thresholdDb) || p.thresholdDb > 0))
    throw RangeError("请设定不高于 0 dB 的相对接收门限");
  if (p.budget != null) {
    for (const key of [
      "eirpDbm",
      "boresightDbi",
      "additionalLossDb",
      "templateDbm",
      "sensitivityDbm",
    ]) {
      if (!Number.isFinite(p.budget[key]))
        throw RangeError("缺少虚拟链路预算参数：" + key);
    }
    if (p.budget.additionalLossDb < 0) throw RangeError("附加损耗必须非负");
  }
  if (
    !Array.isArray(p.mountYawPitchRollDeg) ||
    p.mountYawPitchRollDeg.length !== 3 ||
    !p.mountYawPitchRollDeg.every(Number.isFinite)
  )
    throw RangeError("请完整设定端口的三个安装转角");
  const [yaw, pitch, roll] = p.mountYawPitchRollDeg.map(
    (angle) => ((angle % 360) * Math.PI) / 180,
  );
  const [cy, cp, cr] = [yaw, pitch, roll].map(Math.cos),
    [sy, sp, sr] = [yaw, pitch, roll].map(Math.sin);
  const mountAxes = [
    [cy * cp, sy * cp, -sp],
    [cy * sp * sr - sy * cr, sy * sp * sr + cy * cr, cp * sr],
    [cy * sp * cr + sy * sr, sy * sp * cr - cy * sr, cp * cr],
  ];
  if (p.frequencyHz < 10.7e9 || p.frequencyHz > 12.7e9)
    throw RangeError("试验频率必须在 10.7–12.7 GHz 内");
  if (p.widthM <= p.heightM) throw RangeError("TE₁₀ 算例要求波导宽边大于窄边");
  for (const n of [beamElements, portElements]) {
    if (!Number.isInteger(n) || n < 2 || n > 128)
      throw RangeError("不支持的有限元网格");
  }
  return {
    params: { ...p },
    mountAxes,
    diagnostic: true,
    carrier_source: "user_supplied",
    physical_carrier_hz: null,
    beam: cantilever(p, beamElements),
    port: aperture(p, portElements),
  };
}

// With down axis d, forward axis f, tip lever L f + (q-H)d and bending
// displacement q, the apparent acceleration along d is a0 + |d'|² q.
// Coriolis acceleration is perpendicular to d for this scalar motion.
function load(m, state, p, leftLimit = false) {
  const vector = (v) =>
    Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
  if (
    !Number.isFinite(m.gravity) ||
    !vector(state?.acceleration) ||
    !validMountAxes(state.basis)
  )
    throw Object.assign(
      new RangeError("缺少机体加速度或姿态，天线支架响应不可用"),
      { status: "unavailable" },
    );
  const motion = leverAxisMotion(m, state, leftLimit);
  if (!motion || !Number.isFinite(motion.forwardAccelerationDown))
    throw Object.assign(
      new RangeError("缺少角速度或角加速度，天线支架响应不可用"),
      { status: "unavailable" },
    );
  const down = state.basis[2];
  const linear = -dot(state.acceleration, down) - m.gravity * down[2];
  const spin = dot(motion.downRate, motion.downRate);
  const rotation =
    -p.spanM * motion.forwardAccelerationDown - p.mountHeightM * spin;
  return {
    motion,
    spin,
    rotation,
    base: linear + rotation,
    normalLeverSpeed: p.spanM * dot(motion.forwardRate, down),
  };
}

// Exact damped oscillator response to a linear endpoint load. The rotation
// term at the new deformed tip is implicit in the same update.
function advance(q, velocity, prior, next, h, w, z) {
  const phase = w * h,
    a = z * w,
    wd = w * Math.sqrt(1 - z * z);
  const decay = Math.exp(-a * h);
  const g = (decay * Math.sin(wd * h)) / wd;
  const velocityFactor = decay * Math.cos(wd * h) - a * g;
  let step, ramp;
  if (phase < 0.01) {
    // Integrals of the impulse response. Series avoid subtracting nearly
    // equal numbers at playback times immediately next to a checkpoint.
    const a1 = -2 * z,
      a2 = 4 * z * z - 1,
      a3 = a1 * (a2 - 1);
    const a4 = a1 * a3 - a2;
    step =
      h *
      h *
      (1 / 2 +
        phase *
          (a1 / 6 +
            phase * (a2 / 24 + phase * (a3 / 120 + (phase * a4) / 720))));
    ramp =
      h *
      h *
      (1 / 6 +
        phase *
          (a1 / 24 +
            phase * (a2 / 120 + phase * (a3 / 720 + (phase * a4) / 5040))));
  } else {
    step = (1 - decay * Math.cos(wd * h) - a * g) / (w * w);
    ramp = (1 - (g + 2 * a * step) / h) / (w * w);
  }
  const denominator = 1 - ramp * next.spin;
  if (denominator < 0.5) return null; // Retry a smaller integration interval.
  const f0 = prior.base + prior.spin * q;
  const drive = f0 - w * w * q;
  const bend =
    (q + g * velocity + step * drive + ramp * (next.base - f0)) / denominator;
  const deltaLoad = next.base + next.spin * bend - f0;
  return [bend, velocityFactor * velocity + g * drive + (step / h) * deltaLoad];
}

function installedAxes(joint, mountAxes) {
  return mountAxes.map(column => [0, 1, 2].map(i =>
    column.reduce((sum, value, k) => sum + value * joint[k][i], 0)));
}

// Same attachment, port alignment and body motion, with zero beam displacement
// and slope. This counterfactual supplies geometry only, never receiver data.
export function rigidSupport(state, model) {
  const p = model?.params;
  if (!vector3(state?.position) || !validMountAxes(state.basis) ||
      !validMountAxes(model?.mountAxes) || !Number.isFinite(p?.spanM) ||
      p.spanM <= 0 || !Number.isFinite(p.mountHeightM) || p.mountHeightM <= 0) return null;
  const [forward, right, down] = state.basis;
  const base = plus(state.position, scale(down, -p.mountHeightM));
  return {position: plus(base, scale(forward, p.spanM)),
    axes: installedAxes([forward, scale(right, -1), scale(down, -1)], model.mountAxes)};
}

export function mountTrajectory(m, model, maxStep = 0.05) {
  if (!Number.isFinite(maxStep) || maxStep <= 0)
    throw RangeError("载荷积分步长无效");
  const { params: p, beam } = model,
    omega = beam.omega,
    nodes = beam.nodes;
  const phaseBoundaries = [
    m.lift,
    m.turnStart,
    m.turnStart + m.turn,
    m.descentStart,
    m.duration,
  ];
  let boundaries = phaseBoundaries,
    controlTimes = [];
  const step = Math.min(maxStep, m.lift / 80, m.turn / 160);
  const at = (t, left = false) => load(m, sample(m, t, left), p, left);
  const initial = at(0),
    initialStiffness = omega ** 2 - initial.spin;
  if (!(initialStiffness > 0))
    throw RangeError("转动状态下支架没有稳定的初始静平衡");
  const cache = [
    { time: 0, bend: initial.base / initialStiffness, velocity: 0 },
  ];
  function integrate(start, target) {
    let { time, bend, velocity } = start;
    if (time === target) return start;
    let force = at(time);
    while (time < target) {
      const stop = boundaries.find((t) => t > time) ?? target;
      let nextTime = Math.min(time + step, target, stop);
      for (;;) {
        const corner =
          !m.stateAt &&
          (nextTime === m.turnStart || nextTime === m.turnStart + m.turn);
        const controlUpdate = controlTimes.includes(nextTime);
        const endForce = at(nextTime, corner || controlUpdate);
        const result = advance(
          bend,
          velocity,
          force,
          endForce,
          nextTime - time,
          omega,
          p.dampingRatio,
        );
        if (result) {
          [bend, velocity] = result;
          force = corner || controlUpdate ? at(nextTime) : endForce;
          // Finite one-sided angular velocities of the prescribed command
          // need not agree. Inertial normal tip momentum is continuous.
          if (corner)
            velocity += endForce.normalLeverSpeed - force.normalLeverSpeed;
          break;
        }
        nextTime = time + (nextTime - time) / 2;
        if (!(nextTime > time)) throw RangeError("转动载荷超出数值时间分辨率");
      }
      time = nextTime;
      if (!Number.isFinite(bend) || Math.abs(bend * nodes.at(-1).slope) > 0.1)
        throw RangeError("此飞行载荷超出线性小挠度算例的适用范围");
    }
    return { time, bend, velocity };
  }
  // Keep checkpoints on the integer simulation seconds, so scrubbing and
  // playback take the same integration path. No pose measurements are filled.
  return (time) => {
    if (!Number.isFinite(time) || time < 0 || time > m.duration)
      throw RangeError("结构求解时刻不属于本次飞行");
    const updates = m.correctionTimes;
    if (updates && updates.length !== controlTimes.length) {
      // A newly accepted navigation fix changes future thrust, including at
      // an off-grid latch. Keep only already-causal structural checkpoints.
      cache.length = Math.min(
        cache.length,
        Math.floor(updates[controlTimes.length]) + 1,
      );
      controlTimes = updates;
      boundaries = phaseBoundaries.concat(updates).sort((a, b) => a - b);
    }
    const sec = Math.floor(time);
    while (cache.length <= sec)
      cache.push(integrate(cache.at(-1), cache.length));
    const { bend, velocity: bendRate } = integrate(cache[sec], time);
    const state = sample(m, time),
      [forward, right, down] = state.basis;
    const slope = bend * nodes.at(-1).slope;
    if (!Number.isFinite(slope) || Math.abs(slope) > 0.1)
      throw RangeError("挠曲斜率超出线性小挠度算例的适用范围");
    const angle = Math.atan(slope),
      c = Math.cos(angle),
      s = Math.sin(angle);
    const base = plus(state.position, scale(down, -p.mountHeightM));
    const points = nodes.map((n) =>
      plus(plus(base, scale(forward, n.x)), scale(down, bend * n.bend)),
    );
    const joint = [
      plus(scale(forward, c), scale(down, s)),
      scale(right, -1),
      plus(scale(forward, s), scale(down, -c)),
    ];
    const axes = installedAxes(joint, model.mountAxes);
    const force = load(m, state, p);
    const { forwardRate, downRate } = force.motion;
    const velocity =
      state.velocity?.length === 3 && state.velocity.every(Number.isFinite)
        ? state.velocity.map(
            (v, i) =>
              v +
              p.spanM * forwardRate[i] +
              (bend - p.mountHeightM) * downRate[i] +
              bendRate * down[i],
          )
        : null;
    const corner =
      !m.stateAt && (time === m.turnStart || time === m.turnStart + m.turn);
    const impulse = corner
      ? p.tipMassKg *
        (load(m, state, p, true).normalLeverSpeed - force.normalLeverSpeed)
      : null;
    return {
      position: points.at(-1),
      bodyPositionSigmaM: state.sigma ?? null,
      normalLoadN: impulse
        ? null
        : p.tipMassKg * (force.base + force.spin * bend),
      rotationalLoadN: impulse
        ? null
        : p.tipMassKg * (force.rotation + force.spin * bend),
      normalImpulseNs: impulse,
      loadReason: impulse
        ? "指定航线的角速度在此刻不连续，瞬时作用以冲量表示"
        : null,
      bendingAxis: down,
      velocity,
      leverENU: plus(
        scale(forward, p.spanM),
        scale(down, bend - p.mountHeightM),
      ),
      base,
      rigidTip: plus(base, scale(forward, p.spanM)),
      points,
      axes,
      bendM: bend,
      angleRad: angle,
    };
  };
}

const vector3 = (v) =>
  Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);

export function validMountAxes(axes) {
  if (!Array.isArray(axes) || axes.length !== 3 || !axes.every(vector3))
    return false;
  const [x, y, z] = axes;
  return (
    axes.every((v) => Math.abs(dot(v, v) - 1) <= 1e-9) &&
    Math.abs(dot(x, y)) <= 1e-9 &&
    Math.abs(dot(y, z)) <= 1e-9 &&
    Math.abs(dot(z, x)) <= 1e-9 &&
    dot(cross(x, y), z) > 0
  );
}

function apertureLink(
  xyz,
  toENU,
  mount,
  model,
  rateForDirection,
  sky,
) {
  const sat = toENU(xyz),
    los = sat.map((v, i) => v - mount.position[i]),
    r = Math.hypot(...los);
  if (!(r > 0)) throw RangeError("天线和卫星位置不能重合");
  const direction = scale(los, 1 / r),
    local = mount.axes.map((axis) => dot(direction, axis));
  const power = model.port.relativePower(local);
  const { budget, frequencyHz } = model.params;
  const above = sky ? sky.elevation_rad > 0 : null,
    front = local[2] > 0;
  const pathLossDb = 20 * Math.log10((4 * Math.PI * r * frequencyHz) / C);
  const boresightDbm = budget
    ? budget.eirpDbm +
      budget.boresightDbi -
      pathLossDb -
      budget.additionalLossDb
    : null;
  const boresightVoltage = budget
    ? 10 ** ((boresightDbm - budget.templateDbm) / 20)
    : 1;
  const receivedDbm =
    budget && above && front && power > 0
      ? boresightDbm + 10 * Math.log10(power)
      : null;
  const amplitude =
    budget && above === null
      ? null
      : budget
        ? receivedDbm === null
          ? 0
          : 10 ** ((receivedDbm - budget.templateDbm) / 20)
        : Math.sqrt(power);
  if (amplitude !== null && !Number.isFinite(amplitude))
    throw RangeError("链路设置超出可表示的 IQ 幅度范围");
  const rangeRate = rateForDirection(direction);
  return {
    direction,
    localDirection: local,
    aboveHorizon: above,
    horizonReason: above === null ? "缺少接收点的 WGS84 地平面或有效视线" : null,
    front,
    rangeM: r,
    rangeRateMps: rangeRate,
    modelDopplerHz: rangeRate === null ? null : (-rangeRate * frequencyHz) / C,
    pathLossDb,
    receivedDbm,
    boresightVoltage,
    amplitude,
    power,
  };
}

export function apertureAtEpoch(
  epoch,
  toENU,
  mount,
  model,
  receiveMountAt = null,
) {
  const links = new Map();
  const horizon = flightHorizon(toENU, mount.position);
  for (const [name, xyz] of Object.entries(epoch.positions_ecef_m)) {
    const v = epoch.velocities_ecef_m_s?.[name];
    const snapshotRate = (direction) =>
      vector3(v) && vector3(mount.velocity) && toENU.vectorToENU
        ? dot(
            direction,
            toENU.vectorToENU(v).map((n, i) => n - mount.velocity[i]),
          )
        : null;
    const sky = horizon?.lookAt(xyz) ?? null;
    links.set(name, apertureLink(xyz, toENU, mount, model, snapshotRate, sky));
  }
  const aperture = {
    position: mount.position,
    links,
    thresholdDb: model.params.budget
      ? model.params.budget.sensitivityDbm - model.params.budget.templateDbm
      : model.params.thresholdDb,
    frequencyHz: model.params.frequencyHz,
    receiveMode: {
      widthM: model.params.widthM,
      heightM: model.params.heightM,
      field: model.port.field,
      cutoffHz: model.port.cutoffHz,
      secondCutoffHz: model.port.secondCutoffHz,
    },
  };
  return receiveMountAt
    ? withPssPaths(aperture, epoch, toENU, model, receiveMountAt)
    : aperture;
}

export function validArrivalHorizon(link) {
  const elevation = link?.arrivalSky?.elevation_rad;
  return (
    Number.isFinite(elevation) &&
    Math.abs(elevation) <= Math.PI / 2 &&
    link.aboveHorizon === elevation > 0
  );
}

// Each OCM state is an emission event. Solve for the phase centre at reception
// before evaluating the local horizon, including for catalogue-only objects.
export function arrivalGeometry(xyz, frame, receiveMountAt) {
  let mount;
  const path = vacuumPath(xyz, (delay) => {
    mount = receiveMountAt(delay);
    const p = mount?.position;
    return vector3(p) ? frame.toECEF(p) : null;
  });
  // The final evaluation in vacuumPath used the returned transit time.
  if (path.status !== "available") return { path, mount: null, sky: null };
  const horizon = localHorizon(path.receiver_at_arrival_ecef_m);
  const look = horizon?.lookAt(path.emission_in_receive_frame_ecef_m);
  const sky = look ? {
    diagnostic: true,
    provenance: "derived",
    ...look,
    upENU: frame.vectorToENU(horizon.axes[2]),
    heightM: horizon.heightM,
  } : null;
  return { path, mount, sky };
}

export function withPssPaths(aperture, epoch, frame, model, receiveMountAt) {
  const links = new Map();
  for (const [name, snapshot] of aperture.links) {
    const { path, mount, sky } = arrivalGeometry(epoch.positions_ecef_m[name], frame, receiveMountAt);
    let reception = null;
    if (sky && validMountAxes(mount?.axes)) {
      const rate = arrivalRangeRate(
        path,
        epoch.velocities_ecef_m_s?.[name],
        vector3(mount.velocity) ? frame.vectorToECEF(mount.velocity) : null,
      );
      reception = apertureLink(
        path.emission_in_receive_frame_ecef_m,
        frame,
        mount,
        model,
        () => rate,
        sky,
      );
      reception.boresightENU = mount.axes[2];
      reception.arrivalSky = sky;
    }
    links.set(name, {
      ...snapshot,
      pssPath: path,
      pssReception: reception,
      pssMount: reception ? mount : null,
    });
  }
  return { ...aperture, links, pss_epoch_utc: epoch.utc };
}

// Each harmonic reaches the antenna at its own Doppler-shifted RF. This
// table applies to a single direction in the moving mount's local frame.
export function portHarmonics(aperture, link, grid) {
  const mode = aperture.receiveMode,
    local = link.localDirection;
  if (
    !mode ||
    ![mode.widthM, mode.heightM, mode.cutoffHz, mode.secondCutoffHz].every(
      (v) => Number.isFinite(v) && v > 0,
    ) ||
    !Array.isArray(mode.field) ||
    mode.field.length < 3 ||
    !mode.field.every((v) => Number.isFinite(v) && v >= 0) ||
    mode.field[0] !== 0 ||
    mode.field.at(-1) !== 0 ||
    !mode.field.some((v) => v > 0) ||
    !Array.isArray(local) ||
    local.length !== 3 ||
    !local.every(Number.isFinite) ||
    Math.abs(Math.hypot(...local) - 1) > 1e-10 ||
    !Number.isFinite(link.rangeRateMps) ||
    Math.abs(link.rangeRateMps) >= C ||
    !Number.isFinite(aperture.frequencyHz)
  )
    throw Error("缺少有效的有限元端口场、天线系来向或视线速度");
  if (
    !Number.isInteger(grid?.first_bin) ||
    !Number.isInteger(grid.last_bin) ||
    grid.first_bin >= 0 ||
    grid.last_bin <= 0 ||
    !Number.isFinite(grid.spacing_hz) ||
    grid.spacing_hz <= 0 ||
    !Number.isFinite(grid.adc_rate_hz) ||
    grid.adc_rate_hz <= 0
  )
    throw Error("缺少播发器谐波频率网格");
  const a = 1 - link.rangeRateMps / C,
    rf = (k) => (aperture.frequencyHz + k * grid.spacing_hz) * a;
  const lower = rf(grid.first_bin),
    upper = rf(grid.last_bin);
  if (
    lower < aperture.frequencyHz - grid.adc_rate_hz / 2 ||
    upper >= aperture.frequencyHz + grid.adc_rate_hz / 2
  )
    throw Error("接收谐波超出虚拟 ADC 支持的无混叠频带");
  if (lower <= mode.cutoffHz || upper >= mode.secondCutoffHz)
    throw Error("接收谐波跨过波导截止频率，当前 TE₁₀ 单模模型不可用");
  const voltage = modalVoltage(mode.field, mode.widthM, mode.heightM);
  const gains = Array.from(
    { length: grid.last_bin - grid.first_bin + 1 },
    (_, i) => voltage(local, rf(grid.first_bin + i)),
  );
  return {
    provenance: "derived",
    diagnostic: true,
    lower_rf_hz: lower,
    upper_rf_hz: upper,
    center_rf_hz: rf(0),
    first_bin: grid.first_bin,
    relative_voltage: gains,
  };
}
