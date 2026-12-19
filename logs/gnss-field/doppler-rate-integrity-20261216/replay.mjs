import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
const json = path => JSON.parse(readFileSync(path, "utf8"));
const artifact = path => ({ path, sha256: sha256(readFileSync(path)) });
const runtime_wasm_sha256 = await receiverModuleSha256();
const limits_m_s = [0.05, 0.15, 0.50];
const settings = {
  gps_ionosphere: true, bds_ionosphere: true, minimum_elevation_deg: 15,
  code_residual_limit_m: 20, same_toe_orbit_limit_m: 1000, pre_toe_orbit_limit_m: 1000,
};
const results = [];

function score(speeds) {
  if (!speeds.length) return { epochs: 0, p95_m_s: null, rmse_m_s: null };
  const ranked = speeds.slice().sort((a, b) => a - b);
  return {
    epochs: ranked.length,
    p95_m_s: ranked[Math.ceil(ranked.length * 0.95) - 1],
    rmse_m_s: Math.sqrt(ranked.reduce((sum, speed) => sum + speed ** 2, 0) / ranked.length),
  };
}

function compare(station, window, cadence_s, observation, original, reference, nav, point) {
  const input = {
    observation: readFileSync(observation.path, "utf8"),
    navigation: nav.map(({ path, sha256 }) => {
      assert.equal(artifact(path).sha256, sha256);
      return gunzipSync(readFileSync(path)).toString("utf8");
    }),
    static_reference: Object.fromEntries(["latitude_deg", "longitude_deg", "ellipsoid_height_m"]
      .map(key => [key, point[key]])),
    ...settings,
  };
  const run = limit => calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256, input: { ...input, doppler_residual_limit_m_s: limit },
  });
  const originalReport = run(undefined);
  const velocities = report => report.epochs.map(row => row.velocity.speed_m_s);
  const baseline = velocities(originalReport);
  const candidates = limits_m_s.map(limit => {
    const audited = run(limit);
    assert.deepEqual(audited.epochs.map(row => row.position_ecef_m),
      originalReport.epochs.map(row => row.position_ecef_m));
    const trial = velocities(audited);
    const common = baseline.map((before, index) => [before, trial[index]])
      .filter(([before, after]) => before != null && after != null);
    const stats = audited.doppler_residual_screen;
    const exclusions = audited.epochs.flatMap((epoch, index) => {
      const residual = epoch.velocity.residual_check;
      if (!residual?.excluded_satellite) return [];
      assert.equal(epoch.ranges.find(row => row.id === residual.excluded_satellite).doppler_used, false);
      assert(Math.abs(residual.excluded_prediction_error_m_s) > limit);
      return [{ index, time: epoch.original_time, satellite: residual.excluded_satellite,
        previous_speed_m_s: baseline[index], screened_speed_m_s: trial[index],
        baseline_sigma_m_s: residual.baseline_sigma_m_s, accepted_sigma_m_s: residual.accepted_sigma_m_s }];
    });
    assert.equal(exclusions.length, stats.epoch_status_counts.excluded ?? 0);
    return { ...stats, velocity_fixes: audited.velocity_epochs, common_baseline: score(common.map(row => row[0])),
      common_screened: score(common.map(row => row[1])), exclusions };
  });
  results.push({ station, window, cadence_s, observation, original, reference, navigation: nav,
    position_solutions_unchanged: true, baseline: score(baseline.filter(value => value != null)), candidates });
  console.log(station, window, originalReport.velocity_epochs, candidates.map(item => [
    item.limit_m_s, item.velocity_fixes, item.common_baseline.p95_m_s,
    item.common_screened.p95_m_s, item.exclusions.length,
  ]));
}

for (const station of ["brux", "jfng", "delft"]) {
  const referencePath = `logs/gnss-field/storm-2024132/${station}-2024132.json`;
  const fixed = json(referencePath);
  const nav = fixed.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  const manifest = json(`logs/gnss-field/velocity-2024132/${station}-1hz-inputs.json`);
  for (const { name, observation, source_member } of manifest.windows) {
    assert.equal(artifact(observation.path).sha256, observation.sha256);
    assert.equal(artifact(source_member.path).sha256, source_member.sha256);
    compare(station, `2024-05-11 ${name}`, 1, observation, source_member, artifact(referencePath), nav, fixed.reference);
  }
}

for (const [station, marker] of [["brux", "BRUX00BEL"], ["jfng", "JFNG00CHN"]]) {
  const folder = `logs/gnss-field/${station}-2024075`;
  const referencePath = `${folder}/reference-and-weather.json`;
  const nav = ["074", "075"].map(day => artifact(
    `logs/gnss-field/bds-2024075/input/BRD400DLR_S_2024${day}0000_01D_MN.rnx.gz`));
  compare(station, "2024-03-15", 30, artifact(`target/gnss-field-${station}-2024075/observation.rnx`),
    artifact(`${folder}/input/${marker}_R_20240750000_01D_30S_MO.crx.gz`),
    artifact(referencePath), nav, json(referencePath).reference_arp);
}

writeFileSync(new URL("comparison.json", import.meta.url), `${JSON.stringify({
  scope: "decoded fixed-station Doppler against a nominally stationary antenna; experimental limits",
  runtime_wasm_sha256, settings, limits_m_s, results,
}, null, 2)}\n`);
