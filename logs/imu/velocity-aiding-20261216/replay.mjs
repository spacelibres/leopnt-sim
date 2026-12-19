import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const out = "target/velocity-aiding-20261216";
mkdirSync(out, { recursive:true });
const utc = ms => new Date(Date.UTC(2026, 11, 5, 8, 0, 0, ms)).toISOString();
const origin = [6378137, 0, 0];
const covariance = (size, diagonal) => Array.from({length:size}, (_, i) =>
  Array.from({length:size}, (_, j) => i === j ? diagonal(i) : 0));
const time = (observation, receipt) => ({utc:utc(observation), available_utc:utc(receipt)});
const track = (source, solutions) => ({source, time_sync_source:"synthetic shared clock",
  uncertainty_source:"synthetic covariance", reference_point:"IMU", relative_clock_bound_ms:0.1, solutions});
const position = (ms, id) => ({...time(ms, ms + 2), observation_ids:[id], spatial_rank:3,
  position_ecef_m:origin, covariance_ecef_m2:covariance(3, () => 1)});
const velocity = (ms, receipt, id, variance) => ({...time(ms, receipt), observation_ids:[id],
  spatial_rank:3, velocity_ecef_m_s:[0,0,0],
  calibrated_covariance_ecef_m2_s2:variance == null ? null : covariance(3, () => variance)});
const velocityTrack = (source, solutions) => ({...track(source, solutions),
  coordinate_frame:"WGS84_ECEF", measurement_kind:"instantaneous_doppler",
  independence_source:"synthetic innovations with documented shared IDs",});
const epochs = [0, 100, 200, 300, 400, 500, 600];
const manifest = {
  raw_imu:{source:"synthetic IMU", sensor_calibration_source:"synthetic FRD calibration", body_frame:"FRD",
    reference_point:"IMU", time_sync_source:"synthetic shared clock", relative_clock_bound_ms:0.1,
    max_sample_gap_ms:105, samples:epochs.map(ms => ({...time(ms, ms+1),
      gyro_rad_s:[0,0,7.2921151467e-5], specific_force_m_s2:[9.78,0,0]}))},
  independent_position:{source:"synthetic fixed reference", reference_point:"IMU",
    samples:epochs.map(ms => ({utc:utc(ms), position_ecef_m:origin}))},
  inertial_replay:{initialization_source:"synthetic independent initialization", reference_point:"IMU",
    max_arc_ms:600, max_output_latency_ms:20, initial:{...time(0,1), position_ecef_m:origin,
      velocity_ecef_m_s:[0,2,0], body_to_ecef_wxyz:[1,0,0,0], independent_of_velocity_observations:true},
    error_state:{source:"synthetic process and initialization covariance",
      initial_covariance:covariance(15, i => i < 6 ? 1 : 0.01),
      gyro_bias_frd_rad_s:[0,0,0], accelerometer_bias_frd_m_s2:[0,0,0],
      gyro_white_psd_frd_rad2_per_s:[1e-5,1e-5,1e-5], accelerometer_white_psd_frd_m2_per_s3:[0.01,0.01,0.01],
      gyro_bias_walk_psd_frd_rad2_per_s3:[1e-7,1e-7,1e-7], accelerometer_bias_walk_psd_frd_m2_per_s5:[1e-4,1e-4,1e-4]},
    position_aiding:{max_innovation_squared:25, allow_asynchronous_updates:true,
      velocity_aiding:{max_innovation_squared:16,
        gnss:velocityTrack("synthetic GNSS Doppler", [
          velocity(100,102,"gnss-raw-1",0.01), velocity(300,302,"gnss-missing-covariance",null),
          velocity(390,415,"gnss-after-shared-cutoff",0.01)]),
        ku:velocityTrack("synthetic Ku Doppler", [velocity(150,206,"ku-raw-1",0.01)])}}},
  satellite_replay:{schedule:{source:"synthetic 200 ms window plan", first_utc:utc(0),
    period_ns:200_000_000, period_count:3, deadline_after_window_ms:10},
    reference_point:"IMU", coordinate_alignment_source:"synthetic WGS84 ECEF",
    gnss:track("synthetic GNSS code", [position(200,"gnss-raw-1"), position(400,"gnss-position-2")]),
    ku:track("synthetic Ku position", [position(400,"ku-position-1")]), max_difference_squared:16,
    inertial_comparison:{reference_independent_of_inertial_inputs:true, segments:[]}},
};
const trackReport = report => report.inertial_comparison.inertial_velocity_aiding;
function run(label, input) {
  const json = JSON.stringify(input);
  const path = out + "/" + label + ".manifest.json";
  writeFileSync(path, json);
  const reference = JSON.parse(execFileSync("target/debug/starlink-simulate.exe",
    ["gnss-ku","reference",path], {timeout:30_000, windowsHide:true, maxBuffer:8*1024*1024}));
  const wasm = calculateSimulationCore("satellite_position_replay", {manifest_json:json});
  const audit = trackReport(reference.satellite_replay);
  assert.deepEqual(audit && {...audit, branches:{imu_gnss_ku:audit.branches.imu_gnss_ku}}, trackReport(wasm));
  const endpoints = report => report.inertial_comparison.rows.filter(row => row.inertial)
    .map(({period, inertial}) => ({period, ...inertial}));
  const fromCli = endpoints(reference.satellite_replay);
  const fromWasm = endpoints(wasm);
  assert(fromCli.length > 0);
  assert.equal(fromCli.length, fromWasm.length);
  for (const [i, endpoint] of fromCli.entries()) {
    const web = fromWasm[i];
    assert.equal(endpoint.period, web.period);
    assert.deepEqual(endpoint.estimate_epoch, web.estimate_epoch);
    assert.deepEqual(endpoint.inputs_ready_epoch, web.inputs_ready_epoch);
    assert.deepEqual(endpoint.last_applied_satellite_epochs, web.last_applied_satellite_epochs);
    assert(endpoint.position_ecef_m.every((coordinate, axis) =>
      Math.abs(coordinate - web.position_ecef_m[axis]) < 1e-8));
  }
  return {reference, wasm, matchedEndpoints:fromCli.length,
    sha256:createHash("sha256").update(json).digest("hex")};
}

const aided = run("aided", manifest);
const joint = trackReport(aided.wasm).branches.imu_gnss_ku;
assert.deepEqual(joint, {gnss:{applied:1,rejections:{
  calibrated_velocity_covariance_unavailable_or_invalid:1, solution_arrived_after_deadline:1}},
  ku:{applied:1,rejections:{}}});
const control = structuredClone(manifest);
delete control.inertial_replay.position_aiding.velocity_aiding;
const baseline = run("control", control);
const endpoint = ({reference}) => reference.inertial_replay.rows[1].position_aiding.imu_gnss_ku;
assert.equal(endpoint(aided).source_gate_reasons.gnss, "fix_reuses_applied_observations");
const errors = result => ({position_y_abs_m:Math.abs(endpoint(result).displacement_ecef_m[1]),
  velocity_y_abs_m_s:Math.abs(endpoint(result).velocity_ecef_m_s[1])});
const before = errors(baseline);
const after = errors(aided);
assert(after.position_y_abs_m < before.position_y_abs_m / 4);
assert(after.velocity_y_abs_m_s < before.velocity_y_abs_m_s / 4);
const paced = JSON.parse(execFileSync("target/debug/starlink-simulate.exe", [
  "gnss-ku","fusion-timing",out + "/aided.manifest.json",
], {timeout:30_000, windowsHide:true, maxBuffer:8*1024*1024}));
const first = paced.delivery_trace_input.rows.find(row => row.period === 1);
assert(first, "the two velocity observations support the first joint endpoint");
assert.equal(first.solver.payload_json, first.consumer.payload_json);
const payload = JSON.parse(first.solver.payload_json);
const endpointNs = BigInt(payload.estimate_epoch.gps_ns);
const ageMs = source => Number(endpointNs - BigInt(payload.last_applied_satellite_epochs[source].gps_ns)) / 1e6;
assert.equal(ageMs("gnss"), 100);
assert.equal(ageMs("ku"), 50);
const completionAfterEndpointMs = Number(BigInt(first.solver.epoch.gps_ns) - endpointNs) / 1e6;
// Receipt is 6 ms after the endpoint, with a 0.1 ms declared relative clock bound.
assert(completionAfterEndpointMs >= 6.1);
const result = {diagnostic:true, provenance:"derived",
  experiment:"synthetic fixed IMU with deliberately biased initial ECEF velocity",
  endpoint_elapsed_ms:200, control:before, aided:after,
  joint_velocity_aiding:joint, native_and_wasm_velocity_aiding_match:true,
  native_and_wasm_matched_position_endpoints:{control:baseline.matchedEndpoints,aided:aided.matchedEndpoints},
  paced_diagnostic:{latest_gnss_observation_age_ms:ageMs("gnss"), latest_ku_observation_age_ms:ageMs("ku"),
    estimate_to_solver_completion_ms:completionAfterEndpointMs, estimate_to_solver_completion_provenance:"measured",
    ku_receipt_bound_after_endpoint_ms:6.1, solver_and_consumer_payload_match:true},
  aided_manifest_sha256:aided.sha256, control_manifest_sha256:baseline.sha256,
  wasm_sha256:await receiverModuleSha256(),
  field_measurements:"unavailable", field_reason:"synchronized calibrated raw IMU and independent moving velocity are missing"};
writeFileSync(out + "/comparison.json", JSON.stringify(result, null, 2) + "\n");
console.log(JSON.stringify(result));
