import assert from "node:assert/strict";
import { test } from "node:test";
import { holdFix } from "../web/reports/usb-nav-view.mjs";

// The measured flight source is a zero-order hold of the newest GNSS fix, never
// an interpolation (AGENTS §1).  The velocity is a finite difference of the two
// newest distinct fixes (`derived`), and it is `null`—never `0`—while only one
// distinct fix exists (AGENTS §8).  A fake identity frame keeps the test free of
// the WASM frame math.
const frame = ecef => ecef;

const twoFixes = [
  { utc: 1000, ecef: [0, 0, 0] },
  { utc: 2000, ecef: [3, 4, 0] },
];

test("a fix inside the hold window is zero-order held into the frame", () => {
  const held = holdFix(twoFixes, frame, 2500);
  assert.equal(held.fix_utc, 2000, "holds the newest fix at or before utc");
  assert.deepEqual(held.position, [3, 4, 0], "position is the held fix, not interpolated");
  assert.equal(held.age_ms, 500, "reports the hold age");
  assert.equal(held.source, "gnss_zero_order_hold");
});

test("a fix older than the 2 s hold window is treated as missing", () => {
  assert.equal(holdFix(twoFixes, frame, 2000 + 2001), null,
    "past the hold window the epoch must not invent a position");
  assert.equal(holdFix(twoFixes, frame, 999), null,
    "a utc before the first fix has nothing to hold");
});

test("velocity is the finite difference of the two newest distinct fixes", () => {
  const held = holdFix(twoFixes, frame, 2500);
  assert.deepEqual(held.velocity, [3, 4, 0], "1 s spacing gives the raw displacement rate");
});

test("a repeated epoch keeps the same derived velocity instead of decaying to zero", () => {
  const first = holdFix(twoFixes, frame, 2400);
  const later = holdFix(twoFixes, frame, 2600);
  assert.deepEqual(later.velocity, first.velocity,
    "the finite difference pairs the two newest distinct fixes, not the held epoch with itself");
});

test("with no earlier distinct fix the velocity is null, never zero", () => {
  const held = holdFix([{ utc: 1000, ecef: [1, 2, 3] }], frame, 1500);
  assert.deepEqual(held.position, [1, 2, 3]);
  assert.equal(held.velocity, null, "a lone fix cannot support a finite-difference velocity");
});
