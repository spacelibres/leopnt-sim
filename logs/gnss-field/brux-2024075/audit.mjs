import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";

const archive = "logs/gnss-field/brux-2024075/";
const input = `${archive}input/`;
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const read = path => JSON.parse(readFileSync(path));
const modes = ["baseline", "iono", "weather", "all", "dual"];
const runs = Object.fromEntries(modes.map(mode => [mode, read(`${archive}${mode}-summary.json`)]));
const {baseline, iono, weather, all, dual} = runs;
for (const run of Object.values(runs)) {
  assert.equal(run.runtime_wasm_sha256, baseline.runtime_wasm_sha256);
  assert.deepEqual(run.navigation_inputs, baseline.navigation_inputs);
  assert.deepEqual(run.observation_file, baseline.observation_file);
  assert.deepEqual(run.reference_arp, baseline.reference_arp);
  assert.equal(run.field_validation.availability.recorded_epochs, 2880);
}

function readTrace(run) {
  const bytes = readFileSync(run.epoch_trace.path);
  assert.equal(hash(bytes), run.epoch_trace.sha256);
  const rows = JSON.parse(bytes);
  assert.equal(rows.length, 2880);
  return rows;
}

const baselineRows = readTrace(baseline);
const ionoRows = readTrace(iono);
const weatherRows = readTrace(weather);
const bothRows = readTrace(all);
const pairs = [];
for (const [index, corrected] of ionoRows.entries()) {
  const original = baselineRows[index];
  assert.equal(original.gps_seconds, corrected.gps_seconds);
  assert.equal(original.gps_picoseconds, corrected.gps_picoseconds);
  if (!original.reference_error || !corrected.reference_error || corrected.iono_coverage === 0) continue;
  assert.deepEqual(original.geometry, corrected.geometry);
  pairs.push([original.reference_error, corrected.reference_error]);
}
assert.equal(pairs.length, iono.gps_ionosphere.applied_epochs);
assert.equal(iono.bds_ionosphere.applied_epochs, 0);
const p95 = values => values.sort((a, b) => a - b)[Math.ceil(values.length * 0.95) - 1];
const matchedP95 = [0, 1].map(side => ["horizontal_m", "up_m", "spatial_m"].map(field =>
  p95(pairs.map(pair => Math.abs(pair[side][field])))));
const airComparison = all.atmosphere_comparison;
const weatherReason = "缺少可与气象资料对齐的 RINEX 接收时标";
for (const rows of [weatherRows, bothRows]) {
  assert(rows.every(row => row.tropo_coverage === 0 && row.weather_reason === weatherReason));
}
assert.equal(airComparison.common_corrected_reference_epochs, 0);

const summary = {
  provenance: "derived",
  station: "BRUX00BEL",
  observation_day_gpst: "2024-03-15",
  recorded_epochs: baselineRows.length,
  p95_axis_order: ["horizontal", "absolute_up", "spatial"],
  runtime_wasm_sha256: baseline.runtime_wasm_sha256,
  original_inputs: readdirSync(input).sort().map(file => {
    const bytes = readFileSync(`${input}${file}`);
    return {file, bytes: bytes.length, sha256: hash(bytes)};
  }),
  gps_broadcast_ionosphere: {
    compared_epochs: pairs.length,
    comparison: "同 RINEX 历元、同参解卫星、同星历参考历元、同信号代码，且实际应用 GPS 广播改正",
    baseline_p95_m: matchedP95[0],
    corrected_p95_m: matchedP95[1],
    spatial_p95_relative_reduction: 1 - matchedP95[1][2] / matchedP95[0][2],
    daily_baseline_p95_m: baseline.field_validation.position_errors.p95_m,
    daily_corrected_p95_m: iono.field_validation.position_errors.p95_m,
    baseline_fixes: baseline.available_epochs,
    corrected_fixes: iono.available_epochs,
    applied_satellite_epochs: airComparison.runs.find(run => run.mode === "ionosphere").ionosphere_applied_satellite_epochs,
    navigation_time_scope: iono.navigation_availability,
  },
  dual_frequency_code: {
    ...dual.dual_frequency_comparison,
    spatial_p95_relative_reduction: 1 - dual.dual_frequency_comparison.ionosphere_free_reference_p95_m[2]
      / dual.dual_frequency_comparison.mono_reference_p95_m[2],
  },
  bds_broadcast_ionosphere: {
    status: "unavailable",
    applied_epochs: iono.bds_ionosphere.applied_epochs,
    p95_m: null,
    reason: "DLR RINEX 3.04 的 BDSA/B 记录缺少可核验的北斗时段和发送星标识",
  },
  troposphere: {
    status: "unavailable",
    weather_records: read(`${archive}reference-and-weather.json`).weather.length,
    hydrostatic_applied_epochs: weather.troposphere.hydrostatic_epochs,
    wet_applied_epochs: weather.troposphere.wet_epochs,
    paired_four_run_epochs: airComparison.common_corrected_reference_epochs,
    p95_m: null,
    reason: weatherReason,
  },
};
writeFileSync(`${archive}static-comparison.json`, `${JSON.stringify(summary, null, 2)}\n`);
