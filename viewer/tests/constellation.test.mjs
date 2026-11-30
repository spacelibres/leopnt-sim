import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import { constellationIndex } from "../web/reports/constellation.mjs";
import { tangentFrame } from "../web/reports/navigation.mjs";
import { localHorizon } from "../web/reports/geoid.mjs";
import { mountedModel } from "../web/reports/antenna-fem.mjs";

const read = (path) =>
  JSON.parse(readFileSync(new URL("../web/reports/" + path, import.meta.url)));
const navigation = read("navigation-case.json");
const data = read("constellation.json");
const utc = navigation.epochs[0].utc;
const anchor = navigation.anchor_ecef_m;
const frame = tangentFrame(anchor);

test("catalog uses only exact states and assesses the local sky only with an observer", () => {
  const index = constellationIndex(data);
  const rows = data.epochs[utc];
  assert.ok(index.listed > 10000);
  assert.ok(
    rows.length > 10000,
    "bundled flight epoch contains over 10,000 exact OCM positions",
  );
  const layer = index.at(utc, frame, null);
  assert.equal(layer.count, rows.length);
  assert.equal(layer.vertices.length, rows.length * 9);
  assert.equal(layer.above, null);
  const at = index.at(utc.replace(".000000Z", "Z"), frame, anchor);
  const up = localHorizon(anchor).axes[2];
  const above = rows.filter(
    ([, x, y, z]) =>
      (x - anchor[0]) * up[0] +
        (y - anchor[1]) * up[1] +
        (z - anchor[2]) * up[2] >
      0,
  ).length;
  assert.equal(at.above, above);
  assert.equal(at.passes, null);
  assert.equal(at.count + at.missing, index.listed);
  assert.equal(
    at.outsideCoverage + at.betweenSamples + at.missingFiles,
    at.missing,
  );
  assert.equal(
    index.at(utc.replace(".000000Z", ".000000001Z"), frame, anchor),
    null,
  );
  for (const [name, position] of Object.entries(
    navigation.epochs[0].positions_ecef_m,
  )) {
    const row = rows.find((r) => data.objects[r[0]] === name);
    assert.deepEqual(row.slice(1), position);
  }
});

test("duplicate, unknown and unsourced satellite states cannot add a point", () => {
  assert.throws(() => constellationIndex({ ...data, ccsds_ocm_version: null }));
  const row = data.epochs[utc][0];
  const name = data.objects[row[0]],
    source = data.sources[name];
  for (const [rows, sources] of [
    [[row, row], data.sources],
    [[[-1, ...row.slice(1)]], data.sources],
    [[row], {}],
    [[row], { [name]: { ...source, message_id: "wrong object" } }],
    [[row], { [name]: { ...source, stop_utc: source.start_utc } }],
  ]) {
    assert.throws(() =>
      constellationIndex({ ...data, epochs: { [utc]: rows }, sources }),
    );
  }
  const empty = constellationIndex({ ...data, epochs: { [utc]: [] } });
  assert.equal(empty.at(utc, frame, anchor).above, null);
});

test("compares two distinct OCM byte revisions only at the same exact covered instant", () => {
  const name = Object.keys(data.archive_revisions)[0];
  const rev = data.archive_revisions[name];
  const i = data.objects.indexOf(name);
  const row = data.epochs[utc].find(([j]) => j === i);
  const at = revision => constellationIndex({ ...data, objects: [name], epochs: {
    [utc]: [[0, ...row.slice(1)]],
  }, archive_revisions: { [name]: revision } }).at(utc.replace(".000000Z", "Z"), frame, null).record(0);
  const expected = Math.hypot(...rev.positions_ecef_m[utc].map((x, k) => x - row[k + 1]));
  assert.equal(at(rev).archiveComparison.separation_m, expected);
  const single = at(undefined).archiveComparison;
  assert.equal(single.separation_m, null);
  assert.equal(single.status, "unavailable");
  assert.ok(single.reason);
  for (const revision of [
    { ...rev, source: data.sources[name] },
    { ...rev, source: { ...rev.source, message_id: data.objects.find(n => n !== name) + "_0" } },
    { ...rev, source: { ...rev.source, stop_utc: rev.source.start_utc } },
    { ...rev, exact_epochs: [] }, { ...rev, positions_ecef_m: null },
    { ...rev, positions_ecef_m: { [utc.replace(".000000Z", ".000000001Z")]: row.slice(1) } },
    { ...rev, positions_ecef_m: { [utc]: row.slice(1), [utc.replace(".000000Z", "Z")]: row.slice(1) } },
  ]) {
    const record = at(revision);
    assert.equal(record.archiveComparison.status, "unavailable");
    assert.equal(record.archiveComparison.separation_m, null);
    assert.ok(record.archiveComparison.reason);
    assert.deepEqual(record.position, row.slice(1));
  }
});

test("a navigation ring requires the same object, OCM revision, position and snapshot instant", () => {
  const rows = data.epochs[utc].slice(0, 2);
  const index = constellationIndex({ ...data, epochs: { [utc]: rows } });
  const [i, ...position] = rows[1],
    name = data.objects[i],
    source = data.sources[name];
  const mark = { name, source, position, utc: utc.replace(".000000Z", "Z") };
  const rings = (entry) =>
    index.at(utc, frame, anchor, null, null, null, new Map([[name, entry]]))
      .navigationRows;
  assert.deepEqual(rings(mark), [1]);
  for (const changed of [
    { ...mark, name: data.objects[rows[0][0]] },
    { ...mark, source: null },
    { ...mark, position: null },
    { ...mark, source: { ...source, sha256: "0".repeat(64) } },
    { ...mark, source: { ...source, message_id: name + "_other" } },
    { ...mark, utc: utc.replace(".000000Z", ".000000001Z") },
    { ...mark, position: position.map((v) => v + 1) },
  ])
    assert.deepEqual(rings(changed), []);
});

// Diagnostic port and poses deliberately exercise a significant lever sweep.
const port = mountedModel({
  mountYawPitchRollDeg: [0, 0, 0],
  spanM: 0.18,
  rigidityNm2: 0.6,
  tipMassKg: 0.045,
  dampingRatio: 0.035,
  mountHeightM: 0.16,
  widthM: 0.02,
  heightM: 0.01,
  frequencyHz: 11.7e9,
  thresholdDb: -12,
});
const mount = {
  axes: [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ],
  leverENU: [0.18, 0, 0.16],
  bodyPositionSigmaM: [12, 8, 6],
};

test("the catalogue uses each signal's arrival pose and separates geometry from configured waveforms", () => {
  const index = constellationIndex(data);
  const emitters = new Set(navigation.sources.map(s => s.object));
  // Explicit turning and translating virtual port. Integrate the light time
  // independently below, directly from each printed emission position.
  const mountAt = t => ({
    position: [50 * t, 0, 0],
    axes: [[1, 0, 0], [0, Math.cos(110 * t), Math.sin(110 * t)], [0, -Math.sin(110 * t), Math.cos(110 * t)]],
  });
  const layer = index.at(utc, frame, anchor, mountAt(0), port, null, null, {mountAt, emitters});
  layer.arrivals.advance(0);
  assert.equal(layer.arrivals.summary, null);
  layer.arrivals.advance(Infinity);
  let above = 0, passing = 0, configured = 0, changed = 0;
  for (const [i, [id, x, y, z]] of data.epochs[utc].entries()) {
    let tau = 0, delta, site;
    for (let k = 0; k < 6; k++) {
      site = frame.toECEF([50 * tau, 0, 0]);
      const a = 7.292115e-5 * tau;
      delta = [x * Math.cos(a) + y * Math.sin(a) - site[0],
        y * Math.cos(a) - x * Math.sin(a) - site[1], z - site[2]];
      tau = Math.hypot(...delta) / 299792458;
    }
    const up = localHorizon(site).axes[2];
    const visible = delta.reduce((sum, v, j) => sum + v * up[j], 0) > 0;
    if (visible) above++;
    const ray = frame.vectorToENU(delta).map(v => v / Math.hypot(...delta));
    const s = Math.sin(110 * tau), c = Math.cos(110 * tau);
    const local = [ray[0], c * ray[1] + s * ray[2], c * ray[2] - s * ray[1]];
    const pass = visible && local[2] > 0 && port.port.relativePower(local) >= 10 ** (port.params.thresholdDb / 10);
    if (pass) {
      passing++;
      if (emitters.has(data.objects[id])) configured++;
    }
    const coloredPass = layer.arrivals.vertices[i * 9 + 3] === 1;
    assert.equal(coloredPass, pass);
    if (coloredPass)
      assert.equal(layer.arrivals.vertices[i * 9 + 4], Math.fround(emitters.has(data.objects[id]) ? 0.8 : 0.54));
    if (coloredPass !== (layer.vertices[i * 9 + 3] === 1)) changed++;
    if (emitters.has(data.objects[id])) {
      const arrival = layer.arrivals.at(i);
      assert.ok(Math.abs(arrival.transit_s - tau) <= 1e-14);
      assert.equal(arrival.passes, pass);
    }
  }
  assert.ok(changed > 0 && configured > 0 && passing > configured);
  assert.deepEqual(layer.arrivals.summary, {
    diagnostic: true, provenance: "derived", above, passes: passing,
    passing_with_allocation: configured, passing_without_allocation: passing - configured,
    pose_count_bounds: null, pose_bounds_reason: "缺少有效的姿态转角上限", unassessed_count: 0, reason: null,
    support_comparison: {status: "unavailable", paired_count: 0, rigid_pass_count: null,
      gained_count: null, lost_count: null, reason: "缺少同机体的刚性支架对照轨迹"},
  });
});

test("missing arrival pose, epoch rows or allocation inventory keep dependent counts unknown", () => {
  const row = data.epochs[utc].find(([, ...xyz]) => localHorizon(anchor).lookAt(xyz).elevation_rad > 0);
  const scan = (rows, mountAt, emitters) => {
    const layer = constellationIndex({ ...data, epochs: { [utc]: rows } })
      .at(utc, frame, anchor, mount, port, null, null, { mountAt, emitters });
    layer.arrivals.advance(Infinity);
    return layer.arrivals;
  };
  const fixed = { ...mount, position: [0, 0, 0] };
  const ended = scan([row], t => t === 0 ? fixed : null, new Set());
  assert.equal(ended.summary.passes, null);
  assert.equal(ended.summary.above, null);
  assert.equal(ended.at(0).receiver_ecef_m, null);
  assert.ok(ended.at(0).reason);
  const missingAxes = scan([row], () => ({position: fixed.position}), new Set());
  assert.equal(missingAxes.summary.above, 1);
  assert.equal(missingAxes.summary.passes, null);
  const belowHorizon = data.epochs[utc].find(([, ...xyz]) => localHorizon(anchor).lookAt(xyz).elevation_rad < 0);
  const blocked = scan([belowHorizon], () => ({position: fixed.position}), new Set()).at(0);
  assert.equal(blocked.passes, false);
  assert.equal(blocked.relative_power, null);
  assert.match(blocked.reason, /天线三轴/);
  const invalidLoad = scan([row], t => {
    if (t > 0) throw new RangeError("结构挠度超出适用范围");
    return fixed;
  }, new Set());
  assert.equal(invalidLoad.summary.above, null);
  assert.equal(invalidLoad.summary.unassessed_count, 1);
  assert.match(invalidLoad.at(0).reason, /挠度/);
  assert.equal(scan([], () => fixed, new Set()).summary.passes, null);
  const noList = scan([row], () => fixed, null);
  assert.notEqual(noList.summary.passes, null);
  assert.equal(noList.summary.passing_with_allocation, null);
  assert.equal(noList.summary.passing_without_allocation, null);
});

test("arrival count bounds use the pose at each transit and allow for absent exact OCM rows", () => {
  const index = constellationIndex(data);
  const at = (t, perturb = 0) => {
    const a = 65 * t + perturb;
    return {
      axes: [[1,0,0], [0,Math.cos(a),Math.sin(a)], [0,-Math.sin(a),Math.cos(a)]],
      position: [60*t, 0, 0], leverENU: [0,0,0], bodyPositionSigmaM: [2,1,3],
    };
  };
  const sky = (deg, mountAt, idx = index) => {
    const scan = idx.at(utc, frame, anchor, at(0), port, deg, null, {mountAt}).arrivals;
    scan.advance(Infinity);
    return scan.summary;
  };
  const { pose_count_bounds: bounds } = sky(5, t => at(t));
  assert.ok(bounds.minimum_count > 0);
  for (const angle of [-5, 0, 5]) {
    const moved = sky(null, t => at(t, Math.PI * angle / 180));
    assert.ok(bounds.minimum_count <= moved.passes && moved.passes <= bounds.maximum_count);
  }
  const fixed = t => ({...at(t), bodyPositionSigmaM: [0,0,0]});
  const exact = sky(0, fixed);
  assert.deepEqual(exact.pose_count_bounds, {minimum_count: exact.passes, maximum_count: exact.passes});
  const partial = constellationIndex({ ...data, epochs: {[utc]: data.epochs[utc].slice(1)} });
  const oneMissing = sky(0, fixed, partial);
  assert.deepEqual(oneMissing.pose_count_bounds, {minimum_count: oneMissing.passes, maximum_count: oneMissing.passes + 1});
  const unavailable = sky(5, t => ({...at(t), bodyPositionSigmaM: t === 0 ? [0,0,0] : null}));
  assert.equal(unavailable.pose_count_bounds, null);
  assert.match(unavailable.pose_bounds_reason, /位置 1σ/);
});

test("catalogue port bounds enclose independently moved WGS84 horizons and rotated antennas", () => {
  const index = constellationIndex(data);
  const baseline = index.at(utc, frame, anchor, mount, port, 5);
  const bounds = baseline.poseThresholdBounds;
  assert.equal(bounds.status, "available");
  assert.ok(bounds.minimum_count > 0 && bounds.minimum_count < baseline.passes);
  assert.ok(
    bounds.maximum_count > baseline.passes &&
      bounds.maximum_count < baseline.count,
  );
  const candidates = Array.from(
    { length: baseline.count },
    (_, i) => baseline.record(i).poseThresholdState,
  );
  const certain = candidates.filter((s) => s === "passes").length;
  const uncertain = candidates.filter((s) => s === "unresolved").length;
  assert.ok(
    certain <= bounds.minimum_count &&
      bounds.maximum_count <= certain + uncertain,
  );
  assert.ok(bounds.maximum_count - bounds.minimum_count < uncertain);
  const dot = (a, b) => a.reduce((sum, v, i) => sum + v * b[i], 0);
  const level = 10 ** (port.params.thresholdDb / 10);
  const unrestricted = index.at(utc, frame, anchor, mount, port, 180);
  for (const [sky, turns, displacement] of [
    [baseline, [-5, 0, 0], [12, 0, 0]],
    [baseline, [0, 3, 0], [0, 8, 0]],
    [baseline, [2, -1, 2], [0, 0, -6]],
    [unrestricted, [180, 0, 0], [0, 0, 6]],
    [unrestricted, [0, 90, 90], [-12, 0, 0]],
  ]) {
    // Independent coordinate-plane rotations (roll, pitch, yaw).
    const rotate = (v) => {
      const out = [...v];
      for (const [axis, degrees] of turns.entries()) {
        const a = (axis + 1) % 3,
          b = (axis + 2) % 3;
        const rad = (degrees * Math.PI) / 180,
          x = out[a],
          y = out[b];
        out[a] = x * Math.cos(rad) - y * Math.sin(rad);
        out[b] = x * Math.sin(rad) + y * Math.cos(rad);
      }
      return out;
    };
    const offset = rotate(mount.leverENU).map(
      (v, i) => displacement[i] + v - mount.leverENU[i],
    );
    const receiver = frame.toECEF(offset);
    const up = localHorizon(receiver).axes[2];
    const axes = mount.axes.map(rotate);
    let passes = 0;
    for (let i = 0; i < sky.count; i++) {
      const { position, poseThresholdState } = sky.record(i);
      const delta = position.map((v, j) => v - receiver[j]);
      const ray = frame.vectorToENU(delta).map((v) => v / Math.hypot(...delta));
      const local = axes.map((axis) => dot(axis, ray));
      const hit =
        dot(up, delta) > 0 &&
        local[2] > 0 &&
        port.port.relativePower(local) >= level;
      if (hit) passes++;
      if (poseThresholdState === "passes") assert.equal(hit, true);
      if (poseThresholdState === "excluded") assert.equal(hit, false);
    }
    assert.ok(
      sky.poseThresholdBounds.minimum_count <= passes &&
        passes <= sky.poseThresholdBounds.maximum_count,
    );
  }
  const fixed = index.at(
    utc,
    frame,
    anchor,
    { ...mount, bodyPositionSigmaM: [0, 0, 0] },
    {
      ...port,
      params: { ...port.params, budget: { sensitivityDbm: 0 } },
    },
    0,
  );
  assert.equal(fixed.poseThresholdBounds.minimum_count, fixed.passes);
  assert.equal(fixed.poseThresholdBounds.maximum_count, fixed.passes);
  assert.equal(fixed.passes, baseline.passes);
  const thresholdDb = -28.7,
    power = 10 ** (thresholdDb / 10);
  const equality = index.at(
    utc,
    frame,
    anchor,
    { ...mount, bodyPositionSigmaM: [0, 0, 0] },
    {
      params: { thresholdDb },
      port: {
        relativePower: () => power,
        frontAmplitudeBounds: () => [Math.sqrt(power), Math.sqrt(power)],
      },
    },
    0,
  );
  assert.ok(equality.passes > 0);
  assert.equal(equality.poseThresholdBounds.minimum_count, equality.passes);
  assert.equal(equality.poseThresholdBounds.maximum_count, equality.passes);
});

test("missing pose inputs withhold bounds; an absent catalogue orbit can only widen the upper bound", () => {
  const rows = data.epochs[utc];
  const subset = (list) =>
    constellationIndex({ ...data, epochs: { [utc]: list } });
  const index = subset(rows.slice(1));
  const partial = index.at(
    utc,
    frame,
    anchor,
    { ...mount, bodyPositionSigmaM: [0, 0, 0] },
    port,
    0,
  );
  assert.equal(partial.missing, 1);
  assert.equal(partial.poseThresholdBounds.minimum_count, partial.passes);
  assert.equal(partial.poseThresholdBounds.maximum_count, partial.passes + 1);
  assert.ok(partial.poseThresholdBounds.missing_inputs.length);
  for (const [idx, observer, pose, model, angle] of [
    [index, anchor, mount, port, null],
    [index, anchor, mount, port, -1],
    [index, null, mount, port, 5],
    [index, anchor, { ...mount, axes: null }, port, 5],
    [index, anchor, { ...mount, leverENU: null }, port, 5],
    [index, anchor, { ...mount, bodyPositionSigmaM: null }, port, 5],
    [
      index,
      anchor,
      mount,
      { params: port.params, port: { relativePower: port.port.relativePower } },
      5,
    ],
    [subset([]), anchor, mount, port, 5],
  ]) {
    const sky = idx.at(utc, frame, observer, pose, model, angle);
    const bounds = sky.poseThresholdBounds;
    assert.equal(bounds.status, "unavailable");
    assert.equal(bounds.minimum_count, null);
    assert.equal(bounds.maximum_count, null);
    assert.ok(bounds.missing_inputs.length && bounds.reason);
    if (sky.count) assert.equal(sky.record(0).poseThresholdState, null);
  }
});

test("horizontal displacement can bring an OCM object above a previously tangent WGS84 horizon", () => {
  // Set up a diagnostic equatorial observer 1 m below the visibility boundary
  // for an actual OCM row. At this longitude the satellite is to the west.
  const equatorialRadius = 6378137;
  const [id, x, y] = data.epochs[utc].find(
    ([, x, y]) => Math.hypot(x, y) > equatorialRadius + 200000,
  );
  const longitude =
    Math.atan2(y, x) + Math.acos((equatorialRadius - 1) / Math.hypot(x, y));
  const origin = [
    equatorialRadius * Math.cos(longitude),
    equatorialRadius * Math.sin(longitude),
    0,
  ];
  const local = tangentFrame(origin);
  const name = data.objects[id],
    row = data.epochs[utc].find((r) => r[0] === id);
  const index = constellationIndex({
    ...data,
    objects: [name],
    sources: { [name]: data.sources[name] },
    epochs: { [utc]: [[0, ...row.slice(1)]] },
  });
  const west = {
    ...mount,
    leverENU: [0, 0, 0],
    bodyPositionSigmaM: [100, 0, 0],
    axes: [
      [0, 0, 1],
      [0, 1, 0],
      [-1, 0, 0],
    ],
  };
  const sky = index.at(utc, local, origin, west, port, 0);
  assert.equal(sky.above, 0);
  assert.equal(sky.record(0).poseThresholdState, "unresolved");
  assert.equal(sky.poseThresholdBounds.minimum_count, 0);
  assert.equal(sky.poseThresholdBounds.maximum_count, 1);
  assert.equal(
    index.at(utc, local, local.toECEF([-100, 0, 0]), west, port).passes,
    1,
  );
});

test("one displaced phase centre sets the OCM, antenna, raw broadcast and gated horizons", async () => {
  const { apertureAtEpoch } = await import("../web/reports/antenna-fem.mjs");
  const { transmitEpoch } = await import("../web/reports/navigation.mjs");
  const { buildBroadcastReference, prepareBroadcast } = await import(
    "../web/reports/broadcast.mjs"
  );
  const { flightPoseEnvelope } = await import(
    "../web/reports/earth-flight.mjs"
  );
  // Analytic diagnostic at the equator. After moving east, the local ellipsoid
  // normal is proportional to [a, 2000, 0] in ECEF. Both masks change sign.
  const a = 6378137;
  const origin = [0, 0, 0],
    position = [2000, 0, 0],
    axes = [
      [1, 0, 0],
      [0, 0, -1],
      [0, 1, 0],
    ];
  const basis = [
    [1, 0, 0],
    [0, 0, 1],
    [0, -1, 0],
  ];
  const local = tangentFrame([a, 0, 0]),
    rx = local.toECEF(position);
  const ids = data.objects.slice(0, 2);
  const rays = [
    [2500000, 1000000, -300],
    [-2500000, 1000000, 300],
  ];
  const sats = rays.map((ray) =>
    local.toECEF(ray.map((v, j) => v + position[j])),
  );
  const rows = sats.map((r, i) => [i, ...r]);
  const catalog = constellationIndex({
    ...data,
    objects: ids,
    epochs: { [utc]: rows },
  });
  const mount = {
    position,
    velocity: origin,
    axes,
    leverENU: origin,
    bodyPositionSigmaM: origin,
  };
  const truth = { position, basis, sigma: origin };
  const model = { ...port, params: { ...port.params, thresholdDb: -100 } };
  const epoch = {
    utc,
    positions_ecef_m: Object.fromEntries(ids.map((n, i) => [n, sats[i]])),
    velocities_ecef_m_s: Object.fromEntries(ids.map((n) => [n, origin])),
  };
  const ap = apertureAtEpoch(epoch, local, mount, model, () => mount);
  const sky = catalog.at(utc, local, rx, mount, model, 0);
  assert.equal(sky.above, 1);
  assert.equal(sky.passes, 1);
  const sources = ids.map((name, i) => ({ name, position: local(sats[i]) }));
  const frozen = flightPoseEnvelope(
    { truth, mount, receptionSources: sources },
    local,
    model,
    0,
  );
  assert.deepEqual([frozen.minimum_count, frozen.maximum_count], [1, 1]);
  assert.equal(
    flightPoseEnvelope(
      { truth, mount, receptionSources: sources },
      null,
      model,
      0,
    ).minimum_count,
    null,
  );
  const tape = readFileSync(
    new URL("../web/reports/broadcast-reference.ci16le", import.meta.url),
  );
  const ref = await buildBroadcastReference(navigation.broadcast, tape);
  for (const [i, ray] of rays.entries()) {
    const range = Math.hypot(...ray);
    const cos = a / Math.hypot(a, 2000),
      sin = 2000 / Math.hypot(a, 2000);
    const u = cos * ray[2] + sin * ray[0],
      e = cos * ray[0] - sin * ray[2];
    const elevation = Math.atan2(u, Math.hypot(e, ray[1]));
    const az = (Math.atan2(e, ray[1]) + 2 * Math.PI) % (2 * Math.PI);
    const sight = sky.sightAt(i);
    assert.ok(Math.abs(sight.look.range_m - range) < 1e-8);
    assert.ok(Math.abs(sight.look.elevation_rad - elevation) < 1e-13);
    assert.ok(Math.abs(sight.look.azimuth_rad - az) < 1e-13);
    assert.ok(
      Math.abs(sight.off_boresight_rad - Math.acos(ray[1] / range)) < 1e-13,
    );
    assert.equal(sight.passes_threshold, i === 0);
    assert.equal(sight.look.elevation_rad > 0, i === 0);
    assert.equal(ap.links.get(ids[i]).aboveHorizon, i === 0);
    assert.equal(ap.links.get(ids[i]).pssReception.aboveHorizon, i === 0);
    const noAxes = catalog.at(utc, local, rx, null, model).sightAt(i);
    assert.deepEqual(noAxes.look, sight.look);
    assert.equal(noAxes.relative_power, null);
    assert.equal(noAxes.off_boresight_rad, null);
    if (!i) assert.equal(noAxes.passes_threshold, null);
  }
  for (const aperture of [ap, null]) {
    const settings = { sigma: 1, bias: 0, seed: 17, aperture };
    const packet = transmitEpoch(
      epoch,
      local,
      truth,
      settings,
      navigation.pulse,
      0,
    );
    assert.deepEqual(
      packet.channels.map((c) => c.name),
      [ids[0]],
    );
    const { frame: f } = prepareBroadcast(
      epoch,
      local,
      truth,
      settings,
      ref,
      0,
    );
    const view = new DataView(f.bytes.buffer);
    const active = f.lanes.filter((_, i) =>
      Array.from({ length: f.samples }, (_, t) =>
        view.getInt32(4 * (t * f.lanes.length + i), true),
      ).some(Boolean),
    );
    assert.deepEqual(
      active.map((l) => l.name),
      [ids[0]],
    );
  }
  const noObserver = catalog.at(utc, local, null, mount, model).sightAt(0);
  assert.equal(noObserver.look, null);
  assert.match(noObserver.reason, /地平面/);
  const unknown = { ...truth, position: null };
  const settings = { sigma: 1, bias: 0, seed: 17 };
  assert.equal(
    transmitEpoch(epoch, local, unknown, settings, navigation.pulse, 0).status,
    "unavailable",
  );
  const { frame: empty } = prepareBroadcast(
    epoch,
    local,
    unknown,
    settings,
    ref,
    0,
  );
  assert.equal(empty.antenna_port.bytes, null);
  assert.equal(empty.unavailable_lanes.length, 2);
  assert.match(empty.unavailable_lanes[0].reason, /地平面/);
});

test("catalogue sky preserves real zeros and withholds unavailable bearing, direction and port response", () => {
  const a = 6378137,
    rx = [a, 0, 0],
    frame = tangentFrame(rx);
  const rows = [
    [0, a + 500000, 0, 0],
    [1, a, 500000, 0],
    [2, ...rx],
  ];
  const index = constellationIndex({
    ...data,
    objects: data.objects.slice(0, 3),
    epochs: { [utc]: rows },
  });
  const sky = index.at(utc, frame, rx, mount, port);
  const zenith = sky.sightAt(0);
  assert.equal(zenith.look.azimuth_rad, null);
  assert.match(zenith.look.azimuth_reason, /水平投影/);
  assert.equal(zenith.look.elevation_rad, Math.PI / 2);
  assert.equal(zenith.off_boresight_rad, 0);
  assert.equal(zenith.passes_threshold, true);
  const horizontal = sky.sightAt(1);
  assert.equal(horizontal.look.elevation_rad, 0);
  assert.equal(horizontal.look.azimuth_rad, Math.PI / 2);
  assert.equal(horizontal.passes_threshold, false);
  assert.equal(sky.sightAt(2).look, null);
  assert.equal(sky.above, null);
  assert.equal(sky.passes, null);
  assert.match(sky.sightAt(2).reason, /视线/);
  const absent = index.at(utc, frame, rx, mount, null).sightAt(0);
  assert.equal(absent.relative_power, null);
  assert.equal(absent.passes_threshold, null);
  assert.equal(absent.off_boresight_rad, 0);
  assert.match(absent.reason, /方向响应/);
  const noThreshold = index
    .at(utc, frame, rx, mount, { port: port.port })
    .sightAt(0);
  assert.ok(noThreshold.relative_power > 0);
  assert.equal(noThreshold.passes_threshold, null);
  assert.match(noThreshold.reason, /门限/);
  const onlyZenith = constellationIndex({
    ...data,
    objects: [data.objects[0]],
    epochs: { [utc]: [rows[0]] },
  });
  const badPort = { ...port, port: { ...port.port, relativePower: () => NaN } };
  const unknown = onlyZenith.at(utc, frame, rx, mount, badPort, 0);
  assert.equal(unknown.above, 1);
  assert.equal(unknown.passes, null);
  assert.equal(unknown.sightAt(0).relative_power, null);
  assert.equal(unknown.poseThresholdBounds.maximum_count, null);
  assert.equal(unknown.poseThresholdBounds.status, "unavailable");
});

test("the archive receipt is shown only for its matching manifest, version and counts", async () => {
  const {archiveVerification} = await import("../web/reports/constellation.mjs");
  const load = n => JSON.parse(readFileSync(new URL("../web/reports/" + n, import.meta.url)));
  const report = load("ocm-verification.json");
  for (const n of ["constellation.json", "overlap-constellation.json"]) {
    const index = load(n);
    const text = archiveVerification(report, index);
    assert.match(text, /11,187 份 OCM/);
    assert.match(text, /56,185,989,606 字节/);
    assert.match(text, /11,183 星/);
    assert.equal(archiveVerification(null, index), null);
    for (const changes of [{official_manifest_sha256: null}, {ccsds_ocm_version: "unknown"},
      {downloaded_objects:null}, {bytes_in_complete_ocm_files:null}, {missing_downloads:null},
      {verified_message_metadata_count:report.downloaded_objects+1}, {listed_in_frozen_official_manifest:null}])
      assert.equal(archiveVerification({...report,...changes}, index), null);
  }
});

test("paired support comparison uses both light times and preserves transitions even when their net count is small", () => {
  // Synthetic receiver trajectories on the exact archived sky. Different
  // offsets make reusing either arrival time detectable. No RF inputs.
  const turn = (a,w,p) => t => {
    const b = a + w*t, c = Math.cos(b), s = Math.sin(b);
    return {position:p.map((x,i)=>x*(1+t)),axes:[[1,0,0],[0,c,s],[0,-s,c]]};
  };
  const flex = turn(0.45,5,[31,-9,5]), rigid = turn(-0.45,-7,[-23,12,-3]);
  const idx = constellationIndex(data);
  const scan = (rows, flexAt=flex, rigidAt=rigid) => {
    const layer = (rows === data.epochs[utc] ? idx : constellationIndex({...data,epochs:{[utc]:rows}}))
      .at(utc,frame,anchor,flex(0),port,null,null,{mountAt:flexAt,rigidMountAt:rigidAt});
    layer.arrivals.advance(Infinity);
    return layer.arrivals;
  };
  const rows = data.epochs[utc], result = scan(rows);
  const oracle = (xyz, poseAt) => {
    let dt = 0, delta, site, pose;
    for (let i=0;i<10;i++) {
      const a = 7.292115e-5*dt, c = Math.cos(a), s = Math.sin(a);
      const emit = [c*xyz[0]+s*xyz[1],-s*xyz[0]+c*xyz[1],xyz[2]];
      pose=poseAt(dt); site=frame.toECEF(pose.position);
      delta=emit.map((v,k)=>v-site[k]); dt=Math.hypot(...delta)/299792458;
    }
    const dot = (a,b)=>a.reduce((sum,v,k)=>sum+v*b[k],0);
    const ray=frame.vectorToENU(delta).map(v=>v/Math.hypot(...delta));
    const local=pose.axes.map(v=>dot(v,ray));
    return {dt,range:Math.hypot(...delta), pass:dot(localHorizon(site).axes[2],delta)>0 &&
      local[2]>0 && port.port.relativePower(local)>=10**(port.params.thresholdDb/10)};
  };
  let rCount=0, gains=0, losses=0;
  const markers=[];
  for(const [i,[, ...xyz]] of rows.entries()) {
    const f=oracle(xyz,flex), r=oracle(xyz,rigid);
    if(r.pass) rCount++;
    if(f.pass===r.pass) continue;
    const a=result.at(i);
    assert.equal(a.threshold_change,f.pass?"gained":"lost");
    assert.equal(result.changedRows.get(i),a.threshold_change);
    assert.ok(Math.abs(a.transit_s-f.dt)<5e-15 && Math.abs(a.rigid_support.transit_s-r.dt)<5e-15);
    assert.ok(Math.abs(a.path_change_m-(f.range-r.range))<2e-8);
    if(f.pass) gains++; else losses++;
    markers.push(...frame(xyz).map(v=>v/1e6),...(f.pass?[0.5,1,0.32]:[1,0.37,0.35]),0,0,0);
  }
  assert.ok(gains>0 && losses>0);
  assert.deepEqual(result.flexureMarkers,new Float32Array(markers));
  assert.deepEqual(result.summary.support_comparison,{status:"available", paired_count:rows.length,
    rigid_pass_count:rCount, gained_count:gains, lost_count:losses,reason:null});
  assert.equal(rCount+gains-losses,result.summary.passes);
  const partial=scan(rows.slice(0,15), flex, t=>t>0?null:rigid(t));
  assert.equal(partial.at(0).path_change_m,null);
  assert.equal(partial.at(0).threshold_change,null);
  assert.equal(partial.summary.support_comparison.gained_count,null);
  assert.equal(partial.summary.support_comparison.rigid_pass_count,null);
  assert.deepEqual(partial.summary.passes,scan(rows.slice(0,15)).summary.passes);
  const subset=rows.slice(0,15);
  const times=subset.map(([, ...xyz])=>oracle(xyz,rigid).dt).sort((a,b)=>a-b);
  const deadline=(times[6]+times[7])/2;
  const interrupted=scan(subset,flex,t=>t<=deadline?rigid(t):null);
  assert.equal(interrupted.summary.support_comparison.paired_count,7);
  assert.equal(interrupted.summary.support_comparison.lost_count,null);
  assert.equal(interrupted.summary.support_comparison.gained_count,null);
  for (const i of interrupted.changedRows.keys()) assert.notEqual(interrupted.at(i).rigid_support.look,null);
  const equal=scan(rows.slice(0,15),flex,flex);
  assert.equal(equal.summary.support_comparison.lost_count,0);
  assert.equal(equal.summary.support_comparison.gained_count,0);
  assert.equal(equal.at(0).path_change_m,0);
  assert.equal(scan([]).summary.support_comparison.rigid_pass_count,null);
});
