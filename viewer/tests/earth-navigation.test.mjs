import {
  vacuumPath,
  arrivalRangeRate,
  stationaryRange,
  rotatingEarth,
} from "../web/reports/light-time.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import { assembleAirframe, dynamicMission } from "../web/reports/airframe.mjs";
import {
  initialInertialCovariance,
  propagateInertialCovariance,
  conditionOnPosition,
} from "../web/reports/inertial-navigation.mjs";
import {
  mission,
  sample,
  flightTrailKnots,
  scenario,
  cross,
  dot,
} from "../web/reports/flight-model.mjs";
import {
  mountedModel,
  mountTrajectory,
  apertureAtEpoch,
} from "../web/reports/antenna-fem.mjs";
import {
  solveEarthEpoch,
  tangentFrame,
  transmitEpoch,
  receiveEpoch,
  positionEllipsoid,
} from "../web/reports/navigation.mjs";
const p = {
  hubKg: 1,
  hubSideM: 0.2,
  armKg: 0.08,
  armM: 0.36,
  motorKg: 0.06,
  maxThrustN: 9,
  yawMomentM: 0.025,
  positionRate: 1,
  attitudeRate: 7,
  gustStartS: 59,
  gustDurationS: 4,
  gustPeakN: 3,
};
const antenna = {
  spanM: 0.18,
  rigidityNm2: 0.6,
  tipMassKg: 0.045,
  mountHeightM: 0.16,
  widthM: 0.02,
  heightM: 0.01,
  frequencyHz: 12.7e9,
  mountYawPitchRollDeg: [0, 0, 0],
  dampingRatio: 0.035,
  thresholdDb: -12,
};
const data = JSON.parse(
  readFileSync(new URL("../web/reports/navigation-case.json", import.meta.url)),
);
const near = (a, b, tol) => assert.ok(Math.abs(a - b) <= tol, `${a} vs ${b}`);

test("sequential position and velocity estimates agree with independent batch least squares in rotated axes", () => {
  const initial = initialInertialCovariance({
    horizontalSigma: 2,
    verticalSigma: 2,
    velocitySigma: 0.5,
  });
  const noise = [
    [3, 1, 0],
    [1, 3, 0],
    [0, 0, 1.5],
  ];
  const times = [7, 17],
    points = [
      [1, -2, 0.4],
      [3, 5, 1.2],
    ];
  const end = 30;
  let mean = Array(6).fill(0),
    covariance = initial,
    last = 0;
  function advanceEstimate(t) {
    const dt = t - last;
    mean = mean.map((v, i) => (i < 3 ? v + dt * mean[i + 3] : v));
    covariance = propagateInertialCovariance(covariance, dt);
    last = t;
  }
  for (const [k, t] of times.entries()) {
    advanceEstimate(t);
    const update = conditionOnPosition(
      covariance,
      points[k].map((v, i) => v - mean[i]),
      noise,
    );
    mean = mean.map((v, i) => v + update.delta[i]);
    covariance = update.covariance;
  }
  advanceEstimate(end);
  // In the eigenbasis of R each pair (initial position, constant velocity)
  // is a separate two-parameter weighted line fit with two Gaussian priors.
  const root = Math.SQRT1_2;
  const modes = [
    [root, root, 0],
    [root, -root, 0],
    [0, 0, 1],
  ];
  const batchMean = Array(6).fill(0),
    batchCov = Array.from({ length: 6 }, () => Array(6).fill(0));
  modes.forEach((direction, k) => {
    const r = [4, 2, 1.5][k];
    const a = 1 / 4 + 2 / r,
      b = (7 + 17) / r,
      d = 1 / 0.25 + (7 ** 2 + 17 ** 2) / r;
    const det = a * d - b * b;
    const z = points.map((v) => dot(v, direction));
    const rhs0 = (z[0] + z[1]) / r,
      rhs1 = (7 * z[0] + 17 * z[1]) / r;
    const x0 = (d * rhs0 - b * rhs1) / det,
      velocity = (a * rhs1 - b * rhs0) / det;
    const endCov = [
      [(d - 2 * end * b + end ** 2 * a) / det, (end * a - b) / det],
      [(end * a - b) / det, a / det],
    ];
    for (let i = 0; i < 6; i++) {
      batchMean[i] +=
        direction[i % 3] * (i < 3 ? x0 + end * velocity : velocity);
      for (let j = 0; j < 6; j++)
        batchCov[i][j] +=
          direction[i % 3] *
          direction[j % 3] *
          endCov[Math.floor(i / 3)][Math.floor(j / 3)];
    }
  });
  mean.forEach((v, i) => near(v, batchMean[i], 1e-10));
  covariance.forEach((row, i) =>
    row.forEach((v, j) => near(v, batchCov[i][j], 1e-10)),
  );
  const { axes, principal_directions_enu: directions } = positionEllipsoid(
    covariance.slice(0, 3).map((row) => row.slice(0, 3)),
  );
  for (let i = 0; i < 3; i++)
    for (let j = 0; j < 3; j++)
      near(
        axes.reduce(
          (sum, r, k) => sum + r * r * directions[k][i] * directions[k][j],
          0,
        ),
        batchCov[i][j],
        1e-10,
      );
  assert.equal(
    conditionOnPosition(
      initial,
      [0, 0, 0],
      [
        [1, 3, 0],
        [3, 1, 0],
        [0, 0, 1],
      ],
    ),
    null,
  );
  assert.equal(
    conditionOnPosition(
      initial,
      [0, 0, 0],
      [
        [1, 0, 0],
        [1, 1, 0],
        [0, 0, 1],
      ],
    ),
    null,
  );
  assert.deepEqual(
    positionEllipsoid(Array.from({ length: 3 }, () => [0, 0, 0])).axes,
    [0, 0, 0],
  );
});

test("an airborne correction with missing velocity uncertainty preserves velocity and publishes no joint covariance", () => {
  const body = dynamicMission(mission({ ...scenario, velocitySigma: null }), p),
    free = body.fresh();
  const observed = 8.11,
    close = 8.126;
  const position = sample(free, observed).navPosition.map((v, i) => v + i + 1);
  assert.equal(body.navigationUncertaintyAt(observed), null);
  assert.throws(
    () => body.correctReceiver(close, observed, position, null),
    /时间/,
  );
  const update = body.correctReceiver(observed, close, position, null);
  assert.equal(update.method, "direct_position_fix");
  assert.equal(update.velocity_change_enu_m_s, null);
  assert.deepEqual(
    sample(body, close).navVelocity,
    sample(free, close).navVelocity,
  );
  sample(body, close).navPosition.forEach((v, i) =>
    near(v - sample(free, close).navPosition[i], i + 1, 1e-9),
  );
  assert.equal(body.navigationUncertaintyAt(close + 1), null);
  assert.throws(
    () => body.correctReceiver(observed, close + 1, position, null),
    /时间/,
  );
  assert.deepEqual(body.correctionTimes, [close]);
});

test("the Code 5 sky and pose bounds use only configured active transmitters, including before an ADC window closes", async () => {
  const { code5TransmitterInput } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { runEarthFlight } = await import("../web/reports/earth-flight.mjs");
  const log = JSON.parse(
    readFileSync(
      new URL("../web/reports/four-code5-diagnostic.json", import.meta.url),
    ),
  );
  const source = code5TransmitterInput(log);
  assert.doesNotMatch(
    JSON.stringify(source),
    /corrected_range|height_constraint|receiver_id|rf_bounds|lock_start|first_tick/,
  );
  const emitters = new Set(
    source.snapshots[0].channels.map((ch) => ch.channel_id),
  );
  const archive = {
    ...data,
    epochs: data.epochs.slice(0, 2),
    code5Emitters: emitters,
  };
  const evalEpoch = (
    archive,
    disabled = new Set(),
    model = mountedModel(antenna),
  ) =>
    runEarthFlight(
      archive,
      dynamicMission(mission(scenario), p),
      model,
      { disabled, attitudeBoundDeg: 5 },
      new Map(),
    ).result[1];
  const e = evalEpoch(archive);
  assert.equal(e.satelliteStates.length, 11);
  assert.equal(e.nominalReception.enabled_count, 5);
  assert.equal(e.nominalReception.above_horizon_count, 5);
  assert.equal(e.nominalReception.front_count, 5);
  assert.equal(e.nominalReception.threshold_count, 5);
  assert.deepEqual([...e.poseReception.channels.keys()], [...emitters]);
  assert.equal(e.poseReception.time_scope, "nominal_pss_arrivals");
  assert.deepEqual(
    [e.poseReception.minimum_count, e.poseReception.maximum_count],
    [3, 5],
  );
  assert.deepEqual(e.poseReception.shared_enu_bias_bounds, {
    minimum_count: 4,
    maximum_count: 5,
  });
  assert.deepEqual(e.poseReception.shared_enu_pose_bounds, {
    minimum_count: 4,
    maximum_count: 5,
  });
  // Independent evaluation of the front-face and TE10 power gates at the
  // nominal arrival events. Trial rotations are explicit test conditions.
  const frame = tangentFrame(archive.anchor_ecef_m),
    model = mountedModel(antenna);
  const failedA = "STARLINK-35223",
    failedB = "STARLINK-38128";
  const northeast = [1, 1, 0],
    westUp = [-1, 0, 1];
  function misses(chooseAxis, translationENU = [0, 0, 0]) {
    return [...emitters].filter((name) => {
      const event = e.aperture.links.get(name),
        m = event.pssMount;
      const raw = chooseAxis(name),
        axis = raw?.map((v) => v / Math.hypot(...raw));
      const a = (5 * Math.PI) / 180;
      const rotate = (v) => {
        if (!axis) return v;
        const [x, y, z] = axis,
          cross = [
            y * v[2] - z * v[1],
            z * v[0] - x * v[2],
            x * v[1] - y * v[0],
          ];
        const projection = v.reduce((sum, n, i) => sum + n * axis[i], 0);
        return v.map(
          (n, i) =>
            n * Math.cos(a) +
            cross[i] * Math.sin(a) +
            axis[i] * projection * (1 - Math.cos(a)),
        );
      };
      const pose = {
        ...m,
        axes: m.axes.map(rotate),
        position: rotate(m.leverENU).map(
          (v, i) => m.position[i] + (v - m.leverENU[i]) + translationENU[i],
        ),
      };
      const tx = event.pssPath.emission_in_receive_frame_ecef_m;
      const link = apertureAtEpoch(
        { positions_ecef_m: { [name]: tx } },
        frame,
        pose,
        model,
      ).links.get(name);
      return (
        !link.aboveHorizon ||
        !link.front ||
        20 * Math.log10(link.amplitude) < e.aperture.thresholdDb
      );
    });
  }
  assert.deepEqual(
    misses(() => null),
    [],
  );
  assert.deepEqual(
    misses(() => northeast),
    [failedA],
  );
  assert.deepEqual(
    misses(() => westUp),
    [failedB],
  );
  assert.deepEqual(
    misses((name) =>
      name === failedA ? northeast : name === failedB ? westUp : null,
    ),
    [failedA, failedB],
  );
  const minimumSigma = [0, 1, 2].map((i) =>
    Math.min(
      ...[...emitters].map(
        (name) => e.aperture.links.get(name).pssMount.bodyPositionSigmaM[i],
      ),
    ),
  );
  const jointCounts = new Set();
  for (const rotation of [null, northeast, westUp])
    for (const sign of [-1, 1]) {
      const translation = minimumSigma.map(
        (sigma) => (sign * sigma) / Math.sqrt(3),
      );
      jointCounts.add(
        emitters.size - misses(() => rotation, translation).length,
      );
    }
  assert.deepEqual([...jointCounts].sort(), [4, 5]);
  assert.equal(e.capture, undefined);
  assert.equal(e.solution.rank, null);
  assert.equal(e.solution.position_ecef_m, null);
  const changed = evalEpoch(archive, new Set(["STARLINK-38128"]));
  assert.equal(changed.nominalReception.enabled_count, 4);
  assert.equal(changed.nominalReception.threshold_count, 4);
  assert.equal(changed.poseReception.maximum_count, 4);
  const off = evalEpoch(archive, emitters);
  assert.equal(off.nominalReception.threshold_count, 0);
  assert.deepEqual(
    [off.poseReception.minimum_count, off.poseReception.maximum_count],
    [0, 0],
  );
  const missing = structuredClone(archive);
  delete missing.epochs[1].positions_ecef_m["STARLINK-38128"];
  const incomplete = evalEpoch(missing);
  assert.equal(incomplete.nominalReception.above_horizon_count, null);
  assert.equal(incomplete.nominalReception.threshold_count, null);
  for (const bound of Object.values(incomplete.nominalReception.count_bounds))
    assert.deepEqual(bound, { minimum_count: 4, maximum_count: 5 });
  assert.deepEqual(incomplete.nominalReception.unassessed_sources, [
    { name: "STARLINK-38128", reason: "缺少到达时刻光路所需的 OCM 发射星位" },
  ]);
  assert.equal(incomplete.solution.position_ecef_m, null);
  assert.equal(
    incomplete.satelliteStates.some((s) => s.name === "STARLINK-38128"),
    false,
  );
  assert.match(incomplete.nominalReception.reason, /到达时刻/);
  assert.deepEqual(
    incomplete.poseReception.unassessed_sources,
    incomplete.nominalReception.unassessed_sources,
  );
  for (const bounds of [
    incomplete.poseReception,
    incomplete.poseReception.shared_enu_bias_bounds,
    incomplete.poseReception.shared_enu_pose_bounds,
  ]) {
    assert.deepEqual([bounds.minimum_count, bounds.maximum_count], [3, 5]);
  }
  assert.equal(
    incomplete.poseReception.channels.get("STARLINK-38128"),
    "unavailable",
  );
  assert.equal(
    incomplete.poseReception.channels.get("STARLINK-31548"),
    "passes",
  );
  assert.equal(
    evalEpoch(missing, new Set(["STARLINK-38128"])).nominalReception
      .threshold_count,
    4,
  );
  const unlisted = evalEpoch({ ...archive, code5Emitters: null });
  assert.equal(unlisted.nominalReception.enabled_count, null);
  assert.equal(unlisted.nominalReception.count_bounds.threshold, null);
  assert.equal(unlisted.nominalReception.unassessed_sources, null);
  assert.equal(unlisted.poseReception.maximum_count, null);
  assert.match(unlisted.poseReception.reason, /清单/);
  const noAntenna = evalEpoch(archive, new Set(), null);
  assert.equal(noAntenna.nominalReception.threshold_count, null);
  assert.equal(noAntenna.nominalReception.count_bounds.threshold, null);
  assert.deepEqual(off.nominalReception.count_bounds.threshold, {
    minimum_count: 0,
    maximum_count: 0,
  });
  assert.equal(noAntenna.receiverPosition, null);
  assert.equal(noAntenna.receiverECEF, null);
  assert.equal(noAntenna.poseReception.maximum_count, null);
  assert.match(noAntenna.poseReception.reason, /有限元天线/);
  const strict = evalEpoch(
    archive,
    new Set(),
    mountedModel({ ...antenna, thresholdDb: 0 }),
  );
  assert.equal(strict.nominalReception.threshold_count, 0);
  assert.equal(strict.nominalReception.front_count, 5);
  const duplicate = structuredClone(log);
  duplicate.snapshots[0].channels.push(duplicate.snapshots[0].channels[0]);
  assert.throws(() => code5TransmitterInput(duplicate), /重复/);
  assert.throws(() => code5TransmitterInput({}), /播发输入/);
});
test("distributed frame has analytic rigid inertia and level hover force; missing inputs do not fly", () => {
  const body = assembleAirframe(p);
  near(body.mass, 1.56, 1e-13);
  const radial = 4 * p.armM ** 2 * (p.motorKg + p.armKg / 3);
  near(body.inertia[0], (p.hubKg * p.hubSideM ** 2) / 6 + radial / 2, 1e-14);
  near(body.inertia[2], (p.hubKg * p.hubSideM ** 2) / 6 + radial, 1e-14);
  const m = dynamicMission(mission(scenario), p);
  const hover = sample(m, 0);
  assert.deepEqual(hover.acceleration, [0, 0, 0]);
  hover.rotorThrustN.forEach((f) =>
    near(f, (body.mass * m.gravity) / 4, 1e-12),
  );
  for (const k of Object.keys(p))
    assert.throws(() => dynamicMission(mission(scenario), { ...p, [k]: null }));
  assert.throws(() =>
    dynamicMission(mission(scenario), { ...p, maxThrustN: 1 }),
  );
});
test("3D flight tracks split at the exact onboard update and retain the inertial trajectory through an outage", () => {
  const ref = mission({ ...scenario, radius: 5 });
  const m = dynamicMission(ref, p);
  const n = 12;
  const uncorrected = flightTrailKnots(m, n);
  assert.ok(
    uncorrected.every((k) => k.navigation === null && k.navSegments === 0),
  );
  assert.deepEqual(
    uncorrected.map((k) => k.position),
    uncorrected.map((k) => m.stateAt(k.t).position),
  );
  const t1 = 3.013,
    t2 = (ref.duration * 4) / n;
  const shift = (t, offset) =>
    m.stateAt(t).navPosition.map((x, i) => x + offset[i]);
  m.correct(t1, shift(t1, [1, -2, 0.5]));
  m.correct(t2, shift(t2, [2, 3, -0.5]));
  const knots = flightTrailKnots(m, n);
  assert.equal(knots.length, n + 2); // one new off-grid timestamp and one existing vertex
  const first = knots.find((k) => k.t === t1),
    second = knots.find((k) => k.t === t2);
  assert.equal(first.navigationBefore, null);
  assert.deepEqual(first.navigation, m.stateAt(t1).navPosition);
  assert.deepEqual(second.navigationBefore, m.stateAt(t2, true).navPosition);
  assert.deepEqual(second.navigation, m.stateAt(t2).navPosition);
  assert.ok(
    Math.hypot(
      ...second.navigation.map((x, i) => x - second.navigationBefore[i]),
    ) > 3,
  );
  assert.deepEqual(second.position, m.stateAt(t2, true).position);
  for (const [i, k] of knots.entries()) {
    assert.equal(k.navSegments, Math.max(0, i - knots.indexOf(first)));
    if (k.t < t1) assert.equal(k.navigation, null);
    if (k.t > t2) {
      assert.deepEqual(k.navigation, m.stateAt(k.t).navPosition);
      assert.deepEqual(k.position, m.stateAt(k.t).position);
    }
  }
  assert.deepEqual(flightTrailKnots(m, n), knots);
});

test("forced six-DOF flight converges on step refinement and preserves attitude and seek order", () => {
  const ref = mission(scenario),
    a = dynamicMission(ref, p),
    b = dynamicMission(ref, p, 0.0125);
  const calm = dynamicMission(ref, { ...p, gustPeakN: 0 });
  const x = sample(a, 61.1),
    y = sample(b, 61.1);
  assert.ok(Math.abs(x.position[0] - sample(calm, 61.1).position[0]) > 0.4);
  assert.ok(Math.abs(x.roll - sample(calm, 61.1).roll) > 5);
  near(dot(cross(...x.basis.slice(0, 2)), x.basis[2]), 1, 1e-10);
  near(Math.hypot(...x.position.map((v, i) => v - y.position[i])), 0, 0.002);
  near(x.roll, y.roll, 0.02);
  for (const f of x.rotorThrustN) assert.ok(f >= 0 && f <= p.maxThrustN);
  const early = sample(a, 3.125);
  sample(a, 96);
  assert.deepEqual(early, sample(a, 3.125));
});
test("one ECEF fix uses only simultaneous IQ observables, local rendering is a coordinate transform", () => {
  const frame = tangentFrame(data.anchor_ecef_m),
    m = dynamicMission(mission(scenario), p),
    model = mountedModel(antenna),
    at = mountTrajectory(m, model);
  const counts = [];
  for (const [i, epoch] of data.epochs.entries()) {
    const t = i * 60,
      truth = sample(m, t),
      mount = at(t),
      a = apertureAtEpoch(epoch, frame, mount, model);
    const packet = transmitEpoch(
      epoch,
      frame,
      truth,
      { sigma: 1.5, seed: 17, bias: 30, aperture: a },
      data.pulse,
      t * 250e6,
    );
    const ranges = receiveEpoch(packet, data.pulse.iq);
    counts.push(ranges.length);
    const global = ranges.map(({ satellite_enu_m, ...row }) => row);
    const sol = solveEarthEpoch(epoch.utc, global, frame);
    assert.equal(sol.frame, "ITRF2000");
    if (ranges.length < 4) {
      assert.equal(sol.position_ecef_m, null);
      assert.equal(sol.position_enu_m, null);
      assert.equal(sol.uncertainty.covariance_ecef_m2, null);
      continue;
    }
    assert.equal(sol.rank, 4);
    const enu = frame(sol.position_ecef_m);
    assert.deepEqual(sol.position_enu_m, enu);
    frame.toECEF(enu).forEach((v, j) => near(v, sol.position_ecef_m[j], 2e-9));
    const u = sol.uncertainty;
    for (let j = 0; j < 3; j++)
      for (let k = 0; k < 3; k++)
        near(
          u.covariance_ecef_m2[j][k],
          u.axes.reduce(
            (v, axis, n) =>
              v +
              axis ** 2 *
                u.principal_directions_ecef[n][j] *
                u.principal_directions_ecef[n][k],
            0,
          ),
          1e-9,
        );
    assert.equal(
      solveEarthEpoch(
        epoch.utc,
        global.map((o) => ({ ...o, satellite_ecef_m: null })),
        frame,
      ).position_ecef_m,
      null,
    );
    if (i === 1)
      near(Math.hypot(...enu.map((x, j) => x - mount.position[j])), 2.37, 0.01);
  }
  assert.deepEqual(counts, [5, 5, 6, 7, 5, 3, 5, 2, 2, 1, 3]);
});

test("full-rank airborne ECEF fix steers later flight; disabling all channels leaves inertial propagation", async () => {
  const { runEarthFlight } = await import("../web/reports/earth-flight.mjs");
  const { buildBroadcastReference } = await import(
    "../web/reports/broadcast.mjs"
  );
  data.broadcastReference = await buildBroadcastReference(
    data.broadcast,
    readFileSync(
      new URL("../web/reports/broadcast-reference.ci16le", import.meta.url),
    ),
  );
  const make = () => dynamicMission(mission(scenario), p),
    params = { sigma: 1.5, bias: 30, seed: 17 };
  const m = make(),
    model = mountedModel(antenna),
    run = runEarthFlight(data, m, model, params);
  const blind = make(),
    unobserved = runEarthFlight(data, blind, model, {
      ...params,
      disabled: new Set(data.sources.map((s) => s.object)),
    });
  assert.deepEqual(
    run.result[1].truth.position,
    unobserved.result[1].truth.position,
  );
  assert.equal(run.result[0].corrected, false);
  assert.equal(run.result[1].corrected, true);
  assert.equal(run.result[1].appliedAt, run.result[1].availableAt);
  assert.equal(run.result[1].appliedAtReason, null);
  assert.equal(run.result[0].correctionDistanceM, null);
  const at60 = sample(m, 60),
    obs = run.result[1];
  assert.deepEqual(at60.position, obs.truth.position);
  assert.deepEqual(at60.velocity, obs.truth.velocity);
  assert.deepEqual(at60.basis, obs.truth.basis);
  near(
    obs.correctionDistanceM,
    Math.hypot(...at60.navPosition.map((v, i) => v - obs.truth.navPosition[i])),
    1e-10,
  );
  near(obs.correctionDistanceM, 2.3661, 0.0001);
  obs.solution.position_enu_m.forEach((v, j) =>
    near(at60.navPosition[j] + obs.mount.leverENU[j], v, 1e-10),
  );
  assert.ok(
    Math.hypot(
      ...sample(m, 66).position.map(
        (v, i) => v - sample(blind, 66).position[i],
      ),
    ) > 1,
  );
  assert.ok(
    unobserved.result.every(
      (r) => !r.corrected && r.appliedAt === null && r.appliedAtReason && r.solution.position_ecef_m === null,
    ),
  );
  assert.deepEqual(
    run.result.map((r) => r.observations.length),
    [5, 5, 6, 7, 5, 3, 5, 2, 2, 1, 3],
  );
  for (const entry of run.result) {
    if (entry.corrected) {
      const correctedState = sample(m, entry.t);
      assert.deepEqual(correctedState.position, entry.truth.position);
      assert.deepEqual(correctedState.basis, entry.truth.basis);
    }
    for (const hit of entry.observations) {
      const [low, high] = hit.iq_frequency_shift_hz_bounds;
      const predicted = entry.aperture.links.get(hit.name).modelDopplerHz;
      assert.ok(
        low <= predicted && predicted <= high,
        hit.name + " " + entry.utc,
      );
    }
  }
  assert.equal(run.result[8].corrected, false);
  const probe = make(),
    time = 12.333,
    physical = sample(probe, time);
  probe.correct(
    time,
    physical.position.map((v, i) => v + (i === 0 ? 1 : 0)),
  );
  assert.deepEqual(sample(probe, time).position, physical.position);
  near(sample(probe, time).navPosition[0], physical.position[0] + 1, 1e-12);
  assert.deepEqual(sample(probe, time).navVelocity, physical.navVelocity);
  const h = 0.001,
    turning = sample(m, 61.1),
    next = sample(m, 61.1 + h);
  const support = run.trajectory(61.1);
  const left = run.trajectory(61.1 - h),
    right = run.trajectory(61.1 + h);
  support.velocity.forEach((v, i) =>
    near(v, (right.position[i] - left.position[i]) / (2 * h), 0.005),
  );
  assert.notStrictEqual(turning.navVelocity, turning.velocity);
  for (let i = 0; i < 3; i++) {
    near(turning.navVelocity[i], turning.velocity[i], 1e-8);
    near(
      (next.navPosition[i] - turning.navPosition[i]) / h,
      (turning.navVelocity[i] + next.navVelocity[i]) / 2,
      0.001,
    );
  }
});

test("a new off-grid receiver correction invalidates only subsequent mount dynamics", () => {
  const ref = mission(scenario),
    model = mountedModel(antenna);
  const m = dynamicMission(ref, p),
    at = mountTrajectory(m, model);
  const tick = 60.341,
    later = tick + 1.12;
  const before = at(tick - 0.007);
  const unsolved = at(later);
  const fix = m.stateAt(tick).navPosition.map((x, i) => x + (i === 0 ? 2 : 0));
  m.correct(tick, fix);
  assert.deepEqual(at(tick - 0.007), before);
  const after = at(later);
  const other = dynamicMission(ref, p);
  other.correct(tick, fix);
  const independent = mountTrajectory(other, model)(later);
  assert.deepEqual(after, independent);
  assert.ok(Math.abs(after.rotationalLoadN - unsolved.rotationalLoadN) > 1e-4);
  assert.ok(Math.abs(after.bendM - unsolved.bendM) > 1e-6);
  assert.deepEqual(m.stateAt(tick, true).position, m.stateAt(tick).position);
  assert.notDeepEqual(m.stateAt(tick, true).alpha, m.stateAt(tick).alpha);
});

test("vacuum light time closes on the moving antenna in the reception frame", () => {
  const c = 299792458,
    a = 6378137,
    length = 1e6,
    omega = 7.292115e-5;
  // Analytic axial paths remove Earth rotation entirely.
  for (const speed of [-120, 0, 120]) {
    const r = vacuumPath([0, 0, a + length], (t) => [0, 0, a + speed * t]);
    assert.equal(r.status, "available");
    assert.ok(Math.abs(r.transit_s - length / (c + speed)) < 1e-14);
    assert.equal(r.earth_rotation_delta_m, 0);
    assert.ok(Math.abs(r.receiver_motion_delta_m + speed * r.transit_s) < 1e-8);
  }
  for (const sign of [-1, 1]) {
    const sat = [a, sign * length, 0],
      r = vacuumPath(sat, () => [a, 0, 0]);
    // Independent active rotation of the stationary receiver into emission axes.
    const residual = (t) =>
      Math.hypot(
        sat[0] - a * Math.cos(omega * t),
        sat[1] - a * Math.sin(omega * t),
      ) -
      c * t;
    let lo = 0,
      hi = (2 * length) / c;
    for (let i = 0; i < 55; i++) {
      const mid = (lo + hi) / 2;
      if (residual(mid) > 0) lo = mid;
      else hi = mid;
    }
    assert.ok(Math.abs(c * r.transit_s - (c * (lo + hi)) / 2) < 1e-7);
    assert.equal(Math.sign(r.earth_rotation_delta_m), -sign);
    assert.equal(r.receiver_motion_delta_m, 0);
    assert.ok(Math.abs(r.range_m - length - r.earth_rotation_delta_m) < 1e-8);
  }
});
test("light-time diagnostics do not extrapolate an unavailable phase centre or emission", () => {
  for (const r of [
    vacuumPath(null, () => [1, 0, 0]),
    vacuumPath([0, 0, 2], null),
    vacuumPath([0, 0, 2], (t) => (t === 0 ? [0, 0, 1] : null)),
    vacuumPath([0, 0, 2], () => [0, 0, 2]),
    vacuumPath([0, 0, 1e6], (t) => [0, 0, t > 0.002 ? 8e5 : 0]),
  ]) {
    assert.equal(r.status, "unavailable");
    assert.ok(r.reason);
    for (const k of [
      "transit_s",
      "range_m",
      "earth_rotation_delta_m",
      "receiver_motion_delta_m",
      "receiver_at_arrival_ecef_m",
      "emission_in_receive_frame_ecef_m",
    ])
      assert.equal(r[k], null);
  }
});

test("rotating-Earth navigation recovers emission geometry without knowing the receiver clock", () => {
  const epoch = data.epochs[1],
    receiver = data.anchor_ecef_m;
  const sources = Object.values(epoch.positions_ecef_m)
    .filter((p) => Array.isArray(p))
    .slice(0, 5);
  assert.equal(sources.length, 5);
  // Solve in the emission frame by actively rotating the receiver, independently
  // of the passive emitter rotation in the transmitter and navigation solver.
  const c = 299792458,
    omega = 7.292115e-5;
  const exactRange = (s, r) => {
    let lo = 0,
      hi = 0.1;
    for (let i = 0; i < 60; i++) {
      const t = (lo + hi) / 2,
        a = omega * t,
        x = r[0] * Math.cos(a) - r[1] * Math.sin(a),
        y = r[0] * Math.sin(a) + r[1] * Math.cos(a);
      if (Math.hypot(x - s[0], y - s[1], r[2] - s[2]) > c * t) lo = t;
      else hi = t;
    }
    return (c * (lo + hi)) / 2;
  };
  for (const bias of [-100000, 100000]) {
    const rows = sources.map((s, i) => ({
      name: "fixture " + i,
      geometry_source: "decoded_code5",
      fleet_number: i,
      satellite_ecef_m: s,
      utc: epoch.utc,
      latch_tick: 1,
      clock_id: "test",
      pseudorange_m: exactRange(s, receiver) + bias,
      sigma_m: 1,
      propagation_model: rotatingEarth,
    }));
    const solution = solveEarthEpoch(epoch.utc, rows, null);
    assert.equal(solution.rank, 4);
    assert.equal(solution.status, "available");
    assert.ok(
      Math.hypot(...solution.position_ecef_m.map((x, i) => x - receiver[i])) <
        1e-5,
    );
    assert.ok(Math.abs(solution.clock_bias_m - bias) < 1e-5);
    const mix = rows.map((r) => ({ ...r }));
    delete mix[0].propagation_model;
    assert.equal(solveEarthEpoch(epoch.utc, mix, null).position_ecef_m, null);
    assert.ok(
      solveEarthEpoch(epoch.utc, mix, null).missing_inputs.includes(
        "consistent_propagation_model",
      ),
    );
  }
  for (const s of sources) {
    const gradient = stationaryRange(s, receiver).gradient;
    for (let i = 0; i < 3; i++) {
      const hi = receiver.slice(),
        lo = receiver.slice();
      hi[i]++;
      lo[i]--;
      assert.ok(
        Math.abs(gradient[i] - (exactRange(s, hi) - exactRange(s, lo)) / 2) <
          1e-8,
      );
    }
  }
});

test("receive-time path derivative follows both event velocities in independent inertial coordinates", () => {
  // Explicit analytic test trajectories, with the emission origin at t=0.
  const satellite = [7200000, 880000, -700000],
    velocity = [-2300, 6950, 600];
  const receiver = [6350000, -63000, 145000],
    aircraft = [23, -16, 5];
  const at = (p, v, t) => p.map((x, i) => x + v[i] * t);
  const path = vacuumPath(satellite, (t) => at(receiver, aircraft, t));
  const inertial = ([x, y, z], t) => {
    const a = 7.292115e-5 * t;
    return [
      x * Math.cos(a) - y * Math.sin(a),
      x * Math.sin(a) + y * Math.cos(a),
      z,
    ];
  };
  const rangeAtReception = (t) => {
    const x = inertial(at(receiver, aircraft, t), t);
    let emission = t;
    for (let i = 0; i < 8; i++) {
      const s = inertial(at(satellite, velocity, emission), emission);
      emission = t - Math.hypot(...s.map((v, j) => v - x[j])) / 299792458;
    }
    return (t - emission) * 299792458;
  };
  const h = 0.01,
    t = path.transit_s;
  const numerical =
    (rangeAtReception(t + h) - rangeAtReception(t - h)) / (2 * h);
  const rate = arrivalRangeRate(path, velocity, aircraft);
  assert.ok(
    Math.abs(rate - numerical) < 1e-5,
    JSON.stringify({ rate, numerical }),
  );
  assert.equal(arrivalRangeRate(path, null, aircraft), null);
  assert.equal(arrivalRangeRate(path, velocity, null), null);
  assert.equal(arrivalRangeRate(null, velocity, aircraft), null);
});

test("two late receiver innovations retain their ordered covariance and never modify flown states", () => {
  const body = dynamicMission(mission(scenario), p);
  const a = 8,
    b = 10,
    delivery = 12.1;
  const noise = [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ];
  const first = sample(body, a).navPosition.map((x, i) => x + i + 1);
  const second = sample(body, b).navPosition.map((x, i) => x - i - 1);
  const old = sample(body, delivery - 0.01);
  const closing = sample(body, delivery);
  const firstUpdate = conditionOnPosition(
    body.navigationUncertaintyAt(a).state_covariance,
    [1, 2, 3],
    noise,
  );
  const prior = propagateInertialCovariance(firstUpdate.covariance, b - a);
  const residual = second.map(
    (x, i) =>
      x -
      sample(body, b).navPosition[i] -
      firstUpdate.delta[i] -
      (b - a) * firstUpdate.delta[i + 3],
  );
  const secondUpdate = conditionOnPosition(prior, residual, noise);
  body.correctReceiver(a, delivery, first, noise);
  body.correctReceiver(b, delivery, second, noise);
  assert.deepEqual(sample(body, delivery - 0.01), old);
  assert.deepEqual(sample(body, delivery).position, closing.position);
  assert.deepEqual(
    sample(body, delivery, true).navPosition,
    closing.navPosition,
  );
  for (let i = 0; i < 3; i++)
    near(
      sample(body, delivery).navPosition[i] - closing.navPosition[i],
      firstUpdate.delta[i] +
        (delivery - a) * firstUpdate.delta[i + 3] +
        secondUpdate.delta[i] +
        (delivery - b) * secondUpdate.delta[i + 3],
      1e-9,
    );
  assert.deepEqual(
    body.navigationUncertaintyAt(delivery).state_covariance,
    propagateInertialCovariance(secondUpdate.covariance, delivery - b),
  );
  assert.throws(
    () => body.correctReceiver(b, delivery + 1, second, noise),
    /时间/,
  );
});
