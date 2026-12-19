import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/storm-2024132";
const presetPath = "logs/gnss-field/weight-2024075/plan.json";
const output = process.argv[2];
assert(output, "Provide an output directory");
const cutoff = process.argv[3] == null ? null : Number(process.argv[3]);
assert(cutoff === null || (Number.isFinite(cutoff) && cutoff > 0),
  "The optional training cutoff must be positive metres");
mkdirSync(output, {recursive: true});
const sites = ["brux", "delft", "jfng"];
const codes = {GPS:["C1W/C2W", "C1P/C2P", "C1Y/C2Y"], BDS:["C2I/C6I"]};
const weightsPreset = JSON.parse(readFileSync(presetPath, "utf8"));
const profiles = {
  elevation: weightsPreset.cn0_bins_db_hz.elevation,
  "elevation-and-secondary-cn0": weightsPreset.cn0_bins_db_hz["elevation-and-strength"],
};
const settings = {minimum_elevation_deg:15};
const runtime = await receiverModuleSha256();
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const identity = path => ({path, sha256:sha(readFileSync(path))});
const write = (name, value) =>
  writeFileSync(join(output, name), JSON.stringify(value, null, 2) + "\n", "utf8");

function getInput(site, day) {
  const file = `${archive}/${site}-2024${day}.json`;
  const record = JSON.parse(readFileSync(file, "utf8"));
  for (const input of record.inputs) assert.equal(identity(input.path).sha256, input.sha256, input.path);
  const obs = record.inputs.find(row => row.path.endsWith(".rnx"));
  const nav = record.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  assert.equal(nav.length, 2);
  assert(record.reference);
  return {
    station:record.station,
    day:record.observation_day_gpst,
    source:[identity(file), ...record.inputs],
    obs_sha256:obs.sha256,
    request:{
      observation:readFileSync(obs.path, "utf8"),
      navigation:nav.map(row => gunzipSync(readFileSync(row.path)).toString("utf8")),
      static_reference:record.reference,
      ...settings,
    },
  };
}

function solve(dataset, additions) {
  const result = calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256:runtime,
    input:{...dataset.request, ...additions},
  });
  assert.equal(result.epochs.length, 2880, dataset.station);
  return result;
}

function train(dataset, profile) {
  const elevationBins = weightsPreset.elevation_bins_deg.filter(
    ([lower]) => lower >= settings.minimum_elevation_deg,
  );
  const config = {
    source:`${dataset.station} ${dataset.day} independent fixed ARP, ${profile}`
      + (cutoff === null ? "" : `, training reference residual up to ${cutoff} m`),
    minimum_samples:weightsPreset.minimum_samples,
    minimum_epochs:weightsPreset.minimum_epochs,
    ...(cutoff === null ? {} : {max_abs_reference_residual_m:cutoff}),
    bins:Object.entries(codes).flatMap(([system, pairs]) =>
      pairs.flatMap(ionosphere_free_pair => elevationBins.flatMap(elevation_deg =>
        profiles[profile].map(secondary_cn0_db_hz => ({
          system, ionosphere_free_pair, elevation_deg, secondary_cn0_db_hz,
          cn0_db_hz:weightsPreset.cn0_bins_db_hz.elevation[0],
        }))))),
  };
  const {epochs, code_weight_training:fit} = solve(dataset, {code_weight_training:config});
  if (fit.calibration) {
    assert.equal(fit.calibration.training_observation_sha256, dataset.obs_sha256);
    assert.deepEqual(fit.calibration.training_gps_seconds,
      [epochs[0].gps_seconds, epochs.at(-1).gps_seconds]);
    if (cutoff !== null) assert.equal(fit.calibration.max_abs_reference_residual_m, cutoff);
  }
  return {station:dataset.station, day:dataset.day, profile, source:dataset.source, config, fit};
}

function assess(dataset, trained) {
  const model = trained.fit.calibration;
  if (!model) return {status:"unavailable", reason:"no_calibration_bins"};
  const {epochs, dual_frequency_comparison:dual} = solve(dataset, {
    compare_dual_frequency:true,
    compare_code_weights:true,
    code_weight_calibration:model,
  });
  const holdout = dual.ionosphere_free_weight_holdout;
  assert.equal(holdout.training_observation_sha256, model.training_observation_sha256);
  assert.equal(holdout.evaluation_observation_sha256, dataset.obs_sha256);
  assert(model.training_gps_seconds[1] < epochs[0].gps_seconds);
  assert.equal(holdout.total_epochs, 2880);
  assert.equal(holdout.equal_weight_fixes, dual.ionosphere_free_available_epochs);
  assert(holdout.common_epochs <= holdout.calibrated_weight_epochs);
  assert(holdout.calibrated_weight_epochs <= holdout.calibrated_fixes);
  if (!holdout.common_epochs) assert.equal(holdout.calibrated_p95_m, null);
  return holdout;
}

const training = sites.map(site => {
  const dataset = getInput(site, "075");
  return Object.keys(profiles).map(profile => {
    const run = train(dataset, profile);
    write(`training-${site}-${profile}.json`, run);
    return run;
  });
}).flat();
const holdouts = sites.map(site => {
  const dataset = getInput(site, "132");
  const comparisons = training.map(trained => ({
    trained_station:trained.station,
    profile:trained.profile,
    scoring:assess(dataset, trained),
  }));
  const run = {station:dataset.station, day:dataset.day, source:dataset.source, comparisons};
  write(`holdout-${site}.json`, run);
  return run;
});
const report = {
  scope:"independent_fixed_station_and_later_observation_day",
  runtime_wasm_sha256:runtime,
  settings,
  ...(cutoff === null ? {} : {max_training_reference_residual_m:cutoff}),
  settings_excluded:["broadcast_ionosphere_for_ionosphere_free_combination",
    "troposphere", "carrier_smoothing", "code_residual_exclusion"],
  weights_preset:identity(presetPath),
  training:training.map(({station, day, profile, fit}) => ({
    station, day, profile, status:fit.status,
    calibrated_bins:fit.calibration?.bins.length ?? 0,
    training_observation_sha256:fit.calibration?.training_observation_sha256 ?? null,
    ...(cutoff === null ? {} : {rejected_training_samples:fit.rejected_samples}),
  })),
  holdouts,
};
write("comparison.json", report);
for (const {station, comparisons} of holdouts) {
  for (const {trained_station, profile, scoring} of comparisons) {
    console.log(trained_station, "->", station, profile, scoring.status,
      scoring.calibrated_weight_epochs, scoring.common_epochs,
      scoring.equal_weight_p95_m?.[2], scoring.calibrated_p95_m?.[2]);
  }
}
