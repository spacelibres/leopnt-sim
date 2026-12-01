import assert from "node:assert/strict";
import { test } from "node:test";
import { timingAt, timingSummary } from "../web/reports/flight-timing.mjs";

test("a prepared navigation result is not an applied correction before its flight time", () => {
  const fix = {
    utc: "2026-11-30T13:09:42Z", t: 60, availableAt: 60.012, appliedAt: 62,
    solution: { position_enu_m: [1, 2, 3] }, corrected: true,
  };
  const next = { utc: "2026-11-30T13:10:42Z", t: 120, availableAt: 120.012,
    capture: { pending: true }, corrected: false };
  const epochs = [fix, next];
  const timings = new Map([[fix.utc, { decodeMs: 149, totalMs: 200, completed: true }]]);
  assert.equal(timingAt(epochs, 59, timings).current, undefined);
  assert.equal(timingAt(epochs, 60.005, timings).state, "接收窗尚未闭合");
  assert.equal(timingAt(epochs, 61, timings).age, null);
  assert.equal(timingAt(epochs, 63, timings).age, 1);
  assert.equal(timingAt(epochs, 63, timings).record.decodeMs, 149);
  assert.equal(timingAt(epochs, 121, timings).usingInertial, true);
  assert.equal(timingAt(epochs, 121, timings).state, "等待本窗 IQ 处理");
});

test("P95 samples processed windows while excluding pending and failed tasks", () => {
  const windows = new Map([
    ["a", { completed: true, totalMs: 200 }],
    ["b", { completed: true, totalMs: 250 }],
    ["c", { completed: false, totalMs: 2000 }],
    ["d", {}],
  ]);
  assert.deepEqual(timingSummary(windows), { count: 2, p95: 250 });
  assert.deepEqual(timingSummary(new Map()), { count: 0, p95: null });
});
