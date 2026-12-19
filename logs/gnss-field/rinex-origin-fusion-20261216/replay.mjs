import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const sourcePath = "logs/gnss-field/storm-2024132/brux-2024132.json";
const modelPath = "logs/gnss-field/code-weight-training-screen-20261215/training-brux-elevation-and-secondary-cn0.json";
const read = path => JSON.parse(readFileSync(path, "utf8"));
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const fileInfo = path => ({ path, sha256: sha(readFileSync(path)) });
const source = read(sourcePath);
for (const input of source.inputs) assert.deepEqual(fileInfo(input.path), input);
const raw = source.inputs.find(input => input.path.endsWith(".rnx"));
const original = readFileSync(raw.path, "utf8");
const [header, ...records] = original.split(/(?=^>)/m);
const settings = {
  minimum_elevation_deg: 15, same_toe_orbit_limit_m: 1000, pre_toe_orbit_limit_m: 1000,
  code_residual_limit_m: 20, compare_dual_frequency: true, apply_dual_code_weights: true,
  gps_ionosphere: true, bds_ionosphere: true, dual_phase_doppler_limit_m: 2,
  dual_carrier_smoothing_window_s: 300,
};
const solve = (indices, verify) => calculateSimulationCore("solve_gnss_rinex_observations", { input: {
  ...settings,
  observation: [header, ...indices.map(index => records[index])].join(""),
  ...(verify ? { original_observation: original } : {}),
  navigation: source.inputs.filter(input => input.path.endsWith("_MN.rnx.gz"))
    .map(input => gunzipSync(readFileSync(input.path)).toString("utf8")),
  code_weight_calibration: read(modelPath).fit.calibration,
  static_reference: source.reference,
} });
const indicesA = [0, 1];
const indicesB = [1, 2, 3];
const clipA = solve(indicesA, true);
const clipB = solve(indicesB, true);
const localB = solve(indicesB, false);
const rows = report => report.dual_frequency_comparison.rows;
const weighted = row => {
  assert.equal(row.ionosphere_free_calibrated_fix.weights_applied, true);
  return row.ionosphere_free_calibrated_fix.position;
};
const choose = report => [weighted(rows(clipA)[1]), rows(report)[1].ionosphere_free_smoothed_fix,
  weighted(rows(report)[2])];
const mapped = choose(clipB);
const local = choose(localB);
const lineage = fix => fix.rinex_observations;
for (const fix of mapped) {
  assert.equal(fix.rank, 3);
  assert.equal(lineage(fix).observation_sha256, raw.sha256);
}
assert.notEqual(lineage(local[1]).observation_sha256, raw.sha256);
const numerics = ({ rinex_observations, ...fix }) => fix;
assert.deepEqual(mapped.map(numerics), local.map(numerics));
const hasEpoch = (spans, index) => spans?.some(([first,last]) => first <= index && index <= last);
const sharedAt1 = Object.entries(lineage(mapped[0]).epochs_by_satellite).filter(([satellite, spans]) =>
  hasEpoch(spans, 1) && hasEpoch(lineage(mapped[1]).epochs_by_satellite[satellite], 1)).map(([id]) => id);
assert(sharedAt1.length > 0, "B's smoothed fix must actually reuse A's raw records");
assert(Object.values(lineage(mapped[2]).epochs_by_satellite).every(spans =>
  spans.length === 1 && spans[0][0] === 3 && spans[0][1] === 3));

// Only the three GNSS fixes and their observation times are real. All other
// inputs configure an isolated diagnostic for the position-aiding gate.
const first = rows(clipA)[0];
assert.equal(first.gps_picoseconds, 0);
const fixRows = [rows(clipA)[1], rows(clipB)[1], rows(clipB)[2]];
const offsets = fixRows.map(row => {
  assert.equal(row.gps_picoseconds, 0);
  return 1000 * (row.gps_seconds - first.gps_seconds);
});
assert.deepEqual(offsets, [30000, 60000, 90000]);
const gps = ms => ({ gps_ns: String(BigInt(first.gps_seconds) * 1000000000n + BigInt(ms) * 1000000n), fraction_ns: 0 });
const utc = ms => new Date(Date.UTC(1980, 0, 6) + first.gps_seconds * 1000 - 18000 + ms).toISOString();
const point = source.reference.arp_ecef_m;
const mark = "diagnostic common point at BRUX antenna reference point";
const clock = "diagnostic common time axis; no measured arrival timestamp";
const imuTimes = Array.from({ length: 901 }, (_, index) => index * 100);
const specificForce = point.map(axis => 9.81 * axis / Math.hypot(...point));
const covariance = (size, variance) => Array.from({ length: size }, (_, i) =>
  Array.from({ length: size }, (_, j) => i === j ? variance : 0));
const track = (name, fixes, uncertainty) => ({ source: name, solutions: fixes, reference_point: mark,
  relative_clock_bound_ms: 0, time_sync_source: clock, uncertainty_source: uncertainty });
const replay = fixes => {
  const gnss = fixes.map((fix, i) => ({
    epoch_gps: gps(offsets[i]), available_gps: gps(offsets[i] + 2), spatial_rank: fix.rank,
    position_ecef_m: fix.position_ecef_m, covariance_ecef_m2: fix.uncertainty.formal_position_covariance_ecef_m2,
    rinex_observations: lineage(fix),
  }));
  const manifest = {
    satellite_replay: {
      schedule: { source: "diagnostic 5 Hz schedule", first_epoch_gps: gps(0),
        period_ns: 200000000, period_count: 451, deadline_after_window_ms: 30 },
      reference_point: mark, coordinate_alignment_source: "diagnostic co-location", max_difference_squared: 25,
      gnss: track("BRUX broadcast RINEX code and carrier", gnss, "RINEX solve formal ECEF covariance"),
      ku: track("synthetic Ku", [{ epoch_gps: gps(offsets[0]), available_gps: gps(offsets[0] + 3),
        spatial_rank: 3, position_ecef_m: point, covariance_ecef_m2: covariance(3, 100),
        observation_ids: ["synthetic Ku control"] }], "synthetic variance"),
      reference: { reference_point: mark, alignment_source: clock, independent_of_solutions: true,
        limits: { max_skew_ms: 0, max_speed_m_s: 0, reference_position_bound_m: 0, relative_clock_bound_ms: 0 } },
      inertial_comparison: { reference_independent_of_inertial_inputs: true },
    },
    raw_imu: { source: "synthetic stationary IMU", sensor_calibration_source: "diagnostic FRD",
      time_sync_source: clock, reference_point: mark, body_frame: "FRD", max_sample_gap_ms: 110,
      relative_clock_bound_ms: 0, samples: imuTimes.map(ms => ({ utc: utc(ms), available_utc: utc(ms + 1),
        gyro_rad_s: [0, 0, 7.292115e-5], specific_force_m_s2: specificForce })) },
    inertial_replay: { initialization_source: "diagnostic initial state", reference_point: mark, max_arc_ms: 90000,
      max_output_latency_ms: 30, initial: { utc: utc(0), available_utc: utc(1), position_ecef_m: point,
        velocity_ecef_m_s: [0, 0, 0], body_to_ecef_wxyz: [1, 0, 0, 0] },
      position_aiding: { max_innovation_squared: 1e7 }, error_state: { source: "synthetic inertial noise",
        gyro_bias_frd_rad_s: [0, 0, 0], accelerometer_bias_frd_m_s2: [0, 0, 0], initial_covariance: covariance(15, 0.2),
        gyro_white_psd_frd_rad2_per_s: [1e-5,1e-5,1e-5], accelerometer_white_psd_frd_m2_per_s3: [0.02,0.02,0.02],
        gyro_bias_walk_psd_frd_rad2_per_s3: [1e-7,1e-7,1e-7], accelerometer_bias_walk_psd_frd_m2_per_s5: [1e-5,1e-5,1e-5] } },
  };
  return calculateSimulationCore("satellite_position_replay", { manifest_json: JSON.stringify(manifest) });
};
const baseline = replay(local);
const candidate = replay(mapped);
for (const result of [baseline, candidate]) assert.equal(result.hardware_publication, null);
const usage = result => result.inertial_comparison.inertial_observation_reuse.gnss;
assert.deepEqual(usage(baseline), { applied_with_ids: 3, applied_without_ids: 0, overlapping_fixes_rejected: 0 });
assert.deepEqual(usage(candidate), { applied_with_ids: 2, applied_without_ids: 0, overlapping_fixes_rejected: 1 });
const evidence = {
  diagnostic: true,
  runtime_wasm_sha256: await receiverModuleSha256(),
  station: source.station, observation_day_gpst: source.observation_day_gpst,
  files: [fileInfo(sourcePath), ...source.inputs, fileInfo(modelPath)], settings, indicesA, indicesB,
  clipA: clipA.rinex_observation_lineage, clipB: clipB.rinex_observation_lineage,
  actual_gps_epochs: fixRows.map(row => [row.gps_seconds, row.gps_picoseconds]),
  shared_satellites_at_original_epoch_1: sharedAt1,
  fixes_unchanged_by_mapping: true,
  baseline: usage(baseline), candidate: usage(candidate),
  diagnostic_inputs: ["IMU", "Ku", "arrival delays", "inertial initialization and covariance", "5 Hz scheduling"],
  hardware_publication: null, field_fused_accuracy: null,
};
const output = process.argv[2] ?? new URL("./comparison.json", import.meta.url);
writeFileSync(output, JSON.stringify(evidence, null, 2) + "\n");
console.log(JSON.stringify({ sharedAt1, baseline: usage(baseline), candidate: usage(candidate) }));
