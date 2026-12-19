import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archived = JSON.parse(readFileSync(new URL("../doppler-cn0-20261216/comparison.json", import.meta.url)));
const runtime_wasm_sha256 = await receiverModuleSha256();
const checked = ({path, sha256}) => {
  const bytes = readFileSync(path);
  assert.equal(createHash("sha256").update(bytes).digest("hex"), sha256);
  return bytes;
};

function score(values) {
  const sorted = values.slice().sort((a, b) => a - b);
  return {
    epochs: sorted.length,
    p95_m_s: sorted[Math.ceil(sorted.length * 0.95) - 1] ?? null,
    rmse_m_s: sorted.length ? Math.sqrt(sorted.reduce((sum, value) => sum + value ** 2, 0) / sorted.length) : null,
  };
}

function compare(sample, limit_m_s) {
  const {station, window, cadence_s, observation, original, reference, navigation} = sample;
  checked(original);
  const pointFile = JSON.parse(checked(reference));
  const point = pointFile.reference ?? pointFile.reference_arp;
  const input = {
    observation: checked(observation).toString("utf8"),
    navigation: navigation.map(item => gunzipSync(checked(item)).toString("utf8")),
    static_reference: Object.fromEntries(["latitude_deg", "longitude_deg", "ellipsoid_height_m"]
      .map(key => [key, point[key]])),
    doppler_residual_limit_m_s: limit_m_s,
    ...archived.settings,
  };
  const run = apply => calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256, input: { ...input, apply_doppler_cn0: apply },
  });
  const control = run(false);
  const corrected = run(true);
  assert.equal(control.available_epochs, corrected.available_epochs);
  assert.equal(control.velocity_epochs, corrected.velocity_epochs);
  const appliedSpeed = [];
  const originalSpeed = [];
  let applied = 0;
  let retained = 0;
  let reappliedExclusions = 0;
  for (const [index, trial] of corrected.epochs.entries()) {
    const base = control.epochs[index];
    assert.deepEqual(trial.position_ecef_m, base.position_ecef_m);
    const used = epoch => epoch.ranges.filter(row => row.doppler_used).map(row => row.id);
    assert.deepEqual(used(trial), used(base));
    if (trial.velocity.uses_cn0_weights) {
      applied++;
      const {primary_selection: selection, weighted} = trial.doppler_cn0;
      assert.equal(selection.status, "applied");
      assert(selection.candidate_unweighted_sigma_m_s <= limit_m_s);
      assert.deepEqual(trial.velocity.ecef_m_s, weighted.ecef_m_s);
      assert.equal(trial.velocity.residual_check.status, base.velocity.residual_check.status);
      assert.equal(trial.velocity.residual_check.excluded_satellite, base.velocity.residual_check.excluded_satellite);
      if (trial.velocity.residual_check.excluded_satellite) {
        assert(Math.abs(trial.velocity.residual_check.excluded_prediction_error_m_s) > limit_m_s);
        reappliedExclusions++;
      }
    } else {
      assert.deepEqual(trial.velocity, base.velocity);
      if (base.velocity.ecef_m_s) retained++;
    }
    if (base.velocity.ecef_m_s) {
      originalSpeed.push(base.velocity.speed_m_s);
      appliedSpeed.push(trial.velocity.speed_m_s);
    }
  }
  const selection = corrected.doppler_cn0_comparison.primary_selection_counts;
  assert.equal(applied + retained, corrected.velocity_epochs);
  assert.equal(selection.applied ?? 0, applied);
  const result = {station, window, cadence_s, observation, original, reference, navigation, limit_m_s,
    applied, retained, reappliedExclusions, selection,
    before: score(originalSpeed), after: score(appliedSpeed)};
  console.log(station, window, limit_m_s, applied, retained, result.before.p95_m_s, result.after.p95_m_s);
  return result;
}

const results = archived.results.map(sample => compare(sample, 0.15));
const strict = compare(archived.results.find(sample => sample.station === "jfng" && sample.window === "2024-03-15"), 0.05);
writeFileSync(new URL("comparison.json", import.meta.url), JSON.stringify({
  scope: "fixed-site archived OBS with opt-in primary Doppler C/N0 weights and retained metre-per-second fault screening",
  runtime_wasm_sha256, settings: archived.settings, same_primary_positions_and_satellites: true, results, strict,
}, null, 2) + "\n");
