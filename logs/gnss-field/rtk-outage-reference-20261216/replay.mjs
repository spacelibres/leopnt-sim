import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import * as before from "../../../target/rtk-outage-reference-20261216/navigation-core.mjs";
import * as after from "../../../viewer/web/reports/navigation-core.mjs";

const hash = value => createHash("sha256").update(value).digest("hex");
const artifact = path => ({path, sha256: hash(readFileSync(path))});
const origin = "logs/gnss-field/delft-2024075";
const obsPath = "target/gnss-field-delft-2024075/observation.rnx";
const pointPath = `${origin}/reference-and-weather.json`;
const navPaths = ["074", "075"].map(day =>
  `logs/gnss-field/brux-2024075/input/BRDM00DLR_S_2024${day}0000_01D_MN.rnx.gz`);
const point = JSON.parse(readFileSync(pointPath)).arp_xyz_at_prediction_epoch_m;
const observation = readFileSync(obsPath, "utf8");
const navigation = navPaths.map(path => gunzipSync(readFileSync(path)).toString("utf8"));
const start = (Date.UTC(2024, 2, 15) - Date.UTC(1980, 0, 6)) / 1000;
const epochs = observation.split(/\r?\n/).filter(line => line.startsWith(">"));
assert.equal(epochs.length, 2880);

const header = "% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q";
const timing = seconds => `${Math.floor(seconds / 604800)} ${seconds % 604800}`;
const perturbed = [], clean = [];
for (const [index, line] of epochs.entries()) {
  const [year, month, day, hour, minute, second] = line.slice(1, 29).trim().split(/\s+/).map(Number);
  assert.deepEqual([year, month, day, hour * 3600 + minute * 60 + second], [2024, 3, 15, index * 30]);
  const nominal = timing(start + index * 30);
  const fixed = `${nominal} ${point.join(" ")} 1`;
  clean.push(fixed);
  if (index >= 100 && index < 200) {
    perturbed.push(`${nominal} 0 0 0 2`, `${nominal}.000000005 ${point.join(" ")} 1`);
  } else {
    perturbed.push(fixed);
    if (index >= 300 && index < 320) perturbed.push(`${nominal} 0 0 0 2`);
  }
}

async function compare(engine, rows) {
  const runtime_wasm_sha256 = await engine.receiverModuleSha256();
  const rtk_reference = [header, ...rows].join("\n");
  const referenceAllowance = { source: "diagnostic declared bound", horizontal_m: 0.3, up_m: 0.4 };
  const input = {
    observation, navigation, rtk_reference, minimum_elevation_deg: 15, code_residual_limit_m: 20,
    reference_error_budget: {
      schema: "leopnt.gnss-reference-budget/v1",
      source: "diagnostic fixed EPN ARP and synthetic RTK quality flags",
      coordinate_frame: "diagnostic Earth-fixed frame",
      antenna_reference_point: "archived static antenna",
      reference: {kind: "rtk_fixed_gpst_ecef", sha256: hash(rtk_reference)},
      position: referenceAllowance, frame_alignment: referenceAllowance, antenna_alignment: referenceAllowance,
      clock_alignment: {
        source: "diagnostic fixture clock", relative_clock_bound_ms: 5e-6,
        reference_pairing_tolerance_picoseconds: 10_000,
        reference_speed_bound_m_s: 0, speed_bound_source: "stationary diagnostic reference",
      },
      shared_inputs: {raw_observations: false, time_source: true},
    },
  };
  const snapshot = engine.calculateSimulationCore("capture_gnss_rinex_acceptance_inputs", {input, runtime_wasm_sha256});
  const plan = JSON.stringify({
    schema: "leopnt.gnss-acceptance-plan/v2",
    scenario: "diagnostic replay with reference quality exclusions",
    inputs: snapshot.identity,
    schedule: {
      first_gps_seconds: start, first_gps_picoseconds: 0,
      interval_picoseconds: 30e12, epoch_count: 2880, tolerance_picoseconds: 10_000,
    },
    limits: {
      minimum_fix_fraction: 0.99, minimum_scored_reference_fraction: 0.98, minimum_scored_epochs: 1,
      maximum_position_p95_m: [100, 100, 100],
    },
  });
  const report = engine.calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256,
    input: {
      ...input,
      field_acceptance_plan: {
        plan_json: plan,
        expected_plan_sha256: hash(plan),
        prior_record_source: "diagnostic replay manifest",
      },
    },
  });
  return { runtime_wasm_sha256, reference_sha256: hash(rtk_reference), report };
}

const arms = {
  original_clean: await compare(before, clean),
  original_with_outages: await compare(before, perturbed),
  revised_clean: await compare(after, clean),
  revised_with_outages: await compare(after, perturbed),
};
const baseline = arms.original_clean.report;
for (const {report} of Object.values(arms)) {
  assert.deepEqual(report.epochs.map(row => row.position_ecef_m), baseline.epochs.map(row => row.position_ecef_m));
}
assert.equal(arms.revised_clean.report.compared_epochs, baseline.compared_epochs);
const blocked = arms.revised_with_outages.report;
assert.equal(blocked.reference_trajectory_pairing.ambiguous_observation_epochs, 100);
assert.equal(blocked.reference_trajectory_pairing.unusable_reference_in_window_epochs, 20);
assert.equal(blocked.rtk_coverage.conflicting_quality_epochs, 20);
assert.equal(arms.original_with_outages.report.acceptance.status, "criteria_met");
assert.equal(blocked.acceptance.status, "insufficient_coverage");

const results = Object.fromEntries(Object.entries(arms).map(([arm, { runtime_wasm_sha256, reference_sha256, report }]) =>
  [arm, {runtime_wasm_sha256, reference_sha256, position_fixes: report.available_epochs,
    position_comparisons: report.compared_epochs, fixed_rtk: report.rtk_coverage, pairing: report.reference_trajectory_pairing,
    acceptance_status: report.acceptance.status, scheduled_coverage: report.acceptance.scheduled_coverage}]));
writeFileSync(new URL("comparison.json", import.meta.url), JSON.stringify({
  diagnostic: true, original_observation: artifact(`${origin}/input/DLF100NLD_R_20240750000_01D_30S_MO.crx.gz`),
  observation: artifact(obsPath), station_reference: artifact(pointPath), navigation: navPaths.map(artifact),
  position_solutions_identical: true, simulated_reference_outage_epochs: 100, simulated_quality_conflict_epochs: 20, results,
}, null, 2) + "\n");
console.log(Object.entries(results).map(([arm, value]) =>
  [arm, value.position_fixes, value.position_comparisons, value.acceptance_status]));
