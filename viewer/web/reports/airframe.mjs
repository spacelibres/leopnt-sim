// An opt-in free-flight model in local ENU. Body axes are forward, right, down.
// The central rigid cube, four uniform arm elements and four point motors are
// explicit virtual bodies. The ideal inertial navigator accepts independent airborne position fixes.
import { sample } from "./flight-model.mjs";
import { calculateSimulationCore, fastAirframeLoads, fastAirframeStep } from "./navigation-core.mjs";
import {
  initialInertialCovariance,
  propagateInertialCovariance,
  receiverCorrection,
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
  const body = calculateSimulationCore("assemble_airframe", { params: p });
  return { ...body, params: { ...p } };
}

export function dynamicMission(ref, p, step = 0.025) {
  const body = assembleAirframe(p);
  const controls = [p.hubKg, p.hubSideM, p.armKg, p.armM, p.motorKg, p.maxThrustN,
    p.yawMomentM, p.positionRate, p.attitudeRate, p.gustStartS, p.gustDurationS, p.gustPeakN];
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
  function commandAt(t) {
    const { position, velocity, acceleration, yaw } = sample(ref, t);
    return { position, velocity, acceleration, yaw };
  }
  function integrationStep(time, end) {
    const duration = end - time;
    return { time, duration, command: commandAt(time), midpoint: commandAt(time + duration / 2) };
  }
  function integrateSteps(state, steps) {
    return calculateSimulationCore("airframe_steps", {
      body, gravity: ref.gravity, state, steps,
    });
  }
  function argumentsAt(state, time, duration, command) {
    return [...controls, ref.gravity, time, duration, ...state.position, ...state.velocity,
      ...state.navPosition, ...state.navVelocity, ...state.basis.flat(), ...state.omega,
      ...command.position, ...command.velocity, ...command.acceleration, command.yaw];
  }
  function integrate(state, start, end) {
    const step = integrationStep(start, end);
    const mid = step.midpoint;
    const result = fastAirframeStep([
      ...argumentsAt(state, start, step.duration, step.command),
      ...mid.position, ...mid.velocity, ...mid.acceleration, mid.yaw,
    ]);
    if (!result) return integrateSteps(state, [step])[0];
    return {
      position: result.slice(0, 3), velocity: result.slice(3, 6),
      navPosition: result.slice(6, 9), navVelocity: result.slice(9, 12),
      basis: [result.slice(12, 15), result.slice(15, 18), result.slice(18, 21)],
      omega: result.slice(21, 24),
    };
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
      if (fix.t > time) state = integrate(state, time, fix.t);
      state = {
        ...state,
        navPosition: fix.position.slice(),
        navVelocity: fix.velocity.slice(),
      };
      time = fix.t;
    }
    return end > time ? integrate(state, time, end) : state;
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
    const before = stateAt(observed), closing = stateAt(applied);
    const recent = fixes.filter(fix => fix.t > observed);
    if (recent.some(fix => !fix.receiver))
      throw RangeError("接收时刻跨越未知误差模型的飞控更新");
    const corrected = receiverCorrection({
      observed_s: observed,
      applied_s: applied,
      measurement,
      prior_position: before.navPosition,
      closing_position: closing.navPosition,
      closing_velocity: closing.navVelocity,
      prior_covariance: previous?.receiver
        ? propagateInertialCovariance(
            previous.receiver.covariance,
            observed - previous.receiver.observed,
          )
        : covarianceAt(observed),
      measurement_covariance: noise,
      recent_updates: recent.map(({ receiver }) => ({
        observed_s: receiver.observed,
        position: receiver.position,
        velocity: receiver.velocity,
      })),
    });
    if (!corrected) throw RangeError("定位修正超出可表示的飞控状态范围");
    applyCorrection(
      applied,
      corrected.delivered_position,
      corrected.delivered_velocity,
      corrected.delivered_covariance,
      true,
    );
    fixes.at(-1).receiver = {
      observed,
      position: corrected.observed_delta,
      velocity: corrected.velocity_delta,
      covariance: corrected.observed_covariance,
    };
    return {
      method: corrected.velocity_delta ? "position_velocity_update" : "direct_position_fix",
      position_change_m: corrected.position_change_m,
      velocity_change_enu_m_s: corrected.velocity_delta,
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
      const first = cache.length - 1;
      const update = fixes.find(fix => fix.t > first * step)?.t ?? Infinity;
      const batch = [];
      for (let i = first; i < Math.min(n, first + 256) && (i + 1) * step < update; i++)
        batch.push(integrationStep(i * step, (i + 1) * step));
      if (batch.length > 1)
        cache.push(...integrateSteps(cache[first], batch));
      else if (batch.length)
        cache.push(integrate(cache[first], first * step, (first + 1) * step));
      else
        cache.push(advanceWithFixes(cache[first], first * step, (first + 1) * step));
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
    const desired = sample(ref, t);
    const result = fastAirframeLoads(argumentsAt(state, t, 0, desired));
    const loads = result ? {
      acceleration: result.slice(0, 3), alpha: result.slice(3, 6),
      rotorThrustN: result.slice(6, 10), eastForceN: result[10],
      roll: result[11], pitch: result[12], yaw: result[13],
    } : calculateSimulationCore("airframe_loads", {
      body, gravity: ref.gravity, time: t, state, command: desired,
    });
    return {
      ...state,
      ...loads,
      t,
      phase:
        t === ref.duration
          ? state.position[2] === 0
            ? "已着陆"
            : "航线指令结束"
          : desired.phase,
      sigma: desired.sigma,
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
