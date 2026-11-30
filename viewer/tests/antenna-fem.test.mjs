import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import {
  mountedModel,
  mountTrajectory,
  apertureAtEpoch,
  portHarmonics,
} from "../web/reports/antenna-fem.mjs";
import {
  mission,
  scenario,
  sample,
  dot,
} from "../web/reports/flight-model.mjs";
import {
  transmitEpoch,
  receiveEpoch,
  receiveScaledPulse,
  solveEpoch,
  tangentFrame,
} from "../web/reports/navigation.mjs";
const virtual = {
  mountYawPitchRollDeg: [0, 0, 0],
  spanM: 0.18,
  rigidityNm2: 0.6,
  tipMassKg: 0.045,
  dampingRatio: 0.035,
  mountHeightM: 0.16,
  widthM: 0.02,
  heightM: 0.01,
  frequencyHz: 12.7e9,
  thresholdDb: -12,
};
const flight = mission(scenario),
  c = 299792458;
const data = JSON.parse(
  readFileSync(new URL("../web/reports/navigation-case.json", import.meta.url)),
);
const near = (a, b, eps) =>
  assert.ok(Math.abs(a - b) <= eps, `${a} != ${b}, tolerance ${eps}`);

test("local WGS84 sky has a height-independent up at a given latitude and withholds undefined azimuth", () => {
  const a = 6378137,
    f = 1 / 298.257223563,
    b = a * (1 - f),
    e2 = f * (2 - f);
  const lat = (55 * Math.PI) / 180,
    lon = (-70 * Math.PI) / 180,
    h = 30000;
  const N = a / Math.sqrt(1 - e2 * Math.sin(lat) ** 2);
  const up = [
    Math.cos(lat) * Math.cos(lon),
    Math.cos(lat) * Math.sin(lon),
    Math.sin(lat),
  ];
  const anchor = [(N + h) * up[0], (N + h) * up[1], (N * (1 - e2) + h) * up[2]];
  tangentFrame(anchor).axes[2].forEach((v, i) => near(v, up[i], 1e-14));
  assert.throws(() => tangentFrame([0, 0, 0]), /地心/);
  assert.throws(() => tangentFrame(null));
  const model = mountedModel(virtual);
  for (const pole of [-1, 1]) {
    const rx = [0, 0, pole * (b + 100)],
      frame = tangentFrame(rx);
    const mount = {
      position: [0, 0, 0],
      velocity: [0, 0, 0],
      axes: [
        [1, 0, 0],
        [0, 1, 0],
        [0, 0, 1],
      ],
    };
    const epoch = {
      positions_ecef_m: {
        zenith: [0, 0, rx[2] + pole * 500000],
        slant: [500000, 0, rx[2] + pole * 500000],
      },
    };
    const aperture = apertureAtEpoch(epoch, frame, mount, model, () => mount);
    for (const [name, elevation] of [
      ["zenith", 90],
      ["slant", 45],
    ]) {
      const sky = aperture.links.get(name).pssReception.arrivalSky;
      near((sky.elevation_rad * 180) / Math.PI, elevation, 1e-11);
      assert.equal(sky.azimuth_rad, null);
      assert.match(sky.azimuth_reason, /极点/);
    }
  }
  // Prescribe a vertical arrival at the equator by undoing the terrestrial
  // rotation during the known travel time before constructing the OCM state.
  const frame = tangentFrame([a, 0, 0]),
    range = 500000,
    rot = (7.292115e-5 * range) / c;
  const xyz = [(a + range) * Math.cos(rot), (a + range) * Math.sin(rot), 0];
  const m = {
    position: [0, 0, 0],
    velocity: [0, 0, 0],
    axes: [
      [1, 0, 0],
      [0, 1, 0],
      [0, 0, 1],
    ],
  };
  const link = apertureAtEpoch(
    { positions_ecef_m: { vertical: xyz } },
    frame,
    m,
    model,
    () => m,
  ).links.get("vertical");
  near(link.pssReception.arrivalSky.elevation_rad, Math.PI / 2, 1e-13);
  assert.equal(link.pssReception.arrivalSky.azimuth_rad, null);
  assert.match(link.pssReception.arrivalSky.azimuth_reason, /水平投影/);
});

test("clamped beam stiffness, mass-loaded frequency, equilibrium shape and tangent match closed form", () => {
  const p = virtual,
    F = p.tipMassKg * flight.gravity;
  for (const beamElements of [2, 4, 8]) {
    const model = mountedModel(p, { beamElements }),
      s = mountTrajectory(flight, model)(0);
    near(
      model.beam.omega,
      Math.sqrt((3 * p.rigidityNm2) / (p.tipMassKg * p.spanM ** 3)),
      1e-8,
    );
    for (const { x, bend } of model.beam.nodes)
      near(
        s.bendM * bend,
        (F * x * x * (3 * p.spanM - x)) / (6 * p.rigidityNm2),
        1e-12,
      );
    near(
      s.angleRad,
      Math.atan((F * p.spanM ** 2) / (2 * p.rigidityNm2)),
      1e-12,
    );
    const [x, y, z] = s.axes;
    near(dot(x, z), 0, 1e-12);
    near(dot(y, z), 0, 1e-12);
    near(dot(z, z), 1, 1e-12);
    near(s.position[2], p.mountHeightM - s.bendM, 1e-12);
  }
});

test("transient response converges to independent impulse-response convolution and is reproducible on seek", () => {
  const model = mountedModel(virtual),
    w = model.beam.omega,
    z = virtual.dampingRatio,
    wd = w * Math.sqrt(1 - z * z);
  const T = flight.lift,
    H = flight.height,
    n = 20000,
    t = 1.87,
    times = [0.15, 0.4, 0.8, 1.21, t, 2.25, 4, 6.12];
  const reference = times.map((time) => {
    let convolution = 0;
    for (let j = 0; j <= n; j++) {
      const s = (time * j) / n,
        u = s / T,
        az = (60 * H * u * (1 - u) * (1 - 2 * u)) / T ** 2;
      convolution +=
        (((j === 0 || j === n ? 1 : j % 2 ? 4 : 2) *
          Math.exp(-z * w * (time - s)) *
          Math.sin(wd * (time - s))) /
          wd) *
        az;
    }
    return flight.gravity / w ** 2 + (convolution * time) / (3 * n);
  });
  const errors = [0.04, 0.02, 0.01].map((h) => {
    const at = mountTrajectory(flight, model, h);
    return Math.max(
      ...times.map((time, i) => Math.abs(at(time).bendM - reference[i])),
    );
  });
  assert.ok(errors[0] / errors[1] > 3 && errors[1] / errors[2] > 3);
  assert.ok(errors[2] < 2e-9);
  const at = mountTrajectory(flight, model);
  const first = at(t);
  at(200);
  assert.deepEqual(at(t), first);
});

test("TE10 cutoff and normalized receive field converge against the rectangular PEC aperture", () => {
  const p = virtual,
    fc = c / (2 * p.widthM),
    d = [0.43, 0.37, Math.sqrt(1 - 0.43 ** 2 - 0.37 ** 2)];
  const k = (2 * Math.PI * p.frequencyHz) / c;
  const a = (k * d[0] * p.widthM) / 2,
    b = (k * d[1] * p.heightM) / 2;
  const expected =
    (1 - d[0] ** 2) *
    (((Math.cos(a) / (1 - ((2 * a) / Math.PI) ** 2)) * Math.sin(b)) / b) ** 2;
  const errors = [];
  for (const n of [8, 16, 32, 64]) {
    const { port } = mountedModel(p, { portElements: n });
    errors.push(port.cutoffHz - fc);
    near(port.relativePower([0, 0, 1]), 1, 1e-12);
    assert.equal(port.relativePower([0, 0, -1]), 0);
    if (n === 64) near(port.relativePower(d), expected, 2e-5);
  }
  errors
    .slice(1)
    .forEach((v, i) =>
      assert.ok(v > 0 && errors[i] / v > 3.8 && errors[i] / v < 4.2),
    );
});

test("each Doppler-shifted harmonic follows its analytical TE10 pattern and field of view", () => {
  const grid = {
    first_bin: -512,
    last_bin: 511,
    spacing_hz: 234375,
    adc_rate_hz: 250e6,
  };
  const d = [0.6, 0.3, Math.sqrt(0.55)];
  const frame = Object.assign((v) => v, { vectorToENU: (v) => v });
  const mount = {
    position: [0, 0, 0],
    velocity: [0, 0, 0],
    axes: [
      [1, 0, 0],
      [0, 1, 0],
      [0, 0, 1],
    ],
  };
  function at(params, dir, speed) {
    const model = mountedModel(
      { ...virtual, frequencyHz: 11.7e9, ...params },
      { portElements: 64 },
    );
    const ap = apertureAtEpoch(
      {
        positions_ecef_m: { a: dir.map((x) => x * 1000) },
        velocities_ecef_m_s: { a: dir.map((x) => x * speed) },
      },
      frame,
      mount,
      model,
    );
    return portHarmonics(ap, ap.links.get("a"), grid);
  }
  for (const speed of [-5000, 5000]) {
    const result = at({}, d, speed);
    const rf = (k) => (11.7e9 + k * 234375) * (1 - speed / c);
    assert.equal(result.relative_voltage.length, 1024);
    assert.equal(result.lower_rf_hz, rf(-512));
    assert.equal(result.upper_rf_hz, rf(511));
    for (let i = 0; i < 1024; i++) {
      const k = (Math.PI * rf(i - 512)) / c,
        u = k * d[0] * virtual.widthM,
        v = k * d[1] * virtual.heightM;
      const analytic =
        (((Math.sqrt(1 - d[0] ** 2) * Math.cos(u)) /
          (1 - ((2 * u) / Math.PI) ** 2)) *
          Math.sin(v)) /
        v;
      near(result.relative_voltage[i], analytic, 4e-5);
    }
    assert.ok(result.relative_voltage[0] > result.relative_voltage.at(-1));
    assert.ok(at({}, [0, 0, 1], speed).relative_voltage.every((v) => v === 1));
  }
  assert.throws(
    () => at({ widthM: c / (2 * 11.65e9), heightM: 0.008 }, d, 0),
    /截止/,
  );
  assert.throws(() => at({ heightM: c / (2 * 11.76e9) }, d, 0), /截止/);
  assert.throws(() => at({}, d, 1e6), /无混叠/);
  assert.throws(() => portHarmonics({}, {}, grid), /缺少/);
});

test("unprovided frequency, unsupported modes, invalid structure and large deformations never generate a substitute result", () => {
  for (const k of Object.keys(virtual))
    assert.throws(() => mountedModel({ ...virtual, [k]: null }));
  for (const extra of [
    { frequencyHz: 13e9 },
    { widthM: 0.011, heightM: 0.004 },
    { widthM: 0.04 },
    { heightM: 0.022 },
    { dampingRatio: 1 },
    { thresholdDb: 1 },
    { rigidityNm2: 0 },
  ])
    assert.throws(() => mountedModel({ ...virtual, ...extra }));
  assert.throws(() =>
    mountTrajectory(
      flight,
      mountedModel({ ...virtual, rigidityNm2: 0.001 }),
    )(0),
  );
});

test("port response changes transmitted quantized IQ, timing fit, channel count and navigation rank", () => {
  const m = mountedModel(virtual),
    at = mountTrajectory(flight, m),
    frame = tangentFrame(data.anchor_ecef_m);
  const expected = [5, 5, 6, 7, 5, 3, 5, 2, 2, 1, 3];
  for (const [i, e] of data.epochs.entries()) {
    const t = i * 60,
      s = sample(flight, t),
      a = apertureAtEpoch(e, frame, at(t), m);
    const packet = transmitEpoch(
      e,
      frame,
      s,
      { bias: 30, seed: 17, sigma: 1.5, aperture: a },
      data.pulse,
      t * 250e6,
    );
    assert.equal(packet.diagnostic_frequency_hz, virtual.frequencyHz);
    assert.equal(packet.rf_carrier_hz, null);
    const obs = receiveEpoch(packet, data.pulse.iq);
    assert.equal(obs.length, expected[i]);
    for (const o of obs) {
      const bounds = o.fitted_template_scale_bounds,
        predicted = Math.sqrt(a.links.get(o.name).power);
      assert.ok(bounds[0] <= predicted && predicted <= bounds[1]);
    }
    const sol = solveEpoch(e.utc, obs);
    assert.equal(sol.rank, Math.min(4, expected[i]));
    if (expected[i] < 4) assert.equal(sol.position_enu_m, null);
    else assert.ok(sol.position_enu_m.every(Number.isFinite));
    const gate = packet.channels[0].gate;
    assert.equal(receiveScaledPulse(gate, data.pulse.iq, 250e6, null), null);
    gate.bytes.fill(0);
    assert.equal(receiveScaledPulse(gate, data.pulse.iq, 250e6, -12), null);
  }
});

test("free-space power needs explicit RF levels, scales with inverse square distance, and gates IQ at sensitivity", () => {
  const budget = {
    eirpDbm: 60,
    boresightDbi: 10,
    additionalLossDb: 3,
    templateDbm: -100,
    sensitivityDbm: -108,
  };
  for (const k of Object.keys(budget))
    assert.throws(() =>
      mountedModel({ ...virtual, budget: { ...budget, [k]: null } }),
    );
  const model = mountedModel({ ...virtual, budget }),
    mount = mountTrajectory(flight, model)(0),
    s = sample(flight, 0);
  const r = 1e6,
    up = mount.axes[2],
    frame = tangentFrame(data.anchor_ecef_m),
    sat = (range) => frame.toECEF(up.map((v, i) => v * range + mount.position[i]));
  const epoch = {
    utc: data.epochs[0].utc,
    positions_ecef_m: { near: sat(r), far: sat(2 * r) },
  };
  const unreferenced = apertureAtEpoch(epoch, (v) => v, mount, model).links.get("near");
  assert.equal(unreferenced.aboveHorizon, null);
  assert.equal(unreferenced.receivedDbm, null);
  assert.equal(unreferenced.amplitude, null);
  assert.match(unreferenced.horizonReason, /地平面/);
  const a = apertureAtEpoch(epoch, frame, mount, model);
  const nearLink = a.links.get("near"),
    farLink = a.links.get("far");
  near(
    nearLink.receivedDbm,
    67 - 20 * Math.log10((4 * Math.PI * r * virtual.frequencyHz) / c),
    1e-10,
  );
  near(nearLink.receivedDbm - farLink.receivedDbm, 20 * Math.log10(2), 1e-10);
  near(nearLink.amplitude, farLink.amplitude * 2, 1e-12);
  const packet = transmitEpoch(
    epoch,
    frame,
    s,
    { sigma: 1, bias: 0, seed: 5, aperture: a },
    data.pulse,
    0,
  );
  const cut =
    (nearLink.receivedDbm + farLink.receivedDbm) / 2 - budget.templateDbm;
  assert.deepEqual(
    receiveEpoch({ ...packet, relative_threshold_db: cut }, data.pulse.iq).map(
      (o) => o.name,
    ),
    ["near"],
  );
  for (const frequency of [undefined, null, 0, 10.6e9, 12.8e9])
    assert.deepEqual(
      receiveEpoch(
        { ...packet, diagnostic_frequency_hz: frequency },
        data.pulse.iq,
      ),
      [],
    );
  for (const field of [
    "waveform_mode",
    "carrier_source",
    "relative_threshold_db",
  ]) {
    const incomplete = { ...packet };
    delete incomplete[field];
    assert.deepEqual(receiveEpoch(incomplete, data.pulse.iq), []);
  }
  const clipped = packet.channels[0].gate,
    view = new DataView(clipped.bytes.buffer);
  for (let i = 0; i < clipped.bytes.length; i += 2)
    if (view.getInt16(i, true) !== 0) {
      view.setInt16(i, 32767, true);
      break;
    }
  assert.equal(receiveScaledPulse(clipped, data.pulse.iq, 250e6, -60), null);
});

test("installation rotations use a right handed forward-left-up port and redirect the receiving hemisphere", () => {
  const p = mountedModel(virtual),
    up = mountTrajectory(flight, p)(0);
  const rot = mountedModel({ ...virtual, mountYawPitchRollDeg: [0, 90, 0] }),
    tilted = mountTrajectory(flight, rot)(0);
  near(dot(tilted.axes[2], up.axes[0]), 1, 1e-12);
  const down = mountTrajectory(
    flight,
    mountedModel({ ...virtual, mountYawPitchRollDeg: [180, 0, 180] }),
  )(0);
  near(dot(down.axes[2], up.axes[2]), -1, 1e-12);
  assert.deepEqual(up.position, down.position);
  assert.throws(() =>
    mountedModel({ ...virtual, mountYawPitchRollDeg: [0, 90] }),
  );
  const direction = [0, 0, 1],
    fake = {
      utc: "test",
      positions_ecef_m: {
        z: up.position.map((v, i) => v + 1e6 * direction[i]),
      },
    };
  assert.equal(
    apertureAtEpoch(fake, (v) => v, down, p).links.get("z").power,
    0,
  );
});

test("quantized amplitude intersecting a reception threshold and ambiguous time yield no range", () => {
  const ref = [10, 1, -20, 2],
    bytes = new Uint8Array(2 * ref.length);
  const v = new DataView(bytes.buffer);
  ref.forEach((x, i) => v.setInt16(2 * i, x, true));
  const gate = { bytes, start_tick: 100, tx_tick: 0 };
  const hit = receiveScaledPulse(gate, ref, 250e6, -4);
  assert.ok(hit);
  near(hit.scaleBounds[0], 0.975, 1e-12);
  assert.equal(receiveScaledPulse(gate, ref, 250e6, 0), null);
  const two = new Uint8Array(3 * bytes.length);
  two.set(bytes);
  two.set(bytes, 2 * bytes.length);
  assert.equal(
    receiveScaledPulse({ ...gate, bytes: two }, ref, 250e6, -4),
    null,
  );
});

test("pose bounds enclose simultaneous tilted and translated apertures and handle missing inputs", async () => {
  const { poseReception: bounds } = await import("../web/reports/pose-reception.mjs");
  const frame = tangentFrame(data.anchor_ecef_m),
    epoch = data.epochs[1];
  const poseReception = (states, truth, mount, model, angle, disabled) =>
    bounds(states, truth, mount, model, angle, disabled, false, frame);
  const states = Object.entries(epoch.positions_ecef_m).map(([name, xyz]) => ({
    name,
    position: frame(xyz),
  }));
  const truth = sample(flight, 60),
    ideal = { ...truth, sigma: [0, 0, 0] };
  assert.throws(() => frame([null, 0, 0]));
  for (const params of [
    virtual,
    {
      ...virtual,
      budget: {
        eirpDbm: 65,
        boresightDbi: 10,
        additionalLossDb: 3,
        templateDbm: -100,
        sensitivityDbm: -110,
      },
    },
  ]) {
    const model = mountedModel(params),
      mount = mountTrajectory(flight, model)(60);
    const gate = (original, disabled = new Set()) => {
      const links = apertureAtEpoch(epoch, frame, original, model).links;
      return new Map(
        [...links].map(([name, l]) => [
          name,
          !disabled.has(name) &&
            l.aboveHorizon &&
            l.front &&
            (params.budget
              ? l.receivedDbm !== null &&
                l.receivedDbm >= params.budget.sensitivityDbm
              : 10 * Math.log10(l.power) >= params.thresholdDb),
        ]),
      );
    };
    const eq = poseReception(states, ideal, mount, model, 0);
    const count = [...gate(mount).values()].filter(Boolean).length;
    assert.equal(eq.minimum_count, count);
    assert.equal(eq.maximum_count, count);
    assert.equal(eq.attitude_limit_rad, 0);
    const unknown = { ...states[0], position: null };
    const partial = poseReception(
      [unknown, ...states.slice(1)],
      ideal,
      mount,
      model,
      0,
    );
    const known = poseReception(states.slice(1), ideal, mount, model, 0);
    assert.equal(partial.minimum_count, known.minimum_count);
    assert.equal(partial.maximum_count, known.maximum_count + 1);
    assert.equal(partial.channels.get(unknown.name), "unavailable");
    assert.deepEqual(
      partial.unassessed_sources.map((s) => s.name),
      [unknown.name],
    );
    assert.equal(
      poseReception([unknown], ideal, mount, model, 0).minimum_count,
      null,
    );
    const off = poseReception(
      [unknown],
      ideal,
      mount,
      model,
      0,
      new Set([unknown.name]),
    );
    assert.deepEqual([off.minimum_count, off.maximum_count], [0, 0]);
    for (const [state, angle, list] of [
      [{ ...truth, sigma: [null, 0, 0] }, 5, states],
      [truth, null, states],
      [truth, 181, states],
      [truth, 0, []],
      [truth, 0, [states[0], states[0]]],
    ]) {
      const unavailable = poseReception(list, state, mount, model, angle);
      assert.equal(unavailable.status, "unavailable");
      assert.equal(unavailable.minimum_count, null);
      assert.equal(unavailable.maximum_count, null);
      assert.equal(unavailable.attitude_limit_rad, null);
      assert.ok(unavailable.missing_inputs.length);
    }
    const disabled = new Set([states[0].name]),
      angle = 9;
    const result = poseReception(states, truth, mount, model, angle, disabled);
    assert.equal(result.channels.get(states[0].name), "excluded");
    // Simultaneous rigid rotations about the body centre, followed by
    // translations on the supplied ellipsoid. Check the *actual* FE gate.
    for (let i = 0; i < 71; i++) {
      const a = (i * 2 * Math.PI) / 71,
        t = (((2 * i) / 70 - 1) * angle * Math.PI) / 180;
      const axis = [
        Math.cos(a) * Math.sin(2 * a),
        Math.sin(a) * Math.sin(2 * a),
        Math.cos(2 * a),
      ];
      const rot = (v) => {
        const [x, y, z] = axis,
          [u, w, q] = v,
          cross = [y * q - z * w, z * u - x * q, x * w - y * u];
        return v.map(
          (n, j) =>
            n * Math.cos(t) +
            cross[j] * Math.sin(t) +
            axis[j] * dot(axis, v) * (1 - Math.cos(t)),
        );
      };
      const lever = rot(mount.leverENU);
      const displaced = {
        ...mount,
        axes: mount.axes.map(rot),
        position: truth.position.map(
          (v, j) => v + lever[j] + truth.sigma[j] * axis[j],
        ),
      };
      const actual = gate(displaced, disabled);
      const found = [...actual.values()].filter(Boolean).length;
      assert.ok(result.minimum_count <= found && result.maximum_count >= found);
      for (const [name, status] of result.channels) {
        if (status === "passes") assert.equal(actual.get(name), true);
        if (status === "excluded") assert.equal(actual.get(name), false);
      }
    }
    const free = poseReception(states, truth, mount, model, 180, disabled);
    assert.equal(free.minimum_count, 0);
    assert.ok(free.maximum_count >= result.maximum_count);
  }
  const tested = poseReception(states, ideal, null, null, 0);
  assert.equal(tested.minimum_count, tested.maximum_count);
});

test("rotating tip equilibrium uses the deformed lever and preserves the signed normal load", () => {
  const model = mountedModel(virtual),
    rate = 10;
  // Free fall cancels the translational specific force. Uniform pitch
  // makes the supported rotating point's equilibrium independently solvable.
  const spinning = {
    ...flight,
    stateAt(t) {
      const z = rate * t,
        c = Math.cos(z),
        s = Math.sin(z);
      return {
        t,
        position: [0, 0, (-flight.gravity * t * t) / 2],
        velocity: [0, 0, -flight.gravity * t],
        acceleration: [0, 0, -flight.gravity],
        omega: [0, rate, 0],
        alpha: [0, 0, 0],
        basis: [
          [c, 0, s],
          [0, -1, 0],
          [s, 0, -c],
        ],
      };
    },
  };
  const at = mountTrajectory(spinning, model);
  const expected =
    (-virtual.mountHeightM * rate ** 2) / (model.beam.omega ** 2 - rate ** 2);
  for (const t of [0, 0.45, 4.07, 0.95, 1e-10]) {
    const mount = at(t);
    near(mount.bendM, expected, 2e-12);
    near(
      mount.normalLoadN,
      virtual.tipMassKg * model.beam.omega ** 2 * expected,
      2e-10,
    );
    near(mount.rotationalLoadN, mount.normalLoadN, 1e-14);
    assert.deepEqual(mount.bendingAxis, spinning.stateAt(t).basis[2]);
    assert.equal(mount.normalImpulseNs, null);
  }
  for (const key of ["omega", "alpha", "basis", "acceleration"]) {
    const incomplete = {
      ...spinning,
      stateAt(t) {
        return { ...spinning.stateAt(t), [key]: null };
      },
    };
    assert.throws(
      () => mountTrajectory(incomplete, model)(1),
      (err) => err.status === "unavailable",
    );
  }
});

test("prescribed turns include rotational loads and conserve normal phase-centre velocity across rate steps", () => {
  // Strong, finite test turn with known analytic position and attitude.
  const command = mission({ ...scenario, radius: 3, speed: 4 });
  const at = mountTrajectory(command, mountedModel(virtual), 0.004);
  for (const fraction of [0.16, 0.38, 0.52, 0.76]) {
    const t = command.turnStart + fraction * command.turn,
      dt = 0.0002;
    const mount = at(t);
    const lever = (s) =>
      s.basis[0].map(
        (v, i) =>
          virtual.spanM * v +
          (mount.bendM - virtual.mountHeightM) * s.basis[2][i],
      );
    const lo = lever(sample(command, t - dt)),
      mid = lever(sample(command, t)),
      hi = lever(sample(command, t + dt));
    const second = mid.map((v, i) => (lo[i] - 2 * v + hi[i]) / dt ** 2);
    near(
      mount.rotationalLoadN,
      -virtual.tipMassKg * dot(mount.bendingAxis, second),
      1e-8,
    );
    assert.ok(Math.abs(mount.rotationalLoadN) > 1e-5);
  }
  for (const t of [command.turnStart, command.turnStart + command.turn]) {
    const corner = at(t),
      h = 1e-8;
    assert.equal(corner.normalLoadN, null);
    assert.equal(corner.rotationalLoadN, null);
    assert.ok(Math.abs(corner.normalImpulseNs) > 1e-5);
    assert.ok(corner.loadReason);
    near(
      dot(corner.bendingAxis, at(t - h).velocity),
      dot(corner.bendingAxis, at(t + h).velocity),
      2e-6,
    );
    const after = at(t + 0.1);
    at(t - 0.1);
    assert.deepEqual(at(t + 0.1), after);
  }
});

test("a pitching clamp's gravity-driven transient converges to the rotating oscillator solution", () => {
  const model = mountedModel(virtual),
    r = 12;
  // Fixed centre, spin about the right axis. Gravity in the down axis is
  // g cos(rt). Condensation gives a scalar linear ODE with constant shifted
  // stiffness and a sinusoidal excitation, with an exact damped solution.
  const testFlight = {
    ...flight,
    stateAt(t) {
      const c = Math.cos(r * t),
        s = Math.sin(r * t);
      return {
        t,
        position: [0, 0, 0],
        velocity: [0, 0, 0],
        acceleration: [0, 0, 0],
        basis: [
          [c, 0, s],
          [0, -1, 0],
          [s, 0, -c],
        ],
        omega: [0, r, 0],
        alpha: [0, 0, 0],
      };
    },
  };
  const w = model.beam.omega,
    a = virtual.dampingRatio * w,
    stiffness = w * w - r * r;
  const offset = (-virtual.mountHeightM * r * r) / stiffness;
  const detune = stiffness - r * r,
    loss = 2 * a * r,
    denom = detune ** 2 + loss ** 2;
  const cosine = (flight.gravity * detune) / denom,
    sine = (flight.gravity * loss) / denom;
  const natural = Math.sqrt(stiffness - a * a),
    u0 = flight.gravity / stiffness - cosine;
  const v0 = (a * u0 - r * sine) / natural;
  const exact = (t) =>
    offset +
    cosine * Math.cos(r * t) +
    sine * Math.sin(r * t) +
    Math.exp(-a * t) *
      (u0 * Math.cos(natural * t) + v0 * Math.sin(natural * t));
  const errors = [0.02, 0.01, 0.005].map((h) => {
    const at = mountTrajectory(testFlight, model, h);
    return Math.max(
      ...[0.29, 0.83, 1.23, 2.1].map((t) => Math.abs(at(t).bendM - exact(t))),
    );
  });
  assert.ok(
    errors[0] / errors[1] > 3 && errors[1] / errors[2] > 3,
    String(errors),
  );
  assert.ok(errors[2] < 6e-7, String(errors));
});

test("a missing nominal input affects only its source and dependent reception stages", async () => {
  const { nominalReception } = await import(
    "../web/reports/pose-reception.mjs"
  );
  const beam = {
    aboveHorizon: true,
    arrivalSky: { elevation_rad: 0.5 },
    front: true,
    amplitude: 1,
  };
  const links = new Map(
    Object.entries({
      good: beam,
      weak: { ...beam, amplitude: 0 },
      back: { ...beam, front: false, amplitude: null },
      below: { aboveHorizon: false, arrivalSky: { elevation_rad: -0.5 } },
      unknownDirection: { ...beam, front: null },
      unknownPower: { ...beam, amplitude: null },
    }).map(([name, pssReception]) => [name, { pssReception }]),
  );
  const states = [...links.keys()].map((name) => ({ name }));
  const summary = nominalReception(states, { links, thresholdDb: 0 });
  assert.equal(summary.above_horizon_count, 5);
  assert.deepEqual(summary.count_bounds.front, {
    minimum_count: 3,
    maximum_count: 4,
  });
  assert.deepEqual(summary.count_bounds.threshold, {
    minimum_count: 1,
    maximum_count: 3,
  });
  assert.equal(summary.front_count, null);
  assert.equal(summary.threshold_count, null);
  assert.deepEqual(
    summary.unassessed_sources.map((s) => s.name),
    ["unknownDirection", "unknownPower"],
  );
  const missingGate = nominalReception(states, { links, thresholdDb: null });
  assert.equal(missingGate.channels.get("below").threshold, false);
  assert.equal(missingGate.channels.get("back").threshold, false);
  assert.equal(missingGate.channels.get("good").threshold, null);
  assert.equal(missingGate.channels.get("weak").threshold, false);
  assert.deepEqual(missingGate.count_bounds.threshold, {
    minimum_count: 0,
    maximum_count: 3,
  });
});

test("equal physical arrival times share one pose; unequal times retain both admissible attitude histories", async () => {
  const { arrivalPoseReception, nominalReception } = await import(
    "../web/reports/pose-reception.mjs"
  );
  // Diagnostic, symmetric north/south rays at the equator. Earth rotation
  // about z preserves the equality of the two vacuum ranges in the first run.
  const a = 6378137,
    frame = tangentFrame([a, 0, 0]);
  const model = mountedModel({ ...virtual, thresholdDb: -60 });
  const mount = {
    axes: [
      [1, 0, 0],
      [0, 1, 0],
      [0, 0, 1],
    ],
    position: [0, 0, 0],
    leverENU: [0, 0, 0],
    velocity: [0, 0, 0],
    bodyPositionSigmaM: [0, 0, 0],
  };
  const states = [{ name: "north" }, { name: "south" }];
  const geometry = (offset) => {
    const height = 1e6 * Math.tan(Math.PI / 60);
    return apertureAtEpoch(
      {
        positions_ecef_m: {
          north: [a + height, 0, 1e6],
          south: [a + height, 0, -1e6 - offset],
        },
      },
      frame,
      mount,
      model,
      () => mount,
    );
  };
  const bound = (aperture, angle = 5) =>
    arrivalPoseReception(states, aperture, frame, model, angle);
  const together = geometry(0),
    apart = geometry(0.01);
  assert.equal(
    together.links.get("north").pssPath.transit_s,
    together.links.get("south").pssPath.transit_s,
  );
  assert.notEqual(
    apart.links.get("north").pssPath.transit_s,
    apart.links.get("south").pssPath.transit_s,
  );
  // At 250 MS/s both unequal paths still round to the same ADC sample.
  assert.equal(
    Math.round(apart.links.get("north").pssPath.transit_s * 250e6),
    Math.round(apart.links.get("south").pssPath.transit_s * 250e6),
  );
  const same = bound(together),
    separate = bound(apart);
  assert.deepEqual([same.minimum_count, same.maximum_count], [1, 2]);
  assert.deepEqual([separate.minimum_count, separate.maximum_count], [0, 2]);
  assert.deepEqual(separate.shared_enu_bias_bounds, {
    minimum_count: 1,
    maximum_count: 2,
  });
  const nominal = nominalReception(states, apart);
  assert.equal(bound(apart, 0).minimum_count, nominal.threshold_count);
  for (const invalid of [null, [states[0], states[0]], [{ name: " " }]]) {
    assert.equal(nominalReception(invalid, apart).enabled_count, null);
    const result = arrivalPoseReception(invalid, apart, frame, model, 5);
    assert.equal(result.minimum_count, null);
    assert.equal(result.shared_enu_bias_bounds, null);
    assert.match(result.reason, /清单/);
  }
  for (const remove of [
    (l) => {
      l.pssMount = {
        ...l.pssMount,
        axes: [
          [1, 0, 0],
          [0, 1, 0],
          [0, 0, -1],
        ],
      };
    },
    (l) => {
      l.pssMount = { ...l.pssMount, bodyPositionSigmaM: null };
    },
    (l) => {
      l.pssPath = { ...l.pssPath, transit_s: null };
    },
  ]) {
    const incomplete = geometry(1000);
    remove(incomplete.links.get("north"));
    const result = bound(incomplete);
    assert.equal(result.status, "available");
    assert.deepEqual([result.minimum_count, result.maximum_count], [0, 2]);
    assert.deepEqual(result.shared_enu_bias_bounds, {
      minimum_count: 0,
      maximum_count: 2,
    });
    assert.deepEqual(
      result.shared_enu_pose_bounds,
      result.shared_enu_bias_bounds,
    );
    assert.deepEqual(
      result.unassessed_sources.map((s) => s.name),
      ["north"],
    );
    assert.equal(result.channels.get("north"), "unavailable");
    assert.equal(result.channels.get("south"), "unresolved");
    assert.match(result.reason, /north/);
    const onlyMissing = arrivalPoseReception(
      states,
      incomplete,
      frame,
      model,
      5,
      new Set(["south"]),
    );
    assert.equal(onlyMissing.status, "unavailable");
    assert.equal(onlyMissing.maximum_count, null);
    assert.equal(onlyMissing.shared_enu_pose_bounds, null);
  }
  // The unmodeled source cannot weaken the known lower bound from the
  // two opposite rays, or count twice in the fixed-bias comparison.
  const inventory = [...states, { name: "unknown", position: null }];
  for (const geometry of [together, apart]) {
    const partial = arrivalPoseReception(inventory, geometry, frame, model, 5);
    const complete = bound(geometry);
    for (const [a, b] of [
      [partial, complete],
      [partial.shared_enu_bias_bounds, complete.shared_enu_bias_bounds],
      [partial.shared_enu_pose_bounds, complete.shared_enu_pose_bounds],
    ]) {
      assert.equal(a.minimum_count, b.minimum_count);
      assert.equal(a.maximum_count, b.maximum_count + 1);
    }
    const off = arrivalPoseReception(
      inventory,
      geometry,
      frame,
      model,
      5,
      new Set(["unknown"]),
    );
    assert.deepEqual(off.unassessed_sources, []);
    assert.equal(off.maximum_count, complete.maximum_count);
  }
});

test("four individual link budgets cannot use opposing displacements of one airborne antenna at the same event", async () => {
  const { arrivalPoseReception } = await import(
    "../web/reports/pose-reception.mjs"
  );
  const frame = tangentFrame([6378137, 0, 0]);
  const mount = {
    position: [0, 0, 0],
    leverENU: [0, 0, 0],
    axes: [
      [1, 0, 0],
      [0, 1, 0],
      [0, 0, 1],
    ],
    velocity: [0, 0, 0],
    bodyPositionSigmaM: [0, 100, 0],
  };
  const fe = mountedModel(virtual);
  // Diagnostic threshold at a known direction of the very same FEM port.
  const north = 1e6 - 50,
    up = 1e6,
    range = Math.hypot(north, up);
  const params = {
    ...virtual,
    thresholdDb:
      10 * Math.log10(fe.port.relativePower([0, north / range, up / range])),
  };
  const model = mountedModel(params);
  function geometry(extraSouth) {
    const positions = Object.fromEntries(
      Object.entries({
        north: [0, 1e6, up],
        south: [0, -1e6 - extraSouth, up],
        overheadA: [100, 0, up],
        overheadB: [-200, 0, 1.1e6],
      }).map(([name, enu]) => [name, frame.toECEF(enu)]),
    );
    return apertureAtEpoch(
      { positions_ecef_m: positions },
      frame,
      mount,
      model,
      () => mount,
    );
  }
  const same = geometry(0),
    later = geometry(0.1);
  const states = [...same.links.keys()].map((name) => ({ name }));
  const bounds = (aperture) =>
    arrivalPoseReception(states, aperture, frame, model, 0);
  const simultaneous = bounds(same),
    sequential = bounds(later);
  assert.equal(
    same.links.get("north").pssPath.transit_s,
    same.links.get("south").pssPath.transit_s,
  );
  assert.notEqual(
    later.links.get("north").pssPath.transit_s,
    later.links.get("south").pssPath.transit_s,
  );
  assert.deepEqual(
    [simultaneous.minimum_count, simultaneous.maximum_count],
    [2, 3],
  );
  assert.deepEqual(
    [sequential.minimum_count, sequential.maximum_count],
    [2, 4],
  );
  assert.deepEqual(sequential.shared_enu_bias_bounds, {
    minimum_count: 2,
    maximum_count: 4,
  });
  assert.deepEqual(sequential.shared_enu_pose_bounds, {
    minimum_count: 2,
    maximum_count: 3,
  });
  // Evaluate the actual port on both extremes and at nominal, independent of
  // the bound algorithm. The marginal stars require opposite displacements.
  for (const [aperture, expected] of [
    [same, simultaneous],
    [later, sequential],
  ]) {
    const targets = Object.fromEntries(
      [...aperture.links].map(([name, link]) => [
        name,
        link.pssPath.emission_in_receive_frame_ecef_m,
      ]),
    );
    const passing = (offset) =>
      [
        ...apertureAtEpoch(
          { positions_ecef_m: targets },
          frame,
          { ...mount, position: [0, offset, 0] },
          model,
        ).links,
      ]
        .filter(
          ([, l]) =>
            l.aboveHorizon &&
            l.front &&
            10 * Math.log10(l.power) >= params.thresholdDb,
        )
        .map(([name]) => name);
    assert.deepEqual(passing(-100), ["south", "overheadA", "overheadB"]);
    assert.deepEqual(passing(0), ["overheadA", "overheadB"]);
    assert.deepEqual(passing(100), ["north", "overheadA", "overheadB"]);
    for (let dy = -100; dy <= 100; dy += 5) {
      const n = passing(dy).length;
      assert.ok(
        n >= expected.shared_enu_pose_bounds.minimum_count &&
          n <= expected.shared_enu_pose_bounds.maximum_count,
      );
    }
  }
  later.links.get("north").pssMount = {
    ...mount,
    bodyPositionSigmaM: [0, 0, 0],
  };
  const anchored = bounds(later);
  assert.equal(anchored.maximum_count, 3);
  assert.deepEqual(anchored.shared_enu_pose_bounds, {
    minimum_count: 2,
    maximum_count: 2,
  });
  later.links.get("north").pssMount = { ...mount, bodyPositionSigmaM: null };
  const partial = bounds(later);
  assert.equal(partial.status, "available");
  assert.equal(partial.channels.get("north"), "unavailable");
  assert.deepEqual(partial.shared_enu_pose_bounds, {
    minimum_count: 2,
    maximum_count: 4,
  });
  assert.equal(partial.maximum_count, 4);
});

test("straight support shares the bent antenna's attachment, body attitude and installed port angles", async () => {
  const {rigidSupport} = await import("../web/reports/antenna-fem.mjs");
  const model = mountedModel({...virtual, mountYawPitchRollDeg:[24,-17,31]});
  const deform = mountTrajectory(flight, model);
  for (const t of [0, flight.turnStart + flight.turn / 3, flight.duration - 1]) {
    const state = sample(flight,t), flex = deform(t), rigid = rigidSupport(state,model);
    const [f,r,d] = state.basis;
    for (let i = 0; i < 3; i++) {
      near(rigid.position[i], state.position[i] + virtual.spanM*f[i] - virtual.mountHeightM*d[i], 1e-11);
      near(rigid.position[i], flex.rigidTip[i], 1e-11);
      near(flex.position[i] - rigid.position[i], flex.bendM*d[i], 1e-11);
    }
    // Recover the port's installed vectors in the forward/left/up frame
    // using independently expanded yaw-pitch-roll rotations.
    const [yaw,pitch,roll] = model.params.mountYawPitchRollDeg.map(a=>a*Math.PI/180);
    const v = [Math.cos(yaw)*Math.sin(pitch)*Math.cos(roll)+Math.sin(yaw)*Math.sin(roll),
      Math.sin(yaw)*Math.sin(pitch)*Math.cos(roll)-Math.cos(yaw)*Math.sin(roll), Math.cos(pitch)*Math.cos(roll)];
    for (let i=0;i<3;i++)
      near(rigid.axes[2][i], f[i]*v[0]-r[i]*v[1]-d[i]*v[2], 1e-12);
    const unbend = v.map((x,i)=>i === 1 ? x :
      i === 0 ? Math.cos(flex.angleRad)*v[0]+Math.sin(flex.angleRad)*v[2]
        : -Math.sin(flex.angleRad)*v[0]+Math.cos(flex.angleRad)*v[2]);
    for (let i=0;i<3;i++) near(flex.axes[2][i], f[i]*unbend[0]-r[i]*unbend[1]-d[i]*unbend[2], 1e-12);
  }
  const s = sample(flight,0);
  assert.equal(rigidSupport({...s,position:null}, model),null);
  assert.equal(rigidSupport({...s,basis:[s.basis[0],s.basis[1],s.basis[0]]},model),null);
  assert.equal(rigidSupport(s, {...model, mountAxes: null}),null);
  assert.equal(rigidSupport(s, {...model, params:{...model.params,spanM:null}}),null);
});
