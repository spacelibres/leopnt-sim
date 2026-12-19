import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gunzipSync } from "node:zlib";
import * as current from "../../../viewer/web/reports/navigation-core.mjs";

const [output, oldModule = "target/before-troposphere-mapping/navigation-core.mjs"] = process.argv.slice(2);
assert(output, "provide an output JSON path");
const previous = await import(pathToFileURL(resolve(oldModule)));
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const checked = record => {
  const bytes = readFileSync(record.path);
  assert.equal(hash(bytes), record.sha256, record.path);
  return bytes;
};
const archived = path => {
  const bytes = readFileSync(path);
  return {content: JSON.parse(bytes), receipt: {path, sha256:hash(bytes)}};
};
const version = await current.receiverModuleSha256();
const oldVersion = await previous.receiverModuleSha256();
assert.notEqual(version, oldVersion);
const operation = "solve_gnss_rinex_observations";
const solve = (runtime, digest, input) =>
  runtime.calculateSimulationCore(operation, {input, runtime_wasm_sha256:digest});

function timingGeometry(row) {
  const {gps_seconds, gps_picoseconds, reference_epoch, ranges, reference_error, position_ecef_m} = row;
  const support = ranges.filter(range => range.used).map(range => ({
    key:[range.id, range.code, range.ephemeris_toe_gps_s, range.satellite_ecef_at_emission_m],
    delay:range.tropospheric_delay,
  }));
  return {epoch:[gps_seconds,gps_picoseconds,reference_epoch], support,
    point:position_ecef_m, error:reference_error};
}
const percent95 = values => {
  if (!values.length) return null;
  const sorted = [...values].sort((a,b) => a-b);
  return sorted[Math.ceil(sorted.length * .95)-1];
};
function score(errors) {
  return {
    epochs:errors.length,
    horizontal_p95_m:percent95(errors.map(row => row.horizontal_m)),
    absolute_vertical_p95_m:percent95(errors.map(row => Math.abs(row.up_m))),
    spatial_p95_m:percent95(errors.map(row => row.spatial_m)),
    spatial_rmse_m:errors.length ? Math.sqrt(errors.reduce((sum, row) => sum + row.spatial_m**2, 0) / errors.length) : null,
  };
}
function pairing(baseline, chao) {
  const errors = [[],[]];
  const shifts = [[],[]];
  const matchKey = row => row.support.map(({key,delay}) => [key, delay !== null, delay?.wet_m != null]);
  let changedGeometry = 0;
  baseline.forEach((a,index) => {
    const b = chao[index];
    assert.deepEqual(a.epoch,b.epoch);
    if (a.error == null || b.error == null) return;
    if (JSON.stringify(matchKey(a)) !== JSON.stringify(matchKey(b))) {
      changedGeometry++;
      return;
    }
    if (!a.support.some(range => range.delay)) return;
    errors[0].push(a.error);
    errors[1].push(b.error);
    a.support.forEach(({delay},satellite) => {
      if (delay == null) return;
      const paired = b.support[satellite].delay;
      shifts[0].push(Math.abs(delay.hydrostatic_m - paired.hydrostatic_m));
      if (delay.wet_m != null) shifts[1].push(Math.abs(delay.wet_m - paired.wet_m));
    });
  });
  return {
    excluded_different_geometry_or_correction_support_epochs: changedGeometry,
    same_geometry:{black_eisner:score(errors[0]),chao:score(errors[1])},
    maximum_absolute_slant_delay_difference_m:{
      hydrostatic:shifts[0].length ? Math.max(...shifts[0]) : null,
      wet:shifts[1].length ? Math.max(...shifts[1]) : null,
    },
  };
}
const days = [
  ["logs/gnss-field/delft-2024075/static-comparison.json",
    "logs/gnss-field/delft-2024075/reference-and-weather.json"],
  ["logs/gnss-field/storm-2024132/delft-2024132.json",
    "logs/gnss-field/storm-2024132/delft-2024132-weather.json"],
];
const results = [];
const l5 = [];
for (const [sitePath, weatherPath] of days) {
  const {content:site, receipt:siteReceipt} = archived(sitePath);
  const {content:met, receipt:weatherReceipt} = archived(weatherPath);
  const files = site.inputs ?? site.input_files;
  const inputs = [...new Map([...files, ...(met.input_files ?? [])].map(row => [row.path,row])).values()];
  inputs.forEach(checked);
  const obs = files.find(row => row.path.endsWith(".rnx"));
  const nav = files.filter(row => /_(MN|GN)\.rnx\.gz$/.test(row.path));
  assert.equal(nav.length,2);
  const navigation = nav.map(row => gunzipSync(checked(row)).toString("utf8"));
  for (const [i,product] of navigation.entries()) {
    const lines = product.split(/\r?\n/);
    const healthCodes = {};
    for (const [j,line] of lines.entries()) {
      if (!/^> EPH G\d{2} CNAV\s*$/.test(line)) continue;
      const literal = lines[j+7].slice(23,42).trim();
      const health = Number(literal.replace(/[Dd]/,"e"));
      assert(literal && Number.isInteger(health) && health >= 0 && health <= 7);
      healthCodes[health] = (healthCodes[health] ?? 0) + 1;
    }
    if (Object.keys(healthCodes).length) {
      l5.push({navigation:nav[i],health_codes:healthCodes,
        all_records_report_l5_unhealthy:Object.keys(healthCodes).every(code => Number(code) & 1)});
    }
  }
  const coords = site.reference ?? met.reference_arp;
  const {latitude_deg,longitude_deg,ellipsoid_height_m} = coords;
  const setup = {
    observation:checked(obs).toString("utf8"), navigation, gps_ionosphere:true, bds_ionosphere:true,
    code_residual_limit_m:20, same_toe_orbit_limit_m:1000, pre_toe_orbit_limit_m:1000,
    static_reference:{latitude_deg,longitude_deg,ellipsoid_height_m},
  };
  assert.equal(met.weather.length,26);
  const profiles = [];
  for (const minimum_elevation_deg of [10,15]) {
    for (const mode of ["pressure_only","pressure_and_wet"]) {
      const troposphere = met.weather.map(({model_input}) => {
        if (mode === "pressure_and_wet") return model_input;
        const {temperature_k, vapor_pressure_hpa, ...pressureOnly} = model_input;
        return pressureOnly;
      });
      const input = {...setup,minimum_elevation_deg,troposphere};
      const before = solve(current,version,input);
      const baseline = before.epochs.map(timingGeometry);
      const defaultIdentity = minimum_elevation_deg === 15 && mode === "pressure_and_wet";
      if (defaultIdentity) {
        const old = solve(previous,oldVersion,input);
        assert.deepEqual(old.troposphere,before.troposphere);
        assert.deepEqual(old.epochs.map(timingGeometry),baseline);
      }
      const after = solve(current,version,{...input,troposphere_mapping:"chao"});
      const chao = after.epochs.map(timingGeometry);
      assert.equal(baseline.length,2880);
      assert.equal(chao.length,baseline.length);
      assert.equal(before.troposphere.model,"saastamoinen_black_eisner");
      assert.equal(after.troposphere.model,"saastamoinen_chao");
      assert(before.troposphere.hydrostatic_epochs > 0 && after.troposphere.hydrostatic_epochs > 0);
      assert((before.troposphere.wet_epochs > 0) === (mode === "pressure_and_wet"));
      assert((after.troposphere.wet_epochs > 0) === (mode === "pressure_and_wet"));
      const summary = {
        weather_mode:mode, minimum_elevation_deg, default_result_compared_with_previous_wasm:defaultIdentity,
        availability:{black_eisner:before.available_epochs,chao:after.available_epochs},
        applied:{black_eisner:before.troposphere,chao:after.troposphere},
        all_position_errors:{
          black_eisner:score(baseline.flatMap(row => row.error ?? [])),
          chao:score(chao.flatMap(row => row.error ?? [])),
        },
        ...pairing(baseline,chao),
      };
      profiles.push(summary);
      console.log(site.observation_day_gpst, minimum_elevation_deg, mode, "availability", summary.availability,
        "common",summary.same_geometry.black_eisner.epochs,
        "3D P95",summary.same_geometry.black_eisner.spatial_p95_m, summary.same_geometry.chao.spatial_p95_m,
        "RMSE",summary.same_geometry.black_eisner.spatial_rmse_m, summary.same_geometry.chao.spatial_rmse_m);
    }
  }
  results.push({date_gpst:site.observation_day_gpst,inputs:[siteReceipt,weatherReceipt,...inputs],
    reference:setup.static_reference, profiles});
}
writeFileSync(output, JSON.stringify({
  scope:"two approved Delft static archive days with matched meteorological records",
  station:"DLF100NLD", runtime_wasm_sha256:version, previous_wasm_sha256:oldVersion,
  common_settings:{gps_ionosphere:true,bds_ionosphere:true, code_residual_limit_m:20,same_toe_orbit_limit_m:1000,pre_toe_orbit_limit_m:1000},
  gps_l5_archive_health_preflight:l5,
  provenance:{weather:"existing official station meteorology corrected to surveyed antenna height",
    mapping:"documented analytical model",error_and_coverage:"derived",receiver_clock_bias:"fitted_nuisance"},
  dynamic_performance:null,results,
},null,2) + "\n");

