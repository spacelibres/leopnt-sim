import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [station] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(station));
const root = "logs/gnss-field/";
const archive = root + "storm-2024132/";
const fieldInput = `${archive}${station}-2024132.json`;
const read = path => readFileSync(path, "utf8");
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const evidence = path => ({ path, sha256: hash(readFileSync(path)) });
const record = JSON.parse(read(fieldInput));
const runtime = await receiverModuleSha256();
assert.equal(runtime, record.runtime_wasm_sha256);
for (const row of record.inputs) assert.equal(evidence(row.path).sha256, row.sha256);
const obsPath = record.inputs.find(row => row.path.endsWith(".rnx")).path;
const navPaths = record.inputs.filter(row => row.path.endsWith("_MN.rnx.gz")).map(row => row.path);
const observation = read(obsPath);
const input = {
  observation, navigation: navPaths.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
  static_reference: record.reference, gps_ionosphere: true, bds_ionosphere: false,
};
const solve = additions => calculateSimulationCore("solve_gnss_rinex_observations", {
  runtime_wasm_sha256: runtime, input: { ...input, ...additions },
});

function rowDigest(row) {
  return {
    time: [row.gps_seconds, row.gps_picoseconds],
    error: row.reference_error,
    dof: row.residual_degrees_of_freedom,
    ranges: row.ranges.filter(range => range.used).map(range => ({
      key: [range.id, range.code, range.ephemeris_toe_gps_s, range.emission_gps_s],
      elevation: range.elevation_deg,
      residual: range.residual_m,
    })),
  };
}

const describe = result => ({
  availability: result.field_validation.availability,
  error: result.field_validation.position_errors,
});
const p95 = values => values.sort((a, b) => a - b)[Math.ceil(0.95 * values.length) - 1] ?? null;
function baseline() {
  const result = solve({});
  return { report: describe(result), rows: result.epochs.map(rowDigest) };
}
const equal = baseline();
assert.equal(equal.rows.length, 2880);

function checkMinimumElevation() {
  const result = solve({ minimum_elevation_deg: 15 });
  const pairs = [[], []];
  for (const [index, candidate] of result.epochs.entries()) {
    const original = equal.rows[index];
    assert.deepEqual([candidate.gps_seconds, candidate.gps_picoseconds], original.time);
    if (original.error && candidate.reference_error) {
      pairs[0].push(original.error);
      pairs[1].push(candidate.reference_error);
    }
  }
  return {
    unmasked: equal.report,
    masked: describe(result),
    paired_epochs: pairs[0].length,
    paired_p95_before_after_m: pairs.map(rows => [
      p95(rows.map(error => error.horizontal_m)),
      p95(rows.map(error => Math.abs(error.up_m))),
      p95(rows.map(error => error.spatial_m)),
    ]),
  };
}

function checkWeights(calibrationPath) {
  const prior = JSON.parse(read(calibrationPath));
  const calibration = prior.report.calibration;
  assert.equal(prior.report.status, "available");
  assert.equal(calibration.training_observation_sha256, prior.training.subset_obs_sha256);
  assert.deepEqual(calibration.training_gps_seconds, prior.training.gps_seconds_inclusive);
  assert(calibration.training_gps_seconds[1] < equal.rows[0].time[0]);
  const result = solve({ code_weight_calibration: calibration, compare_code_weights: true });
  const holdout = result.code_weight_holdout;
  assert.equal(holdout.training_observation_sha256, calibration.training_observation_sha256);
  assert.equal(holdout.evaluation_observation_sha256, hash(observation));
  assert.equal(holdout.equal_weight_fixes, equal.report.availability.position_fixes);
  assert.equal(holdout.total_epochs, equal.rows.length);
  const residuals = [[], []];
  const status = {};
  for (const [index, row] of result.epochs.entries()) {
    const state = row.code_weight_status ?? (row.position_ecef_m == null ? "无有效解" : "状态缺失");
    status[state] = (status[state] ?? 0) + 1;
    const original = equal.rows[index];
    assert.deepEqual([row.gps_seconds, row.gps_picoseconds], original.time);
    if (!row.reference_error || !original.error || !(row.residual_degrees_of_freedom > 0 && original.dof > 0)) continue;
    const used = row.ranges.filter(range => range.used);
    if (!used.some(range => range.code_sigma_m != null)) continue;
    const weighted = rowDigest(row);
    if (JSON.stringify(weighted.ranges.map(range => range.key)) !==
      JSON.stringify(original.ranges.map(range => range.key))) continue;
    for (const [i, range] of original.ranges.entries()) {
      if (range.elevation == null || range.elevation < 0 || range.elevation >= 15) continue;
      const revised = weighted.ranges[i];
      if (!Number.isFinite(range.residual) || !Number.isFinite(revised.residual)) continue;
      residuals[0].push(Math.abs(range.residual));
      residuals[1].push(Math.abs(revised.residual));
    }
  }
  return {
    calibration: evidence(calibrationPath), holdout, overall: describe(result), code_weight_status_epochs: status,
    low_elevation_0_15_deg: { matched_satellite_epochs: residuals[0].length, p95_before_after_m: residuals.map(p95) },
  };
}

const mask = checkMinimumElevation();
const weights = {};
for (const trainedSite of ["brux", "delft"]) {
  for (const profile of ["elevation", "elevation-and-strength"]) {
    weights[`${trainedSite}-${profile}`] =
      checkWeights(`${root}weight-2024075/training-${trainedSite}-${profile}.json`);
  }
}
const summary = {
  station: record.station, day_gpst: record.observation_day_gpst, runtime_wasm_sha256: runtime,
  provenance: "derived", inputs: [fieldInput, obsPath, ...navPaths].map(evidence),
  settings: {
    gps_ionosphere: true, bds_ionosphere: false, troposphere: null, code_residual_limit_m: null,
    navigation_received_at: null,
  },
  columns: ["horizontal", "absolute_up", "spatial"],
  mask,
  weights,
};
writeFileSync(`${archive}${station}-weights.json`, JSON.stringify(summary, null, 2) + "\n");
console.log(station, mask.paired_p95_before_after_m, Object.fromEntries(Object.entries(weights).map(([key, row]) =>
  [key, [row.holdout.common_epochs, row.holdout.equal_weight_p95_m?.[2], row.holdout.calibrated_p95_m?.[2]]])));
