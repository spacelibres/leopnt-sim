import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [destination, previous = "target/browser-receiver-pre-dual-code-screen.wasm"] = process.argv.slice(2);
assert(destination, "provide an output directory");
mkdirSync(destination, {recursive: true});
const read = path => JSON.parse(readFileSync(path, "utf8"));
const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const file = path => ({path, sha256: digest(readFileSync(path))});
const verify = row => assert.deepEqual(file(row.path), {path:row.path, sha256:row.sha256});
const version = await receiverModuleSha256();
const oldBytes = readFileSync(previous);
let oldOutput;
const old = await WebAssembly.instantiate(oldBytes, {receiver:{
  read_iq: () => -1,
  output_line: (ptr, length) => {
    oldOutput = JSON.parse(Buffer.from(old.instance.exports.memory.buffer, ptr, length).toString("utf8"));
  },
}});
const operation = "solve_gnss_rinex_observations";
function oldSolve(input) {
  const bytes = Buffer.from(JSON.stringify({operation, input, runtime_wasm_sha256:digest(oldBytes)}));
  const api = old.instance.exports;
  const ptr = api.reserve_request(bytes.length);
  new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
  oldOutput = undefined;
  assert.equal(api.calculate_simulation(), 0);
  assert.equal(oldOutput.event, "simulation");
  return oldOutput.value;
}
const solve = input => calculateSimulationCore(operation, {input,runtime_wasm_sha256:version});
const settings = {
  minimum_elevation_deg:15, same_toe_orbit_limit_m:1000, pre_toe_orbit_limit_m:1000,
  code_residual_limit_m:20, gps_ionosphere:true, bds_ionosphere:true, compare_dual_frequency:true,
  dual_phase_doppler_limit_m:2, dual_carrier_smoothing_window_s:120,
};
const key = row => [row.gps_seconds, row.gps_picoseconds];
const smoothed = row => row.ionosphere_free_smoothed_fix;
const sats = row => Object.keys(smoothed(row).rinex_observations?.epochs_by_satellite ?? {}).sort();
const metrics = values => {
  if (!values.length) return {count:0, p95_m:null, rmse_m:null, maximum_error_m:null};
  const ordered = [...values].sort((a,b) => a-b);
  return {
    count: values.length, p95_m:ordered[Math.ceil(values.length * .95) - 1],
    rmse_m:Math.sqrt(values.reduce((sum, x) => sum + x*x, 0) / values.length),
    maximum_error_m: ordered.at(-1),
  };
};
const windows = [];
for (const site of ["brux", "jfng", "delft"]) {
  const sourcePath = `logs/gnss-field/velocity-2024132/${site}-1hz-inputs.json`;
  const referencePath = `logs/gnss-field/storm-2024132/${site}-2024132.json`;
  const staticReport = read(referencePath);
  staticReport.inputs.forEach(verify);
  const nav = staticReport.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  assert.equal(nav.length, 2);
  const navigation = nav.map(row => gunzipSync(readFileSync(row.path)).toString("utf8"));
  let weather, meteorology;
  if (site === "delft") {
    const path = "logs/gnss-field/storm-2024132/delft-2024132-weather.json";
    const data = read(path);
    data.input_files.forEach(verify);
    meteorology = [file(path), ...data.input_files];
    weather = data.weather.map(record => record.model_input);
  }
  for (const window of read(sourcePath).windows) {
    verify(window.source_member);
    verify(window.observation);
    const input = {
      ...settings, navigation, observation:readFileSync(window.observation.path, "utf8"),
      observation_archive_name:basename(window.source_member.path),
      static_reference:staticReport.reference, troposphere:weather,
    };
    const baseline = solve(input).dual_frequency_comparison;
    assert.deepEqual(baseline, oldSolve(input).dual_frequency_comparison);
    assert.equal(baseline.rows.length, 900);
    const cases = [];
    for (const limit of [2, 5]) {
      const newResults = solve({...input,dual_smoothing_code_limit_m:limit}).dual_frequency_comparison;
      const oldErrors = [], newErrors = [];
      const allErrors = [[], []];
      const held = [], restarted = [];
      let changedPositions = 0;
      for (const [index, after] of newResults.rows.entries()) {
        const before = baseline.rows[index];
        assert.deepEqual(key(after), key(before));
        assert.deepEqual(after.ionosphere_free_fix, before.ionosphere_free_fix);
        const previousFix = smoothed(before), screenedFix = smoothed(after);
        const a = previousFix.reference_error_3d_m, b = screenedFix.reference_error_3d_m;
        if (Number.isFinite(a)) allErrors[0].push(a);
        if (Number.isFinite(b)) allErrors[1].push(b);
        if (Number.isFinite(a) && Number.isFinite(b) && JSON.stringify(sats(before)) === JSON.stringify(sats(after))) {
          oldErrors.push(a);
          newErrors.push(b);
        }
        if (JSON.stringify(previousFix.position_ecef_m) !== JSON.stringify(screenedFix.position_ecef_m)) changedPositions++;
        for (const pair of after.pairs) {
          if (pair.smoothing_code_screen === "current_code_held") {
            held.push([...key(after), pair.satellite]);
          }
          if (pair.smoothing_code_screen === "persistent_shift_restart") {
            restarted.push([...key(after), pair.satellite]);
          }
        }
      }
      const {code_screen: counts, available_epochs: afterAvailable} = newResults.ionosphere_free_carrier_smoothing;
      assert.equal(counts.held_code_samples, held.length);
      assert.equal(counts.persistent_shift_restarts, restarted.length);
      const beforeAvailable = baseline.ionosphere_free_carrier_smoothing.available_epochs;
      const sameSatellites = {baseline:metrics(oldErrors), screened:metrics(newErrors)};
      cases.push({
        limit_m:limit, available_position_epochs:{baseline:beforeAvailable,screened:afterAvailable},
        changed_positions:changedPositions, held_samples:held.length, persistent_restarts:restarted.length,
        first_held_samples:held.slice(0,8), first_persistent_restarts:restarted.slice(0,8),
        all_reference_epochs:{baseline:metrics(allErrors[0]),screened:metrics(allErrors[1])},
        same_satellite_reference_epochs:sameSatellites,
      });
      console.log(site, window.name, limit, "held/restarts", held.length, restarted.length,
        "available", beforeAvailable, afterAvailable, "matched",oldErrors.length,
        "P95",sameSatellites.baseline.p95_m,sameSatellites.screened.p95_m,
        "RMSE",sameSatellites.baseline.rmse_m,sameSatellites.screened.rmse_m);
    }
    windows.push({
      site, window:window.name,
      inputs:[window.source_member,window.observation,...nav,file(referencePath),...(meteorology ?? [])],
      independent_reference:staticReport.reference, default_result_equal_to_previous_wasm:true,
      cases,
    });
  }
}
writeFileSync(join(destination,"comparison.json"), JSON.stringify({
  provenance:"derived", scope:"six authorized 1 Hz IGS fixed-site files; no dynamic reference",
  runtime_wasm_sha256:version, previous_wasm_sha256:digest(oldBytes), settings,
  raw_dual_positions_exactly_equal_across_profiles:true, windows,
},null,2)+"\n");

