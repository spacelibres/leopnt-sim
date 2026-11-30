import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import {
  mission,
  sample,
  scenario,
  dot,
  cross,
} from "../web/reports/flight-model.mjs";
import {
  transmitEpoch,
  receiveEpoch,
  receivePulse,
  solveEarthEpoch,
  compareNavigationEllipsoid,
  solveEpoch,
  tangentFrame,
} from "../web/reports/navigation.mjs";
const data = JSON.parse(
  readFileSync(new URL("../web/reports/navigation-case.json", import.meta.url)),
);

test("a matched reference is compared along the rotated navigation ellipsoid", () => {
  const fix = [1000, -2000, 3000];
  const q = Math.SQRT1_2;
  const solution = {
    status: "available",
    rank: 4,
    position_ecef_m: fix,
    uncertainty: {
      axes: [4, 2, 1],
      principal_directions_ecef: [
        [q, q, 0],
        [-q, q, 0],
        [0, 0, 1],
      ],
    },
  };
  const offset = (v) => fix.map((n, i) => n + v[i]);
  const check = compareNavigationEllipsoid(solution, offset([2, 0, 0]));
  // In ECEF, the inverse position covariance has xx = (1/16 + 1/4)/2.
  const expectedRadius = Math.sqrt(32 / 5);
  assert.ok(Math.abs(check.radial_boundary_m - expectedRadius) < 1e-13);
  assert.ok(Math.abs(check.normalized_distance - 2 / expectedRadius) < 1e-13);
  assert.equal(check.inside_or_on, true);
  assert.equal(
    compareNavigationEllipsoid(solution, offset([0, 0, 1])).inside_or_on,
    true,
  );
  assert.equal(
    compareNavigationEllipsoid(solution, offset([0, 0, 2])).inside_or_on,
    false,
  );
  const exact = compareNavigationEllipsoid(solution, fix);
  assert.equal(exact.normalized_distance, 0);
  assert.equal(exact.radial_boundary_m, null);
  assert.ok(exact.reason);
  for (const invalid of [
    [solution, null],
    [{ ...solution, rank: 3 }, fix],
    [{ ...solution, status: "underdetermined" }, fix],
    [{ ...solution, uncertainty: null }, fix],
    [
      {
        ...solution,
        uncertainty: { ...solution.uncertainty, axes: [4, 0, 1] },
      },
      fix,
    ],
    [
      {
        ...solution,
        uncertainty: {
          ...solution.uncertainty,
          principal_directions_ecef: [
            [1, 0, 0],
            [1, 0, 0],
            [0, 0, 1],
          ],
        },
      },
      fix,
    ],
  ]) {
    const result = compareNavigationEllipsoid(...invalid);
    assert.equal(result.normalized_distance, null);
    assert.equal(result.inside_or_on, null);
    assert.equal(result.radial_boundary_m, null);
    assert.ok(result.reason);
  }
});
const m = mission(scenario),
  frame = tangentFrame(data.anchor_ecef_m);
const options = { sigma: 1.5, bias: 30, seed: 17 };

function observe(epoch, frame, state, settings, pulse, tick) {
  return receiveEpoch(
    transmitEpoch(epoch, frame, state, settings, pulse, tick),
    pulse.iq,
  );
}

test("mission returns to the pad; attitude follows acceleration; unknown covariance stays null", () => {
  assert.deepEqual(sample(m, 0).position, [0, 0, 0]);
  assert.deepEqual(sample(m, m.duration).position, [0, 0, 0]);
  assert.deepEqual(sample(m, m.duration).velocity, [0, 0, 0]);
  for (const time of [
    m.lift / 2,
    m.turnStart + m.turn * 0.27,
    m.turnStart + m.turn * 0.5,
  ]) {
    const s = sample(m, time),
      [forward, right, down] = s.basis;
    assert.ok(Math.abs(dot(forward, right)) < 1e-12);
    assert.ok(Math.abs(dot(cross(forward, right), down) - 1) < 1e-12);
    assert.ok(s.velocity.every(Number.isFinite));
    const h = 0.01,
      before = sample(m, time - h),
      after = sample(m, time + h);
    for (let i = 0; i < 3; i++)
      assert.ok(
        Math.abs(
          (after.position[i] - before.position[i]) / (2 * h) - s.velocity[i],
        ) < 1e-4,
      );
  }
  assert.deepEqual(
    sample(mission({ ...scenario, velocitySigma: null }), 7).sigma,
    [null, null, null],
  );
  assert.throws(() => mission({ ...scenario, height: undefined }));
  assert.throws(() => mission({ ...scenario, climb: 120 }));
});

test("a timestamped ci16_le gate recovers only the unique matching pulse", () => {
  const ref = data.pulse.iq,
    bytes = new Uint8Array(ref.length * 2 + 48);
  const gate = { bytes, start_tick: 100, tx_tick: 0 };
  assert.equal(receivePulse(gate, ref, 250000000), null);
  const view = new DataView(bytes.buffer);
  ref.forEach((v, i) => view.setInt16(12 + 2 * i, v, true));
  assert.equal(
    receivePulse(gate, ref, 250000000),
    103 * (299792458 / 250000000),
  );
  assert.equal(receivePulse({ ...gate, tx_tick: null }, ref, 250000000), null);
  const duplicate = new Uint8Array(bytes.length * 2);
  duplicate.set(bytes);
  duplicate.set(bytes, bytes.length);
  assert.equal(
    receivePulse({ ...gate, bytes: duplicate }, ref, 250000000),
    null,
  );
});

test("the eleven OCM epochs retain all ranges and withhold the two ambiguous four-channel fixes in every display frame", () => {
  const counts = [];
  for (const [i, e] of data.epochs.entries()) {
    const t = (Date.parse(e.utc) - Date.parse(data.epochs[0].utc)) / 1000,
      s = sample(m, t);
    const rows = observe(
      e,
      frame,
      s,
      options,
      data.pulse,
      t * data.pulse.sample_rate_hz,
    );
    counts.push(rows.length);
    const out = solveEpoch(e.utc, rows);
    assert.equal(out.rank, 4);
    assert.equal(out.diagnostic, true);
    assert.ok(out.condition_number >= 1);
    if (i === 8 || i === 9) {
      const otherFrame = tangentFrame(rows[0].satellite_ecef_m);
      for (const result of [
        out,
        ...[frame, otherFrame, null].map((view) =>
          solveEarthEpoch(e.utc, rows, view),
        ),
      ]) {
        assert.equal(result.status, "underdetermined");
        assert.equal(result.rank, 4);
        assert.match(result.reason, /多个/);
        assert.equal(result.position_enu_m, null);
        if (Object.hasOwn(result, "position_ecef_m"))
          assert.equal(result.position_ecef_m, null);
        assert.equal(result.clock_bias_m, null);
        assert.deepEqual(result.uncertainty.axes, []);
      }
      continue;
    }
    assert.equal(out.status, "available");
    assert.equal(out.uncertainty.axes.length, 3);
    assert.ok(out.uncertainty.axes.every((a) => a > 0));
    const {
      axes,
      principal_directions_enu: directions,
      covariance_enu_m2: cov,
    } = out.uncertainty;
    for (let i = 0; i < 3; i++)
      for (let j = 0; j < 3; j++) {
        assert.ok(
          Math.abs(dot(directions[i], directions[j]) - Number(i === j)) < 1e-12,
        );
        const reconstructed = axes.reduce(
          (sum, axis, k) =>
            sum + axis ** 2 * directions[k][i] * directions[k][j],
          0,
        );
        assert.ok(Math.abs(reconstructed - cov[i][j]) < 1e-10);
      }
    assert.ok(
      Math.hypot(...out.position_enu_m.map((x, i) => x - s.position[i])) < 25,
    );
    assert.ok(Math.abs(out.clock_bias_m - options.bias) < 25);
  }
  assert.deepEqual(counts, [6, 7, 7, 7, 7, 5, 5, 5, 4, 4, 5]);
});

test("exact independent input recovers position and clock; absence, duplicate, mixed epochs and rank loss yield no fix", () => {
  const epoch = data.epochs[0],
    truth = [52, -31, 17],
    bias = -21;
  const rows = observe(epoch, frame, sample(m, 0), options, data.pulse, 0).map(
    (row) => ({
      ...row,
      pseudorange_m:
        Math.hypot(...row.satellite_enu_m.map((x, i) => x - truth[i])) + bias,
    }),
  );
  const sol = solveEpoch(epoch.utc, rows);
  assert.ok(
    Math.hypot(...sol.position_enu_m.map((x, i) => x - truth[i])) < 1e-6,
  );
  assert.ok(Math.abs(sol.clock_bias_m - bias) < 1e-6);
  for (const utc of [
    "unknown",
    "2026-02-30T00:00:00Z",
    "2026-11-29T23:59:60Z",
    null,
  ]) {
    const bad = solveEarthEpoch(
      utc,
      rows.map((o) => ({ ...o, utc })),
      frame,
    );
    assert.equal(bad.position_ecef_m, null);
    assert.equal(bad.clock_bias_m, null);
    assert.deepEqual(bad.used, []);
    assert.ok(bad.missing_inputs.includes("synchronized_epoch"));
  }
  for (const r of [
    [],
    rows.slice(0, 3),
    [...rows, rows[0]],
    rows.map((o) => ({ ...o, utc: "other" })),
    rows.map((o) => ({ ...o, clock_id: " " })),
    rows.map((o) => ({ ...o, satellite_enu_m: rows[0].satellite_enu_m })),
    rows.map((o) => ({ ...o, sigma_m: null })),
  ]) {
    const s = solveEpoch(epoch.utc, r);
    assert.equal(s.position_enu_m, null);
    assert.equal(s.clock_bias_m, null);
    assert.deepEqual(s.uncertainty.axes, []);
    assert.deepEqual(s.uncertainty.principal_directions_enu, []);
    assert.ok(s.missing_inputs.length > 0);
  }
  assert.equal(solveEpoch(epoch.utc, rows.slice(0, 3)).rank, 3);
});

test("four OCM ranges with one positive-distance branch give the same fix with or without a display frame", () => {
  const e = data.epochs[3];
  const t = (Date.parse(e.utc) - Date.parse(data.epochs[0].utc)) / 1000;
  const names = [
    "STARLINK-31548",
    "STARLINK-35223",
    "STARLINK-38045",
    "STARLINK-38117",
  ];
  const rows = observe(
    e,
    frame,
    sample(m, t),
    options,
    data.pulse,
    t * data.pulse.sample_rate_hz,
  ).filter((row) => names.includes(row.name));
  assert.equal(rows.length, 4);
  const earth = solveEarthEpoch(e.utc, rows, null);
  assert.equal(earth.status, "available");
  assert.deepEqual(
    solveEarthEpoch(e.utc, rows, frame).position_ecef_m,
    earth.position_ecef_m,
  );
  const local = solveEpoch(e.utc, rows);
  assert.equal(local.status, "available");
  const projected = frame(earth.position_ecef_m);
  assert.ok(
    Math.hypot(...local.position_enu_m.map((v, i) => v - projected[i])) < 1e-5,
  );
  for (const row of rows) {
    const distance = Math.hypot(
      ...earth.position_ecef_m.map((v, i) => v - row.satellite_ecef_m[i]),
    );
    assert.ok(
      Math.abs(distance + earth.clock_bias_m - row.pseudorange_m) < 1e-6,
    );
  }
});

test("independent channels share one hardware gate; removing a burst or mixing clocks prevents a four-star fix", () => {
  const e = data.epochs[8],
    t = 480;
  const packet = transmitEpoch(
    e,
    frame,
    sample(m, t),
    options,
    data.pulse,
    t * 250000000,
  );
  assert.equal(packet.channels.length, 4);
  assert.ok(
    packet.channels.every(
      (c) =>
        c.gate.start_tick === packet.start_tick &&
        c.gate.bytes.length === packet.samples * 4,
    ),
  );
  const obs = receiveEpoch(packet, data.pulse.iq);
  assert.equal(new Set(obs.map((o) => o.latch_tick)).size, 1);
  for (const key of ["clock_id", "latch_tick"]) {
    const mixed = obs.map((o, i) => (i ? o : { ...o, [key]: null }));
    assert.equal(solveEpoch(e.utc, mixed).position_enu_m, null);
  }
  packet.channels[0].gate.bytes.fill(0);
  const loss = solveEpoch(e.utc, receiveEpoch(packet, data.pulse.iq));
  assert.equal(loss.rank, 3);
  assert.equal(loss.position_enu_m, null);
  assert.equal(loss.uncertainty.observable_modes.length, 3);
  assert.ok(loss.observable_condition_number >= 1);
});

test("one sample-major receiver frame retains all IQ lanes; navigation uses independent same-epoch ephemerides", async () => {
  const { multiplexFrame, receiveFrame } = await import(
    "../web/reports/receiver-frame.mjs"
  );
  const e = data.epochs[8],
    packet = transmitEpoch(
      e,
      frame,
      sample(m, 480),
      options,
      data.pulse,
      480 * 250000000,
    );
  const iq = multiplexFrame(packet),
    count = iq.lanes.length;
  assert.equal(count, 4);
  assert.deepEqual(receiveFrame(iq, data.pulse.iq, { utc: e.utc }, frame), []);
  assert.deepEqual(
    receiveFrame({ ...iq, lanes: [null] }, data.pulse.iq, e, frame),
    [],
  );
  assert.deepEqual(Object.keys(iq.lanes[0]).sort(), ["name", "tx_tick"]);
  assert.equal(Object.hasOwn(iq, "channels"), false);
  const rows = receiveFrame(iq, data.pulse.iq, e, frame);
  assert.deepEqual(rows, receiveEpoch(packet, data.pulse.iq));
  for (let t = 0; t < iq.samples; t++)
    iq.bytes.fill(0, 4 * t * count, 4 * (t * count + 1));
  assert.equal(
    solveEpoch(e.utc, receiveFrame(iq, data.pulse.iq, e, frame)).rank,
    3,
  );
  assert.deepEqual(receiveFrame(iq, data.pulse.iq, data.epochs[7], frame), []);
  assert.deepEqual(
    receiveFrame(
      { ...iq, bytes: iq.bytes.subarray(1) },
      data.pulse.iq,
      e,
      frame,
    ),
    [],
  );
  assert.deepEqual(
    receiveFrame(
      { ...iq, lanes: iq.lanes.map(() => iq.lanes[0]) },
      data.pulse.iq,
      e,
      frame,
    ),
    [],
  );
  assert.deepEqual(
    receiveFrame(iq, data.pulse.iq, { ...e, positions_ecef_m: {} }, frame),
    [],
  );
});
