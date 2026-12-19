import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const common = "logs/gnss-field/brux-2024075/input/";
const nav = ["074", "075"].map(day => `${common}BRDM00DLR_S_2024${day}0000_01D_MN.rnx.gz`);
const navigation = nav.map(path => gunzipSync(readFileSync(path)).toString("utf8"));
const wasm = await receiverModuleSha256();
const gpsDayStart = (Date.UTC(2024, 2, 15) - Date.UTC(1980, 0, 6)) / 1000;
const fixtureTolerance = 10_000;

function run(station, pointKey, sourceFile, rawFile, exactArm) {
  const observation = readFileSync(`target/gnss-field-${station}-2024075/observation.rnx`, "utf8");
  const folder = `logs/gnss-field/${station}-2024075/`;
  const referenceFile = `${folder}reference-and-weather.json`;
  const coordinateFile = readFileSync(referenceFile);
  const reference = JSON.parse(coordinateFile);
  const recorded = observation.split(/\r?\n/).filter(line => line.startsWith(">"));
  assert.equal(recorded.length, 2880);
  assert.match(observation, /^\s+30\.000\s+INTERVAL\s*$/m);
  const timeSamples = recorded.map((line, i) => {
    const [year, month, day, hour, minute, seconds] = line.slice(1, 29).trim().split(/\s+/).map(Number);
    assert.deepEqual([year, month, day], [2024, 3, 15]);
    const secondsOfDay = hour * 3600 + minute * 60 + seconds;
    assert.equal(secondsOfDay, i * 30);
    return {
      gps_seconds: gpsDayStart + secondsOfDay,
      gps_picoseconds: 0,
      position_ecef_m: reference[pointKey],
      usable: true,
      quality: "diagnostic fixed EPN ARP on recorded nominal grid",
    };
  });
  const position_reference = JSON.stringify({
    metadata: {
      schema: "leopnt.gnss-position-reference/v1",
      source: `diagnostic repeated fixed EPN position, ${sourceFile}`,
      coordinate_frame: "WGS84_ECEF",
      reference_point: "rinex_antenna_phase_centre",
      reference_point_alignment_source: referenceFile,
      time_alignment_source: "diagnostic nominal GPST epoch grid from the same observation file",
      shares_raw_observations: false,
    },
    epochs: timeSamples,
  });
  const diagnosticComponent = { source: "synthetic diagnostic allowance only", horizontal_m: 0.3, up_m: 0.4 };
  const budget = {
    schema: "leopnt.gnss-reference-budget/v1",
    source: "diagnostic parameters, not a field error budget",
    coordinate_frame: "diagnostic aligned Earth-fixed frame",
    antenna_reference_point: "archived station ARP",
    reference: { kind: "independent_trajectory_gpst_ecef", sha256: digest(position_reference) },
    position: diagnosticComponent,
    frame_alignment: diagnosticComponent,
    antenna_alignment: diagnosticComponent,
    clock_alignment: {
      source: "diagnostic relative clock allowance",
      relative_clock_bound_ms: 5,
      reference_speed_bound_m_s: 4,
      speed_bound_source: "synthetic diagnostic speed allowance",
      reference_pairing_tolerance_picoseconds: fixtureTolerance,
    },
    shared_inputs: { raw_observations: false, time_source: true },
  };
  const input = {
    observation, navigation, position_reference, gps_ionosphere: false, bds_ionosphere: false,
    minimum_elevation_deg: 15, code_residual_limit_m: 20, compare_dual_frequency: true,
  };
  const solve = input => calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256: wasm, input,
  });
  const summarize = report => ({
    position_fixes: report.available_epochs,
    matched_epochs: report.position_reference_coverage.matched_observation_epochs,
    clock_unreferenced_epochs: report.position_reference_coverage.epochs_without_clock_reference,
    compared_epochs: report.compared_epochs,
    position_p95_3d_m: report.reference_p95_3d_m,
    dual_common_reference_epochs: report.dual_frequency_comparison.common_reference_epochs,
    pairing: report.reference_trajectory_pairing ?? null,
    position_bound_m: report.field_validation.reference_budget?.combined_position_upper_bounds_m ?? null,
  });
  const exact = exactArm ? solve(input) : null;
  const tolerant = solve({ ...input, reference_error_budget: budget });
  if (exact) {
    const zeroClockOffset = recorded.filter(line => {
      const offset = line.slice(41).trim();
      return offset !== "" && Number(offset) === 0;
    }).length;
    assert.equal(exact.position_reference_coverage.matched_observation_epochs, zeroClockOffset);
    assert(tolerant.compared_epochs > exact.compared_epochs);
    assert(tolerant.dual_frequency_comparison.common_reference_epochs
      > exact.dual_frequency_comparison.common_reference_epochs);
    assert.equal(tolerant.compared_epochs, exact.available_epochs);
    assert(tolerant.reference_trajectory_pairing.nonexact_matches > 0);
    assert.deepEqual(exact.epochs.map(row => row.position_ecef_m), tolerant.epochs.map(row => row.position_ecef_m));
    assert.equal(tolerant.reference_trajectory_pairing.ambiguous_observation_epochs, 0);
  } else {
    assert.equal(tolerant.position_reference_coverage.epochs_without_clock_reference, 2880);
    assert.equal(tolerant.compared_epochs, 0);
    assert.equal(tolerant.reference_p95_3d_m, null);
  }
  return {
    station,
    obs_archive: { path: folder + rawFile, sha256: digest(readFileSync(folder + rawFile)) },
    obs_text_sha256: digest(observation),
    reference_file: { path: referenceFile, sha256: digest(coordinateFile) },
    reference_input_sha256: digest(position_reference),
    diagnostic_budget: budget,
    exact: exact && summarize(exact),
    bounded: summarize(tolerant),
    primary_positions_identical: exact ? true : null,
  };
}

const results = [
  run("delft", "arp_xyz_at_prediction_epoch_m", "Delft EPN C2295", "input/DLF100NLD_R_20240750000_01D_30S_MO.crx.gz", true),
  run("brux", "antennaEcefM", "BRUX EPN C2295", "input/BRUX00BEL_R_20240750000_01D_30S_MO.crx.gz", false),
];
const report = {
  diagnostic: true,
  scope: "archived fixed-station samples on their observed nominal GPST grid; no independent dynamic timing evidence",
  wasm_sha256: wasm,
  navigation: nav.map(path => ({ path, sha256: digest(readFileSync(path)) })),
  results,
};
writeFileSync(new URL("comparison.json", import.meta.url), `${JSON.stringify(report, null, 2)}\n`);
console.log(results.map(({ station, exact, bounded }) => ({ station, exact, bounded })));
