import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const readJson = path => JSON.parse(readFileSync(path, "utf8"));
const sha256 = value => createHash("sha256").update(value).digest("hex");
function verify({ path, sha256: expected }) {
  const bytes = readFileSync(path);
  assert.equal(sha256(bytes), expected, path);
  return bytes;
}
const runtime = await receiverModuleSha256();
const archive = "logs/gnss-field/velocity-2024132/";
const dayGpsSeconds = (Date.UTC(2024, 4, 11) - Date.UTC(1980, 0, 6)) / 1000;
const diagnosticTiming = {
  pairing_tolerance_picoseconds: 10_000,
  relative_clock_bound_picoseconds: 5_000_000_000,
  relative_clock_bound_source: "synthetic clock allowance for negative-control replay",
  reference_acceleration_bound_m_s2: 1,
  acceleration_bound_source: "synthetic acceleration allowance for negative-control replay",
};
const results = [];

for (const station of ["delft", "brux", "jfng"]) {
  const fixedSource = `logs/gnss-field/storm-2024132/${station}-2024132.json`;
  const fixed = readJson(fixedSource);
  const nav = fixed.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  const navigation = nav.map(file => gunzipSync(verify(file)).toString("utf8"));
  const manifest = readJson(`${archive}${station}-1hz-inputs.json`);
  for (const window of manifest.windows) {
    verify(window.source_member);
    const observation = verify(window.observation).toString("utf8");
    const epochLines = observation.split(/\r?\n/).filter(line => line.startsWith(">"));
    assert.equal(epochLines.length, 900);
    const start = Number(window.name.slice(0, 2)) * 3600 + Number(window.name.slice(2)) * 60;
    const epochs = epochLines.map((line, index) => {
      const [year, month, day, hour, minute, second] = line.slice(1, 29).trim().split(/\s+/).map(Number);
      assert.deepEqual([year, month, day, hour * 3600 + minute * 60 + second], [2024, 5, 11, start + index]);
      return {
        gps_seconds: dayGpsSeconds + start + index,
        gps_picoseconds: 0,
        position_ecef_m: fixed.reference.arp_ecef_m,
        velocity_ecef_m_s: [0, 0, 0],
      };
    });
    const metadata = {
      schema: "leopnt.gnss-velocity-reference/v1",
      source: "diagnostic nominally fixed antenna, archived EPN position",
      coordinate_frame: "WGS84_ECEF",
      reference_point: "rinex_antenna_phase_centre",
      reference_point_alignment_source: fixedSource,
      time_alignment_source: "diagnostic scheduled GPST copied from the observation grid",
      shares_raw_observations: false,
      error_bound: { source: "synthetic budget for negative-control replay", spatial_upper_m_s: 0.01 },
    };
    const run = velocity_reference => calculateSimulationCore("solve_gnss_rinex_observations", {
      runtime_wasm_sha256: runtime,
      input: {
        observation, observation_archive_name: basename(window.observation.path), navigation,
        velocity_reference, gps_ionosphere: true, bds_ionosphere: true, minimum_elevation_deg: 15,
        fallback_elevation_deg: 5, code_residual_limit_m: 20,
        correct_doppler_atmosphere: true, tdcp_residual_limit_m: 0.15,
      },
    });
    const exactReference = JSON.stringify({ metadata, epochs });
    const boundedReference = JSON.stringify({ metadata: { ...metadata, timing_budget: diagnosticTiming }, epochs });
    const exact = run(exactReference);
    const bounded = run(boundedReference);
    const scores = report => report.field_validation.doppler_dynamic_reference;
    const summary = report => {
      const score = scores(report);
      assert.equal(score.status, "insufficient_for_score");
      assert.equal(score.coverage.scored_velocity_epochs, 0);
      assert.equal(score.errors.p95_m_s, null);
      assert.equal(score.applied_timing_budget, undefined);
      assert.equal(score.atmosphere_comparison.paired_epochs, 0);
      return { velocity_fixes: report.velocity_epochs, coverage: score.coverage,
        trajectory_pairing: score.trajectory_pairing ?? null };
    };
    const solutions = report => report.epochs.map(row => [row.position_ecef_m, row.velocity.ecef_m_s, row.tdcp?.average_velocity_ecef_m_s]);
    assert.deepEqual(solutions(exact), solutions(bounded));
    assert.equal(scores(bounded).coverage.observation_epochs_without_reference_clock, station === "delft" ? 0 : 900);
    assert.equal(scores(bounded).coverage.matched_reference_epochs, station === "delft" ? 900 : 0);
    assert.equal(bounded.velocity_epochs > 0, station !== "delft");
    assert.equal(bounded.doppler_atmosphere.applied_velocity_epochs, 0);
    results.push({
      station, window: window.name, source_observation: window.source_member, decoded_observation: window.observation,
      source_navigation: nav, exact_velocity_reference_sha256: sha256(exactReference),
      bounded_velocity_reference_sha256: sha256(boundedReference), exact: summary(exact), bounded: summary(bounded),
      position_doppler_tdcp_solutions_identical: true,
    });
  }
}

writeFileSync(new URL("comparison.json", import.meta.url), `${JSON.stringify({
  diagnostic: true, runtime_wasm_sha256: runtime, diagnostic_timing_budget: diagnosticTiming, results,
}, null, 2)}\n`);
for (const { station, window, exact, bounded } of results) {
  console.log(station, window, exact.coverage.matched_reference_epochs, bounded.coverage.matched_reference_epochs,
    bounded.velocity_fixes, bounded.coverage.scored_velocity_epochs);
}
