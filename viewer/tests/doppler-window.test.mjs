import assert from "node:assert/strict";
import { test } from "node:test";
import { existsSync, readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import {
  buildBroadcastReference,
  sampleBroadcast,
  receiveBroadcastFrame,
  inspectAntennaPort,
} from "../web/reports/broadcast.mjs";
import {
  magnitudeIndex,
  matchDopplerWindow,
} from "../web/reports/doppler-window.mjs";
import {
  mountedModel,
  mountTrajectory,
  apertureAtEpoch,
} from "../web/reports/antenna-fem.mjs";
import { mission, scenario, sample } from "../web/reports/flight-model.mjs";
import { tangentFrame, solveEarthEpoch } from "../web/reports/navigation.mjs";
import {
  encodeAntennaPort,
  replayAntennaPort,
  encodeGate,
  replayGate,
} from "../web/reports/gate-recording.mjs";
const file = (path) => new URL(path, import.meta.url);
const archive = JSON.parse(
  readFileSync(file("../web/reports/navigation-case.json")),
);
const tape = readFileSync(file("../web/reports/broadcast-reference.ci16le"));
const ref = (archive.broadcastReference = await buildBroadcastReference(
  archive.broadcast,
  tape,
));
const rate = archive.broadcast.sample_rate_hz,
  t = 60,
  tick = t * rate,
  epoch = archive.epochs[1];
const frame = tangentFrame(archive.anchor_ecef_m),
  flight = mission(scenario);
const body = sample(flight, t),
  model = mountedModel({
    frequencyHz: 12.7e9,
    spanM: 0.18,
    rigidityNm2: 0.6,
    tipMassKg: 0.045,
    mountHeightM: 0.16,
    widthM: 0.02,
    heightM: 0.01,
    dampingRatio: 0.035,
    thresholdDb: -12,
    mountYawPitchRollDeg: [0, 0, 0],
  });
const mount = mountTrajectory(flight, model)(t);
function transmit(e = epoch, m = mount) {
  const aperture = apertureAtEpoch(e, frame, m, model);
  return {
    iq: sampleBroadcast(
      e,
      frame,
      body,
      { bias: 30, sigma: 1.5, seed: 17, aperture },
      ref,
      tick,
    ),
    aperture,
  };
}
const receive = (iq) =>
  receiveBroadcastFrame(
    iq,
    ref,
    { utc: epoch.utc, positions_ecef_m: epoch.positions_ecef_m },
    frame,
  );
const inside = (value, [low, high]) =>
  assert.ok(
    low <= value && value <= high,
    `${value} outside [${low}, ${high}]`,
  );

test("the case retains every same-epoch velocity component from its identified OCM CARTPV row", (t) => {
  const directory = file("../../data/ephemerides/navigation-case/");
  if (!existsSync(directory)) return t.skip("OCM source archive unavailable");
  for (const source of archive.sources) {
    const raw = readFileSync(new URL(source.object + ".txt", directory));
    assert.equal(createHash("sha256").update(raw).digest("hex"), source.sha256);
    const blocks = raw
      .toString("ascii")
      .split("TRAJ_START")
      .slice(1)
      .map((s) => s.split("TRAJ_STOP")[0])
      .filter(
        (s) =>
          /TRAJ_TYPE\s*=\s*CARTPV\b/.test(s) &&
          /TRAJ_REF_FRAME\s*=\s*ITRF2000\b/.test(s),
      );
    const rows = new Map(
      blocks.flatMap((b) =>
        b
          .split(/\r?\n/)
          .filter((l) => /^\d/.test(l))
          .map((l) => {
            const [utc, ...v] = l.trim().split(/\s+/);
            return [utc, v.map((x) => Number(x) * 1000)];
          }),
      ),
    );
    for (const e of archive.epochs)
      assert.deepEqual(
        e.velocities_ecef_m_s[source.object],
        rows.get(e.utc).slice(3),
      );
  }
});

test("independent rotated ADC bytes constrain gain and signed frequency; ambiguity, phase errors, saturation and weak input remove the match", () => {
  const offset = 370000,
    gain = 0.423;
  const samples = (freq, phase) => {
    const y = new Int16Array(ref.width * 2);
    for (let j = 0; j < ref.width; j++) {
      const x = ref.words[(offset + j) * 2],
        q = ref.words[(offset + j) * 2 + 1];
      const theta = phase + (2 * Math.PI * freq * j) / rate;
      y[2 * j] = Math.round(gain * (x * Math.cos(theta) - q * Math.sin(theta)));
      y[2 * j + 1] = Math.round(
        gain * (x * Math.sin(theta) + q * Math.cos(theta)),
      );
    }
    return y;
  };
  for (const [f, phase] of [
    [204321, 2.9],
    [-187652, -3.01],
    [0, Math.PI / 2],
    [-49000000, 2.8],
  ]) {
    const iq = samples(f, phase),
      result = matchDopplerWindow(iq, ref, 0.25, rate);
    assert.equal(result.start, offset);
    inside(f, result.frequencyBounds);
    inside(gain, [result.lo, result.hi]);
    assert.ok(result.frequencyBounds[1] - result.frequencyBounds[0] < 2000);
    assert.equal(matchDopplerWindow(iq, ref, 0.5, rate), null);
  }
  const iq = samples(204321, 2.9);
  const two = new Int16Array(4 * ref.width);
  for (const at of [0, ref.width * 2])
    two.set(ref.words.subarray(offset * 2, (offset + ref.width) * 2), at);
  const twin = {
    words: two,
    n: two.length / 2,
    motionIndex: magnitudeIndex(two),
  };
  assert.equal(matchDopplerWindow(iq, twin, 0.25, rate), null);
  assert.equal(
    matchDopplerWindow(samples(80000000, 0.53), ref, 0.25, rate),
    null,
  );
  const corrupted = iq.slice();
  corrupted[60] *= -1;
  corrupted[61] *= -1;
  assert.equal(matchDopplerWindow(corrupted, ref, 0.25, rate), null);
  for (const bad of [new Int16Array(iq.length), iq.slice().fill(32767, 15, 16)])
    assert.equal(matchDopplerWindow(bad, ref, 0.25, rate), null);
});

test("velocity changes the ADC phase. The listener needs no orbit velocity or model offset to recover delay and frequency", async () => {
  const { iq, aperture } = transmit(),
    original = receive(iq);
  const positive = [],
    negative = [];
  for (const row of original) {
    const expected = aperture.links.get(row.name);
    inside(expected.amplitude, row.fitted_template_scale_bounds);
    inside(expected.modelDopplerHz, row.iq_frequency_shift_hz_bounds);
    if (expected.modelDopplerHz > 0) positive.push(row);
    else negative.push(row);
  }
  assert.equal(positive.length, 3);
  assert.equal(negative.length, 2);
  const name = positive[0].name,
    inverted = {
      ...epoch,
      velocities_ecef_m_s: {
        ...epoch.velocities_ecef_m_s,
        [name]: epoch.velocities_ecef_m_s[name].map((v) => -v),
      },
    };
  const reversed = transmit(inverted);
  const obs = receive(reversed.iq).find((o) => o.name === name);
  assert.notDeepEqual(iq.bytes, reversed.iq.bytes);
  assert.deepEqual(iq.lanes, reversed.iq.lanes);
  assert.equal(obs.reference_sample, positive[0].reference_sample);
  assert.ok(obs.iq_frequency_shift_hz_bounds[1] < 0);
  inside(
    reversed.aperture.links.get(name).modelDopplerHz,
    obs.iq_frequency_shift_hz_bounds,
  );
  const encoded = await encodeGate(iq, archive),
    meta = JSON.parse(await encoded.meta.text()),
    bytes = new Uint8Array(await encoded.iq.arrayBuffer());
  assert.equal(meta.global["core:extensions"][0].version, "3.0.0");
  const replay = await replayGate(meta, bytes, {
    ...archive,
    epochs: archive.epochs.map(({ utc, positions_ecef_m }) => ({
      utc,
      positions_ecef_m,
    })),
  });
  assert.deepEqual(replay.observations, original);
  assert.deepEqual(
    replay.solution,
    solveEarthEpoch(epoch.utc, original, frame),
  );
  const tampered = structuredClone(meta);
  tampered.global["core:extensions"][0].version = "2.0.0";
  await assert.rejects(replayGate(tampered, bytes, archive));
});

test("missing OCM or antenna velocity stays unavailable; other independent channels still enter navigation", () => {
  const reduced = {
    ...epoch,
    velocities_ecef_m_s: { ...epoch.velocities_ecef_m_s },
  };
  const hit = receive(transmit().iq)[0].name;
  delete reduced.velocities_ecef_m_s[hit];
  const { iq, aperture } = transmit(reduced);
  assert.equal(aperture.links.get(hit).rangeRateMps, null);
  assert.equal(aperture.links.get(hit).modelDopplerHz, null);
  assert.deepEqual(
    iq.unavailable_lanes.map((l) => l.object),
    [hit],
  );
  assert.ok(iq.lanes.every((l) => l.name !== hit));
  assert.equal(receive(iq).length, 4);
  assert.equal(iq.antenna_port.bytes, null);
  assert.equal(inspectAntennaPort(iq.antenna_port, ref).status, "unavailable");
  assert.ok(iq.antenna_port.reason.includes(hit));
  const absent = transmit(epoch, { ...mount, velocity: null }).iq;
  assert.equal(absent.lanes.length, 0);
  assert.equal(
    absent.unavailable_lanes.length,
    Object.keys(epoch.positions_ecef_m).length,
  );
  assert.equal(
    solveEarthEpoch(epoch.utc, receive(absent), frame).position_ecef_m,
    null,
  );
});

test("one cochannel ADC samples the complex voltage sum before rounding; no simulator identities enter its replay", async () => {
  const aperture = apertureAtEpoch(epoch, frame, mount, model);
  const send = (disabled, transmitters) =>
    sampleBroadcast(
      epoch,
      frame,
      body,
      { bias: 0, sigma: 0, seed: 17, aperture, disabled, transmitters },
      ref,
      tick,
    );
  const f = send(),
    port = f.antenna_port;
  const view = new DataView(port.bytes.buffer);
  const perLane = new DataView(f.bytes.buffer);
  const delays = Array.from(aperture.links.values()).filter(
    (link) => link.aboveHorizon && link.front,
  );
  let beforeRoundingMatters = false;
  for (let j = 0; j < f.samples; j++) {
    const elapsed = f.start_tick + j - tick;
    let i = 0,
      q = 0;
    for (const link of delays) {
      const at = elapsed + ref.n - Math.round(link.rangeM * (rate / 299792458));
      if (at < 0 || at >= ref.n) continue;
      const theta =
        2 *
        Math.PI *
        ((link.modelDopplerHz * elapsed) / rate -
          ((link.rangeM / (299792458 / aperture.frequencyHz)) % 1));
      const x = ref.words[2 * at],
        y = ref.words[2 * at + 1];
      i += link.amplitude * (x * Math.cos(theta) - y * Math.sin(theta));
      q += link.amplitude * (x * Math.sin(theta) + y * Math.cos(theta));
    }
    for (const [h, value] of [i, q].entries()) {
      const expected =
        Math.max(-32768, Math.min(32767, Math.round(value))) || 0;
      assert.equal(view.getInt16(4 * j + 2 * h, true), expected);
      const roundedSum = f.lanes.reduce(
        (sum, _, idx) =>
          sum + perLane.getInt16(4 * (j * f.lanes.length + idx) + 2 * h, true),
        0,
      );
      if (roundedSum !== expected) beforeRoundingMatters = true;
    }
  }
  assert.ok(beforeRoundingMatters);
  assert.equal(inspectAntennaPort(port, ref).status, "no_unique_match");
  const name = receive(f)[0].name,
    disabled = new Set(f.lanes.map((l) => l.name).filter((n) => n !== name));
  const isolated = send(disabled);
  const match = inspectAntennaPort(isolated.antenna_port, ref);
  assert.equal(match.status, "template_compatible");
  assert.equal(
    match.template_start_sample,
    receive(isolated)[0].reference_sample,
  );
  assert.equal(match.source_identity, null);
  assert.equal(match.simultaneous_satellite_count, null);
  const absent = send(null, ["missing-OCM-row"]).antenna_port;
  assert.equal(absent.bytes, null);
  assert.equal(inspectAntennaPort(absent, ref).template_start_sample, null);
  const muted = send(new Set(f.lanes.map((l) => l.name))).antenna_port;
  assert.equal(muted.status, "available");
  assert.ok(muted.bytes.every((v) => v === 0));
  assert.equal(
    inspectAntennaPort(muted, ref).simultaneous_satellite_count,
    null,
  );
  const pair = await encodeAntennaPort(f),
    meta = JSON.parse(await pair.meta.text());
  const bytes = new Uint8Array(await pair.iq.arrayBuffer());
  assert.deepEqual(bytes, port.bytes);
  assert.equal(meta.global["core:num_channels"], 1);
  assert.ok(!JSON.stringify(meta).includes(name));
  const replay = await replayAntennaPort(meta, bytes, archive);
  assert.deepEqual(replay.portReception, inspectAntennaPort(port, ref));
  assert.deepEqual(replay.observations, []);
  assert.equal(replay.solution.rank, 0);
  assert.equal(replay.solution.position_ecef_m, null);
  assert.equal(replay.solution.condition_number, null);
  assert.deepEqual(replay.solution.uncertainty.axes, []);
  for (const change of [
    (m) => m.global["leopnt:antenna_port"].start_tick++,
    (m) => {
      m.global["leopnt:antenna_port"].lanes = [{ name }];
    },
    (m) => {
      m.global["leopnt:antenna_port"].reference_sha256 = null;
    },
    (m) => {
      m.global["core:sha512"] = null;
    },
    (m) => {
      m.global["core:num_channels"] = 2;
    },
  ]) {
    const invalid = structuredClone(meta);
    change(invalid);
    await assert.rejects(replayAntennaPort(invalid, bytes, archive));
  }
  await assert.rejects(encodeAntennaPort({ antenna_port: absent }));
});

test("the prescribed flight's phase-centre velocity follows the moving and flexing mount", () => {
  const at = mountTrajectory(flight, model);
  for (const t of [0.77, 60.27, 291.37]) {
    const dt = 1e-4,
      l = at(t - dt).position,
      r = at(t + dt).position;
    at(t).velocity.forEach((v, i) =>
      assert.ok(Math.abs(v - (r[i] - l[i]) / (2 * dt)) < 2e-5),
    );
  }
});
