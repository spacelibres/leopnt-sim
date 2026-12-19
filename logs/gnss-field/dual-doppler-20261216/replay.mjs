import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const json = path => JSON.parse(readFileSync(path, "utf8"));
const evidence = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
const wasm = await receiverModuleSha256();
const settings = {
  gps_ionosphere: true, bds_ionosphere: true, minimum_elevation_deg: 15,
  code_residual_limit_m: 20, same_toe_orbit_limit_m: 1000, pre_toe_orbit_limit_m: 1000,
};
const results = [];

function compare(station, window, cadence_s, obs, source, nav, point) {
  const observation = readFileSync(obs.path, "utf8");
  const navigation = nav.map(file => gunzipSync(readFileSync(file.path)).toString("utf8"));
  const static_reference = Object.fromEntries(["latitude_deg", "longitude_deg", "ellipsoid_height_m"]
    .map(key => [key, point[key]]));
  const run = compare_dual_doppler => calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256: wasm,
    input: { observation, navigation, static_reference, compare_dual_doppler, ...settings },
  });
  const control = run(false);
  const experiment = run(true);
  const state = report => report.epochs.map(row => [row.position_ecef_m, row.velocity]);
  assert.deepEqual(state(control), state(experiment));
  const pairs_by_signal = {};
  for (const row of experiment.epochs) {
    for (const pair of row.dual_doppler?.paired_satellites ?? []) {
      pairs_by_signal[pair.signal] = (pairs_by_signal[pair.signal] ?? 0) + 1;
    }
  }
  const comparison = experiment.dual_doppler_comparison;
  if (station === "delft") {
    assert.equal(comparison.paired_velocity_fixes, 0);
    assert.equal(comparison.scores, null);
  } else {
    assert(comparison.paired_velocity_fixes > 0);
    assert.equal(comparison.paired_velocity_fixes, comparison.scores.epochs);
  }
  results.push({
    station, window, cadence_s, obs, source, nav, same_main_position_and_velocity: true, pairs_by_signal, comparison,
  });
  console.log(station, window, comparison.paired_velocity_fixes, comparison.scores?.p95_3d_m_s ?? null);
}

for (const station of ["brux", "jfng", "delft"]) {
  const fixedFile = `logs/gnss-field/storm-2024132/${station}-2024132.json`;
  const fixed = json(fixedFile);
  const nav = fixed.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  for (const file of nav) assert.deepEqual(evidence(file.path), { path: file.path, sha256: file.sha256 });
  const windows = json(`logs/gnss-field/velocity-2024132/${station}-1hz-inputs.json`).windows;
  for (const window of windows) {
    const obs = evidence(window.observation.path);
    const source = evidence(window.source_member.path);
    assert.equal(obs.sha256, window.observation.sha256);
    assert.equal(source.sha256, window.source_member.sha256);
    compare(station, `2024-05-11 ${window.name}`, 1, obs, { observation: source, reference: evidence(fixedFile) }, nav, fixed.reference);
  }
}

for (const [station, marker] of [["brux", "BRUX00BEL"], ["jfng", "JFNG00CHN"]]) {
  const folder = `logs/gnss-field/${station}-2024075`;
  const referencePath = `${folder}/reference-and-weather.json`;
  const source = {
    reference: evidence(referencePath),
    observation: evidence(`${folder}/input/${marker}_R_20240750000_01D_30S_MO.crx.gz`),
  };
  const nav = ["074", "075"].map(day => evidence(
    `logs/gnss-field/bds-2024075/input/BRD400DLR_S_2024${day}0000_01D_MN.rnx.gz`));
  compare(station, "2024-03-15", 30, evidence(`target/gnss-field-${station}-2024075/observation.rnx`),
    source, nav, json(referencePath).reference_arp);
}

writeFileSync(new URL("comparison.json", import.meta.url), `${JSON.stringify({
  scope: "archived static antenna velocity, paired using identical code position, emission states and satellites",
  wasm_sha256: wasm, settings, results,
}, null, 2)}\n`);
