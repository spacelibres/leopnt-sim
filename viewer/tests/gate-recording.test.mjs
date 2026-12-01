import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import {
  transmitEpoch,
  receiveEpoch,
  solveEarthEpoch,
  tangentFrame,
} from "../web/reports/navigation.mjs";
import { multiplexFrame } from "../web/reports/receiver-frame.mjs";
import { mission, sample, scenario } from "../web/reports/flight-model.mjs";
import { encodeGate, replayGate } from "../web/reports/gate-recording.mjs";
const archive = JSON.parse(
  readFileSync(new URL("../web/reports/navigation-case.json", import.meta.url)),
);
const enu = tangentFrame(archive.anchor_ecef_m),
  epoch = archive.epochs[8],
  truth = sample(mission(scenario), 480);
const nativePacket = transmitEpoch(
  epoch,
  enu,
  truth,
  { bias: 30, sigma: 1.5, seed: 17 },
  archive.pulse,
  480 * 250000000,
);
async function pair() {
  const files = await encodeGate(multiplexFrame(nativePacket), archive);
  return {
    meta: JSON.parse(await files.meta.text()),
    bytes: new Uint8Array(await files.iq.arrayBuffer()),
  };
}
test("four simulated SigMF lanes preserve the same ambiguous range geometry on replay", async () => {
  const { meta, bytes } = await pair();
  assert.equal(meta.global["core:num_channels"], 4);
  assert.equal(meta.global["leopnt:gate"].rf_carrier_hz, null);
  assert.equal(meta.global["leopnt:gate"].carrier_source, "unavailable");
  assert.doesNotMatch(
    JSON.stringify(meta),
    /position|pseudorange_m|clock_bias|receiver_ecef|solution|anchor/,
  );
  const ref = solveEarthEpoch(
    epoch.utc,
    receiveEpoch(nativePacket, archive.pulse.iq),
    enu,
  );
  const r = await replayGate(meta, bytes, archive);
  assert.equal(r.solution.rank, 4);
  assert.equal(r.solution.status, "underdetermined");
  assert.match(r.solution.reason, /多个/);
  assert.equal(r.solution.position_ecef_m, null);
  assert.deepEqual(r.solution, ref);
  assert.deepEqual(
    r.observations,
    receiveEpoch(nativePacket, archive.pulse.iq),
  );
  for (let i = 0; i < nativePacket.samples; i++)
    bytes.fill(0, 16 * i, 16 * i + 4);
  await assert.rejects(replayGate(meta, bytes, archive), /SHA-512/);
  meta.global["core:sha512"] = createHash("sha512").update(bytes).digest("hex");
  const lost = await replayGate(meta, bytes, archive);
  assert.equal(lost.observations.length, 3);
  assert.equal(lost.solution.rank, 3);
  assert.equal(lost.solution.position_ecef_m, null);
});
test("replay rejects wrong or missing ephemerides, template, clocks, layout and diagnostic provenance", async () => {
  const { meta, bytes } = await pair();
  for (const change of [
    (m) => (m.global["leopnt:gate"].lanes[0].ocm_sha256 = "0".repeat(64)),
    (m) => (m.global["leopnt:gate"].template_sha256 = "0".repeat(64)),
    (m) =>
      (m.global["leopnt:gate"].lanes[1] = m.global["leopnt:gate"].lanes[0]),
    (m) => (m.global["leopnt:gate"].latch_tick = null),
    (m) => (m.global["leopnt:gate"].diagnostic = false),
    (m) => (m.global["leopnt:gate"].rf_carrier_hz = 10.7e9),
    (m) => (m.global["leopnt:gate"].sigma_m = null),
    (m) => (m.global["core:sample_rate"] = 1),
    (m) => (m.captures[0]["core:header_bytes"] = 4),
    (m) => m.captures.push({ "core:sample_start": 1 }),
    (m) => (m.global["leopnt:gate"].utc = null),
  ]) {
    const altered = structuredClone(meta);
    change(altered);
    await assert.rejects(replayGate(altered, bytes, archive));
  }
  const other = {
    input_files: [
      { role: "ocm", object_name: "unknown", sha256: "0".repeat(64) },
    ],
    printed_positions_ecef_m: {},
  };
  await assert.rejects(replayGate(meta, bytes, archive, other), /OCM/);
  const inputs = archive.sources.map((s) => ({
    role: "ocm",
    object_name: s.object,
    sha256: s.sha256,
  }));
  const source = {
    input_files: inputs,
    gate_orbit_sources: {
      utc: epoch.utc.replace(/(\.\d{6})Z$/, "$1000Z"),
      objects: Object.fromEntries(
        inputs.map((s) => [s.object_name, [s.sha256]]),
      ),
    },
    printed_positions_ecef_m: {
      [epoch.utc.replace(/(\.\d{6})Z$/, "$1000Z")]: epoch.positions_ecef_m,
    },
  };
  const raw = await replayGate(meta, bytes, archive, source);
  assert.equal(raw.orbitSource, "所选 OCM 原文件");
  assert.equal(raw.solution.rank, 4);
  await assert.rejects(
    encodeGate({ ...multiplexFrame(nativePacket), lanes: [] }, archive),
    /没有可播发/,
  );
});
