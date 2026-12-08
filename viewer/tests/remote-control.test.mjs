import assert from "node:assert/strict";
import { test } from "node:test";
import { BRIDGE, axis, buttonPayload, routeFor, stickPayload } from "../web/reports/remote-control.mjs";

test("hardware mode selects the matching local bridge", () => {
  assert.equal(routeFor("fly"), "fly");
  assert.equal(routeFor("usb"), "usb");
  // Anything unrecognised falls back to the discrete USB console bridge.
  assert.equal(routeFor("hybrid"), "usb");
  assert.equal(routeFor(undefined), "usb");
  assert.equal(BRIDGE.fly, "http://127.0.0.1:8773");
  assert.equal(BRIDGE.usb, "http://127.0.0.1:8774");
});

test("stick payload is clamped to the firmware -100..100 range", () => {
  assert.deepEqual(stickPayload(-100, 0, 12, -45), { th: -100, r: 0, p: 12, y: -45 });
  assert.deepEqual(stickPayload(250, -250, 30.6, 0), { th: 100, r: -100, p: 31, y: 0 });
  // A missing or non-numeric axis must not become NaN in the payload.
  assert.deepEqual(stickPayload(undefined, "x", null, 0), { th: 0, r: 0, p: 0, y: 0 });
});

test("button payload normalises the press flag", () => {
  assert.deepEqual(buttonPayload(0, 1), { b: 0, s: 1 });
  assert.deepEqual(buttonPayload(2), { b: 2, s: 1 });
  assert.deepEqual(buttonPayload(1, 0), { b: 1, s: 0 });
});

test("axis keeps integers and rejects the unparseable", () => {
  assert.equal(axis("50"), 50);
  assert.equal(axis(-100.4), -100);
  assert.equal(axis("abc"), 0);
});
