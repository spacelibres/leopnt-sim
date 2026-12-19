import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [holdout, output] = process.argv.slice(2);
assert.ok(holdout && output, "provide the holdout recording directory and the output JSON path");
const archive = "logs/imu/host-receipts-bench-20261216/nav-sol-aba/20261215T172652678282Z";
const maximumSeparation = 20;
const maximumWait = 10;
const executable = "target/debug/starlink-attitude.exe";
const run = (...args) => JSON.parse(execFileSync(executable, args, {
  windowsHide:true, timeout:25_000, maxBuffer:8 * 1024 * 1024,
}));
const read = path => JSON.parse(readFileSync(path, "utf8"));

function trial(directory, name, format) {
  const receiver = join(directory, name + "-COM3.bin");
  const attitude = join(directory, name + "-COM5.bin");
  const args = ["--audit-host-frames", format, receiver, attitude];
  const legacy = run(...args);
  const baseline = run(...args, "--attitude-receipt-policy", maximumSeparation, "0");
  const waiting = run(...args, "--attitude-receipt-policy", maximumSeparation, maximumWait);
  const { host_attitude_readiness:summary, fixes, ...unchanged } = waiting;
  const baselineReadiness = baseline.host_attitude_readiness;
  assert.deepEqual(unchanged, Object.fromEntries(Object.entries(legacy).filter(([key]) => key !== "fixes")));
  assert.deepEqual(fixes.map(({host_attitude_readiness, ...row}) => row), legacy.fixes);
  assert.equal(summary.device_sample_alignment, null);
  assert.equal(summary.position_fusion_input, null);
  assert.equal(baselineReadiness.ready_after_wait, 0);
  assert.equal(baselineReadiness.ready_immediately, summary.ready_immediately);
  assert.deepEqual(baselineReadiness.rolling_200ms.immediate, summary.rolling_200ms.immediate);
  assert.equal(legacy.qualified_receiver_fixes, summary.ready_immediately + summary.ready_after_wait
    + summary.no_attitude_receipt_within_limits + summary.observation_ended_before_wait_limit
    + summary.outside_joint_receipt_interval);
  const recovered = [];
  for (const fix of fixes) {
    const row = fix.host_attitude_readiness;
    if (row.outcome === "ready_after_attitude_receive") {
      assert.ok(BigInt(row.ready_host_tick) > BigInt(fix.evidence_ready_host_tick));
      assert.equal(row.ready_host_tick, row.attitude_frame.host_receipt_tick);
      assert.ok(row.extra_wait_ms_bounds[1] <= maximumWait);
      assert.ok(row.receipt_separation_ms_bounds[1] <= maximumSeparation);
      recovered.push({ receiver_epoch_utc:fix.receiver_epoch_utc,
        gnss_source_byte_end:fix.position_frame.source_byte_end,
        attitude_source_byte_end:row.attitude_frame.source_byte_end, wait_ms_bounds:row.extra_wait_ms_bounds });
    }
  }
  assert.equal(recovered.length, summary.ready_after_wait);
  return {
    format, receiver, attitude,
    receiver_fixes: legacy.qualified_receiver_fixes, attitude_frames: legacy.complete_attitude_frames,
    same_host_capture_clock:legacy.gnss_attitude_receipt_clock, summary,
    latest_added_wait_ms:recovered.length ? Math.max(...recovered.map(row => row.wait_ms_bounds[1])) : null,
    recovered,
  };
}

const navSol = trial(archive, "b", "casic-nav-sol");
assert.equal(navSol.receiver_fixes, 124);
assert.equal(navSol.summary.ready_immediately, 102);
assert.equal(navSol.summary.ready_after_wait, 16);
const restored = read(join(holdout, "session.json")).independent_restore_verified;
assert.equal(restored, true);
const sixAxis = run("--inspect-imu-serial", join(holdout, "holdout-COM5.bin"));
assert.equal(sixAxis.valid_frames, 0);
assert.equal(sixAxis.sensor_acquisition_time, null);
const results = {
  scope:"actual_coordinated_com3_com5_host_receipts", device_alignment:null, fusion_measurements:null,
  archived_arms: { text_first:trial(archive, "a1", "nmea"), nav_sol:navSol, text_repeat:trial(archive, "a2", "nmea") },
  holdout:trial(holdout, "holdout", "casic-nav-sol"),
  holdout_six_axis: { valid_frames:sixAxis.valid_frames, source_sha256:sixAxis.source_sha256,
    status:sixAxis.status, reason:sixAxis.reason, sensor_acquisition_time:sixAxis.sensor_acquisition_time },
  receiver_configuration_restored_and_reopened:restored,
};
writeFileSync(output, JSON.stringify(results, null, 2) + "\n");
