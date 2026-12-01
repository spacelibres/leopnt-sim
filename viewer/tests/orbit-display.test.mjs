import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { displayOrbitAnchors, loadOrbitIndex } from "../web/reports/archived-replay.mjs";
import { buildOrbitTrack, sampleOrbitPositions, setOrbitTrackInput } from "../web/reports/navigation-core.mjs";

const reports = new URL("../web/reports/", import.meta.url);
const readReport = async name => new Response(await readFile(new URL(name, reports)));

test("Rust HPOP display moves between exact OCM anchors and preserves the seam", async () => {
  const archive = await loadOrbitIndex(readReport);
  const scenario = await (await readReport("overlap-flight.json")).json();
  const [first, second, third] = scenario.epochs.map(e => e.utc);
  const [left, right] = await Promise.all([
    displayOrbitAnchors(archive, first, second),
    displayOrbitAnchors(archive, second, third),
  ]);
  assert.ok(left.names.length > 10_000);
  assert.equal(await displayOrbitAnchors(archive, first, "2026-11-30T13:08:43Z"), null);
  const row = left.names.findIndex(name => right.names.includes(name));
  const nextRow = right.names.indexOf(left.names[row]);
  const position = (anchors, i, endpoint) =>
    Array.from(anchors.states.subarray(i * 12 + endpoint, i * 12 + endpoint + 3));
  const at = (i, seconds) => Array.from(sampleOrbitPositions(60, seconds).subarray(i * 3, i * 3 + 3));
  const distance = (a, b) => Math.hypot(...a.map((x, i) => x - b[i]));
  const anchor = position(left, row, 6);
  setOrbitTrackInput(buildOrbitTrack(left.states, 60, true));
  assert.deepEqual(at(row, 0), position(left, row, 0));
  assert.ok(distance(at(row, 0), at(row, 30)) > 100_000);
  assert.deepEqual(at(row, 60), anchor);
  const before = at(row, 59.99);
  setOrbitTrackInput(buildOrbitTrack(right.states, 60, true));
  assert.deepEqual(at(nextRow, 0), anchor);
  const after = at(nextRow, 0.01);
  const leftStep = anchor.map((x, i) => x - before[i]);
  const rightStep = after.map((x, i) => x - anchor[i]);
  assert.ok(distance(leftStep, rightStep) < 0.01);
});
