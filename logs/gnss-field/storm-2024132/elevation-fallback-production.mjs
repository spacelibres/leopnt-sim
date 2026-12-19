import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [station, doy] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(station) && ["075", "132"].includes(doy));
const prefix = `logs/gnss-field/storm-2024132/${station}-2024${doy}`;
const priorPath = prefix + "-elevation-fallback.json";
const prior = JSON.parse(readFileSync(priorPath, "utf8"));
const digest = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
for (const item of prior.inputs) assert.equal(digest(item.path).sha256, item.sha256);
const source = JSON.parse(readFileSync(prefix + ".json", "utf8"));
const obs = prior.inputs.find(row => row.path.endsWith(".rnx")).path;
const nav = prior.inputs.filter(row => row.path.endsWith("_MN.rnx.gz")).map(row => row.path);
assert.equal(nav.length, 2);
const settings = {
  minimum_elevation_deg: 15, code_residual_limit_m: 20, gps_ionosphere: true, bds_ionosphere: true,
};
const runtime = await receiverModuleSha256();
assert.match(runtime, /^[a-f0-9]{64}$/);
const shared = {
  ...settings, observation: readFileSync(obs, "utf8"),
  navigation: nav.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
  static_reference: source.reference,
};
function solve(config) {
  const result = calculateSimulationCore("solve_gnss_rinex_observations", {
    input: { ...shared, ...config }, runtime_wasm_sha256: runtime,
  });
  return {
    availability: result.field_validation.availability,
    errors: result.field_validation.position_errors,
    rows: result.epochs.map(epoch => ({
      time: epoch.original_time, position: epoch.position_ecef_m,
      spatial_m: epoch.reference_error?.spatial_m ?? null, fallback: epoch.elevation_fallback ?? null,
      code_quality: epoch.code_quality, redundant_observations: epoch.residual_degrees_of_freedom,
    })),
  };
}

const primary = solve({});
const rescued = solve({ fallback_elevation_deg: 5 });
assert.equal(primary.rows.length, 2880);
assert.equal(rescued.rows.length, primary.rows.length);
assert.deepEqual(primary.availability, source.modes.both.coverage);
assert.equal(primary.errors.p95_m[2], prior.primary.p95_m);
assert.equal(rescued.availability.position_fixes, prior.alternatives["5"].metrics.fixes);
assert.equal(rescued.availability.longest_closed_no_fix_gap_s, prior.alternatives["5"].metrics.longest_closed_no_fix_gap_s);
const recovered = [];
const attempts = [];
const sharedPositionChanges = [];
for (const [i, before] of primary.rows.entries()) {
  const after = rescued.rows[i];
  assert.equal(before.time, after.time);
  assert.equal(before.fallback, null);
  if (before.position) {
    assert(after.position && !after.fallback);
    sharedPositionChanges.push(Math.hypot(...after.position.map((coordinate, axis) => coordinate - before.position[axis])));
  }
  if (after.fallback) {
    attempts.push(after.time);
    assert.equal(after.fallback.minimum_elevation_deg, 5);
  }
  if (!before.position && after.position) {
    assert(after.fallback?.recovered && after.redundant_observations > 0);
    assert(["consistent", "excluded"].includes(after.code_quality.status));
    recovered.push({
      time: after.time, spatial_error_m: after.spatial_m, redundant_observations: after.redundant_observations,
      code_quality: after.code_quality, fallback: after.fallback,
    });
  }
}
assert.deepEqual(attempts, prior.eligible_geometry_failures);
assert.equal(recovered.length, prior.alternatives["5"].recovered_epochs);
const maxChange = Math.max(...sharedPositionChanges);
assert(maxChange < 0.01, `shared position could drift more than 1 cm: ${maxChange}`);
const summary = {
  station: source.station, observation_day_gpst: source.observation_day_gpst, provenance: "derived",
  runtime_wasm_sha256: runtime, files: [digest(priorPath), ...prior.inputs],
  settings: { ...settings, fallback_elevation_deg: 5, navigation_received_at: null },
  original: { coverage: primary.availability, errors: primary.errors },
  with_fallback: { coverage: rescued.availability, errors: rescued.errors },
  recovered,
  max_spatial_change_in_preexisting_fixes_m: maxChange,
};
writeFileSync(prefix + "-elevation-fallback-production.json", JSON.stringify(summary, null, 2) + "\n");
console.log(source.station, source.observation_day_gpst, recovered.map(row => [row.time, row.spatial_error_m]),
  rescued.availability.longest_closed_no_fix_gap_s, maxChange);
