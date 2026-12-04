import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync } from "node:fs";
import { createHash } from "node:crypto";
import {
  buildBroadcastReference,
  prepareBroadcast,
  sampleBroadcast,
  receiveBroadcastFrame,
} from "../web/reports/broadcast.mjs";
import { tangentFrame } from "../web/reports/navigation.mjs";
import { mission, sample, scenario } from "../web/reports/flight-model.mjs";
import { encodeGate, replayGate } from "../web/reports/gate-recording.mjs";
import { runEarthFlight } from "../web/reports/earth-flight.mjs";
import {
  canonicalUtc,
  formatLocalMilliseconds,
  sameUtc,
  taiNanoseconds,
  sampleTick,
} from "../web/reports/ocm-clock.mjs";

const local = (path) => new URL(path, import.meta.url);
const archive = JSON.parse(
  readFileSync(local("../web/reports/navigation-case.json")),
);
const tape = readFileSync(local("../web/reports/broadcast-reference.ci16le"));
const ref = (archive.broadcastReference = await buildBroadcastReference(
  archive.broadcast,
  tape,
));
const enu = tangentFrame(archive.anchor_ecef_m),
  epoch = archive.epochs[8],
  tick = 480 * 250000000;
const state = sample(mission(scenario), 480),
  settings = { bias: 30, sigma: 1.5, seed: 17 };
const send = (s = state, p = settings) =>
  sampleBroadcast(epoch, enu, s, p, ref, tick);
const receive = (frame, r = ref) => receiveBroadcastFrame(frame, r, epoch, enu);
const hash = (algorithm, b) => createHash(algorithm).update(b).digest("hex");

test("UTC leap labels and 250 MS/s latches preserve nanoseconds", () => {
  const last = taiNanoseconds("2016-12-31T23:59:59.999999996Z"),
    leap = taiNanoseconds("2016-12-31T23:59:60Z"),
    midnight = taiNanoseconds("2017-01-01T00:00:00.0Z");
  assert.equal(leap - last, 4n);
  assert.equal(midnight - leap, 1_000_000_000n);
  assert.equal(midnight, taiNanoseconds("2017-01-01T00:00:00.000000000Z"));
  assert.equal(
    canonicalUtc("2016-12-31T23:59:60.500000000Z"),
    "2016-12-31T23:59:60.5Z",
  );
  assert.ok(sameUtc("2017-01-01T00:00:00Z", "2017-01-01T00:00:00.000000000Z"));
  assert.ok(!sameUtc("2016-12-31T23:59:60.999999999Z", "2017-01-01T00:00:00Z"));
  const priorZone = process.env.TZ;
  try {
    process.env.TZ = "Asia/Shanghai";
    assert.equal(formatLocalMilliseconds("2017-01-01T00:00:00Z"), "2017-01-01 08:00:00.000 +08:00");
    assert.equal(formatLocalMilliseconds("2016-12-31T23:59:60.999999999Z"), "2017-01-01 07:59:60.999 +08:00");
    assert.equal(formatLocalMilliseconds("09:30:34.000"), null);
    process.env.TZ = "America/Los_Angeles";
    assert.equal(formatLocalMilliseconds("2026-11-01T08:30:00Z"), "2026-11-01 01:30:00.000 -07:00");
    assert.equal(formatLocalMilliseconds("2026-11-01T09:30:00Z"), "2026-11-01 01:30:00.000 -08:00");
  } finally {
    if (priorZone === undefined) delete process.env.TZ;
    else process.env.TZ = priorZone;
  }
  for (const tag of [
    "unknown",
    "2017-02-30T00:00:00Z",
    "2017-01-01T23:59:60Z",
    "2017-01-01T00:00:00Z\n",
    null,
  ]) {
    assert.equal(canonicalUtc(tag), null);
    assert.equal(sameUtc(tag, tag), false);
  }
  for (const bad of [
    null,
    "1971-12-31T23:59:59Z",
    "2016-02-30T00:00:00Z",
    "2017-01-01T23:59:60Z",
    "2016-12-31T12:00:60Z",
    "2017-01-01T00:00:00.0000000001Z",
    "2017-01-01T00:00:00+01:00",
  ])
    assert.throws(() => taiNanoseconds(bad));
  assert.equal(sampleTick(0n, 250e6), 0);
  assert.equal(sampleTick(leap - last, 250e6), 1);
  for (const ns of [1n, -4n, null, 4n * 2n ** 53n])
    assert.equal(sampleTick(ns, 250e6), null);
  assert.equal(sampleTick(4n, null), null);
});

test("joint flight, SigMF export and replay agree on the exact OCM latch; off-grid windows produce no fix", async () => {
  // Diagnostic clock control. Reuse one geometry without treating these dates as an actual pass.
  const dates = [
    "2016-12-31T23:59:59.999999996Z",
    "2016-12-31T23:59:60Z",
    "2017-01-01T00:00:00.000000001Z",
    "2017-01-01T00:00:00.000000004Z",
  ];
  const controlled = {
    ...archive,
    epochs: dates.map((utc) => ({ ...epoch, utc })),
  };
  const flight = (data, captures = null) =>
    runEarthFlight(data, mission(scenario), null, settings, captures).result;
  const result = flight(controlled);
  assert.deepEqual(
    result.map((e) => e.ocm_elapsed_ns),
    ["0", "4", "1000000005", "1000000008"],
  );
  assert.deepEqual(
    result.map((e) => e.iq?.latch_tick ?? null),
    [0, 1, null, 250000002],
  );
  const missing = result[2];
  assert.equal(missing.iq, null);
  assert.equal(missing.solution.status, "unavailable");
  assert.equal(missing.solution.rank, null);
  assert.equal(missing.solution.position_ecef_m, null);
  assert.equal(missing.corrected, false);
  assert.deepEqual(missing.solution.missing_inputs, [
    "exact_continuous_adc_latch_tick",
  ]);
  assert.deepEqual(flight(controlled, new Map())[2].solution.missing_inputs, [
    "verified_epoch_code5_capture",
  ]);
  const f = result[3].iq;
  for (const broadcast of [
    null,
    { ...controlled.broadcast, sample_rate_hz: null },
    { ...controlled.broadcast, sample_rate_hz: 125e6 },
  ]) {
    const noRate = { ...controlled, broadcast };
    const unavailable = flight(noRate)[3];
    assert.equal(unavailable.iq, null);
    assert.equal(unavailable.solution.position_ecef_m, null);
    assert.deepEqual(unavailable.solution.missing_inputs, [
      "verified_250msps_sample_rate",
    ]);
    await assert.rejects(encodeGate(f, noRate));
  }
  const alternate = {
    ...controlled,
    epochs: controlled.epochs.map((e) => ({
      ...e,
      utc: e.utc.replace("60Z", "60.000000000Z"),
    })),
  };
  assert.deepEqual(flight(alternate)[1].iq.bytes, result[1].iq.bytes);
  const pair = await encodeGate(f, controlled);
  const meta = JSON.parse(await pair.meta.text()),
    bytes = new Uint8Array(await pair.iq.arrayBuffer());
  assert.deepEqual(
    (await replayGate(meta, bytes, controlled)).observations,
    result[3].observations,
  );
  await assert.rejects(
    encodeGate({ ...f, latch_tick: f.latch_tick - 1 }, controlled),
  );
  const g = meta.global["leopnt:gate"];
  g.latch_tick--;
  g.start_tick--;
  g.broadcast.start_tick--;
  await assert.rejects(replayGate(meta, bytes, controlled));
  for (const utc of [dates[1], dates[0], "invalid"])
    assert.throws(() =>
      flight({
        ...controlled,
        epochs: [controlled.epochs[1], { ...epoch, utc }],
      }),
    );
});

test("accelerated flight keeps pending epochs in order and seeking discards stale worker results", async () => {
  const { flightPortReceiver } = await import("../web/reports/flight-port.mjs");
  const entries = archive.epochs.slice(0, 4).map((e) => {
    const t = (Date.parse(e.utc) - Date.parse(archive.epochs[0].utc)) / 1000;
    const job = prepareBroadcast(
      e,
      enu,
      sample(mission(scenario), t),
      { ...settings, disabled: new Set(Object.keys(e.positions_ecef_m)) },
      ref,
      t * 250e6,
    );
    return {
      utc: e.utc,
      iq: job.frame,
      samplePortHistory: job.samplePortHistory,
    };
  });
  const ready = entries.map(() => Promise.withResolvers());
  let calls = 0;
  const reader = flightPortReceiver(
    () => {},
    () => {
      const slot = ready[calls++];
      return {
        postMessage() {
          slot.resolve(this);
        },
        terminate() {},
      };
    },
  );
  function finish(worker, epoch) {
    worker.onmessage({
      data: {
        kind: "complete",
        result: {
          end: {
            diagnostic: true,
            simulation_port: {
              utc: epoch.utc,
              latch_tick: epoch.iq.latch_tick,
            },
            reference_hash_status: "verified",
            decoded_fleet_numbers: [],
          },
          windows: [{ verified_code5_records: [] }],
        },
      },
    });
  }
  const [a, b, c, d] = entries;
  reader.follow(a);
  reader.follow(b);
  reader.follow(b);
  reader.follow(c);
  const first = await ready[0].promise;
  assert.equal(calls, 1);
  finish(first, a);
  assert.deepEqual(a.decodedPort, { count: 0, fleets: [] });
  const second = await ready[1].promise;
  assert.ok(reader.isReading(b));
  reader.follow(d, true);
  finish(second, b);
  assert.equal(b.decodedPort, undefined);
  assert.equal(c.decodedPort, undefined);
  finish(await ready[2].promise, d);
  assert.deepEqual(d.decodedPort, { count: 0, fleets: [] });
  reader.stop();
});

test("the lab broadcast is byte-for-byte the identified source spans, including their own receiver noise", (t) => {
  const path = local("../../data/Starlink_Downlink_IQ_250MSps.bin");
  if (!existsSync(path))
    return t.skip("Original reference recording unavailable");
  const raw = readFileSync(path);
  assert.equal(hash("sha512", raw), archive.broadcast.source_sha512);
  let offset = 0;
  for (const s of archive.broadcast.source_spans) {
    const len = 4 * s.sample_count;
    assert.ok(
      raw
        .subarray(4 * s.first_complex_sample, 4 * s.first_complex_sample + len)
        .equals(tape.subarray(offset, offset + len)),
    );
    offset += len;
  }
  assert.equal(offset, tape.length);
});

test("the transmitter clock and channel list are invariant to aircraft state and clock bias; the observed bytes move", () => {
  const base = send(),
    rows = receive(base);
  assert.equal(rows.length, 4);
  for (const o of rows) {
    assert.equal(
      o.pseudorange_m,
      (base.start_tick - base.broadcast.start_tick - o.reference_sample) *
        (299792458 / 250000000),
    );
    const lane = base.lanes.findIndex((l) => l.name === o.name);
    for (let j = 0; j < base.samples; j++) {
      const at = (base.lanes.length * j + lane) * 4;
      assert.deepEqual(
        [...base.bytes.slice(at, at + 4)],
        [
          ...tape.subarray(
            4 * (o.reference_sample + j),
            4 * (o.reference_sample + j + 1),
          ),
        ],
      );
    }
  }
  for (const f of [
    send({
      ...state,
      position: state.position.map((v, i) => v + (i === 0 ? 1000 : 0)),
    }),
    send(state, { ...settings, bias: settings.bias + 1000 }),
  ]) {
    assert.deepEqual(f.broadcast, base.broadcast);
    assert.deepEqual(f.lanes, base.lanes);
    assert.equal(f.start_tick, base.start_tick);
    assert.notDeepEqual(f.bytes, base.bytes);
    assert.notDeepEqual(
      receive(f).map((o) => o.reference_sample),
      rows.map((o) => o.reference_sample),
    );
  }
  const off = send(state, {
    ...settings,
    disabled: new Set(base.lanes.map((l) => l.name)),
  });
  assert.deepEqual(off.lanes, base.lanes);
  assert.deepEqual(off.broadcast, base.broadcast);
  assert.deepEqual(receive(off), []);
  assert.ok(base.lanes.every((l) => !Object.hasOwn(l, "tx_tick")));
});

test("a missing, ambiguous, saturated or below-threshold match supplies no pseudorange", async () => {
  const f = send(),
    before = receive(f),
    chosen = before[0],
    name = chosen.name;
  const lane = f.lanes.findIndex((l) => l.name === name);
  const scaled = {
    ...f,
    waveform_mode: "scaled_template",
    carrier_source: "user_supplied",
    diagnostic_frequency_hz: 12.7e9,
    relative_threshold_db: -12,
  };
  assert.ok(receive(scaled).some((o) => o.name === name));
  assert.deepEqual(receive({ ...scaled, relative_threshold_db: 1 }), []);
  const rails = { ...scaled, bytes: f.bytes.slice() };
  new DataView(rails.bytes.buffer).setInt16(4 * lane, 32767, true);
  assert.ok(!receive(rails).some((o) => o.name === name));
  for (const delta of [
    { broadcast: null },
    { broadcast: { ...f.broadcast, start_tick: null } },
    { broadcast: { ...f.broadcast, reference_sha256: "wrong" } },
    { sigma_m: null },
    { bytes: f.bytes.subarray(1) },
    { lanes: f.lanes.map((l) => ({ ...l, tx_tick: 0 })) },
  ])
    assert.deepEqual(receive({ ...f, ...delta }), []);
  assert.deepEqual(receiveBroadcastFrame(f, null, epoch, enu), []);
  await assert.rejects(
    buildBroadcastReference(archive.broadcast, tape.subarray(4)),
  );
  await assert.rejects(
    buildBroadcastReference({ ...archive.broadcast, sha256: "bad" }, tape),
  );
  // Duplicate this genuine recorded window elsewhere on an explicitly diagnostic test tape.
  const twin = Buffer.from(tape);
  twin.copy(
    twin,
    0,
    4 * chosen.reference_sample,
    4 * (chosen.reference_sample + f.samples),
  );
  const ambiguous = await buildBroadcastReference(
    { ...archive.broadcast, sha256: hash("sha256", twin) },
    twin,
  );
  assert.ok(
    !receive(
      { ...f, broadcast: { ...f.broadcast, reference_sha256: ambiguous.sha } },
      ambiguous,
    ).some((o) => o.name === name),
  );
});

test("broadcast replay preserves four-lane ambiguity and losing a lane reduces rank", async () => {
  const f = send(),
    rows = receive(f),
    pair = await encodeGate(f, archive);
  const meta = JSON.parse(await pair.meta.text()),
    bytes = new Uint8Array(await pair.iq.arrayBuffer());
  const gate = meta.global["leopnt:gate"];
  assert.equal(meta.global["core:extensions"][0].version, "2.0.0");
  assert.ok(gate.lanes.every((l) => !Object.hasOwn(l, "tx_tick")));
  const replay = await replayGate(meta, bytes, archive);
  assert.deepEqual(replay.observations, rows);
  assert.equal(replay.solution.rank, 4);
  assert.equal(replay.solution.status, "underdetermined");
  assert.equal(replay.solution.position_ecef_m, null);
  for (const change of [
    (g) => {
      g.broadcast.start_tick++;
    },
    (g) => {
      g.broadcast.reference_sha256 = "unknown";
    },
    (g) => {
      g.lanes[0].tx_tick = 0;
    },
    (g) => {
      g.latch_tick++;
      g.start_tick++;
      g.broadcast.start_tick++;
    },
    (g) => {
      delete g.broadcast;
    },
  ]) {
    const bad = structuredClone(meta);
    change(bad.global["leopnt:gate"]);
    await assert.rejects(replayGate(bad, bytes, archive));
  }
  const lane = f.lanes.findIndex((l) => l.name === rows[0].name);
  for (let j = 0; j < f.samples; j++) {
    const at = (j * f.lanes.length + lane) * 4;
    bytes.fill(0, at, at + 4);
  }
  meta.global["core:sha512"] = hash("sha512", bytes);
  const lost = await replayGate(meta, bytes, archive);
  assert.equal(lost.observations.length, 3);
  assert.equal(lost.solution.rank, 3);
  assert.equal(lost.solution.position_ecef_m, null);
  assert.equal(lost.solution.clock_bias_m, null);
});
