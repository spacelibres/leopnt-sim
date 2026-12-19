import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/velocity-2024132/";
const runtime_wasm_sha256 = await receiverModuleSha256();
const checked = ({path, sha256}) => {
  const bytes = readFileSync(path);
  assert.equal(createHash("sha256").update(bytes).digest("hex"), sha256);
  return bytes;
};
const read = path => JSON.parse(readFileSync(path, "utf8"));
const settings = {
  gps_ionosphere:true, bds_ionosphere:true, minimum_elevation_deg:15, fallback_elevation_deg:5,
  code_residual_limit_m:20, tdcp_residual_limit_m:0.15,
};

function metrics(values) {
  const sorted = [...values].sort((a, b) => a - b);
  return { intervals:sorted.length, p95_m_s:sorted[Math.ceil(sorted.length * 0.95) - 1] ?? null,
    max_m_s:sorted.at(-1) ?? null,
    rmse_m_s:sorted.length ? Math.sqrt(sorted.reduce((sum, v) => sum + v ** 2, 0) / sorted.length) : null };
}

function compare(input, baseline, limit) {
  const candidate = calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256, input:{ ...input, tdcp_ephemeris_overlap_limit_m:limit },
  });
  const oldSpeeds = [];
  const newSpeeds = [];
  const sameWindowOld = [];
  const sameWindowNew = [];
  const affected = [];
  let recoveredSolutions = 0;
  let lostSolutions = 0;
  for (const [i, epoch] of candidate.epochs.entries()) {
    const before = baseline.epochs[i];
    assert.deepEqual(epoch.position_ecef_m, before.position_ecef_m);
    assert.deepEqual(epoch.velocity, before.velocity);
    const overlap = epoch.ranges.filter(row => row.tdcp_ephemeris_overlap).map(row => ({
      satellite:row.id, used:row.tdcp_residual_m !== null, ...row.tdcp_ephemeris_overlap,
    }));
    const oldError = before.tdcp.reference_velocity_error_m_s;
    const newError = epoch.tdcp.reference_velocity_error_m_s;
    if (oldError !== null) oldSpeeds.push(oldError);
    if (newError !== null) newSpeeds.push(newError);
    if (!overlap.length || overlap.every(row => row.status !== "accepted")) {
      assert.deepEqual(epoch.tdcp, before.tdcp);
    }
    if (oldError === null && newError !== null) recoveredSolutions++;
    if (oldError !== null && newError === null) lostSolutions++;
    if (overlap.length) {
      if (oldError !== null && newError !== null) {
        sameWindowOld.push(oldError);
        sameWindowNew.push(newError);
      }
      affected.push({time:epoch.original_time, before_error_m_s:oldError, after_error_m_s:newError, overlap});
      for (const row of overlap) {
        if (row.used) {
          assert.equal(row.status, "accepted");
          assert.ok(row.combined_difference_m <= limit);
        }
      }
    }
  }
  const summary = candidate.tdcp.ephemeris_overlap;
  assert.equal(summary.checked_pairs, affected.reduce((sum, row) => sum + row.overlap.length, 0));
  assert.equal(summary.used_pairs, affected.reduce((sum, row) => sum + row.overlap.filter(item => item.used).length, 0));
  return {
    limit, summary, recoveredSolutions, lostSolutions, affected,
    whole_before:metrics(oldSpeeds), whole_after:metrics(newSpeeds),
    affected_paired_before:metrics(sameWindowOld), affected_paired_after:metrics(sameWindowNew),
  };
}

const results = [];
for (const station of ["brux", "delft", "jfng"]) {
  const sourcePath = "logs/gnss-field/storm-2024132/" + station + "-2024132.json";
  const source = read(sourcePath);
  for (const item of source.inputs) checked(item);
  const navigation = source.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  for (const window of read(archive + station + "-1hz-inputs.json").windows) {
    checked(window.source_member);
    const input = {
      ...settings, static_reference:source.reference, observation_archive_name:basename(window.source_member.path),
      observation:checked(window.observation).toString("utf8"),
      navigation:navigation.map(row => gunzipSync(checked(row)).toString("utf8")),
    };
    const baseline = calculateSimulationCore("solve_gnss_rinex_observations", {
      runtime_wasm_sha256, input,
    });
    assert.equal(baseline.tdcp.ephemeris_overlap, undefined);
    const comparison = compare(input, baseline, 5);
    const stricter = window.name === "0000" ? compare(input, baseline, 0.5) : null;
    if (stricter) assert.ok(stricter.summary.used_pairs <= comparison.summary.used_pairs);
    results.push({station, window:window.name, sourcePath, navigation, observation:window.observation,
      original:window.source_member, comparison, stricter});
    console.log(station, window.name, comparison.summary, comparison.recoveredSolutions,
      comparison.lostSolutions, comparison.affected_paired_before, comparison.affected_paired_after);
  }
}
assert.ok(results.some(row => row.comparison.summary.used_pairs > 0));
assert.ok(results.some(row => (row.stricter?.summary.outcomes.orbit_and_clock_difference_above_limit ?? 0) > 0));
writeFileSync(new URL("comparison.json", import.meta.url), JSON.stringify({
  scope:"surveyed_fixed_stations_1hz_broadcast_transition_diagnostic", runtime_wasm_sha256, settings,
  primary_position_and_doppler_unchanged:true, results,
}, null, 2) + "\n");
