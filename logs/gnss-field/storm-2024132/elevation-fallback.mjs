import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [station, doy] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(station) && ["075", "132"].includes(doy));
const archive = "logs/gnss-field/storm-2024132/";
const sourcePath = `${archive}${station}-2024${doy}.json`;
const files = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
const source = JSON.parse(readFileSync(sourcePath, "utf8"));
const runtime = await receiverModuleSha256();
assert.equal(runtime, source.runtime_wasm_sha256);
for (const item of source.inputs) assert.equal(files(item.path).sha256, item.sha256);
const observation = source.inputs.find(row => row.path.endsWith(".rnx")).path;
const navigation = source.inputs.filter(row => row.path.endsWith("_MN.rnx.gz")).map(row => row.path);
assert.equal(navigation.length, 2);
const common = {
  observation: readFileSync(observation, "utf8"),
  navigation: navigation.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
  static_reference: source.reference,
  gps_ionosphere: true,
  bds_ionosphere: true,
  code_residual_limit_m: 20,
};
function solve(mask) {
  return calculateSimulationCore("solve_gnss_rinex_observations", {
    input: { ...common, minimum_elevation_deg: mask },
    runtime_wasm_sha256: runtime,
  }).epochs.map(epoch => ({
    time: epoch.original_time,
    gps: [epoch.gps_seconds, epoch.gps_picoseconds],
    status: epoch.status,
    spatial_m: epoch.reference_error?.spatial_m ?? null,
    missing_inputs: epoch.missing_inputs,
    rank: epoch.rank,
    pdop: epoch.pdop,
    residual_degrees_of_freedom: epoch.residual_degrees_of_freedom,
    quality: epoch.code_quality,
    minimum_used_elevation_deg: minimumElevation(epoch.ranges),
  }));
}
function minimumElevation(ranges) {
  const used = ranges.filter(range => range.used && range.elevation_deg != null);
  return used.length ? Math.min(...used.map(range => range.elevation_deg)) : null;
}
function metrics(rows) {
  let previousFix = null;
  let missing = false;
  let longestGap = null;
  const scores = [];
  for (const row of rows) {
    const [seconds, picoseconds] = row.gps;
    assert.equal(picoseconds, 0);
    if (row.spatial_m == null) {
      missing = true;
      continue;
    }
    if (missing && previousFix != null) longestGap = Math.max(longestGap ?? 0, seconds - previousFix);
    previousFix = seconds;
    missing = false;
    scores.push(row.spatial_m);
  }
  scores.sort((a, b) => a - b);
  return {
    fixes: scores.length, longest_closed_no_fix_gap_s: longestGap,
    p95_m: scores[Math.ceil(scores.length * 0.95) - 1] ?? null,
    rmse_m: scores.length ? Math.sqrt(scores.reduce((sum, value) => sum + value ** 2, 0) / scores.length) : null,
    max_m: scores.at(-1) ?? null,
  };
}

const strict = solve(15);
const needed = strict.flatMap((row, index) =>
  row.status !== "available" && row.missing_inputs.includes("sufficient_code_geometry_above_minimum_elevation") ? [index] : []);
const alternatives = {};
const start = metrics(strict);
assert.equal(start.fixes, source.modes.both.coverage.position_fixes);
assert.equal(start.longest_closed_no_fix_gap_s, source.modes.both.coverage.longest_closed_no_fix_gap_s);
for (const mask of [10, 5, null]) {
  const comparison = needed.length ? solve(mask) : null;
  const evidence = needed.map(index => {
    const original = strict[index];
    const alternative = comparison[index];
    assert.deepEqual(original.gps, alternative.gps);
    const admissible = alternative.status === "available" && alternative.rank === 3 &&
      alternative.residual_degrees_of_freedom > 0 &&
      ["consistent", "excluded"].includes(alternative.quality?.status);
    return { ...alternative, epoch_index: index, admissible };
  });
  const selected = strict.slice();
  for (const item of evidence) if (item.admissible) selected[item.epoch_index] = item;
  alternatives[mask ?? "unmasked"] = {
    minimum_elevation_deg: mask,
    metrics: metrics(selected),
    recovered_epochs: evidence.filter(row => row.admissible).length,
    examined_epochs: evidence,
  };
}
const result = {
  diagnostic: true, provenance: "derived", station: source.station, observation_day_gpst: source.observation_day_gpst,
  runtime_wasm_sha256: runtime,
  inputs: [sourcePath, observation, ...navigation].map(files),
  limitation: "Retrospective same-epoch branch selection from independent full-day solves. Branches may have distinct previous seeds. The replay does not establish real-time decision latency.",
  settings: { primary_minimum_elevation_deg: 15, code_residual_limit_m: 20, gps_ionosphere: true, bds_ionosphere: true },
  primary: start,
  eligible_geometry_failures: needed.map(index => strict[index].time),
  alternatives,
};
writeFileSync(`${archive}${station}-2024${doy}-elevation-fallback.json`, JSON.stringify(result, null, 2) + "\n");
console.log(source.station, source.observation_day_gpst, start, Object.fromEntries(Object.entries(alternatives)
  .map(([mask, row]) => [mask, [row.recovered_epochs, row.metrics.longest_closed_no_fix_gap_s, row.metrics.max_m]])));
