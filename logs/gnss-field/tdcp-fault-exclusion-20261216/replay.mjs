import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/velocity-2024132/";
const runtime_wasm_sha256 = await receiverModuleSha256();
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const read = path => JSON.parse(readFileSync(path, "utf8"));
const checked = ({path, sha256}) => {
  const bytes = readFileSync(path);
  assert.equal(hash(bytes), sha256);
  return bytes;
};
const settings = {
  gps_ionosphere:true, bds_ionosphere:true, minimum_elevation_deg:15, fallback_elevation_deg:5,
  code_residual_limit_m:20, tdcp_residual_limit_m:0.15,
};
const run = (input, enabled) => calculateSimulationCore("solve_gnss_rinex_observations", {
  runtime_wasm_sha256, input:{ ...input, tdcp_single_fault_exclusion:enabled },
});

const previousFile = "target/tdcp-fault-exclusion-20261216/baseline.wasm";
const previousBytes = existsSync(previousFile) ? readFileSync(previousFile) : null;
const previousSha = previousBytes ? hash(previousBytes) : null;
let oldApi;
let oldResult;
if (previousBytes) {
  const { instance } = await WebAssembly.instantiate(previousBytes, { receiver:{
    read_iq:() => -1,
    output_line(ptr, len) {
      oldResult = JSON.parse(new TextDecoder().decode(new Uint8Array(oldApi.memory.buffer, ptr, len)));
    },
  }});
  oldApi = instance.exports;
}
function original(input) {
  const bytes = new TextEncoder().encode(JSON.stringify({
    operation:"solve_gnss_rinex_observations", input, runtime_wasm_sha256:previousSha,
  }));
  const pointer = oldApi.reserve_request(bytes.length);
  new Uint8Array(oldApi.memory.buffer, pointer, bytes.length).set(bytes);
  assert.equal(oldApi.calculate_simulation(), 0, oldResult?.reason);
  return oldResult.value;
}

function compare(input, baseline = run(input, false)) {
  const screened = run(input, true);
  const recovered = [];
  for (const [i, epoch] of screened.epochs.entries()) {
    const old = baseline.epochs[i];
    assert.deepEqual(epoch.position_ecef_m, old.position_ecef_m);
    assert.deepEqual(epoch.velocity, old.velocity);
    const {fault_exclusion:check, ...velocity} = epoch.tdcp;
    if (old.tdcp.average_velocity_ecef_m_s) assert.deepEqual(velocity, old.tdcp);
    if (check?.status !== "excluded") continue;
    assert.equal(old.tdcp.average_velocity_ecef_m_s, null);
    const bad = epoch.ranges.find(row => row.id === check.excluded_satellite);
    assert.equal(bad.tdcp_residual_m, null);
    assert.ok(Math.abs(check.excluded_prediction_error_m) > input.tdcp_residual_limit_m);
    assert.ok(epoch.tdcp.residual_sigma_m <= input.tdcp_residual_limit_m);
    recovered.push({ time:epoch.original_time, exclusion:check,
      accepted_residual_sigma_m:epoch.tdcp.residual_sigma_m,
      retained_pairs:epoch.tdcp.paired_counts, static_velocity_error_m_s:epoch.tdcp.reference_velocity_error_m_s });
  }
  assert.equal(screened.tdcp.available_intervals, baseline.tdcp.available_intervals + recovered.length);
  return {baseline:baseline.tdcp, candidate:screened.tdcp, recovered};
}

function injectPhase(observation, epochIndex, satellite, cycles) {
  const lines = observation.split(/(?<=\n)/);
  const categories = lines.find(line => line.startsWith("G  ") && line.slice(60).includes("SYS / # / OBS TYPES"));
  const column = categories.slice(7, 60).trim().split(/\s+/).indexOf("L1C");
  assert.ok(column >= 0, "fixture must store L1C in the first GPS observation-type line");
  let index = -1;
  const rowIndex = lines.findIndex(line => {
    if (line.startsWith(">")) index++;
    return index === epochIndex && line.startsWith(satellite);
  });
  assert.ok(rowIndex >= 0);
  const row = lines[rowIndex];
  const start = 3 + column * 16;
  const field = row.slice(start, start + 14);
  assert.ok(field.trim() && Number.isFinite(+field));
  const replacement = Number(field) + cycles;
  lines[rowIndex] = row.slice(0,start) + replacement.toFixed(3).padStart(14) + row.slice(start+14);
  assert.equal(lines[rowIndex].length,row.length);
  return lines.join("");
}

const results = [];
let injected;
let combined_overlap_control;
for (const station of ["brux", "delft", "jfng"]) {
  const sourcePath = "logs/gnss-field/storm-2024132/" + station + "-2024132.json";
  const source = read(sourcePath);
  for (const row of source.inputs) checked(row);
  const navigation = source.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  for (const window of read(archive + station + "-1hz-inputs.json").windows) {
    checked(window.source_member);
    const input = {
      ...settings, static_reference:source.reference, observation_archive_name:basename(window.source_member.path),
      observation:checked(window.observation).toString("utf8"),
      navigation:navigation.map(row => gunzipSync(checked(row)).toString("utf8")),
    };
    const baseline = run(input, false);
    if (oldApi) assert.deepEqual(baseline.epochs, original(input).epochs);
    const outcome = compare(input, baseline);
    results.push({station, window:window.name, sourcePath, navigation, observation:window.observation,
      original:window.source_member, ...outcome});
    console.log(station,window.name,outcome.baseline.available_intervals,outcome.candidate.available_intervals,
      outcome.candidate.fault_exclusion_outcomes);
    if (station === "brux" && window.name === "0000") {
      combined_overlap_control = compare({...input, tdcp_ephemeris_overlap_limit_m:5});
      assert.equal(combined_overlap_control.candidate.ephemeris_overlap.used_pairs, 18);
      assert.equal(combined_overlap_control.recovered.length, 2);
    }
    if (station === "brux" && window.name === "0015") {
      const epochIndex = Math.floor(baseline.epochs.length / 2);
      const originalEpoch = baseline.epochs[epochIndex];
      const satellite = originalEpoch.ranges.find(row => row.id.startsWith("G")
        && row.tdcp_residual_m !== null
        && baseline.epochs[epochIndex+1].ranges.some(next => next.id === row.id && next.tdcp_residual_m !== null)).id;
      const observation = injectPhase(input.observation, epochIndex, satellite, 8);
      injected = {diagnostic:true, satellite, phase_added_cycles:8, injection_time:originalEpoch.original_time,
        observation_sha256:hash(observation), ...compare({...input, observation})};
      assert.equal(injected.recovered.length,2);
      assert.ok(injected.recovered.every(row => row.exclusion.excluded_satellite === satellite));
    }
  }
}
writeFileSync(new URL("comparison.json", import.meta.url), JSON.stringify({
  scope:"three_archived_fixed_stations_1hz", runtime_wasm_sha256, previous_wasm_sha256:previousSha, settings,
  disabled_path_matches_previous_module:oldApi ? true : null, results, injected_phase_control:injected,
  combined_overlap_control,
},null,2) + "\n");
