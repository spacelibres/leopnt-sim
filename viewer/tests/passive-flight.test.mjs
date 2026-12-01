import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { loadOrbitIndex } from "../web/reports/archived-replay.mjs";
import { code5TransmitterInput } from "../web/reports/code5-port.mjs";
import { preparePassiveFlight, scorePassiveGroup } from "../web/reports/passive-flight.mjs";
import { passiveQueue } from "../web/reports/passive-queue.mjs";
import { decodePassiveFlight } from "../web/reports/passive-receive.mjs";

test("passive acquisition advances with a busy decoder and stale results stay unpublished", () => {
  const queue = passiveQueue(1000, 2);
  for (let i = 0; i < 3; i++) {
    const input = queue.add({ id: i, readyAt: i * 200 }, i * 200);
    assert.equal(input.accepted, true);
    assert.deepEqual(input.dropped.map(job => job.id), i === 2 ? [0] : []);
  }
  const next = queue.take(1250);
  assert.deepEqual(next.expired.map(job => job.id), [1]);
  assert.equal(next.job.id, 2);
  assert.equal(queue.admit(100, 100, 1250), "expired");
  assert.equal(queue.admit(300, 1140, 1250), "published");
  assert.equal(queue.admit(299, 1135, 1250), "older");
});

test("5 Hz pilot detection uses absolute ADC samples and decoded subsecond transmit time", async () => {
  const root = new URL("../web/reports/", import.meta.url);
  const read = name => readFile(new URL(name, root));
  const [base, log, orbit] = await Promise.all([
    read("overlap-flight.json").then(JSON.parse),
    read("four-code5-diagnostic.json").then(JSON.parse),
    loadOrbitIndex(async name => new Response(await read(name))),
  ]);
  const trial = await preparePassiveFlight(base, orbit, code5TransmitterInput(log), 2);
  const first = await trial.transmit(0);
  const second = await trial.transmit(1);
  assert.equal(second.through_sample - first.through_sample, 50_000_000);
  const result = decodePassiveFlight(second.bytes, second.first_sample, trial.clock);
  assert.equal(result.groups.length, 1);
  const received = result.groups[0];
  assert.equal(received.utc, "2026-11-30T13:09:42.200000000Z");
  assert.equal(received.observations.length, 5);
  assert.equal(received.rank, 4);
  assert.equal(received.status, "available");
  assert.ok(scorePassiveGroup(received, trial.antennaTruth)?.error.spatial_m < 10);
});
