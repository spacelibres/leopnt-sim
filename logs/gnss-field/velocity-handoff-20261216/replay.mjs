import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/velocity-2024132/";
const nominal95 = 7.814727903;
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
  code_residual_limit_m:20, tdcp_residual_limit_m:0.15, tdcp_single_fault_exclusion:true,
  tdcp_ephemeris_overlap_limit_m:5, doppler_residual_limit_m_s:0.15, apply_doppler_cn0:true,
  correct_doppler_atmosphere:true,
};
const run = (input, enabled) => calculateSimulationCore("solve_gnss_rinex_observations", {
  runtime_wasm_sha256, input:{ ...input, export_velocity_observations:enabled },
});
const contains = (support, id, epoch) => support?.epochs_by_satellite[id]
  ?.some(([first,last]) => first <= epoch && epoch <= last);

function normalizedErrorSquared(vector, covariance) {
  const lower = Array.from({length:3}, () => [0,0,0]);
  const solved = [0,0,0];
  for (let i=0; i<3; i++) {
    for (let j=0; j<=i; j++) {
      assert.equal(covariance[i][j], covariance[j][i]);
      let x = covariance[i][j];
      for (let k=0; k<j; k++) x -= lower[i][k] * lower[j][k];
      if (i === j) assert.ok(x > 0, "formal covariance must be positive definite");
      lower[i][j] = i === j ? Math.sqrt(x) : x / lower[j][j];
    }
    let y = vector[i];
    for (let k=0; k<i; k++) y -= lower[i][k] * solved[k];
    solved[i] = y / lower[i][i];
  }
  return solved.reduce((sum, value) => sum + value ** 2, 0);
}

function compare(input, observationHash) {
  const baseline = run(input, false);
  const enriched = run(input, true);
  const modes = Object.fromEntries(["doppler","tdcp"].map(name => [
    name, { solutions:0, with_formal_covariance:0, with_clock_evidence:0, weighted_primary:0,
      normalized_errors:[], sample:null },
  ]));
  assert.equal(baseline.epochs.length, enriched.epochs.length);
  for (const [index, epoch] of enriched.epochs.entries()) {
    const { velocity_observations:records, ...primary } = epoch;
    assert.deepEqual(primary, baseline.epochs[index]);
    for (const [name, result] of Object.entries(modes)) {
      const row = records[name];
      const instant = name === "doppler";
      const speed = instant ? epoch.velocity.ecef_m_s : epoch.tdcp?.average_velocity_ecef_m_s;
      if (speed == null) {
        assert.equal(row, null);
        continue;
      }
      assert.deepEqual(row.velocity_ecef_m_s, speed);
      assert.equal(row.available_gps, null);
      assert.equal(row.calibrated_covariance_ecef_m2_s2, null);
      assert.equal(row.interval_end.gps_picoseconds, epoch.gps_picoseconds);
      assert.equal(row.interval_end.gps_seconds, epoch.gps_seconds);
      assert.equal(row.kind, instant ? "instantaneous_doppler" : "tdcp_interval_mean");
      if (instant) assert.equal(row.interval_start, null);
      else assert.equal(row.interval_start.gps_seconds, enriched.epochs[index-1].gps_seconds);
      assert.equal(row.rinex_observations.observation_sha256, observationHash);
      assert.equal(row.measurement_observations.observation_sha256, observationHash);
      const measured = epoch.ranges.filter(range => instant ? range.doppler_used : range.tdcp_residual_m != null);
      assert.deepEqual(Object.keys(row.measurement_observations.epochs_by_satellite), measured.map(range => range.id).sort());
      for (const range of measured) {
        assert.ok(contains(row.measurement_observations,range.id,index));
        if (!instant) assert.ok(contains(row.measurement_observations,range.id,index-1));
      }
      for (const range of epoch.ranges.filter(range => range.used)) assert.ok(contains(row.rinex_observations,range.id,index));
      if (!instant || measured.some(range => range.atmospheric_range_rate_m_s != null)) {
        for (const range of enriched.epochs[index-1].ranges.filter(range => range.used)) {
          assert.ok(contains(row.rinex_observations,range.id,index-1));
        }
      }
      result.solutions++;
      result.with_clock_evidence += Number(row.interval_end.reception_epoch != null
        && (instant || row.interval_start.reception_epoch != null));
      result.weighted_primary += Number(instant && epoch.velocity.uses_cn0_weights === true);
      if (row.formal_covariance_ecef_m2_s2) {
        result.with_formal_covariance++;
        result.normalized_errors.push(normalizedErrorSquared(speed,row.formal_covariance_ecef_m2_s2));
        result.sample ??= row;
      }
    }
  }
  assert.equal(modes.doppler.solutions,enriched.velocity_epochs);
  assert.equal(modes.tdcp.solutions,enriched.tdcp.available_intervals);
  for (const result of Object.values(modes)) {
    const errors = result.normalized_errors.sort((a,b) => a-b);
    result.formal_95_percent_coverage = errors.length ? errors.filter(value => value <= nominal95).length / errors.length : null;
    result.normalized_error_p95 = errors[Math.ceil(0.95 * errors.length)-1] ?? null;
  }
  return modes;
}

function checkSubset(input, originalHash) {
  const starts = [...input.observation.matchAll(/^>/gm)];
  const cut = input.observation.slice(0,starts[10].index) + input.observation.slice(starts[13].index,starts[23].index);
  const report = run({ ...input, observation:cut, original_observation:input.observation,
    observation_archive_name:null },true);
  assert.equal(report.rinex_observation_lineage.verified_epochs,20);
  assert.equal(report.epochs[10].velocity_observations.tdcp,null);
  const bound = report.epochs[11].velocity_observations.tdcp;
  assert.equal(bound.measurement_observations.observation_sha256,originalHash);
  assert.equal(bound.rinex_observations.observation_sha256,originalHash);
  assert.deepEqual(Object.values(bound.measurement_observations.epochs_by_satellite)[0],[[13,14]]);
  return { first_compared_tdcp_after_gap:bound, skipped_original_epochs:[10,12] };
}

const results = [];
let subset;
for (const station of ["brux","delft","jfng"]) {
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
    const modes = compare(input,window.observation.sha256);
    results.push({station, window:window.name, sourcePath, navigation, observation:window.observation,
      original:window.source_member, modes});
    console.log(station,window.name,...Object.entries(modes).map(([name,result]) =>
      [name,result.solutions,result.with_formal_covariance,result.with_clock_evidence,result.formal_95_percent_coverage]));
    if (station === "brux" && window.name === "0015") subset = checkSubset(input,window.observation.sha256);
  }
}
const holdout = [];
for (const training of results.filter(row => row.window === "0000")) {
  for (const evaluation of results.filter(row => row.window === "0015")) {
    for (const kind of ["doppler","tdcp"]) {
      const calibrator = training.modes[kind];
      const scored = evaluation.modes[kind];
      if (calibrator.normalized_error_p95 === null || !scored.normalized_errors.length) continue;
      const scale = Math.max(1, calibrator.normalized_error_p95 / nominal95);
      const covered = scored.normalized_errors.filter(value => value <= nominal95 * scale).length;
      holdout.push({
        kind, calibration_station:training.station, evaluation_station:evaluation.station,
        calibration_window:training.window, evaluation_window:evaluation.window,
        covariance_scale_fitted_nuisance:scale, scoring_epochs:scored.normalized_errors.length,
        prior_coverage:scored.formal_95_percent_coverage, adjusted_coverage:covered / scored.normalized_errors.length,
      });
    }
  }
}
for (const row of results) for (const result of Object.values(row.modes)) delete result.normalized_errors;
writeFileSync(new URL("comparison.json", import.meta.url), JSON.stringify({
  scope:"fixed_station_formal_velocity_covariance_and_rinex_dependency_audit",runtime_wasm_sha256,settings,
  unchanged_solutions_and_scoring:true,results,original_obs_remapping:subset,
  stationary_inflation_holdout:{ diagnostic:true, nominal95, candidate_models_applied_to_navigation:0, trials:holdout },
},null,2)+"\n");
