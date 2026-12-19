import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [site, weather, output] = process.argv.slice(2);
assert(["brux","delft","jfng"].includes(site) && output);
assert(["none","hydrostatic","full"].includes(weather) && (site === "delft" || weather === "none"));
const read = path => JSON.parse(readFileSync(path, "utf8"));
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const fileInfo = path => ({path,sha256:sha(readFileSync(path))});
const sourcePath = `logs/gnss-field/storm-2024132/${site}-2024132.json`;
const modelPath = `logs/gnss-field/code-weight-training-screen-20261215/training-${site}-elevation-and-secondary-cn0.json`;
const weatherPath = "logs/gnss-field/storm-2024132/delft-2024132-weather.json";
const source = read(sourcePath);
for (const file of source.inputs) assert.equal(fileInfo(file.path).sha256,file.sha256,file.path);
const model = read(modelPath).fit.calibration;
assert.equal(model.max_abs_reference_residual_m,20);
const raw = source.inputs.find(file=>file.path.endsWith(".rnx"));
assert.notEqual(raw.sha256,model.training_observation_sha256);
const settings = {
  minimum_elevation_deg:15, same_toe_orbit_limit_m:1000, pre_toe_orbit_limit_m:1000,
  code_residual_limit_m:20, compare_dual_frequency:true, apply_dual_code_weights:true,
  gps_ionosphere:true, bds_ionosphere:true,
};
const input = {
  ...settings, observation:readFileSync(raw.path,"utf8"),
  navigation:source.inputs.filter(row=>row.path.endsWith("_MN.rnx.gz"))
    .map(row=>gunzipSync(readFileSync(row.path)).toString("utf8")),
  static_reference:source.reference, code_weight_calibration:model,
};
const files = [fileInfo(sourcePath),...source.inputs,fileInfo(modelPath)];
if (weather !== "none") {
  const stationWeather = read(weatherPath);
  for (const file of stationWeather.input_files) assert.equal(fileInfo(file.path).sha256,file.sha256,file.path);
  assert.equal(stationWeather.observation_day_gpst,source.observation_day_gpst);
  files.push(fileInfo(weatherPath),...stationWeather.input_files);
  input.troposphere = stationWeather.weather.map(({model_input: reading}) => {
    if (weather === "full") return reading;
    const {temperature_k, vapor_pressure_hpa, ...pressure} = reading;
    return pressure;
  });
}
const version = await receiverModuleSha256();
const result = calculateSimulationCore("solve_gnss_rinex_observations", {
  runtime_wasm_sha256:version,input,
});
assert.equal(result.epochs.length,2880);
assert(model.training_gps_seconds[1] < result.epochs[0].gps_seconds);
const ordinary = result.dual_frequency_comparison;
const applied = ordinary.ionosphere_free_applied_weights;
const assessment = applied.independent_comparison;
assert.equal(assessment.training_observation_sha256,model.training_observation_sha256);
assert.equal(assessment.evaluation_observation_sha256,raw.sha256);
assert.equal(ordinary.ionosphere_free_available_epochs,assessment.equal_weight_fixes);
assert.equal(applied.available_epochs,assessment.calibrated_fixes);
assert.equal(applied.weighted_epochs,assessment.calibrated_weight_epochs);
assert.equal(applied.equal_weight_fallback_epochs,applied.available_epochs-applied.weighted_epochs);
if (weather !== "none") assert.ok(result.troposphere.hydrostatic_epochs > 0);

const coverage = {equal_only:[],calibrated_only:[]};
const quality = {equal:{},calibrated:{}};
for (const row of ordinary.rows) {
  const regular = row.ionosphere_free_fix;
  const weighted = row.ionosphere_free_calibrated_fix.position;
  const gps = [row.gps_seconds,row.gps_picoseconds];
  if (regular.position_ecef_m && !weighted.position_ecef_m) coverage.equal_only.push(gps);
  if (!regular.position_ecef_m && weighted.position_ecef_m) coverage.calibrated_only.push(gps);
  for (const [key,fix] of [["equal",regular],["calibrated",weighted]]) {
    const category = fix.code_quality?.status ?? "unavailable";
    quality[key][category] = (quality[key][category] ?? 0) + 1;
  }
  if (weighted.position_ecef_m) assert(weighted.rinex_observations);
}
assert.equal(coverage.calibrated_only.length-coverage.equal_only.length,
  applied.available_epochs-ordinary.ionosphere_free_available_epochs);

const evidence = {
  solver_wasm_sha256:version, station:source.station, day:source.observation_day_gpst,
  weather, files, settings, assessment:applied, coverage, code_quality:quality,
  model_training_days_gps:model.training_gps_seconds,
  gps_ionosphere_primary_applied_epochs:result.gps_ionosphere?.applied_epochs ?? null,
  bds_ionosphere_primary_applied_epochs:result.bds_ionosphere?.applied_epochs ?? null,
  primary_hydrostatic_applied_epochs:result.troposphere?.hydrostatic_epochs ?? null,
  primary_wet_applied_epochs:result.troposphere?.wet_epochs ?? null,
};
mkdirSync(output,{recursive:true});
writeFileSync(join(output,`${site}-${weather}.json`),JSON.stringify(evidence,null,2)+"\n");
const all = assessment.all_reference_errors;
console.log(evidence.station,weather,[assessment.equal_weight_fixes,assessment.calibrated_fixes],
  "weighted",applied.weighted_epochs,
  "p95",[all.equal_weight.p95_m?.[2],all.calibrated.p95_m?.[2]],
  "rmse",[all.equal_weight.rmse_m?.[2],all.calibrated.rmse_m?.[2]]);
