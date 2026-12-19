import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const shared = "logs/gnss-field/storm-2024132/";
const runtime_wasm_sha256 = await receiverModuleSha256();
const settings = {
  gps_ionosphere:true, bds_ionosphere:true, minimum_elevation_deg:15,
  code_residual_limit_m:20, same_toe_orbit_limit_m:1000, pre_toe_orbit_limit_m:1000,
};
const separationGate = 5;
const referenceErrorGate = 10;
const json = bytes => JSON.parse(bytes.toString("utf8"));
const checked = input => {
  const bytes = readFileSync(input.path);
  assert.equal(createHash("sha256").update(bytes).digest("hex"), input.sha256);
  return bytes;
};
const percentile = (values, fraction) => [...values].sort((a, b) => a - b)[Math.ceil(values.length * fraction) - 1] ?? null;

function solve(station, doy) {
  const name = station + "-2024" + doy;
  const sources = json(readFileSync(shared + name + "-elevation-fallback.json")).inputs;
  const observation = sources.find(item => item.path.endsWith(".rnx"));
  const navigation = sources.filter(item => item.path.endsWith("_MN.rnx.gz"));
  const reference = sources.find(item => item.path.endsWith(name + ".json"));
  const request = {
    ...settings,
    observation:checked(observation).toString("utf8"),
    navigation:navigation.map(item => gunzipSync(checked(item)).toString("utf8")),
    static_reference:json(checked(reference)).reference,
  };
  const run = apply => calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256, input:{ ...request, compare_code_solution_separation:apply },
  });
  const original = run(false);
  const trial = run(true);
  const { code_solution_separation:summary, epochs, ...unchanged } = trial;
  assert.deepEqual(unchanged, Object.fromEntries(Object.entries(original).filter(([key]) => key !== "epochs")));
  assert.equal(epochs.length, 2880);
  assert.equal(summary.complete_epochs + summary.partial_epochs + summary.unavailable_epochs, epochs.length);
  const complete = [];
  const highShiftWithPassingResidual = [];
  const highErrorWithSmallShift = [];
  let partial_with_clock_loss = 0;
  let partial_with_geometry_loss = 0;
  for (const [index, epoch] of epochs.entries()) {
    const { code_solution_separation:row, ...primary } = epoch;
    assert.deepEqual(primary, original.epochs[index]);
    assert.equal(row.candidate_satellites, row.evaluated_satellites
      + row.blocked_constellation_clock.length + row.blocked_geometry.length);
    if (row.status === "partial") {
      partial_with_clock_loss += Number(row.blocked_constellation_clock.length > 0);
      partial_with_geometry_loss += Number(row.blocked_geometry.length > 0);
    }
    if (row.status !== "available") continue;
    assert.ok(row.largest_tested_3d_m >= row.largest_tested_horizontal_m);
    assert.ok(row.largest_tested_3d_m >= row.largest_tested_vertical_m);
    const shift = row.largest_tested_3d_m;
    const error = epoch.reference_error?.spatial_m ?? null;
    const example = {
      time:epoch.original_time, removed_satellite:row.largest_tested_3d_satellite,
      largest_shift_m:shift, reference_error_m:error,
      code_quality:epoch.code_quality?.status, code_residual_sigma_m:epoch.code_quality?.residual_test?.sigma ?? null,
    };
    complete.push({shift,error});
    if (shift > separationGate && epoch.code_quality?.status === "consistent") highShiftWithPassingResidual.push(example);
    if (shift <= separationGate && error > referenceErrorGate) highErrorWithSmallShift.push(example);
  }
  assert.equal(summary.complete_epoch_max_3d_p95_m, percentile(complete.map(row => row.shift), 0.95));
  const scored = complete.filter(row => row.error != null);
  const smallShift = scored.filter(row => row.shift <= separationGate);
  const result = {
    station, doy, sources, summary,
    available_primary_fixes: trial.available_epochs, partial_with_clock_loss, partial_with_geometry_loss,
    complete_with_reference:scored.length,
    complete_reference_error_p95_m:percentile(scored.map(row => row.error), 0.95),
    small_shift_retained_epochs:smallShift.length,
    small_shift_reference_error_p95_m:percentile(smallShift.map(row => row.error), 0.95),
    high_shift_with_passing_residual_count:highShiftWithPassingResidual.length,
    largest_shift_with_passing_residual:highShiftWithPassingResidual.sort((a, b) => b.largest_shift_m - a.largest_shift_m)[0] ?? null,
    high_error_with_small_shift_count:highErrorWithSmallShift.length,
    largest_reference_error_with_small_shift:highErrorWithSmallShift.sort((a, b) => b.reference_error_m - a.reference_error_m)[0] ?? null,
  };
  console.log(name, summary.complete_epochs, summary.partial_epochs, summary.unavailable_epochs,
    summary.complete_epoch_max_3d_p95_m, result.high_shift_with_passing_residual_count, result.high_error_with_small_shift_count);
  return result;
}

const results = [];
for (const station of ["brux", "delft", "jfng"]) {
  for (const doy of ["075", "132"]) results.push(solve(station, doy));
}
writeFileSync(new URL("comparison.json", import.meta.url), JSON.stringify({
  scope:"archived_surveyed_fixed_stations", runtime_wasm_sha256, settings,
  unchanged_primary_and_residual_decisions:true, illustrative_separation_threshold_m:separationGate,
  illustrative_reference_error_threshold_m:referenceErrorGate, results,
}, null, 2) + "\n");
