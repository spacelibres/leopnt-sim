import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readSymbols, verifySymbolIndex } from "../web/reports/subcarriers.mjs";

test("subcarrier decoding preserves zero and signed IQ and rejects damaged or missing components", async () => {
  const bytes = new ArrayBuffer(16),
    view = new DataView(bytes);
  view.setFloat32(8, -3, true);
  view.setFloat32(12, 4, true);
  const frame = {
    first_slot: 2,
    last_slot: 2,
    sha256: createHash("sha256").update(new Uint8Array(bytes)).digest("hex"),
  };
  const data = await readSymbols(frame, 2, bytes);
  assert.deepEqual([...data.iq], [0, 0, -3, 4]);
  assert.equal(data.max, 5);
  await assert.rejects(readSymbols(frame, 2, bytes.slice(0, 12)), /长度/);
  new Uint8Array(bytes)[0] ^= 1;
  await assert.rejects(readSymbols(frame, 2, bytes), /SHA-256/);
  assert.throws(
    () =>
      verifySymbolIndex({
        schema: "leopnt-subcarrier-symbols/v1",
        status: "unavailable",
        reason: "缺少原始 IQ",
      }),
    /缺少原始 IQ/,
  );
});
