// Opt-in virtual hardware. SI throughout. No capture or OCM field supplies
// material properties, antenna dimensions, RF frequency or a detection margin.
import { cross, dot, sample, leverAxisMotion } from "./flight-model.mjs";
import { vacuumPath, arrivalRangeRate } from "./light-time.mjs";
import { localHorizon, flightHorizon } from "./geoid.mjs";

import { beamStep, calculateSimulationCore, fastAntennaLoad } from "./navigation-core.mjs";

const C = 299792458;
const vector3 = (v) =>
  Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);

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
  if (p.frequencyHz < 10.7e9 || p.frequencyHz > 12.7e9)
    throw RangeError("试验频率必须在 10.7–12.7 GHz 内");
  if (p.widthM <= p.heightM) throw RangeError("TE₁₀ 算例要求波导宽边大于窄边");
  for (const n of [beamElements, portElements]) {
    if (!Number.isInteger(n) || n < 2 || n > 128)
      throw RangeError("不支持的有限元网格");
  }
  const design = calculateSimulationCore("mount_model", {
    span: p.spanM, rigidity: p.rigidityNm2, mass: p.tipMassKg,
    width: p.widthM, height: p.heightM, frequency: p.frequencyHz,
    angles: p.mountYawPitchRollDeg, beam_elements: beamElements, port_elements: portElements,
  });
  const port = design.port;
  return {
    params: { ...p },
    mountAxes: design.mountAxes,
    diagnostic: true,
    carrier_source: "user_supplied",
    physical_carrier_hz: null,
    beam: design.beam,
    port: {
      ...port,
      relativePower: direction => calculateSimulationCore("antenna_power", {
        port, direction, frequency: p.frequencyHz,
      }),
      frontAmplitudeBounds: (direction, chord) =>
        calculateSimulationCore("antenna_bounds", {
          port, direction: direction.slice(0, 2), chord, frequency: p.frequencyHz,
        }),
    },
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
  const [spin, rotation, base, normalLeverSpeed] = fastAntennaLoad([
    ...state.basis[2], ...state.acceleration, m.gravity, p.spanM, p.mountHeightM,
    ...motion.forwardRate, ...motion.downRate, motion.forwardAccelerationDown,
  ]);
  return { motion, spin, rotation, base, normalLeverSpeed };
}

// Same attachment and alignment with zero beam displacement and slope.
export function rigidSupport(state, model) {
  const p = model?.params;
  if (!vector3(state?.position) || !validMountAxes(state.basis) ||
      !validMountAxes(model?.mountAxes) || !Number.isFinite(p?.spanM) ||
      p.spanM <= 0 || !Number.isFinite(p.mountHeightM) || p.mountHeightM <= 0) return null;
  const {position, axes} = calculateSimulationCore("mount_pose", {input: {
    position: state.position, basis: state.basis, mount_axes: model.mountAxes,
    height: p.mountHeightM, span: p.spanM, nodes: [], bend: 0, bend_rate: 0,
  }});
  return {position, axes};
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
        const result = beamStep(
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
    const state = sample(m, time);
    const force = load(m, state, p);
    const pose = calculateSimulationCore("mount_pose", {input: {
      position: state.position, basis: state.basis, mount_axes: model.mountAxes,
      height: p.mountHeightM, span: p.spanM, nodes, bend, bend_rate: bendRate,
      velocity: vector3(state.velocity) ? state.velocity : null, motion: force.motion,
    }});
    const corner =
      !m.stateAt && (time === m.turnStart || time === m.turnStart + m.turn);
    const impulse = corner
      ? p.tipMassKg *
        (load(m, state, p, true).normalLeverSpeed - force.normalLeverSpeed)
      : null;
    return {
      ...pose,
      bodyPositionSigmaM: state.sigma ?? null,
      normalLoadN: impulse ? null : p.tipMassKg * (force.base + force.spin * bend),
      rotationalLoadN: impulse ? null : p.tipMassKg * (force.rotation + force.spin * bend),
      normalImpulseNs: impulse,
      loadReason: impulse
        ? "指定航线的角速度在此刻不连续，瞬时作用以冲量表示"
        : null,
    };
  };
}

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

function apertureLink(xyz, toENU, mount, model, sky, rate = null, relative = null) {
  const link = calculateSimulationCore("aperture_link", {input: {
    satellite: toENU(xyz),
    receiver: mount.position,
    axes: mount.axes,
    port: model.port,
    frequency: model.params.frequencyHz,
    above: sky ? sky.elevation_rad > 0 : null,
    relative_velocity: relative,
    range_rate: rate,
    budget: model.params.budget ?? null,
  }});
  return {
    ...link,
    horizonReason: link.aboveHorizon === null
      ? "缺少接收点的 WGS84 地平面或有效视线" : null,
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
    const relative = vector3(v) && vector3(mount.velocity) && toENU.vectorToENU
      ? toENU.vectorToENU(v).map((n, i) => n - mount.velocity[i])
      : null;
    const sky = horizon?.lookAt(xyz) ?? null;
    links.set(name, apertureLink(xyz, toENU, mount, model, sky, null, relative));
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
        sky,
        rate,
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
export function portHarmonics(aperture, link, grid, useHfss = false) {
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
  const result = calculateSimulationCore("harmonics", {
    port: mode, direction: local, range_rate: link.rangeRateMps,
    frequency: aperture.frequencyHz, grid, use_hfss: useHfss,
  });
  return { ...result, provenance: "derived", diagnostic: true };
}
