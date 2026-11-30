import assert from "node:assert/strict";
import { test } from "node:test";
import { open, readFile } from "node:fs/promises";
import { createHash } from "node:crypto";
import {
  geodetic,
  geoidGrid,
  verticalHeight,
  heightColumn,
  phaseCentreDifference,
} from "../web/reports/geoid.mjs";

test("phase-centre differences preserve a measured zero and the signed local up at either pole", () => {
  const b = 6378137 * (1 - 1 / 298.257223563);
  for (const sign of [-1, 1]) {
    const reference = [0, 0, sign * b];
    const delta = phaseCentreDifference([3, 4, reference[2] + 12], reference);
    assert.deepEqual(delta, {
      delta_ecef_m: [3, 4, 12],
      horizontal_m: 5,
      up_m: sign * 12,
      separation_m: 13,
    });
    assert.equal(phaseCentreDifference(reference, reference).separation_m, 0);
    assert.equal(phaseCentreDifference(null, reference), null);
    assert.equal(phaseCentreDifference(reference, null), null);
    assert.equal(phaseCentreDifference(reference, [0, 0, 0]), null);
  }
});
const root = new URL("../web/reports/egm2008/", import.meta.url);
const index = JSON.parse(await readFile(new URL("index.json", root)));
async function range(start, count) {
  const file = await open(new URL("us_nga_egm08_25.tif", root));
  try {
    const buf = Buffer.alloc(count);
    const { bytesRead } = await file.read(buf, 0, count, start);
    assert.equal(bytesRead, count);
    return buf;
  } finally {
    await file.close();
  }
}
test("full-resolution NGA geoid agrees with PROJ vgridshift, across tile boundaries, poles and longitude seam", async () => {
  // pyproj 3.8.0 / PROJ 9.8.1 Transformer: +proj=vgridshift +grids=us_nga_egm08_25.tif +multiplier=1.
  const grid = geoidGrid(index, range);
  const checks = [
    [30.281491407582, -97.623993083531, -27.02576948737573],
    [0, 0, 17.22508430480957],
    [51.5, -0.12, 46.06868927001953],
    [-33.9, 151.2, 22.248139343261755],
    [89.99, 179.99, 14.878972172546405],
    [-90, 180, -30.14996910095215],
    [32.771, -73.322, -50.761181640869125],
  ];
  for (const [lat, lon, n] of checks) {
    assert.ok(await grid.prefetch(lat, lon));
    assert.ok(Math.abs(grid.query(lat, lon).value - n) < 1e-7);
    assert.ok(Math.abs(grid.query(lat, lon + 360).value - n) < 1e-7);
  }
  assert.ok(await grid.prefetch(90, -180));
  assert.equal(grid.query(90, 180).value, 14.8985013961792);
});
test("WGS84 h, modeled N and H retain the correct sign and missing data cannot create a height", async () => {
  const grid = geoidGrid(index, range),
    position = [6378137 + 125, 0, 0];
  assert.deepEqual(geodetic(position), { lat: 0, lon: 0, h: 125 });
  assert.equal(geodetic([0, 0, 0]), null);
  await grid.prefetch(0, 0);
  const result = verticalHeight(position, grid);
  assert.equal(result.orthometric_height_m, 125 - 17.22508430480957);
  const identity = (v) => v;
  identity.vectorToENU = identity;
  const column = heightColumn(position, result, identity);
  assert.equal(column.ellipsoid[0], 6378137);
  assert.equal(column.geoid[0], 6378137 + result.geoid_undulation_m);
  const local = heightColumn(position, result);
  assert.deepEqual(local.fix, [0, 0, 0]);
  assert.deepEqual(local.ellipsoid, [0, 0, -125]);
  assert.equal(local.heightSigmaBounds, undefined);
  assert.deepEqual(local.geoid, [0, 0, -result.orthometric_height_m]);
  const bounds = { datum: "EGM2008_orthometric", bounds_m: [100, 120] };
  const orthometricColumn = heightColumn(position, result, undefined, bounds);
  assert.deepEqual(
    orthometricColumn.heightBounds,
    bounds.bounds_m.map((h) => [0, 0, h - result.orthometric_height_m]),
  );
  const ellipsoidColumn = heightColumn(position, result, undefined, {
    ...bounds,
    datum: "WGS84_ellipsoid",
  });
  assert.deepEqual(ellipsoidColumn.heightBounds, [
    [0, 0, -25],
    [0, 0, -5],
  ]);
  assert.equal(local.heightBounds, undefined);
  assert.equal(
    heightColumn(position, result, undefined, { ...bounds, datum: "AGL" })
      .heightBounds,
    undefined,
  );
  assert.equal(heightColumn(null, result, identity), null);
  assert.equal(result.model_uncertainty_m, null);
  for (const absent of [null, [], [null, 0, 0]])
    assert.equal(verticalHeight(absent, grid).orthometric_height_m, null);
  const bad = geoidGrid(index, async () => new Uint8Array(1));
  assert.equal(await bad.prefetch(0, 0), false);
  const missing = verticalHeight(position, bad);
  assert.equal(missing.ellipsoid_height_m, 125);
  assert.equal(missing.geoid_undulation_m, null);
  assert.equal(missing.orthometric_height_m, null);
  const projected = heightColumn(position, missing, identity, undefined, {
    ellipsoidal_height_sigma_m: 2,
  });
  assert.deepEqual(projected.heightSigmaBounds, [
    [position[0] - 2, 0, 0],
    [position[0] + 2, 0, 0],
  ]);
  assert.equal(projected.geoid, null);
  const partial = heightColumn(position, missing, undefined, {
    datum: "WGS84_ellipsoid",
    bounds_m: [123, 128],
    reference_bounds_m: [98, 99],
  });
  assert.deepEqual(partial.ellipsoid, [0, 0, -125]);
  assert.deepEqual(partial.heightBounds, [
    [0, 0, -2],
    [0, 0, 3],
  ]);
  assert.deepEqual(partial.referenceHeightBounds, [
    [0, 0, -27],
    [0, 0, -26],
  ]);
  assert.equal(partial.geoid, null);
  assert.equal(
    heightColumn(position, missing, undefined, bounds).heightBounds,
    undefined,
  );
  assert.match(missing.reason, /摘要/);
  assert.equal(await grid.prefetch(91, 0), false);
});
test("global 3D mesh contains the source nodes and the original file matches the published checksum", async () => {
  const file = await open(new URL("us_nga_egm08_25.tif", root)),
    hash = createHash("sha256");
  for await (const part of file.createReadStream()) hash.update(part);
  assert.equal(hash.digest("hex"), index.sha256);
  const bytes = await readFile(new URL("surface.f32le", root));
  assert.equal(
    createHash("sha256").update(bytes).digest("hex"),
    index.surface.sha256,
  );
  const grid = geoidGrid(index, range);
  for (const [x, y] of [
    [0, 0],
    [90, 45],
    [13, 62],
    [179, 90],
  ]) {
    const lat = 90 - 2 * y,
      lon = 2 * x - 180;
    await grid.prefetch(lat, lon);
    assert.equal(
      bytes.readFloatLE((y * 180 + x) * 4),
      grid.query(lat, lon).value,
    );
  }
});
