import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [station, doy] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(station) && ["075", "132"].includes(doy));
const root = "logs/gnss-field/";
const archive = root + "storm-2024132/";
const sourcePath = `${archive}${station}-2024${doy}.json`;
const read = path => readFileSync(path, "utf8");
const evidence = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
const source = JSON.parse(read(sourcePath));
const runtime = await receiverModuleSha256();
assert.equal(runtime, source.runtime_wasm_sha256);
for (const row of source.inputs) assert.equal(evidence(row.path).sha256, row.sha256);
const obsPath = source.inputs.find(row => row.path.endsWith(".rnx")).path;
const navPaths = source.inputs.filter(row => row.path.endsWith("_MN.rnx.gz")).map(row => row.path);
assert.equal(navPaths.length, 2);
const day = source.observation_day_gpst;
const start = (Date.parse(day) - Date.UTC(1980, 0, 6)) / 1000;
const input = {
  observation: read(obsPath),
  navigation: navPaths.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
  static_reference: source.reference,
  gps_ionosphere: true,
  bds_ionosphere: true,
};
const weights = { equal: null };
for (const site of ["brux", "delft"]) {
  const path = `${root}weight-2024075/training-${site}-elevation.json`;
  const training = JSON.parse(read(path));
  const model = training.report.calibration;
  assert.equal(training.report.status, "available");
  assert.equal(training.training.subset_obs_sha256, model.training_observation_sha256);
  assert.deepEqual(training.training.gps_seconds_inclusive, model.training_gps_seconds);
  if (doy === "132") assert(model.training_gps_seconds[1] < start);
  weights[site] = { ...evidence(path), model };
}

const diagnosticLimitM = 100;
function statistics(values) {
  if (!values.length) return null;
  const sorted = values.slice().sort((a, b) => a - b);
  const n = sorted.length;
  return {
    n,
    p95: sorted[Math.ceil(n * 0.95) - 1],
    p99: sorted[Math.ceil(n * 0.99) - 1],
    rmse: Math.sqrt(values.reduce((sum, v) => sum + v * v, 0) / n),
    max: sorted[n - 1],
  };
}
const counts = (target, key) => { target[key] = (target[key] ?? 0) + 1; };
const runName = (mask, limit, weight) => `e${mask ?? 0}-r${limit ?? 0}-${weight}`;

function solve(mask, limit, weight) {
  const result = calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256: runtime,
    input: {
      ...input,
      minimum_elevation_deg: mask,
      code_residual_limit_m: limit,
      code_weight_calibration: weights[weight]?.model ?? null,
    },
  });
  assert.equal(result.epochs.length, 2880);
  const assessments = {};
  const reasons = {};
  const weightStates = {};
  const exclusions = [];
  const largeErrors = [];
  const unavailable = [];
  const rows = result.epochs.map((fix, i) => {
    assert.deepEqual([fix.gps_seconds, fix.gps_picoseconds], [start + i * 30, 0]);
    const time = fix.original_time;
    const error = fix.reference_error?.spatial_m ?? null;
    const quality = fix.code_quality;
    if (quality) counts(assessments, quality.status);
    if (quality?.isolation_failure) counts(reasons, quality.isolation_failure);
    if (fix.code_weight_status != null) counts(weightStates, fix.code_weight_status);
    const used = fix.ranges.filter(range => range.used);
    if (quality?.status === "excluded") {
      assert(used.every(range => range.id !== quality.excluded_satellite));
      exclusions.push({
        time, satellite: quality.excluded_satellite,
        before_position_error_m: quality.baseline_reference_error_3d_m,
        after_position_error_m: error,
        detection: quality.residual_test,
      });
    }
    if (error > diagnosticLimitM) largeErrors.push({ time, error_m: error });
    if (error == null) unavailable.push({
      time, reason: fix.reason, quality_status: quality?.status ?? null, rank: fix.rank,
      condition_number: fix.condition_number, residual_test: quality?.residual_test ?? null,
    });
    return {
      time,
      error,
      weighted: used.some(range => range.code_sigma_m != null),
      geometry: JSON.stringify(used.map(range =>
        [range.id, range.code, range.ephemeris_toe_gps_s, range.emission_gps_s,
          range.satellite_ecef_at_emission_m])),
    };
  });
  const errors = rows.filter(row => row.error != null).map(row => row.error);
  const availability = result.field_validation.availability;
  assert.equal(errors.length, availability.position_fixes);
  return {
    rows,
    report: {
      minimum_elevation_deg: mask,
      code_residual_limit_m: limit,
      training_weight_table: weights[weight] ? {
        path: weights[weight].path,
        sha256: weights[weight].sha256,
        training_gps_seconds: weights[weight].model.training_gps_seconds,
        training_observation_sha256: weights[weight].model.training_observation_sha256,
      } : null,
      availability,
      spatial_m: statistics(errors),
      actual_weight_epochs: rows.filter(row => row.weighted).length,
      code_weight_status_epochs: weightStates,
      residual_test_status_epochs: assessments,
      isolation_failure_reasons: reasons,
      single_satellite_exclusions: exclusions,
      unavailable_epochs: unavailable,
      large_error_epochs: largeErrors,
    },
  };
}

const runs = {};
for (const mask of [null, 15]) {
  for (const limit of [null, 20]) {
    for (const weight of Object.keys(weights)) {
      runs[runName(mask, limit, weight)] = solve(mask, limit, weight);
    }
  }
}
const reference = source.modes.both;
const baseline = runs["e15-r20-equal"].report;
assert.deepEqual(baseline.availability, reference.coverage);
assert.equal(baseline.spatial_m.p95, reference.accuracy.spatial_m.p95);
assert.equal(baseline.spatial_m.max, reference.accuracy.spatial_m.max);

function compare(before, after) {
  const pairs = [[], []];
  const beforeOnly = [];
  const afterOnly = [];
  let changedGeometry = 0;
  for (const [i, first] of runs[before].rows.entries()) {
    const second = runs[after].rows[i];
    assert.equal(first.time, second.time);
    if (first.error != null && second.error == null) beforeOnly.push(first.time);
    if (first.error == null && second.error != null) afterOnly.push(second.time);
    if (first.error == null || second.error == null) continue;
    changedGeometry += Number(first.geometry !== second.geometry);
    pairs[0].push(first.error);
    pairs[1].push(second.error);
  }
  return {
    before, after, common_scored_epochs: pairs[0].length, changed_geometry_epochs: changedGeometry,
    before_only_epochs: beforeOnly, after_only_epochs: afterOnly, spatial_m: pairs.map(statistics),
  };
}

const comparisons = [];
for (const mask of [null, 15]) {
  for (const weight of Object.keys(weights)) {
    comparisons.push(compare(runName(mask, null, weight), runName(mask, 20, weight)));
  }
  for (const limit of [null, 20]) {
    for (const weight of ["brux", "delft"]) {
      comparisons.push(compare(runName(mask, limit, "equal"), runName(mask, limit, weight)));
    }
  }
}
for (const limit of [null, 20]) {
  for (const weight of Object.keys(weights)) {
    comparisons.push(compare(runName(null, limit, weight), runName(15, limit, weight)));
  }
}

const output = {
  station: source.station, observation_day_gpst: day, runtime_wasm_sha256: runtime, provenance: "derived",
  inputs: [sourcePath, obsPath, ...navPaths].map(evidence),
  comparison_scope: doy === "075" ? "same-day replay including calibration hours" : "cross-day held-out measurements",
  options_common_to_all_runs: {
    gps_ionosphere: true, bds_ionosphere: true, troposphere: null, navigation_received_at: null,
    large_error_diagnostic_m: diagnosticLimitM,
  },
  runs: Object.fromEntries(Object.entries(runs).map(([name, run]) => [name, run.report])),
  comparisons,
};
writeFileSync(`${archive}${station}-2024${doy}-quality-combinations.json`, JSON.stringify(output, null, 2) + "\n");
console.log(source.station, day, Object.fromEntries(Object.entries(output.runs).map(([name, run]) =>
  [name, [run.availability.position_fixes, run.spatial_m.p95, run.spatial_m.rmse, run.spatial_m.max]])));
