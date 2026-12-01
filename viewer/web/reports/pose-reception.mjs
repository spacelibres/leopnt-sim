import { cross, dot } from "./flight-model.mjs";
import { validMountAxes, validArrivalHorizon } from "./antenna-fem.mjs";
import { minimumCurvatureRadiusM, flightHorizon } from "./geoid.mjs";

const C = 299792458;
const DEG = Math.PI / 180;
const validAngle = (a) => Number.isFinite(a) && a >= 0 && a <= 180;

const vector = (v) =>
  Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
export const validPositionSigma = (v) => vector(v) && v.every((s) => s >= 0);
const validInventory = (states) =>
  Array.isArray(states) &&
  states.every((s) => typeof s?.name === "string" && s.name.trim().length) &&
  new Set(states.map((s) => s.name)).size === states.length;

function boundsResult(missing, angle, scope, reason) {
  return {
    diagnostic: true,
    status: missing.length ? "unavailable" : "available",
    provenance: missing.length ? "unavailable" : "derived",
    time_scope: scope,
    missing_inputs: missing,
    unassessed_sources: missing.length ? null : [],
    reason: missing.length ? "缺少" + missing.join("、") : reason,
    minimum_count: null,
    maximum_count: null,
    attitude_limit_rad: missing.length ? null : angle * DEG,
    channels: new Map(),
  };
}

// Each unassessed enabled source can contribute zero or one to any upper
// bound. It supplies no attitude or displacement constraint on the others.
function includeUnassessed(result, sources, hasEvidence) {
  if (!sources.length) return result;
  result.unassessed_sources = sources;
  result.missing_inputs = sources.map(
    ({ name, reason }) => name + " " + reason,
  );
  result.reason += " 未评估的来源及缺项为 " + result.missing_inputs.join("、");
  if (!hasEvidence) {
    result.status = "unavailable";
    result.provenance = "unavailable";
    result.minimum_count = null;
    result.maximum_count = null;
    result.attitude_limit_rad = null;
    if ("shared_enu_bias_bounds" in result) {
      result.shared_enu_bias_bounds = null;
      result.shared_enu_pose_bounds = null;
    }
    return result;
  }
  for (const bounds of [
    result,
    result.shared_enu_bias_bounds,
    result.shared_enu_pose_bounds,
  ]) {
    if (bounds) bounds.maximum_count += sources.length;
  }
  return result;
}

// Counts at the actual simulated pose, before generating ADC samples. Every
// count uses the same declared and enabled transmitter inventory.
export function nominalReception(states, aperture, disabled) {
  const active = validInventory(states)
    ? states.filter((s) => !disabled?.has(s.name))
    : null;
  const result = {
    diagnostic: true,
    enabled_count: active?.length ?? null,
    above_horizon_count: null,
    front_count: null,
    threshold_count: null,
    count_bounds: { above_horizon: null, front: null, threshold: null },
    channels: new Map(),
    unassessed_sources: active ? [] : null,
    reason: null,
  };
  if (!active) {
    result.reason = "缺少可区分的 Code 5 播发源清单";
    return result;
  }
  for (const { name, position } of active) {
    const link = aperture?.links?.get(name)?.pssReception;
    const above = validArrivalHorizon(link) ? link.aboveHorizon : null;
    const front =
      above === true
        ? typeof link.front === "boolean"
          ? link.front
          : null
        : above;
    let threshold = front;
    if (front === true) {
      if (link.amplitude === 0) threshold = false;
      else if (
        Number.isFinite(aperture.thresholdDb) &&
        Number.isFinite(link.amplitude) &&
        link.amplitude > 0
      )
        threshold = 20 * Math.log10(link.amplitude) >= aperture.thresholdDb;
      else threshold = null;
    }
    if (threshold === null) {
      const reason =
        position === null && !link
          ? "缺少到达时刻光路所需的 OCM 发射星位"
          : above === null
            ? "缺少到达时刻的光路、当地地平面或天线姿态"
            : front === null
              ? "缺少同刻端口朝向"
              : "缺少天线响应或接收门限";
      result.unassessed_sources.push({ name, reason });
    }
    result.channels.set(name, { above_horizon: above, front, threshold });
  }
  const assessments = [...result.channels.values()];
  for (const stage of Object.keys(result.count_bounds)) {
    const passed = assessments.filter((s) => s[stage] === true).length;
    const unknown = assessments.filter((s) => s[stage] === null).length;
    if (!unknown) result[stage + "_count"] = passed;
    if (!unknown || unknown < active.length) {
      result.count_bounds[stage] = {
        minimum_count: passed,
        maximum_count: passed + unknown,
      };
    }
  }
  if (result.unassessed_sources.length) {
    result.reason = result.unassessed_sources
      .map(({ name, reason }) => name + " " + reason)
      .join("；");
  }
  return result;
}

// One simultaneous pose for all satellites. Separate necessary and sufficient
// tests enclose the count over the entire set without assuming independent hits.
export function poseReception(
  states,
  truth,
  mount,
  model,
  angleDeg,
  disabled,
  requireMounted = false,
  frame,
) {
  const missing = [];
  const horizon = flightHorizon(
    frame,
    mount ? mount.position : truth?.position,
  );
  const upENU = horizon && frame.vectorToENU?.(horizon.axes[2]);
  if (!vector(upENU)) missing.push("接收点的 WGS84 当地地平面");
  if (requireMounted && (!mount || !model))
    missing.push("机载有限元天线与相位中心");
  if (
    !vector(truth?.position) ||
    !vector(truth?.basis?.[2]) ||
    !!mount !== !!model ||
    (mount &&
      (!vector(mount.leverENU) ||
        !vector(mount.position) ||
        !validMountAxes(mount.axes)))
  )
    missing.push("同刻机体与天线姿态");
  if (!validAngle(angleDeg)) missing.push("天线姿态转角上限（0–180°）");
  if (!validPositionSigma(truth?.sigma)) missing.push("该历元的位置 1σ 椭球");
  if (!validInventory(states) || !states.length)
    missing.push(
      states == null ? "已声明的 Code 5 播发源清单" : "同刻可区分的 OCM 星位",
    );
  const result = boundsResult(
    missing,
    angleDeg,
    "common_epoch",
    "同一机体姿态作用于所有启用播发源。给定位置椭球和转角范围内，显示量化前门限通过数的保守界。",
  );
  if (missing.length) return result;
  const active = states.filter((s) => !disabled?.has(s.name));
  const unassessed = active
    .filter((s) => !vector(s.position))
    .map(({ name }) => ({ name, reason: "缺少同刻 OCM 星位" }));
  const inputs = active
    .filter((s) => vector(s.position))
    .map((s) => ({
      ...s,
      centre: mount?.position ?? truth.position,
      axes: mount?.axes,
      normal: mount?.axes[2] ?? truth.basis[2].map((v) => -v),
      lever: mount?.leverENU,
      sigma: truth.sigma,
      sky: {
        upENU,
        heightM: horizon.heightM,
        elevation_rad: s.snapshotLook?.elevation_rad,
      },
    }));
  const bound = boundTogether(inputs, model, result.attitude_limit_rad);
  Object.assign(result, bound.sharedPosition);
  for (const { name } of states)
    result.channels.set(
      name,
      disabled?.has(name)
        ? "excluded"
        : (bound.channels.get(name) ?? "unavailable"),
    );
  return includeUnassessed(result, unassessed, inputs.length > 0);
}

// With no link budget this tests only the port's relative power threshold.
export function poseThresholdClassifier(model, budget = model?.params.budget) {
  const threshold = budget ? budget.sensitivityDbm : model?.params.thresholdDb;
  const level = (amplitude, range) => {
    const relativeDb = 20 * Math.log10(amplitude);
    if (!budget) return relativeDb;
    return (
      relativeDb +
      budget.eirpDbm +
      budget.boresightDbi -
      budget.additionalLossDb -
      20 * Math.log10((4 * Math.PI * range * model.params.frequencyHz) / C)
    );
  };
  return function classify(s, rotate, rotationError, translation = null) {
    const leverSweep = s.lever
      ? 2 * Math.hypot(...s.lever) * Math.sin(rotationError / 2)
      : 0;
    const radius =
      (translation ? Math.hypot(...translation.half) : Math.max(...s.sigma)) +
      leverSweep;
    const axes = rotate ? s.axes?.map(rotate) : s.axes;
    const centre =
      rotate && s.lever
        ? rotate(s.lever).map((v, i) => s.centre[i] + (v - s.lever[i]))
        : s.centre;
    const los = s.position.map(
      (v, i) => v - centre[i] - (translation ? translation.mid[i] : 0),
    );
    const range = Math.hypot(...los);
    if (!s.sky) return "unresolved";
    const { upENU, heightM, elevation_rad } = s.sky;
    const offset = Math.hypot(
      ...centre.map((v, i) => v - s.centre[i] + (translation?.mid[i] ?? 0)),
    );
    const height =
      offset === 0 && Number.isFinite(elevation_rad)
        ? range * Math.sin(elevation_rad)
        : dot(upENU, los);
    const projected = upENU.map(
      (u, i) => u * (translation ? translation.half[i] : s.sigma[i]),
    );
    let margin =
      leverSweep +
      (translation
        ? projected.reduce((sum, v) => sum + Math.abs(v), 0)
        : Math.hypot(...projected));
    // Along any straight displacement the change in ellipsoid-normal
    // angle is bounded by path length / minimum local curvature radius.
    const displacement = offset + radius;
    const curvature = minimumCurvatureRadiusM + heightM - displacement;
    const tilt =
      curvature > 0 ? Math.min(Math.PI, displacement / curvature) : Math.PI;
    margin += (range + radius) * 2 * Math.sin(tilt / 2);
    if (height + margin <= 0) return "excluded";
    if (range <= radius) return "unresolved";
    const direction = los.map((v) => v / range);
    const local = axes?.map((axis) => dot(axis, direction));
    const front = local
      ? local[2]
      : dot(rotate ? rotate(s.normal) : s.normal, direction);
    // The sightline cone subtended by the enclosing position sphere is
    // asin(radius/range). Body rotation also acts on the antenna coordinate axes.
    const spread = Math.min(Math.PI, rotationError + Math.asin(radius / range));
    const chord = 2 * Math.sin(spread / 2);
    const frontElevation = Math.asin(Math.max(-1, Math.min(1, front)));
    if (frontElevation + spread <= 0) return "excluded";
    const clear = height > margin && frontElevation > spread;
    if (!model) return clear ? "passes" : "unresolved";
    if (radius === 0 && rotationError === 0) {
      const nominal = Math.sqrt(model.port.relativePower(local));
      if (level(nominal, range) < threshold) return "excluded";
      return clear ? "passes" : "unresolved";
    }
    const [lo, hi] = model.port.frontAmplitudeBounds(local, chord);
    if (level(hi, range - radius) < threshold) return "excluded";
    if (clear && level(lo, range + radius) >= threshold) return "passes";
    return "unresolved";
  };
}

// Refine a conservative count over ONE rotation shared by all unresolved rays.
// Fewer subdivisions widen the numerical enclosure without sampling a pose.
export function sharedRotationBounds(
  uncertain,
  lower,
  angle,
  classify,
  subdivisions,
) {
  // Every admissible attitude has a rotation vector in the ball |w| <= angle.
  // Along a straight segment in rotation-vector space, the angular velocity
  // of exp(w) is an average of rotated copies of the segment tangent; its
  // norm cannot exceed the tangent norm. A cell's half-diagonal therefore
  // bounds the rotation error for every satellite, about the SAME attitude.
  function boundCell(mid, half, depth, remaining, passed) {
    const magnitude = Math.hypot(...mid);
    const axis = magnitude ? mid.map((x) => x / magnitude) : [0, 0, 0];
    const sin = Math.sin(magnitude),
      cosc = 2 * Math.sin(magnitude / 2) ** 2;
    const rotate = (v) => {
      const a = cross(axis, v),
        b = cross(axis, a);
      return v.map((x, i) => x + sin * a[i] + cosc * b[i]);
    };
    const spread = Math.min(Math.PI, Math.sqrt(3) * half + 64 * Number.EPSILON);
    const rest = [];
    for (const s of remaining) {
      const status = classify(s, rotate, spread);
      if (status === "passes") passed++;
      if (status === "unresolved") rest.push(s);
    }
    if (depth === 0 || !rest.length) return [passed, passed + rest.length];
    return splitRotationBox(mid, half / 2, depth - 1, rest, passed);
  }
  function splitRotationBox(parent, half, depth, remaining, passed) {
    let min = Infinity,
      max = -Infinity;
    for (const i of [-1, 1])
      for (const j of [-1, 1])
        for (const k of [-1, 1]) {
          const mid = [i, j, k].map((sign, n) => parent[n] + sign * half);
          if (
            Math.hypot(...mid.map((x) => Math.max(0, Math.abs(x) - half))) >
            angle + 64 * Number.EPSILON
          )
            continue;
          const [lo, hi] = boundCell(mid, half, depth, remaining, passed);
          min = Math.min(min, lo);
          max = Math.max(max, hi);
          if (min === passed && max === passed + remaining.length)
            return [min, max];
        }
    return min <= max ? [min, max] : [passed, passed + remaining.length];
  }
  return uncertain.length && angle > 0
    ? splitRotationBox([0, 0, 0], angle / 2, subdivisions - 1, uncertain, lower)
    : [lower, lower + uncertain.length];
}

// Bound the count for one rotation vector shared by these paths. Each path
// retains the nominal position, lever and antenna axes of its own event.
function boundTogether(sources, model, angle) {
  const result = {
    minimum_count: null,
    maximum_count: null,
    channels: new Map(),
  };
  const classify = poseThresholdClassifier(model);
  let lower = 0;
  const uncertain = [];
  for (const source of sources) {
    const state = classify(source, null, angle);
    result.channels.set(source.name, state);
    if (state === "passes") lower++;
    if (state === "unresolved") uncertain.push(source);
  }
  const [min, max] = sharedRotationBounds(uncertain, lower, angle, classify, 4);
  result.minimum_count = min;
  result.maximum_count = max;
  result.sharedPosition = sharedTranslationBounds(
    sources,
    uncertain,
    lower,
    min,
    max,
    (source, box) => classify(source, null, angle, box),
  );
  if (
    result.sharedPosition.minimum_count === lower + uncertain.length ||
    result.sharedPosition.maximum_count === lower
  ) {
    for (const s of uncertain)
      result.channels.set(
        s.name,
        result.sharedPosition.maximum_count === lower ? "excluded" : "passes",
      );
  }
  return result;
}

// A displacement is expressed in physical ENU metres. Across distinct events
// a constant bias must lie in the intersection of their own 1-sigma ellipsoids.
// The cell's circumsphere bounds translation. classify() adds the lever sweep
// and bounds the sightline and the port axes for every permitted rotation.
function sharedTranslationBounds(
  sources,
  uncertain,
  passed,
  rotationMin,
  rotationMax,
  classify,
) {
  const result = { minimum_count: rotationMin, maximum_count: rotationMax };
  if (rotationMin === rotationMax || !uncertain.length) return result;
  const half = [0, 1, 2].map((i) =>
    Math.min(...sources.map((s) => s.sigma[i])),
  );
  function visit(mid, half, remaining, known, depth) {
    const nearest = mid.map((x, i) => Math.max(0, Math.abs(x) - half[i]));
    if (
      sources.some(
        (s) =>
          Math.hypot(
            ...nearest.map((x, i) => (s.sigma[i] === 0 ? 0 : x / s.sigma[i])),
          ) >
          1 + 64 * Number.EPSILON,
      )
    )
      return null;
    const box = { mid, half },
      pending = [];
    for (const s of remaining) {
      const status = classify(s, box);
      if (status === "passes") known++;
      if (status === "unresolved") pending.push(s);
    }
    const possible = known + pending.length;
    if (!depth || !pending.length) return [known, possible];
    const axis = half.indexOf(Math.max(...half));
    const childHalf = [...half];
    childHalf[axis] /= 2;
    let lo = Infinity,
      hi = -Infinity;
    for (const sign of [-1, 1]) {
      const centre = [...mid];
      centre[axis] += sign * childHalf[axis];
      const interval = visit(centre, childHalf, pending, known, depth - 1);
      if (!interval) continue;
      lo = Math.min(lo, interval[0]);
      hi = Math.max(hi, interval[1]);
      if (lo === known && hi === possible) break;
    }
    return lo <= hi ? [lo, hi] : [known, possible];
  }
  // Limited refinement widens the enclosure. No sampled pose is substituted
  // for a bound. Intersect with the independent rotation-space enclosure.
  const [lo, hi] = visit(
    [0, 0, 0],
    half,
    uncertain,
    passed,
    half.some((h) => h > 0) ? 9 : 0,
  );
  result.minimum_count = Math.max(rotationMin, lo);
  result.maximum_count = Math.min(rotationMax, hi);
  return result;
}

// Position and attitude sensitivity at the modeled PSS events. Simultaneous
// rays share the same uncertainty domain. No cross-time attitude-error
// correlation or conditional lock probability is supplied by this experiment.
export function arrivalPoseReception(
  states,
  aperture,
  frame,
  model,
  angleDeg,
  disabled,
) {
  const missing = new Set(),
    unassessed = [],
    groups = new Map(),
    channels = new Map();
  if (!validInventory(states)) missing.add("可区分的 Code 5 播发源清单");
  if (!model || !aperture) missing.add("机载有限元天线与相位中心");
  if (typeof frame !== "function") missing.add("地固坐标至当地坐标的转换");
  if (!validAngle(angleDeg)) missing.add("天线姿态转角上限（0–180°）");
  const validInputs = !missing.size;
  for (const source of Array.isArray(states) ? states : []) {
    const name = source?.name;
    if (!name) continue;
    if (disabled?.has(name)) {
      channels.set(name, "excluded");
      continue;
    }
    channels.set(name, "unavailable");
    if (!validInputs) continue;
    const link = aperture.links?.get(name),
      path = link?.pssPath;
    if (
      !link?.pssMount ||
      path?.status !== "available" ||
      !Number.isFinite(path.transit_s) ||
      path.transit_s <= 0 ||
      !vector(path.emission_in_receive_frame_ecef_m)
    ) {
      unassessed.push({
        name,
        reason:
          !link && source.position === null
            ? "缺少到达时刻光路所需的 OCM 发射星位"
            : (path?.reason ?? "缺少到达时光路或天线姿态"),
      });
      continue;
    }
    const mount = link.pssMount;
    const sky = link.pssReception?.arrivalSky;
    if (
      !validArrivalHorizon(link.pssReception) ||
      !vector(sky?.upENU) ||
      !Number.isFinite(sky.heightM) ||
      !Number.isFinite(sky.elevation_rad)
    ) {
      unassessed.push({ name, reason: "缺少到达时 WGS84 当地地平面" });
      continue;
    }
    if (!vector(mount.position) || !validMountAxes(mount.axes)) {
      unassessed.push({ name, reason: "缺少到达时相位中心或天线三轴" });
      continue;
    }
    if (
      !vector(mount.leverENU) ||
      !validPositionSigma(mount.bodyPositionSigmaM)
    ) {
      unassessed.push({ name, reason: "缺少到达时杆臂或位置 1σ 椭球" });
      continue;
    }
    if (!groups.has(path.transit_s)) groups.set(path.transit_s, []);
    groups.get(path.transit_s).push({
      name,
      position: frame(path.emission_in_receive_frame_ecef_m),
      centre: mount.position,
      sky,
      axes: mount.axes,
      normal: mount.axes[2],
      lever: mount.leverENU,
      sigma: mount.bodyPositionSigmaM,
    });
  }
  let lower = 0,
    upper = 0;
  for (const sources of groups.values()) {
    const bound = boundTogether(sources, model, angleDeg * DEG);
    lower += bound.sharedPosition.minimum_count;
    upper += bound.sharedPosition.maximum_count;
    for (const [name, state] of bound.channels) channels.set(name, state);
  }
  const result = boundsResult(
    [...missing],
    angleDeg,
    "nominal_pss_arrivals",
    "按同步峰的名义到达时刻计算中心频率门限通过数。同刻各星共用一个机体位置和姿态。跨时刻的固定偏角、固定位移均为条件对照。",
  );
  result.channels = channels;
  result.shared_enu_bias_bounds = null;
  result.shared_enu_pose_bounds = null;
  if (!missing.size) {
    result.minimum_count = lower;
    result.maximum_count = upper;
    const shared =
      groups.size > 1 && lower !== upper
        ? boundTogether([...groups.values()].flat(), model, angleDeg * DEG)
        : result;
    result.shared_enu_bias_bounds = {
      minimum_count: Math.max(lower, shared.minimum_count),
      maximum_count: Math.min(upper, shared.maximum_count),
    };
    result.shared_enu_pose_bounds = {
      minimum_count: Math.max(
        lower,
        shared.sharedPosition?.minimum_count ?? lower,
      ),
      maximum_count: Math.min(
        upper,
        shared.sharedPosition?.maximum_count ?? upper,
      ),
    };
  }
  return includeUnassessed(result, unassessed, groups.size > 0);
}
