// Independent epoch solver. The inputs are simultaneous corrected pseudoranges,
// their known one-sigma errors, and transmitter positions in one Cartesian frame.
import {
  inReceiveFrame,
  rotatingEarth,
  stationaryRange,
} from "./light-time.mjs";
import { geodetic, localHorizon, flightHorizon } from "./geoid.mjs";
import { validH3Packet } from "./code5-h3.mjs";
import { canonicalUtc, sameUtc } from "./ocm-clock.mjs";
import { dot } from "./flight-model.mjs";

const eye = (n) =>
  Array.from({ length: n }, (_, i) =>
    Array.from({ length: n }, (_, j) => Number(i === j)),
  );
const dist = (a, b) => Math.hypot(...a.map((x, i) => x - b[i]));
// One-sided Jacobi SVD. Orthogonalize columns of A directly, avoiding AᵀA
// for the rank decision and for the least-squares update.
function decompose(rows, n) {
  const b = rows.map((r) => r.slice()),
    v = eye(n);
  for (let iter = 0; iter < 48; iter++) {
    let changed = false;
    for (let p = 0; p < n; p++)
      for (let q = p + 1; q < n; q++) {
        let aa = 0,
          bb = 0,
          ab = 0;
        for (const r of b) {
          aa += r[p] ** 2;
          bb += r[q] ** 2;
          ab += r[p] * r[q];
        }
        if (Math.abs(ab) <= Number.EPSILON * 8 * Math.sqrt(aa * bb)) continue;
        const z = (bb - aa) / (2 * ab),
          t = (z < 0 ? -1 : 1) / (Math.abs(z) + Math.hypot(1, z));
        const c = 1 / Math.hypot(1, t),
          s = t * c;
        for (const set of [b, v])
          for (const r of set) {
            const x = r[p],
              y = r[q];
            r[p] = c * x - s * y;
            r[q] = s * x + c * y;
          }
        changed = true;
      }
    if (!changed) break;
  }
  const sv = Array.from({ length: n }, (_, i) =>
    Math.hypot(...b.map((r) => r[i])),
  );
  const max = Math.max(...sv),
    significant = sv.filter(
      (s) => s > max * Math.max(rows.length, n) * Number.EPSILON * 16,
    );
  return {
    b,
    v,
    sv,
    rank: significant.length,
    observableCondition: significant.length
      ? max / Math.min(...significant)
      : null,
    resolved: sv.map((s) => significant.includes(s)),
    condition: significant.length === n ? max / Math.min(...sv) : null,
  };
}

// The caller supplies a symmetric PSD marginal of its propagated covariance.
export function positionEllipsoid(covariance) {
  const scale = Math.max(...covariance.flat().map(Math.abs));
  if (scale === 0) return { axes: [0, 0, 0], principal_directions_enu: eye(3) };
  const { v, sv } = decompose(
    covariance.map((row) => row.map((x) => x / scale)),
    3,
  );
  const order = [0, 1, 2].sort((a, b) => sv[b] - sv[a]);
  return {
    axes: order.map((i) => Math.sqrt(sv[i]) * Math.sqrt(scale)),
    principal_directions_enu: order.map((i) => v.map((row) => row[i])),
  };
}

// Project the square root of the marginal position covariance. The horizontal
// marginal retains the East/North correlation even for a tilted 3D ellipsoid.
function projectAtFix(
  position,
  observations,
  positionFactor,
  weightedColumns,
  singularValues,
) {
  const horizon = localHorizon(position);
  if (!horizon) return null;
  const [east, north, up] = horizon.axes;
  // A = U S Vᵀ for the whitened range design. Each column of V S⁻¹ Uᵀ
  // responds to one +1σ range perturbation, with the clock estimated jointly.
  const localFactor = positionFactor.map((row) =>
    horizon.axes.map((axis) => dot(row, axis)),
  );
  const components = weightedColumns.map((row) =>
    horizon.axes.map((_, j) =>
      row.reduce(
        (sum, value, k) =>
          sum + (value / singularValues[k]) * localFactor[k][j],
        0,
      ),
    ),
  );
  const largest = components.reduce(
    (max, [e, n]) => Math.max(max, Math.abs(e), Math.abs(n)),
    0,
  );
  if (!(largest > 0 && Number.isFinite(largest))) return null;
  const horizontal = components.map(([e, n]) => [e / largest, n / largest]);
  const { sv, v } = decompose(horizontal, 2);
  const order = sv[0] >= sv[1] ? [0, 1] : [1, 0];
  const semiaxes = order.map((i) => sv[i] * largest);
  const vertical = Math.hypot(...components.map((row) => row[2]));
  if (![...semiaxes, vertical].every((s) => Number.isFinite(s) && s > 0))
    return null;
  return {
    provenance: "derived",
    horizontal_semiaxes_m: semiaxes,
    ellipsoidal_height_sigma_m: vertical,
    range_responses: components.map(([e, n, u], i) => ({
      name: observations[i].name,
      horizontal_m: Math.hypot(e, n),
      ellipsoidal_height_m: u,
      displacement_ecef_m: east.map((v, j) => e * v + n * north[j] + u * up[j]),
    })),
    // Each row is a whole ECEF vector, in metres, for the metric 3D overlay.
    basis_vectors_ecef_m: [
      ...order.map((k, j) =>
        east.map((e, i) => (v[0][k] * e + v[1][k] * north[i]) * semiaxes[j]),
      ),
      up.map((component) => component * vertical),
    ],
  };
}

// Geometric containment of a reference point in the solved position ellipsoid.
// The reference is supplied only after the caller has matched its epoch and frame.
export function compareNavigationEllipsoid(solution, reference) {
  const unavailable = (reason) => ({
    status: "unavailable",
    provenance: "unavailable",
    normalized_distance: null,
    radial_boundary_m: null,
    inside_or_on: null,
    reason,
  });
  const vector = (v) =>
    Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
  const fix = solution?.position_ecef_m;
  if (solution?.status !== "available" || solution.rank !== 4 || !vector(fix))
    return unavailable("缺少唯一的满秩三维导航解");
  if (!vector(reference))
    return unavailable("缺少与解同刻、同坐标系的天线参考位置");
  const { axes, principal_directions_ecef: directions } =
    solution.uncertainty ?? {};
  if (
    !vector(axes) ||
    axes.some((a) => a <= 0) ||
    !Array.isArray(directions) ||
    directions.length !== 3 ||
    !directions.every(vector) ||
    !directions.every((a, i) =>
      directions.every(
        (b, j) => Math.abs(dot(a, b) - Number(i === j)) <= 64 * Number.EPSILON,
      ),
    )
  )
    return unavailable("缺少完整的导航 1σ 主半轴和地固正交方向");
  const delta = reference.map((n, i) => n - fix[i]);
  const distance = Math.hypot(...delta);
  const normalized = Math.hypot(
    ...directions.map((axis, i) => dot(delta, axis) / axes[i]),
  );
  const radius = distance > 0 ? distance / normalized : null;
  if (
    !Number.isFinite(normalized) ||
    (distance > 0 && !(Number.isFinite(radius) && radius > 0))
  )
    return unavailable("沿参考方向的椭球距离超出可表示范围");
  return {
    status: "available",
    provenance: "derived",
    normalized_distance: normalized,
    radial_boundary_m: radius,
    inside_or_on: normalized <= 1,
    reason: distance === 0 ? "两点重合，未定义参考方向" : null,
  };
}

function leastSquaresStep({ b, v, sv, resolved }, residual) {
  const projected = sv.map((s, j) =>
    resolved[j]
      ? b.reduce((sum, r, i) => sum + r[j] * residual[i], 0) / (s * s)
      : 0,
  );
  return v.map((row) => dot(row, projected));
}

// Subtract the first squared-range equation from the others. With y relative
// to satellite 0 and q its geometric range, d·y + deltaP*q = (d²-deltaP²)/2.
// These are starting points for the weighted unsquared observations only.
function rangeStarts(observations, key) {
  const first = observations[0],
    sat = first[key];
  const rows = [],
    rhs = [];
  for (const o of observations.slice(1)) {
    const d = o[key].map((v, i) => v - sat[i]);
    const delta = o.pseudorange_m - first.pseudorange_m;
    rows.push([...d, delta]);
    rhs.push((dot(d, d) - delta * delta) / 2);
  }
  const svd = decompose(rows, 4);
  if (svd.rank < 3) return null;
  const base = leastSquaresStep(svd, rhs);
  let candidates = [base];
  if (svd.rank === 3) {
    const k = svd.resolved.indexOf(false),
      v = svd.v.map((row) => row[k]);
    const lorentz = (p, q) => dot(p.slice(0, 3), q.slice(0, 3)) - p[3] * q[3];
    const a = lorentz(v, v),
      b = 2 * lorentz(base, v),
      c = lorentz(base, base);
    const discriminant = b * b - 4 * a * c;
    if (discriminant < 0) return [];
    let roots;
    if (Math.abs(a) < 64 * Number.EPSILON) return null;
    else if (discriminant === 0) roots = [-b / (2 * a)];
    else {
      const numerator = -0.5 * (b + (b < 0 ? -1 : 1) * Math.sqrt(discriminant));
      roots = [numerator / a, c / numerator];
    }
    candidates = roots.map((t) => base.map((x, i) => x + t * v[i]));
  }
  return candidates
    .filter(
      (p) =>
        p.every(Number.isFinite) &&
        observations.every(
          (o) => p[3] + (o.pseudorange_m - first.pseudorange_m) > 0,
        ),
    )
    .map((p) => [...sat.map((v, i) => v + p[i]), first.pseudorange_m - p[3]]);
}

// Receiver-file ticks are unsigned 64-bit integers. The JSON bridge preserves
// large integers as decimal strings. Equality is exact throughout a latch.
function latchKey(tick) {
  if (Number.isSafeInteger(tick) && tick >= 0) return String(tick);
  if (
    typeof tick === "string" &&
    /^(0|[1-9][0-9]{0,19})$/.test(tick) &&
    BigInt(tick) <= 0xffffffffffffffffn
  )
    return tick;
  return null;
}

// Evaluate the signed residuals at the accepted linearization. The limit,
// when present, belongs to the receiving hardware latch and its actual redundancy.
function assessRangeFit(observations, normalized, rank, limit) {
  const residuals = observations.map((o, i) => ({
    name: o.name,
    channel_id: o.channel_id ?? null,
    residual_m: normalized[i] * o.sigma_m,
    sigma_m: o.sigma_m,
  }));
  const q = normalized.reduce((sum, r) => sum + r * r, 0);
  if (
    !Number.isFinite(q) ||
    !residuals.every((r) => Number.isFinite(r.residual_m))
  )
    return null;
  const dof = observations.length - rank;
  const fit = {
    provenance: "derived",
    degrees_of_freedom: dof,
    weighted_sum_squares: q,
    residuals,
    limit_status: dof ? "not_supplied" : "not_testable",
    range_fit_limit: limit ?? null,
  };
  if (limit == null) return fit;
  if (
    latchKey(limit.tick) === null ||
    latchKey(limit.tick) !== latchKey(observations[0].latch_tick) ||
    !["measured", "derived"].includes(limit.provenance) ||
    typeof limit.source !== "string" ||
    !limit.source.trim() ||
    !Number.isSafeInteger(limit.degrees_of_freedom) ||
    limit.degrees_of_freedom <= 0 ||
    !Number.isFinite(limit.max_weighted_sum_squares) ||
    limit.max_weighted_sum_squares < 0
  ) {
    fit.limit_status = "invalid";
  } else if (!dof) {
    fit.limit_status = "not_testable";
  } else if (limit.degrees_of_freedom !== dof) {
    fit.limit_status = "invalid";
  } else {
    fit.limit_status =
      q <= limit.max_weighted_sum_squares ? "passed" : "exceeded";
  }
  return fit;
}

// The native receiver resolves a signed height difference against a surveyed
// reference at the hardware latch. All consumers use the same resulting bounds.
export function heightAtLatch(snapshot) {
  const height = snapshot?.height_constraint;
  if (!height?.relative_height) return height ?? null;
  const check = snapshot.height_reference_check;
  const rangesMatch = snapshot.ranging?.observations?.every(
    (o) => o.phase_centre_id === height.relative_height.phase_centre_id,
  );
  if (check?.status === "available" && rangesMatch)
    return {
      ...height,
      bounds_m: check.absolute_bounds_m,
      reference_bounds_m: check.reference.bounds_m,
    };
  const missing =
    check?.status === "available"
      ? "height_requires_ranges_at_same_phase_centre"
      : (check?.reason ?? "missing_height_reference_check");
  const reasons = {
    conflicting_absolute_and_relative_height:
      "同一高度观测同时给出了绝对界和相对界",
    relative_height_requires_same_receiver_latch:
      "高度差与本次接收的硬件锁存时刻未配对",
    relative_height_phase_centre_mismatch: "高度差与伪距的天线相位中心未配对",
    height_requires_ranges_at_same_phase_centre:
      "缺少伪距已归算到高度观测所用天线相位中心的记录",
    missing_or_ambiguous_height_reference: "高度差没有唯一对应的参考点",
    height_reference_datum_mismatch:
      "参考高程与高度差的垂直基准不一致或无法识别",
    missing_height_measurement_source: "缺少参考高程或高度差的独立来源",
    invalid_reference_height_interval: "缺少有效的参考高程上下界",
    invalid_relative_height_interval: "缺少有效的天线高度差上下界",
    height_interval_overflow: "归算高程超出数值范围",
  };
  return {
    ...height,
    bounds_m: null,
    missing_input: missing,
    reason: reasons[missing] ?? "缺少参考高程配对结果",
  };
}

function* solveCartesian(
  utc,
  observations,
  coordinateKey,
  heightConstraint,
  searchCenter,
  rangeFitLimit,
) {
  const out = {
    status: "underdetermined",
    diagnostic: true,
    rank: 0,
    identifiable_2d: false,
    condition_number: null,
    observable_condition_number: null,
    position_m: null,
    clock_bias_m: null,
    uncertainty: {
      axes: [],
      directions: [],
      covariance_m2: null,
    },
    missing_inputs: [],
    reason: "",
    provenance: "unavailable",
    used: [],
    fit: null,
  };
  const fail = (reason, missing) => ({
    ...out,
    reason,
    missing_inputs: [missing],
  });
  const epochKey = canonicalUtc(utc);
  if (!epochKey)
    return fail("缺少可验证的 UTC 定位历元", "synchronized_epoch");
  if (!Array.isArray(observations))
    return fail("缺少同刻观测", "synchronized_epoch");
  if (
    observations.some((o) => o?.geometry_source === "decoded_code5") &&
    observations.some((o) => o?.geometry_source !== "decoded_code5")
  )
    return fail(
      "两种星位来源缺少经验证的统一坐标系和校正模型",
      "common_satellite_state_reference",
    );
  const seen = new Set();
  const fleets = new Set();
  for (const o of observations) {
    if (o?.geometry_source === "decoded_code5") {
      if (
        !Number.isInteger(o.fleet_number) ||
        o.fleet_number < 0 ||
        o.fleet_number > 32767 ||
        fleets.has(o.fleet_number)
      )
        return fail(
          "伪距须来自可识别的不同 Code 5 卫星",
          "distinct_decoded_fleet_identities",
        );
      fleets.add(o.fleet_number);
    }
    if (
      !o?.name ||
      seen.has(o.name) ||
      canonicalUtc(o.utc) !== epochKey ||
      latchKey(o.latch_tick) === null ||
      latchKey(o.latch_tick) !== latchKey(observations[0].latch_tick) ||
      typeof o.clock_id !== "string" ||
      !o.clock_id.trim() ||
      o.clock_id !== observations[0].clock_id
    )
      return fail(
        "同一历元须有独立卫星编号，时标必须一致",
        "unique_same_epoch_observations",
      );
    seen.add(o.name);
    if (
      !Array.isArray(o[coordinateKey]) ||
      o[coordinateKey].length !== 3 ||
      !o[coordinateKey].every(Number.isFinite) ||
      !Number.isFinite(o.pseudorange_m) ||
      o.pseudorange_m <= 0 ||
      !Number.isFinite(o.sigma_m) ||
      o.sigma_m <= 0
    )
      return fail(
        "观测缺少有效伪距、误差或卫星坐标",
        "corrected_pseudorange_sigma_and_state",
      );
  }
  if (
    observations.some((o) => Object.hasOwn(o, "snapshot_ticks_equivalent")) &&
    !observations.every(
      (o) =>
        o.snapshot_ticks_equivalent === true &&
        o.propagation_model === rotatingEarth &&
        o.geometry_source === "decoded_code5",
    )
  ) {
    out.rank = null;
    return fail(
      "各同步峰对应不同的天线位置，缺少将测距归算到同一历元的独立运动观测",
      "independent_receiver_motion_between_arrivals",
    );
  }
  const bounds = heightConstraint?.bounds_m;
  const orthometric = heightConstraint?.datum === "EGM2008_orthometric";
  const heightLabel = orthometric ? "EGM2008 正高" : "椭球高";
  const inconsistentHeight = orthometric
    ? "consistent_independent_orthometric_height_bounds"
    : "consistent_independent_ellipsoid_height_bounds";
  const validHeight =
    !heightConstraint ||
    ((orthometric || heightConstraint.datum === "WGS84_ellipsoid") &&
      typeof heightConstraint.source === "string" &&
      heightConstraint.source.trim() &&
      latchKey(heightConstraint.tick) !== null &&
      latchKey(heightConstraint.tick) ===
        latchKey(observations[0]?.latch_tick) &&
      Array.isArray(bounds) &&
      bounds.length === 2 &&
      bounds.every(Number.isFinite) &&
      bounds[0] <= bounds[1]);
  let heightError = null;
  function* insideHeight(p) {
    const point = geodetic(p.slice(0, 3));
    if (!point) {
      heightError = "候选位置无法转换为大地经纬度";
      return null;
    }
    let h = point.h;
    if (orthometric) {
      const n = yield point;
      if (!Number.isFinite(n?.value)) {
        heightError = n?.reason || "缺少候选位置处已验证的 EGM2008 格网";
        return null;
      }
      h -= n.value;
    }
    return h >= bounds[0] && h <= bounds[1];
  }
  const heightUnavailable = () =>
    fail(
      heightError,
      orthometric
        ? "egm2008_undulation_at_candidate"
        : "candidate_geodetic_height",
    );
  const propagation = observations[0]?.propagation_model ?? null;
  if (
    observations.some((o) => (o.propagation_model ?? null) !== propagation) ||
    (propagation !== null &&
      (propagation !== rotatingEarth ||
        coordinateKey !== "satellite_ecef_m" ||
        observations.some((o) => o.geometry_source !== "decoded_code5")))
  )
    return fail("伪距传播模型与地固星位不一致", "consistent_propagation_model");
  out.used = [...seen];
  const rotating = propagation === rotatingEarth;
  let starts = null;
  if (observations.length >= 4) {
    // P_i=r_i+b. Rotating each emission by omega*P_i/c leaves just
    // one common receiver rotation by omega*b/c. Both positive-distance
    // branches of the original four-range equation are preserved.
    const geometry = rotating
      ? observations.map((o) => ({
          ...o,
          [coordinateKey]: inReceiveFrame(
            o[coordinateKey],
            o.pseudorange_m / 299792458,
          ),
        }))
      : observations;
    starts = rangeStarts(geometry, coordinateKey);
    if (rotating && starts)
      starts = starts.map((p) => [
        ...inReceiveFrame(p.slice(0, 3), -p[3] / 299792458),
        p[3],
      ]);
  }
  // A hardware envelope can distinguish quadratic branches. Never impose a
  // default flight height or use an antenna telemetry position as a seed.
  const screenBranches = starts?.length > 1 && heightConstraint && validHeight;
  let accepted = null;
  if (
    Array.isArray(starts) &&
    (observations.length === 4 || screenBranches) &&
    heightConstraint &&
    validHeight
  ) {
    accepted = [];
    for (const candidate of starts)
      if ((yield* insideHeight(candidate)) === true) accepted.push(candidate);
    if (heightError) accepted = null;
  }
  if (observations.length === 4) {
    const tested = Array.isArray(starts);
    out.four_range_branches = {
      provenance: tested ? "derived" : "unavailable",
      positive_distance_count: tested ? starts.length : null,
      within_height_count: accepted?.length ?? null,
      reason: !tested
        ? "星位几何未确定可计数的离散分支"
        : (heightError ??
          heightConstraint?.reason ??
          (accepted ? null : "缺少有效的同刻独立高度界")),
    };
  }
  if (screenBranches && accepted) starts = accepted;
  const initial = searchCenter
    ? [
        ...searchCenter,
        observations[0].pseudorange_m -
          dist(searchCenter, observations[0][coordinateKey]),
      ]
    : (starts?.[0] ?? [0, 0, 0, 0]);
  const first = yield* refine(initial);
  // H3 supplies no constraint. A valid external height interval can select
  // the other root even when the H3 iteration converges cleanly.
  if (
    first.status !== "available" &&
    searchCenter &&
    screenBranches &&
    starts.length === 1
  )
    return yield* refine(starts[0]);
  return first;

  function* refine(x) {
    for (let iter = 0; iter < 20; iter++) {
      const design = [],
        residual = [];
      for (const o of observations) {
        const position = x.slice(0, 3),
          satellite = o[coordinateKey];
        const path = rotating ? stationaryRange(satellite, position) : null;
        const range = rotating ? path?.range : dist(position, satellite);
        if (!Number.isFinite(range) || range === 0)
          return fail("视线未定义", "valid_line_of_sight");
        const gradient = rotating
          ? path.gradient
          : position.map((v, i) => (v - satellite[i]) / range);
        design.push([...gradient, 1].map((v) => v / o.sigma_m));
        residual.push((o.pseudorange_m - range - x[3]) / o.sigma_m);
      }
      const { b, v, sv, rank, condition, observableCondition, resolved } =
        decompose(design, 4);
      out.rank = rank;
      out.condition_number = condition;
      out.observable_condition_number = observableCondition;
      if (
        rank !== 4 ||
        condition > 1e8 ||
        !validHeight ||
        heightError ||
        starts?.length !== 1
      ) {
        // These joint position/clock modes are local to this linearization.
        // In particular, two isolated roots have no single position covariance.
        out.uncertainty.observable_modes = sv.flatMap((s, i) =>
          resolved[i]
            ? [{ direction_clock: v.map((row) => row[i]), sigma_m: 1 / s }]
            : [],
        );
      }
      if (rank !== 4) {
        return fail(
          "三维位置与接收机钟差尚未满秩",
          "independent_pseudorange_geometry",
        );
      }
      if (condition > 1e8)
        return fail(
          "几何条件过差，无法稳定解算",
          "better_conditioned_geometry",
        );
      if (!validHeight)
        return fail(
          heightConstraint.reason ?? "独立高度界缺少同刻时标、基准、范围或来源",
          heightConstraint.missing_input ??
            (heightConstraint.datum === "WGS84_ellipsoid"
              ? "valid_independent_ellipsoid_height_bounds"
              : "valid_independent_height_bounds"),
        );
      if (heightError) return heightUnavailable();
      if (observations.length >= 4 && starts?.length !== 1) {
        if (screenBranches && starts.length === 0)
          return fail(
            "所有正传播距离分支均超出独立的" + heightLabel + "范围",
            inconsistentHeight,
          );
        return fail(
          starts?.length > 1
            ? "伪距支持多个正传播距离的位置分支"
            : "伪距未确定唯一有效初始解",
          "independent_observation_or_position_constraint",
        );
      }
      const delta = leastSquaresStep({ b, v, sv, resolved }, residual);
      if (!delta.every(Number.isFinite))
        return fail("数值解无效", "finite_solution");
      if (Math.hypot(...delta) < 1e-6) {
        if (heightConstraint) {
          const inside = yield* insideHeight(x);
          if (inside === null) return heightUnavailable();
          if (!inside)
            return fail(
              "伪距解超出独立的" + heightLabel + "范围",
              inconsistentHeight,
            );
        }
        const fit = assessRangeFit(observations, residual, rank, rangeFitLimit);
        if (!fit)
          return fail("伪距残差超出可表示范围", "finite_range_residuals");
        if (rangeFitLimit != null && fit.limit_status !== "passed") {
          const [reason, missing] = {
            exceeded: [
              "本历元伪距残差超过接收机提供的验收限",
              "consistent_corrected_ranges",
            ],
            not_testable: [
              "本历元缺少检验伪距残差的冗余观测",
              "redundant_independent_pseudorange",
            ],
            invalid: [
              "伪距验收限的硬件时标、自由度、数值或来源无效",
              "valid_same_latch_range_fit_limit",
            ],
          }[fit.limit_status];
          return { ...fail(reason, missing), status: "unavailable", fit };
        }
        const covariance = v
          .slice(0, 3)
          .map((a) =>
            v
              .slice(0, 3)
              .map((b) =>
                a.reduce((sum, y, k) => sum + (y * b[k]) / sv[k] ** 2, 0),
              ),
          );
        // Singular values of the 4x3 square-root factor are position ellipsoid semiaxes.
        const factor = sv.map((s, k) => v.slice(0, 3).map((a) => a[k] / s));
        const principal = decompose(factor, 3);
        const modes = principal.sv
          .map((sigma, i) => ({
            sigma,
            direction: principal.v.map((row) => row[i]),
          }))
          .sort((a, b) => b.sigma - a.sigma);
        return {
          ...out,
          status: "available",
          identifiable_2d: true,
          fit,
          position_m: x.slice(0, 3),
          clock_bias_m: x[3],
          uncertainty: {
            axes: modes.map((mode) => mode.sigma),
            directions: modes.map((mode) => mode.direction),
            covariance_m2: covariance,
            ...(coordinateKey === "satellite_ecef_m" && {
              local_projection: projectAtFix(
                x.slice(0, 3),
                observations,
                factor,
                b,
                sv,
              ),
            }),
          },
          reason: heightConstraint
            ? "同刻加权伪距三维解与钟差，满足独立" + heightLabel + "界"
            : "同刻加权伪距三维位置与钟差解",
          provenance: "derived",
        };
      }
      delta.forEach((d, i) => {
        x[i] += d;
      });
    }
    return fail("迭代未收敛", "converged_solution");
  }
}

function localSolution(result, frame) {
  const { position_m, uncertainty: u, ...status } = result;
  const uncertainty = {
    axes: u.axes,
    principal_directions_enu: u.directions.map(frame.vectorToENU),
    covariance_enu_m2: null,
  };
  if (u.covariance_m2) {
    uncertainty.covariance_enu_m2 = frame.axes.map((a) =>
      frame.axes.map((b) =>
        dot(
          a,
          u.covariance_m2.map((row) => dot(row, b)),
        ),
      ),
    );
  }
  if (u.observable_modes)
    uncertainty.observable_modes = u.observable_modes.map(
      ({ direction_clock: d, sigma_m }) => ({
        direction_enu_clock: [...frame.vectorToENU(d.slice(0, 3)), d[3]],
        sigma_m,
      }),
    );
  return {
    ...status,
    position_enu_m: position_m ? frame(position_m) : null,
    uncertainty,
  };
}
export function solveEpoch(utc, observations) {
  const identity = (v) => v.slice();
  identity.axes = eye(3);
  identity.vectorToENU = identity;
  return localSolution(
    solveCartesian(utc, observations, "satellite_enu_m").next().value,
    identity,
  );
}

function* earthEpoch(
  utc,
  observations,
  frame,
  diagnostic = true,
  heightConstraint = null,
  h3Packets = [],
  rangeFitLimit = null,
) {
  const rangedSeed =
    Array.isArray(observations) &&
    observations.find(
      (o) =>
        o?.geometry_source === "decoded_code5" &&
        Array.isArray(o.h3_search_center_ecef_m) &&
        o.h3_search_center_ecef_m.length === 3 &&
        o.h3_search_center_ecef_m.every(Number.isFinite),
    );
  // The latch (or common-emission ADC batch) is verified by the caller.
  // Match the exact encoded state time across all rows before borrowing an
  // initial centre from a packet that supplied no pseudorange.
  const gps = observations?.[0]?.state_gps_ns;
  const commonCode5 =
    Array.isArray(observations) &&
    typeof gps === "string" &&
    observations.every(
      (o) => o?.geometry_source === "decoded_code5" && o.state_gps_ns === gps,
    );
  const hint =
    commonCode5 &&
    Array.isArray(h3Packets) &&
    h3Packets
      .filter(
        (p) =>
          validH3Packet(p) &&
          p.state_gps_ns === gps &&
          sameUtc(p.epoch_utc, utc) &&
          p.clock_id === observations[0].clock_id &&
          latchKey(p.latch_tick) !== null &&
          latchKey(p.latch_tick) === latchKey(observations[0].latch_tick),
      )
      .sort(
        (a, b) =>
          a.fleet_number - b.fleet_number ||
          a.allocation_sha256.localeCompare(b.allocation_sha256),
      )[0];
  const center = hint?.center_ecef_m ?? rangedSeed?.h3_search_center_ecef_m;
  const result = yield* solveCartesian(
    utc,
    observations,
    "satellite_ecef_m",
    heightConstraint,
    center,
    rangeFitLimit,
  );
  if (center && result.used.length)
    result.search_reference = {
      role: "numerical_initialization_only",
      source: "decoded_code5_h3_beam_center",
      fleet_number: hint?.fleet_number ?? rangedSeed.fleet_number,
      allocation_sha256:
        hint?.allocation_sha256 ?? rangedSeed?.code5_allocation_sha256 ?? null,
      state_gps_ns: hint?.state_gps_ns ?? rangedSeed?.state_gps_ns ?? null,
      supplied_pseudorange: hint
        ? observations.some(
            (o) =>
              o.fleet_number === hint.fleet_number &&
              o.code5_allocation_sha256 === hint.allocation_sha256,
          )
        : true,
      center_ecef_m: center,
      cell_resolution: null,
    };
  // A raw recording can be imported without a local tangent frame.
  const { position_m, ...earthStatus } = result;
  const projection = result.uncertainty.local_projection ?? null;
  const local = frame
    ? localSolution(result, frame)
    : {
        ...earthStatus,
        position_enu_m: null,
        uncertainty: {
          axes: result.uncertainty.axes,
          covariance_enu_m2: null,
          principal_directions_enu: [],
        },
      };
  return {
    ...local,
    diagnostic,
    frame:
      Array.isArray(observations) &&
      observations.some((o) => o?.geometry_source === "decoded_code5")
        ? "ECEF"
        : "ITRF2000",
    position_ecef_m: position_m,
    uncertainty: {
      ...local.uncertainty,
      covariance_ecef_m2: result.uncertainty.covariance_m2,
      principal_directions_ecef: result.uncertainty.directions,
      local_projection: projection,
      local_projection_reason: projection
        ? null
        : position_m
          ? "缺少定位点处有效的 WGS84 地平面或伪距位置协方差"
          : result.reason,
      ...(result.uncertainty.observable_modes && {
        observable_modes_ecef: result.uncertainty.observable_modes.map(
          ({ direction_clock, sigma_m }) => ({
            direction_ecef_clock: direction_clock,
            sigma_m,
          }),
        ),
      }),
    },
  };
}

// The same solver requests grid values at individual roots and at the
// refined point. No intermediate candidate positions enter its report.
export function solveEarthEpoch(
  utc,
  observations,
  frame,
  diagnostic = true,
  heightConstraint = null,
  h3Packets = [],
  rangeFitLimit = null,
) {
  const solver = earthEpoch(
    utc,
    observations,
    frame,
    diagnostic,
    heightConstraint,
    h3Packets,
    rangeFitLimit,
  );
  let step = solver.next();
  while (!step.done) step = solver.next(null);
  return step.value;
}

export async function solveLoggedEarthEpoch(
  utc,
  observations,
  diagnostic,
  heightConstraint,
  openGrid,
  h3Packets = [],
  rangeFitLimit = null,
) {
  const solver = earthEpoch(
    utc,
    observations,
    null,
    diagnostic,
    heightConstraint,
    h3Packets,
    rangeFitLimit,
  );
  let step = solver.next();
  while (!step.done) {
    const { lat, lon } = step.value;
    let n;
    try {
      const grid = await openGrid();
      await grid.prefetch(lat, lon);
      n = grid.query(lat, lon);
    } catch (error) {
      n = { value: null, reason: error.message };
    }
    step = solver.next(n);
  }
  return step.value;
}

export function tangentFrame(anchor) {
  if (
    !Array.isArray(anchor) ||
    anchor.length !== 3 ||
    !anchor.every(Number.isFinite)
  )
    throw RangeError("缺少地固场景原点");
  const horizon = localHorizon(anchor);
  if (!horizon) throw RangeError("地心没有当地地平面");
  const { axes } = horizon;
  const vectorToENU = (v) => axes.map((axis) => dot(axis, v));
  const vectorToECEF = (v) =>
    [0, 1, 2].map((i) => axes.reduce((a, axis, j) => a + axis[i] * v[j], 0));
  const frame = (v) => {
    if (!Array.isArray(v) || v.length !== 3 || !v.every(Number.isFinite))
      throw RangeError("缺少有效的三维地固位置");
    return vectorToENU(v.map((x, i) => x - anchor[i]));
  };
  return Object.assign(frame, {
    axes,
    origin: anchor.slice(),
    vectorToENU,
    vectorToECEF,
    toECEF: (v) => vectorToECEF(v).map((x, i) => x + anchor[i]),
  });
}

// Reproducible independent draws in the diagnostic range model. The seed is
// part of the scenario. No draws are inserted into measured capture products.
export function normal(key) {
  let h = 2166136261;
  for (const ch of key) h = Math.imul(h ^ ch.charCodeAt(0), 16777619);
  const draw = () => {
    h = (h + 0x6d2b79f5) | 0;
    let v = Math.imul(h ^ (h >>> 15), 1 | h);
    v ^= v + Math.imul(v ^ (v >>> 7), 61 | v);
    return (((v ^ (v >>> 14)) >>> 0) + 0.5) / 4294967296;
  };
  return Math.sqrt(-2 * Math.log(draw())) * Math.cos(2 * Math.PI * draw());
}

const C = 299792458;
// A single short, timestamped receive gate carries interleaved little-endian
// signed I,Q. The receiver has the gate timestamp, not the injected peak index.
export function receivePulse(gate, reference, rate) {
  if (
    !Number.isSafeInteger(gate.start_tick) ||
    !Number.isSafeInteger(gate.tx_tick) ||
    rate !== 250000000 ||
    !(gate.bytes instanceof Uint8Array) ||
    gate.bytes.length % 4 !== 0 ||
    !reference.length ||
    reference.length % 2
  )
    return null;
  const data = new DataView(
    gate.bytes.buffer,
    gate.bytes.byteOffset,
    gate.bytes.byteLength,
  );
  const length = reference.length / 2,
    count = data.byteLength / 4;
  const energy = reference.reduce((v, x) => v + x * x, 0);
  let best = 0,
    peak = null,
    tied = false;
  for (let i = 0; i <= count - length; i++) {
    let real = 0,
      imag = 0,
      power = 0;
    for (let j = 0; j < length; j++) {
      const x = data.getInt16(4 * (i + j), true),
        y = data.getInt16(4 * (i + j) + 2, true);
      const a = reference[2 * j],
        b = reference[2 * j + 1];
      real += x * a + y * b;
      imag += y * a - x * b;
      power += x * x + y * y;
    }
    if (!power || !energy) continue;
    const score = (real * real + imag * imag) / (energy * power);
    if (score > best) {
      best = score;
      peak = i;
      tied = false;
    } else if (score === best) {
      tied = true;
    }
  }
  // This diagnostic channel replays an exact burst with no waveform noise.
  if (peak === null || tied || best < 1 - 1e-12) return null;
  const ticks = gate.start_tick - gate.tx_tick + peak;
  return Number.isSafeInteger(ticks) && ticks > 0 ? ticks * (C / rate) : null;
}

// For the opt-in amplitude-modulated test channel, each ADC component is the
// known template times an unknown positive scale, rounded to the nearest count.
// Intersect every component's quantization interval at every candidate delay.
// Ambiguous timing or a threshold-straddling scale cannot qualify a channel.
export function receiveScaledPulse(gate, reference, rate, thresholdDb) {
  if (
    rate !== 250000000 ||
    !Number.isFinite(thresholdDb) ||
    !Number.isSafeInteger(gate?.tx_tick) ||
    !Number.isSafeInteger(gate?.start_tick) ||
    !(gate.bytes instanceof Uint8Array) ||
    gate.bytes.length % 4 ||
    !reference.length ||
    reference.length % 2
  )
    return null;
  const view = new DataView(
    gate.bytes.buffer,
    gate.bytes.byteOffset,
    gate.bytes.byteLength,
  );
  let result = null;
  for (
    let start = 0;
    start <= (gate.bytes.length - 2 * reference.length) / 4;
    start++
  ) {
    let lo = 0,
      hi = Infinity,
      nonzero = false;
    for (let j = 0; j < reference.length; j++) {
      const r = reference[j],
        y = view.getInt16(4 * start + 2 * j, true);
      // A rail count does not bound the analogue amplitude on both sides.
      if (y === 32767 || y === -32768) {
        hi = -1;
        break;
      }
      nonzero ||= y !== 0;
      if (r === 0) {
        if (y !== 0) {
          hi = -1;
          break;
        }
        continue;
      }
      const a = (y - 0.5) / r,
        b = (y + 0.5) / r;
      lo = Math.max(lo, Math.min(a, b));
      hi = Math.min(hi, Math.max(a, b));
      if (lo > hi) break;
    }
    if (lo > hi || !nonzero) continue;
    if (result) return null;
    const ticks = gate.start_tick - gate.tx_tick + start;
    if (!Number.isSafeInteger(ticks) || ticks <= 0) return null;
    result = { range: ticks * (C / rate), scaleBounds: [lo, hi] };
  }
  return result && result.scaleBounds[0] >= 10 ** (thresholdDb / 20)
    ? result
    : null;
}

function transmitGate(rxTick, txTick, pulse, startTick, halfWidth, amplitude) {
  const bytes = new Uint8Array((pulse.iq.length / 2 + 2 * halfWidth) * 4);
  const view = new DataView(bytes.buffer);
  const offset = (rxTick - startTick) * 4;
  if (offset >= 0 && offset + 2 * pulse.iq.length <= bytes.length)
    pulse.iq.forEach((v, i) =>
      view.setInt16(
        offset + 2 * i,
        Math.max(-32768, Math.min(32767, Math.round(v * amplitude))),
        true,
      ),
    );
  return { start_tick: startTick, tx_tick: txTick, bytes };
}

export function transmitEpoch(epoch, toENU, state, settings, pulse, epochTick) {
  const seedEpoch = canonicalUtc(epoch?.utc, 6);
  if (!seedEpoch) throw Error("虚拟播发缺少有效 UTC 历元");
  const channels = [];
  const scale = pulse.sample_rate_hz / C;
  const latchTick = epochTick + Math.round(settings.bias * scale);
  const width = Math.max(32, Math.ceil(8 * settings.sigma * scale) + 2);
  const aperture = settings.aperture;
  const origin = aperture ? aperture.position : state.position;
  const horizon = flightHorizon(toENU, origin);
  for (const [name, xyz] of Object.entries(epoch.positions_ecef_m)) {
    if (settings.disabled?.has(name) || !(horizon?.lookAt(xyz)?.elevation_rad > 0)) continue;
    const sat = toENU(xyz),
      los = sat.map((v, i) => v - origin[i]),
      range = Math.hypot(...los);
    const link = aperture?.links.get(name);
    if (aperture ? !link?.front : dot(los, state.basis[2]) >= 0) continue;
    const noisyRange =
      range +
      settings.bias +
      settings.sigma *
        normal(settings.seed + "|" + name + "|" + seedEpoch);
    // Schedule each virtual transmitter for this single receiver latch.
    // Every channel gets the same gate timestamps and duration.
    const txTick = epochTick - Math.round(range * scale);
    const rxTick = txTick + Math.round(noisyRange * scale);
    const gate = transmitGate(
      rxTick,
      txTick,
      pulse,
      latchTick - width,
      width,
      aperture ? link.amplitude : 1,
    );
    channels.push({
      name,
      gate,
      satellite_enu_m: sat,
      satellite_ecef_m: xyz.slice(),
    });
  }
  return {
    utc: epoch.utc,
    diagnostic: true,
    ...(!horizon && { status: "unavailable", reason: "缺少接收点的 WGS84 当地地平面" }),
    latch_tick: latchTick,
    start_tick: latchTick - width,
    samples: pulse.iq.length / 2 + 2 * width,
    sample_rate_hz: pulse.sample_rate_hz,
    datatype: "ci16_le",
    clock_id: "virtual-receiver",
    sigma_m: Math.hypot(
      settings.sigma,
      C / pulse.sample_rate_hz / Math.sqrt(12),
    ),
    ...(settings.aperture && {
      waveform_mode: "scaled_template",
      relative_threshold_db: settings.aperture.thresholdDb,
      diagnostic_frequency_hz: settings.aperture.frequencyHz,
      carrier_source: "user_supplied",
      rf_carrier_hz: null,
      rf_carrier_reason: "No measured carrier in this diagnostic receive gate.",
    }),
    channels,
  };
}

// This boundary passes only a common clock/gate, ephemeris, transmit tags
// and bytes. The receiver never gets a true position, range or injected peak.
export function receiveEpoch(packet, reference) {
  if (
    packet?.diagnostic !== true ||
    !packet.clock_id ||
    !packet.utc ||
    packet.datatype !== "ci16_le" ||
    !Number.isSafeInteger(packet.latch_tick) ||
    !Number.isSafeInteger(packet.start_tick) ||
    !Number.isSafeInteger(packet.samples) ||
    packet.samples <= 0 ||
    !Number.isFinite(packet.sigma_m) ||
    packet.sigma_m <= 0 ||
    !Array.isArray(packet.channels)
  )
    return [];
  const scaledMetadata = [
    "waveform_mode",
    "relative_threshold_db",
    "diagnostic_frequency_hz",
    "carrier_source",
  ].some((key) => Object.hasOwn(packet, key));
  if (
    scaledMetadata &&
    (packet.waveform_mode !== "scaled_template" ||
      packet.carrier_source !== "user_supplied" ||
      !Number.isFinite(packet.diagnostic_frequency_hz) ||
      packet.diagnostic_frequency_hz < 10.7e9 ||
      packet.diagnostic_frequency_hz > 12.7e9 ||
      !Number.isFinite(packet.relative_threshold_db))
  )
    return [];
  const rows = [];
  for (const {
    name,
    gate,
    satellite_enu_m,
    satellite_ecef_m,
  } of packet.channels) {
    if (
      !gate ||
      gate.start_tick !== packet.start_tick ||
      gate.bytes?.length !== 4 * packet.samples
    )
      continue;
    const scaled = packet.waveform_mode === "scaled_template";
    const match = scaled
      ? receiveScaledPulse(
          gate,
          reference,
          packet.sample_rate_hz,
          packet.relative_threshold_db,
        )
      : null;
    const measured = scaled
      ? (match?.range ?? null)
      : receivePulse(gate, reference, packet.sample_rate_hz);
    if (measured !== null)
      rows.push({
        name,
        utc: packet.utc,
        latch_tick: packet.latch_tick,
        clock_id: packet.clock_id,
        satellite_enu_m,
        satellite_ecef_m,
        pseudorange_m: measured,
        sigma_m: packet.sigma_m,
        ...(match && { fitted_template_scale_bounds: match.scaleBounds }),
      });
  }
  return rows;
}
