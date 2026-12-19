import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const digest = value => createHash("sha256").update(value).digest("hex");
const file = path => ({ path, sha256: digest(readFileSync(path)) });
const json = path => JSON.parse(readFileSync(path, "utf8"));
const fixedPath = "logs/gnss-field/storm-2024132/delft-2024132.json";
const fixed = json(fixedPath);
const manifest = json("logs/gnss-field/velocity-2024132/delft-1hz-inputs.json");
const source = manifest.windows.find(window => window.name === "0000");
assert.equal(file(source.observation.path).sha256, source.observation.sha256);
assert.equal(file(source.source_member.path).sha256, source.source_member.sha256);
const observation = readFileSync(source.observation.path, "utf8");
const nav = fixed.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
const navigation = nav.map(row => {
  assert.equal(file(row.path).sha256, row.sha256);
  return gunzipSync(readFileSync(row.path)).toString("utf8");
});
const runtime = await receiverModuleSha256();
const startGps = (Date.UTC(2024, 4, 11) - Date.UTC(1980, 0, 6)) / 1000;
const epochs = observation.split(/\r?\n/).filter(line => line.startsWith(">")).map((line, index) => {
  const [year, month, day, hour, minute, seconds] = line.slice(1, 29).trim().split(/\s+/).map(Number);
  assert.deepEqual([year, month, day, hour * 3600 + minute * 60 + seconds], [2024, 5, 11, index]);
  return {
    gps_seconds: startGps + index,
    gps_picoseconds: 0,
    position_ecef_m: fixed.reference.arp_ecef_m,
    usable: true,
    quality: "diagnostic archived fixed antenna on the nominal observation grid",
  };
});
assert.equal(epochs.length, 900);
const metadata = {
  schema: "leopnt.gnss-position-reference/v1",
  source: "diagnostic repeated surveyed EPN antenna point",
  coordinate_frame: "WGS84_ECEF",
  reference_point: "rinex_antenna_phase_centre",
  reference_point_alignment_source: fixedPath,
  time_alignment_source: "diagnostic nominal GPST grid from the original observation file",
  shares_raw_observations: false,
};
const existing = JSON.stringify({ metadata, epochs });
const unaligned = JSON.stringify({
  metadata: {
    ...metadata,
    antenna_lever_arm: {
      source: "synthetic nonzero arm for the unavailable-pose control",
      source_reference_point: "synthetic raw reference point",
      source_to_antenna_frd_m: [1, 0, 0],
    },
  },
  epochs,
});
const run = position_reference => calculateSimulationCore("solve_gnss_rinex_observations", {
  runtime_wasm_sha256: runtime,
  input: {
    observation, navigation, position_reference, gps_ionosphere: true, bds_ionosphere: true,
    minimum_elevation_deg: 15, code_residual_limit_m: 20,
  },
});
const aligned = run(existing);
const missing = run(unaligned);
assert(aligned.compared_epochs > 0);
assert.equal(missing.compared_epochs, 0);
assert.equal(missing.position_reference_coverage.epochs_without_antenna_alignment, 900);
assert.equal(missing.reference_p95_3d_m, null);
assert.deepEqual(missing.epochs.map(row => row.position_ecef_m), aligned.epochs.map(row => row.position_ecef_m));
const summarize = (reference, result) => ({
  input_reference_sha256: digest(reference),
  position_fixes: result.available_epochs,
  compared_epochs: result.compared_epochs,
  reference_coverage: result.position_reference_coverage,
});
const audit = {
  diagnostic: true,
  scope: "negative control using original fixed-station measurements and an explicitly synthetic arm with no pose",
  runtime_wasm_sha256: runtime,
  original_observation: source.source_member,
  decoded_observation: source.observation,
  navigation: nav,
  fixed_reference_report: file(fixedPath),
  main_positions_identical: true,
  already_aligned: summarize(existing, aligned),
  missing_pose: summarize(unaligned, missing),
};
writeFileSync(new URL("comparison.json", import.meta.url), `${JSON.stringify(audit, null, 2)}\n`);
console.log("Delft scored epochs", aligned.compared_epochs, "→", missing.compared_epochs,
  "rejected without orientation", missing.position_reference_coverage.epochs_without_antenna_alignment);
