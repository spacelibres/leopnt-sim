import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const previous = JSON.parse(readFileSync(new URL("../dual-doppler-20261216/comparison.json", import.meta.url)));
const runtime_wasm_sha256 = await receiverModuleSha256();
const limits_m_s = [0.05, 0.15, 0.50];

function checked(artifact) {
  const bytes = readFileSync(artifact.path);
  assert.equal(createHash("sha256").update(bytes).digest("hex"), artifact.sha256);
  return bytes;
}

function score(speeds) {
  if (!speeds.length) return null;
  const ranked = speeds.slice().sort((a, b) => a - b);
  return {
    epochs: ranked.length,
    p95_m_s: ranked[Math.ceil(ranked.length * 0.95) - 1],
    rmse_m_s: Math.sqrt(ranked.reduce((sum, value) => sum + value ** 2, 0) / ranked.length),
  };
}

const results = previous.results.map(({ station, window, cadence_s, obs, nav, source, comparison }) => {
  checked(source.observation);
  const reference = JSON.parse(checked(source.reference));
  const point = reference.reference_arp ?? reference.reference;
  const input = {
    observation: checked(obs).toString("utf8"),
    navigation: nav.map(item => gunzipSync(checked(item)).toString("utf8")),
    static_reference: Object.fromEntries(["latitude_deg", "longitude_deg", "ellipsoid_height_m"]
      .map(key => [key, point[key]])),
    ...previous.settings,
  };
  const run = (enabled, limit) => calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256,
    input: { ...input, compare_dual_doppler: enabled, doppler_residual_limit_m_s: limit },
  });
  const baseline = run(true);
  assert.deepEqual(baseline.dual_doppler_comparison, comparison);
  const state = report => report.epochs.map(row => [row.position_ecef_m, row.velocity]);
  const control = run(false, 0.15);
  const positions = report => report.epochs.map(row => row.position_ecef_m);
  const pairedSpeeds = check => [check?.primary.speed_m_s, check?.ionosphere_free.speed_m_s];
  const candidates = limits_m_s.map(limit => {
    const screened = run(true, limit);
    assert.deepEqual(positions(screened), positions(baseline));
    if (limit === 0.15) assert.deepEqual(state(screened), state(control));
    const common = [];
    const excluded = {};
    for (const [i, epoch] of screened.epochs.entries()) {
      const before = baseline.epochs[i].dual_doppler;
      const after = epoch.dual_doppler;
      const speeds = [...pairedSpeeds(before), ...pairedSpeeds(after)];
      if (speeds.every(Number.isFinite)) common.push(speeds);
      const isolated = after?.residual_check?.excluded_satellite;
      if (!isolated) continue;
      assert(after.paired_satellites.some(pair => pair.satellite === isolated));
      assert.deepEqual(after.primary.used_counts, after.ionosphere_free.used_counts);
      assert.equal(after.primary.used_counts.reduce((a, b) => a + b), before.primary.used_counts.reduce((a, b) => a + b) - 1);
      assert(after.residual_check.accepted_sigma_m_s.every(sigma => sigma <= limit));
      excluded[isolated] = (excluded[isolated] ?? 0) + 1;
    }
    const stats = screened.dual_doppler_comparison;
    assert.equal(Object.values(excluded).reduce((a, b) => a + b, 0), stats.residual_status_counts.excluded ?? 0);
    return {
      limit_m_s: limit, residual_status_counts: stats.residual_status_counts, exclusions_by_satellite: excluded,
      paired_velocity_fixes: stats.paired_velocity_fixes,
      common_before: [0, 1].map(index => score(common.map(row => row[index]))),
      common_after: [2, 3].map(index => score(common.map(row => row[index]))),
    };
  });
  console.log(station, window, comparison.paired_velocity_fixes,
    candidates.map(row => [row.limit_m_s, row.paired_velocity_fixes, row.residual_status_counts,
      row.common_after.map(metric => metric?.p95_m_s ?? null)]));
  return { station, window, cadence_s, obs, source, nav, baseline: comparison, candidates };
});

writeFileSync(new URL("comparison.json", import.meta.url), `${JSON.stringify({
  scope: "fixed archived antennas, same two frequency rates and satellite sets in each dual Doppler comparison",
  runtime_wasm_sha256, settings: previous.settings, limits_m_s, order: ["paired_primary", "ionosphere_free"],
  position_solutions_unchanged: true, main_velocity_unchanged_by_paired_option_at_0_15_m_s: true, results,
}, null, 2)}\n`);
