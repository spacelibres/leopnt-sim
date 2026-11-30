// An opt-in free-flight model in local ENU. Body axes are forward, right, down.
// The central rigid cube, four uniform arm elements and four point motors are
// explicit virtual bodies. The ideal inertial navigator accepts independent airborne position fixes.
import { dot, cross, unit, sample } from "./flight-model.mjs";
import {
  initialInertialCovariance,
  propagateInertialCovariance,
  conditionOnPosition,
} from "./inertial-navigation.mjs";
import { positionEllipsoid } from "./navigation.mjs";

export function assembleAirframe(p) {
  for (const key of [
    "hubKg",
    "hubSideM",
    "armKg",
    "armM",
    "motorKg",
    "maxThrustN",
    "yawMomentM",
    "positionRate",
    "attitudeRate",
    "gustDurationS",
  ]) {
    if (!Number.isFinite(p?.[key]) || p[key] <= 0)
      throw RangeError("动力学参数须为正数：" + key);
  }
  if (
    !Number.isFinite(p.gustPeakN) ||
    !Number.isFinite(p.gustStartS) ||
    p.gustStartS < 0
  )
    throw RangeError("缺少侧向载荷或起始时刻");
  const a = p.armM / Math.SQRT2;
  const rotors = [
    [a, a, 1],
    [-a, a, -1],
    [-a, -a, 1],
    [a, -a, -1],
  ];
  const mass = p.hubKg + 4 * (p.armKg + p.motorKg);
  const inertia = Array(3).fill((p.hubKg * p.hubSideM ** 2) / 6);
  // Uniform two-node arm: the root translation for a pure rigid rotation is
  // zero, so the outer node contributes the consistent mass entry m/3.
  for (const [x, y] of rotors) {
    const tipMass = p.motorKg + p.armKg / 3;
    inertia[0] += tipMass * y * y;
    inertia[1] += tipMass * x * x;
    inertia[2] += tipMass * (x * x + y * y);
  }
  return { params: { ...p }, mass, inertia, rotors };
}

// Exponential of the body rotation increment. Each column is a body axis
// expressed in ENU. The exponential preserves orthonormality at finite steps.
function rotate(axes, omega, dt) {
  const angle = Math.hypot(...omega) * dt;
  if (angle === 0) return axes;
  const w = omega.map((v) => v * dt),
    sinc =
      Math.abs(angle) < 1e-5
        ? 1 - (angle * angle) / 6
        : Math.sin(angle) / angle;
  const cosc = 2 * (Math.sin(angle / 2) / angle) ** 2;
  return [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ].map((axis) => {
    const first = cross(w, axis),
      second = cross(w, first);
    const coefficients = axis.map(
      (x, i) => x + sinc * first[i] + cosc * second[i],
    );
    return [0, 1, 2].map((i) =>
      axes.reduce((s, col, j) => s + col[i] * coefficients[j], 0),
    );
  });
}

function loads(ref, t, state, body) {
  const { position, velocity, basis, omega } = state,
    { params: p, mass, inertia, rotors } = body;
  const desired = sample(ref, t);
  const accel = desired.acceleration.map(
    (v, i) =>
      v +
      p.positionRate ** 2 * (desired.position[i] - state.navPosition[i]) +
      2 * p.positionRate * (desired.velocity[i] - state.navVelocity[i]) +
      (i === 2 ? ref.gravity : 0),
  );
  const down = unit(accel.map((v) => -v));
  const heading = (desired.yaw * Math.PI) / 180;
  const right = unit(cross(down, [Math.sin(heading), Math.cos(heading), 0]));
  const wanted = [cross(right, down), right, down];
  const errors = basis.map((axis, i) => cross(axis, wanted[i]));
  const error = [0, 1, 2].map((i) => errors.reduce((s, e) => s + e[i] / 2, 0));
  const gyroscopic = cross(
    omega,
    omega.map((w, i) => w * inertia[i]),
  );
  const torque = basis.map(
    (axis, i) =>
      inertia[i] *
        (p.attitudeRate ** 2 * dot(axis, error) -
          2 * p.attitudeRate * omega[i]) +
      gyroscopic[i],
  );
  const collective = -mass * dot(accel, basis[2]),
    a2 = p.armM ** 2 / 2;
  const thrust = rotors.map(([x, y, spin]) =>
    Math.max(
      0,
      Math.min(
        p.maxThrustN,
        (collective -
          (y * torque[0]) / a2 +
          (x * torque[1]) / a2 +
          (spin * torque[2]) / p.yawMomentM) /
          4,
      ),
    ),
  );
  const total = thrust.reduce((s, f) => s + f, 0),
    actualTorque = [0, 0, 0];
  rotors.forEach(([x, y, spin], i) => {
    actualTorque[0] -= y * thrust[i];
    actualTorque[1] += x * thrust[i];
    actualTorque[2] += spin * p.yawMomentM * thrust[i];
  });
  const u = (t - p.gustStartS) / p.gustDurationS;
  const eastForce =
    u > 0 && u < 1 ? p.gustPeakN * Math.sin(Math.PI * u) ** 2 : 0;
  const acceleration = basis[2].map(
    (v, i) =>
      (-v * total) / mass +
      (i === 0 ? eastForce / mass : 0) -
      (i === 2 ? ref.gravity : 0),
  );
  if (position[2] <= 0 && velocity[2] <= 0)
    acceleration[2] = Math.max(0, acceleration[2]);
  return {
    acceleration,
    alpha: actualTorque.map((v, i) => (v - gyroscopic[i]) / inertia[i]),
    thrust,
    eastForce,
  };
}

const advance = (start, rate, h) => start.map((v, i) => v + h * rate[i]);

export function dynamicMission(ref, p, step = 0.025) {
  const body = assembleAirframe(p);
  if (
    !Number.isFinite(step) ||
    step <= 0 ||
    step * Math.max(p.positionRate, p.attitudeRate) > 0.3
  )
    throw RangeError("控制响应超出本积分步长的分辨能力");
  const steps = Math.ceil(ref.duration / step);
  if (steps > 180000)
    throw RangeError("此航线超出交互积分容量，请缩短航程或提高航速");
  if (4 * p.maxThrustN <= ref.gravity * body.mass)
    throw RangeError("四台电机的总推力不足以起飞");
  const start = sample(ref, 0);
  const cache = [
    {
      position: start.position,
      velocity: start.velocity,
      navPosition: start.position.slice(),
      navVelocity: start.velocity.slice(),
      basis: start.basis,
      omega: [0, 0, 0],
    },
  ];
  function integrate(state, t, h) {
    const first = loads(ref, t, state, body);
    const stage = (rate, at, dt) => {
      // Ideal virtual accelerometer and attitude readout. Propagate the
      // navigator's own velocity, including specific force from external loads.
      const force = rate.acceleration.map(
        (a, i) => a + (i === 2 ? ref.gravity : 0),
      );
      const bodyForce = at.basis.map((axis) => dot(axis, force));
      const navAcceleration = [0, 1, 2].map(
        (i) =>
          at.basis.reduce((sum, axis, j) => sum + axis[i] * bodyForce[j], 0) -
          (i === 2 ? ref.gravity : 0),
      );
      return {
        position: advance(state.position, at.velocity, dt),
        velocity: advance(state.velocity, rate.acceleration, dt),
        navPosition: advance(state.navPosition, at.navVelocity, dt),
        navVelocity: advance(state.navVelocity, navAcceleration, dt),
        basis: rotate(state.basis, at.omega, dt),
        omega: advance(state.omega, rate.alpha, dt),
      };
    };
    const mid = stage(first, state, h / 2);
    const next = stage(loads(ref, t + h / 2, mid, body), mid, h);
    if (next.position[2] < 0) {
      next.position[2] = 0;
      // The model's inelastic ground contact also acts on the ideal IMU.
      next.navVelocity[2] += Math.max(0, -next.velocity[2]);
      next.velocity[2] = Math.max(0, next.velocity[2]);
    }
    if (
      ![...next.position, ...next.velocity, ...next.omega].every(
        Number.isFinite,
      )
    )
      throw RangeError("虚拟飞行动力学积分失效");
    return next;
  }
  // Split propagation exactly at each receiver update, including off-grid
  // epochs. Corrections affect the navigator and the subsequent thrust, never
  // the physical position at the instant of reception.
  const fixes = [];
  const initialCovariance = initialInertialCovariance(ref);
  function covarianceAt(t) {
    const fix = fixes.findLast((f) => f.t <= t);
    return fix
      ? propagateInertialCovariance(fix.covariance, t - fix.t)
      : propagateInertialCovariance(initialCovariance, t);
  }
  function advanceWithFixes(state, start, end) {
    let time = start;
    for (const fix of fixes) {
      if (fix.t <= start || fix.t > end) continue;
      if (fix.t > time) state = integrate(state, time, fix.t - time);
      state = {
        ...state,
        navPosition: fix.position.slice(),
        navVelocity: fix.velocity.slice(),
      };
      time = fix.t;
    }
    return end > time ? integrate(state, time, end - time) : state;
  }
  function applyCorrection(
    t,
    position,
    velocity,
    covariance,
    sameDelivery = false,
  ) {
    if (
      !(t > 0 && t <= ref.duration) ||
      !Array.isArray(position) ||
      position.length !== 3 ||
      !position.every(Number.isFinite) ||
      (velocity &&
        (velocity.length !== 3 || !velocity.every(Number.isFinite))) ||
      (fixes.length &&
        (fixes.at(-1).t > t || (!sameDelivery && fixes.at(-1).t === t)))
    )
      throw RangeError("位置更新须有新的飞行历元和完整坐标");
    const prior = stateAt(t);
    fixes.push({
      t,
      priorPosition: prior.navPosition.slice(),
      priorVelocity: prior.navVelocity.slice(),
      position: position.slice(),
      velocity: (velocity ?? prior.navVelocity).slice(),
      covariance,
    });
    cache.length = Math.min(cache.length, Math.max(1, Math.ceil(t / step)));
  }
  function correctReceiver(observed, applied, measurement, noise) {
    const previous = fixes.at(-1);
    if (
      !Number.isFinite(observed) ||
      !Number.isFinite(applied) ||
      observed < 0 ||
      observed > applied ||
      !Array.isArray(measurement) ||
      measurement.length !== 3 ||
      !measurement.every(Number.isFinite) ||
      (previous &&
        (applied < previous.t ||
          (previous.receiver
            ? observed <= previous.receiver.observed
            : observed < previous.t)))
    )
      throw RangeError("定位观测及应用时间必须属于同一段因果传播区间");
    const before = stateAt(observed),
      closing = stateAt(applied),
      dt = applied - observed;
    const priorPosition = before.navPosition.slice();
    // In this diagnostic's ideal ENU inertial model both estimates receive
    // the same flown acceleration. Carry only still-undelivered innovations
    // to the observation time, leaving the flown control history intact.
    for (const fix of fixes) {
      if (fix.t <= observed) continue;
      const earlier = fix.receiver;
      if (!earlier) throw RangeError("接收时刻跨越未知误差模型的飞控更新");
      for (let i = 0; i < 3; i++)
        priorPosition[i] +=
          earlier.position[i] +
          (observed - earlier.observed) * (earlier.velocity?.[i] ?? 0);
    }
    const residual = measurement.map((v, i) => v - priorPosition[i]);
    const priorCovariance = previous?.receiver
      ? propagateInertialCovariance(
          previous.receiver.covariance,
          observed - previous.receiver.observed,
        )
      : covarianceAt(observed);
    const update = conditionOnPosition(priorCovariance, residual, noise);
    const shift = update
      ? update.delta.slice(0, 3).map((v, i) => v + dt * update.delta[i + 3])
      : residual;
    const speedChange = update?.delta.slice(3);
    applyCorrection(
      applied,
      closing.navPosition.map((x, i) => x + shift[i]),
      speedChange && closing.navVelocity.map((v, i) => v + speedChange[i]),
      update && propagateInertialCovariance(update.covariance, dt),
      true,
    );
    fixes.at(-1).receiver = {
      observed,
      position: update?.delta.slice(0, 3) ?? residual,
      velocity: speedChange,
      covariance: update?.covariance ?? null,
    };
    return {
      method: update ? "position_velocity_update" : "direct_position_fix",
      position_change_m: Math.hypot(...shift),
      velocity_change_enu_m_s: speedChange ?? null,
    };
  }
  function navigationUncertaintyAt(t) {
    if (!Number.isFinite(t) || t < 0 || t > ref.duration)
      throw RangeError("飞控时刻超出航程");
    const p = covarianceAt(t);
    if (!p) return null;
    const position = p.slice(0, 3).map((row) => row.slice(0, 3));
    return {
      ...positionEllipsoid(position),
      covariance_enu_m2: position,
      state_covariance: p,
    };
  }
  const stateAt = (t, leftLimit = false) => {
    if (!Number.isFinite(t) || t < 0 || t > ref.duration)
      throw RangeError("时刻超出动力学航程");
    const n = Math.floor(t / step);
    while (cache.length <= n) {
      const i = cache.length - 1;
      cache.push(advanceWithFixes(cache[i], i * step, (i + 1) * step));
    }
    const h = t - n * step;
    let state = h > 1e-12 ? advanceWithFixes(cache[n], n * step, t) : cache[n];
    if (leftLimit) {
      const fix = fixes.find((f) => f.t === t);
      if (fix)
        state = {
          ...state,
          navPosition: fix.priorPosition,
          navVelocity: fix.priorVelocity,
        };
    }
    const { acceleration, alpha, thrust, eastForce } = loads(
      ref,
      t,
      state,
      body,
    );
    const [forward, right, down] = state.basis,
      deg = 180 / Math.PI;
    const desired = sample(ref, t);
    return {
      ...state,
      t,
      acceleration,
      alpha,
      rotorThrustN: thrust,
      eastForceN: eastForce,
      phase:
        t === ref.duration
          ? state.position[2] === 0
            ? "已着陆"
            : "航线指令结束"
          : desired.phase,
      sigma: desired.sigma,
      roll: deg * Math.atan2(-right[2], -down[2]),
      pitch: deg * Math.asin(Math.min(1, Math.max(-1, forward[2]))),
      yaw: (360 + deg * Math.atan2(forward[0], forward[1])) % 360,
    };
  };
  return {
    ...ref,
    airframe: body,
    stateAt,
    get correctionTimes() {
      return fixes.map((fix) => fix.t);
    },
    correct: (t, position) => applyCorrection(t, position, null, null),
    correctReceiver,
    navigationUncertaintyAt,
    fresh: () => dynamicMission(ref, p, step),
  };
}
