import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [site, output, mode = "archive"] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(site) && output);
assert(["archive", "header-only"].includes(mode));
const read = path => JSON.parse(readFileSync(path, "utf8"));
const file = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
const verify = row => assert.deepEqual(file(row.path), row);
const velocityPath = `logs/gnss-field/velocity-2024132/${site}-1hz-inputs.json`;
const staticPath = `logs/gnss-field/storm-2024132/${site}-2024132.json`;
const modelPath = `logs/gnss-field/code-weight-training-screen-20261215/training-${site}-elevation-and-secondary-cn0.json`;
const weatherPath = "logs/gnss-field/storm-2024132/delft-2024132-weather.json";
const staticSource = read(staticPath);
const velocity = read(velocityPath);
const training = read(modelPath).fit.calibration;
const navFiles = staticSource.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
assert.equal(navFiles.length, 2);
staticSource.inputs.forEach(verify);
velocity.windows.forEach(window => {
  verify(window.source_member);
  verify(window.observation);
  assert.equal(window.header_and_cadence.epoch_observations, 900);
  assert.equal(window.header_and_cadence.missing_1s_epochs, 0);
});

const settings = {
  minimum_elevation_deg: 15, same_toe_orbit_limit_m: 1000, pre_toe_orbit_limit_m: 1000,
  code_residual_limit_m: 20, compare_dual_frequency: true, apply_dual_code_weights: true,
  gps_ionosphere: true, bds_ionosphere: true, dual_phase_doppler_limit_m: 2,
};
const inputs = [file(velocityPath), file(staticPath), ...staticSource.inputs, file(modelPath)];
let weather;
if (site === "delft") {
  const archive = read(weatherPath);
  archive.input_files.forEach(verify);
  inputs.push(file(weatherPath), ...archive.input_files);
  assert.equal(archive.observation_day_gpst, staticSource.observation_day_gpst);
  weather = archive.weather.map(record => record.model_input);
}
const cases = [
  { window_s: 5 }, { window_s: 30 }, { window_s: 120 }, { window_s: 300 },
  { window_s: 120, startup_limit_m: 2 },
];
const metrics = values => {
  if (!values.length) return { count: 0, spatial_p95_m: null, spatial_rmse_m: null, max_spatial_error_m: null };
  const sorted = [...values].sort((a,b) => a - b);
  return { count: values.length, spatial_p95_m: sorted[Math.ceil(0.95 * sorted.length) - 1],
    spatial_rmse_m: Math.sqrt(values.reduce((sum, x) => sum + x*x, 0) / values.length),
    max_spatial_error_m: sorted.at(-1) };
};
const version = await receiverModuleSha256();
const navigation = navFiles.map(row => gunzipSync(readFileSync(row.path)).toString("utf8"));
const outputWindows = [];
for (const window of velocity.windows) {
  const input = {
    ...settings, navigation, observation: readFileSync(window.observation.path, "utf8"),
    observation_archive_name: mode === "archive" ? basename(window.source_member.path) : undefined,
    static_reference: staticSource.reference, code_weight_calibration: training, troposphere: weather,
  };
  const scored = [];
  let rawIdentity;
  for (const profile of cases) {
    const result = calculateSimulationCore("solve_gnss_rinex_observations", {
      runtime_wasm_sha256: version, input: {
        ...input, dual_carrier_smoothing_window_s: profile.window_s, dual_smoothing_startup_limit_m: profile.startup_limit_m,
      },
    });
    const compare = result.dual_frequency_comparison;
    const smoothing = compare.ionosphere_free_carrier_smoothing;
    const applied = compare.ionosphere_free_applied_weights;
    assert.equal(result.epochs.length, 900);
    assert(training.training_gps_seconds[1] < result.epochs[0].gps_seconds);
    assert.equal(smoothing.window_s, profile.window_s);
    const counts = { doppler_pairs: 0, with_smoothing_history: 0, max_samples: null, max_age_s: null };
    const summaries = [[],[],[]];
    const rawResults = [];
    const cadence = result.rinex_archive_cadence ?? null;
    if (site === "brux" && mode === "archive") {
      assert.equal(cadence?.interval_s, 1);
      assert.equal(cadence?.matching_single_intervals, 899);
    }
    for (const row of compare.rows) {
      counts.doppler_pairs += row.pairs.filter(pair => pair.observed_doppler_hz.every(Number.isFinite)).length;
      const fixes = [row.ionosphere_free_fix, row.ionosphere_free_calibrated_fix.position, row.ionosphere_free_smoothed_fix];
      rawResults.push(fixes.slice(0, 2).map(fix => [fix.position_ecef_m, fix.rinex_observations]));
      for (const [index, fix] of fixes.entries()) {
        const error = fix.reference_error_3d_m;
        if (Number.isFinite(error)) summaries[index].push(error);
      }
      for (const pair of row.pairs) {
        const history = pair.smoothed_ionosphere_free;
        if (!history) continue;
        assert(history.sample_count >= 2 && history.history_age_s <= profile.window_s);
        counts.with_smoothing_history++;
        counts.max_samples = Math.max(counts.max_samples ?? history.sample_count, history.sample_count);
        counts.max_age_s = Math.max(counts.max_age_s ?? history.history_age_s, history.history_age_s);
      }
    }
    if (rawIdentity) assert.deepEqual(rawResults, rawIdentity);
    else rawIdentity = rawResults;
    assert.equal(summaries[2].length, smoothing.available_epochs);
    const all = summaries.map(metrics);
    const snapshot = {
      ...profile, start_gps_s: result.epochs[0].gps_seconds, verified_archive_cadence: cadence,
      actual_use: counts, paired_position: smoothing, weighted_position: applied.independent_comparison,
      weighted_fixes: applied.weighted_epochs, weather_primary_wet_epoch_count: result.troposphere?.wet_epochs ?? null,
      all_epoch_position: { raw_equal_weight: all[0], raw_calibrated_weight: all[1], carrier_smoothed: all[2] },
    };
    scored.push(snapshot);
    console.log(site, window.name, profile.window_s, profile.startup_limit_m ?? "off",
      smoothing.available_epochs, smoothing.common_reference_epochs,
      smoothing.raw_p95_m?.[2], smoothing.smoothed_p95_m?.[2],
      all[1].spatial_p95_m, all[2].spatial_p95_m, counts.max_age_s);
  }
  outputWindows.push({ name: window.name, source: window.source_member, decoded_observation: window.observation, profiles: scored });
}
const report = {
  provenance: "derived", runtime_wasm_sha256: version, site: staticSource.station,
  observation_day_gpst: staticSource.observation_day_gpst, interval_mode: mode, inputs, settings,
  reference: staticSource.reference, windows: outputWindows,
  dynamic_accuracy: null, dynamic_accuracy_reason: "Archived observations are from fixed antennas; no dynamic truth or acquisition timing was supplied.",
};
writeFileSync(output, JSON.stringify(report, null, 2) + "\n");
