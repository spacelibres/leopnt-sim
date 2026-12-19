import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = JSON.parse(readFileSync(new URL("../doppler-rate-integrity-20261216/comparison.json", import.meta.url)));
const runtime_wasm_sha256 = await receiverModuleSha256();
const limits = [null, 0.15];
const artifact = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
const checked = ({path, sha256}) => {
  const data = readFileSync(path);
  assert.equal(createHash("sha256").update(data).digest("hex"), sha256);
  return data;
};

const additionalDays = ["brux", "delft", "jfng"].map(station => {
  const reference = artifact(`logs/gnss-field/storm-2024132/${station}-2024132.json`);
  const {inputs} = JSON.parse(checked(reference));
  return {
    station, window: "2024-05-11", cadence_s: 30,
    observation: inputs.find(item => item.path.endsWith(".rnx")),
    original: inputs.find(item => item.path.endsWith("_MO.crx.gz")), reference,
    navigation: inputs.filter(item => item.path.endsWith("_MN.rnx.gz")),
  };
});
const path = new URL("comparison.json", import.meta.url);
const saved = process.argv.includes("--resume") ? JSON.parse(readFileSync(path, "utf8")) : null;
if (saved) {
  assert.equal(saved.runtime_wasm_sha256, runtime_wasm_sha256);
  assert.deepEqual(saved.settings, archive.settings);
}
const results = [...archive.results, ...additionalDays].map(({station, window, cadence_s, observation, original, reference, navigation}) => {
  checked(original);
  const pointFile = JSON.parse(checked(reference));
  const point = pointFile.reference ?? pointFile.reference_arp;
  const previous = saved?.results.find(row => row.station === station && row.window === window);
  if (previous) {
    assert.deepEqual(previous.observation, observation);
    assert.deepEqual(previous.original, original);
    assert.deepEqual(previous.reference, reference);
    assert.deepEqual(previous.navigation, navigation);
    checked(observation);
    navigation.forEach(checked);
    return previous;
  }
  const input = {
    observation: checked(observation).toString("utf8"),
    navigation: navigation.map(item => gunzipSync(checked(item)).toString("utf8")),
    static_reference: Object.fromEntries(["latitude_deg", "longitude_deg", "ellipsoid_height_m"]
      .map(key => [key, point[key]])),
    ...archive.settings,
  };
  const run = (enabled, limit) => calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256,
    input: { ...input, compare_doppler_cn0: enabled, doppler_residual_limit_m_s: limit },
  });
  const state = report => report.epochs.map(row => [row.position_ecef_m, row.velocity]);
  const candidates = limits.map(limit => {
    const control = run(false, limit);
    const report = run(true, limit);
    assert.deepEqual(state(report), state(control));
    const summary = report.doppler_cn0_comparison;
    let screened = 0;
    for (const epoch of report.epochs) {
      const compared = epoch.doppler_cn0;
      if (compared?.status !== "available") continue;
      assert.deepEqual(compared.weighted.used_counts, epoch.velocity.used_counts);
      assert.deepEqual(compared.satellites.map(row => row.satellite).sort(),
        epoch.ranges.filter(row => row.doppler_used).map(row => row.id).sort());
      const weights = compared.satellites.map(row => row.relative_weight);
      assert(Math.abs(weights.reduce((sum, weight) => sum + weight, 0) / weights.length - 1) < 1e-12);
      assert(Math.max(...weights) / Math.min(...weights) <= 10 + 1e-12);
      screened += Number(epoch.velocity.residual_check?.status === "excluded");
    }
    return { limit_m_s: limit, primary_velocity_fixes: report.velocity_epochs,
      primary_position_and_velocity_identical: true, screened_epochs_also_weighted: screened, summary };
  });
  console.log(station, window, candidates.map(row => [row.limit_m_s, row.primary_velocity_fixes,
    row.summary.scored_epochs, row.summary.p95_3d_m_s]));
  return {station, window, cadence_s, observation, original, reference, navigation, candidates};
});

writeFileSync(path, JSON.stringify({
  scope: "same-satellite Doppler weighting against stationary IGS archive antenna references",
  runtime_wasm_sha256, settings: archive.settings, results,
}, null, 2) + "\n");
