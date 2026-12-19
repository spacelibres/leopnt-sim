import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const existing = "logs/imu/imu-capture-segments-20261216/fixture/";
const out = "target/imu-capture-segments-20261216/";
const attitude = "target/debug/starlink-attitude.exe";
const before = out + "before-starlink-attitude.exe";
const simulator = "target/debug/starlink-simulate.exe";
mkdirSync(out, { recursive:true });
const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
const evidence = path => ({ path, sha256: sha256(readFileSync(path)) });
const read = path => JSON.parse(readFileSync(path, "utf8"));
const write = (path, value) => writeFileSync(path, JSON.stringify(value, null, 2) + "\n");
const cli = (program, ...args) => JSON.parse(execFileSync(program, args, {
  windowsHide: true, timeout: 30_000, maxBuffer: 16 * 1024 * 1024,
}));

const calibration = existing + "calibration.json";
const originalCapture = existing + "replay.bin";
const originalTiming = existing + "timing.json";
const prepare = (tool, plan, capture) => cli(tool, "--prepare-imu-replay", plan, calibration, capture);
const continuous = prepare(attitude, originalTiming, originalCapture);
assert.equal(continuous.imu_preparation.status, "available");
assert.equal(continuous.imu_preparation.capture_continuity, undefined);
assert.equal(continuous.imu_preparation.replay_input_check.supported_intervals, 2);
const compareWithPreviousTool = existsSync(before);
if (compareWithPreviousTool) assert.deepEqual(continuous, prepare(before, originalTiming, originalCapture));

function writeBlockCrc(block) {
  let crc = 0xffff;
  for (const byte of block.subarray(0, -2)) {
    crc ^= byte << 8;
    for (let bit = 0; bit < 8; bit++) {
      crc = ((crc << 1) ^ (crc & 0x8000 ? 0x1021 : 0)) & 0xffff;
    }
  }
  block.writeUInt16LE(crc, block.length - 2);
}

// Start from a copy of the archived synthetic capture and use another in-range
// temperature at offset 116 to isolate FIFO continuity from temperature gating.
const prefix = readFileSync(originalCapture);
assert.equal(prefix.readInt16BE(122), 1300);
prefix.copy(prefix, 122, 108, 110);
writeBlockCrc(prefix.subarray(66, 132));

// Append two diagnostic samples after the archived overflow in a new FIFO block.
const trailer = Buffer.from(prefix.subarray(0, 66));
assert.equal(trailer[4], 2);
assert.equal(trailer[5], 2);
trailer.writeUInt32LE(4, 12);
trailer.writeBigUInt64LE(180000n, 16);
trailer.writeBigUInt64LE(180040n, 24);
writeBlockCrc(trailer);
const bytes = Buffer.concat([prefix, trailer]);
const capture = out + "diagnostic-overflow.bin";
writeFileSync(capture, bytes);
const records = [
  {event:"start", schema:"leopnt.serial-receipts/v1", port:"diagnostic_fifo_replay", baud:115200,
    requested_duration_s:2, timing_scope:"host_read_completion", host_start_unix_ns:"1700000009000000000"},
  {event:"read", byte_offset:"0", length:prefix.length, host_elapsed_ns:"70000000"},
  {event:"read", byte_offset:String(prefix.length), length:trailer.length, host_elapsed_ns:"80000000"},
  {event:"end", status:"completed", bytes:bytes.length, read_batches:2, host_elapsed_ns:"2000000000",
    source_sha256:sha256(bytes)},
];
writeFileSync(capture + ".receipts.jsonl", records.map(row => JSON.stringify(row)).join("\n") + "\n");
const decoded = cli(attitude, "--inspect-imu-serial", capture);
const offsets = decoded.fifo.blocks.flatMap(block => block.samples.map(row => row.source_byte_offset));
assert.deepEqual(offsets, [36, 50, 102, 116, 206, 258, 272]);
assert.equal(decoded.fifo.overflow_blocks, 1);
assert.equal(decoded.fifo.continuous_received_segments, 2);

const timing = read(originalTiming);
timing.capture_sha256 = sha256(bytes);
timing.timestamps.push(
  { source_byte_offset:206, acquisition_tick:"41000", available_tick:"42000" },
  { source_byte_offset:258, acquisition_tick:"51000", available_tick:"52000" },
  { source_byte_offset:272, acquisition_tick:"61000", available_tick:"62000" },
);
const manifest = timing.reference_manifest;
manifest.query_utc = "2024-02-04T00:01:22.035Z";
const prior = read("logs/gnss-5hz/fusion-imu-reinitialization-20261215/gap-with-restart.manifest.json").inertial_replay;
manifest.inertial_replay.error_state = prior.error_state;
const init = {
  initialization_source:"diagnostic independent initial state after FIFO overflow",
  relative_clock_bound_ms:0.02, error_state:prior.error_state,
  initial:{...manifest.inertial_replay.initial, utc:"2024-02-04T00:01:22.040Z", available_utc:"2024-02-04T00:01:22.041Z"},
};
manifest.inertial_replay.position_aiding = {max_innovation_squared:25};
manifest.satellite_replay.ku = {...manifest.satellite_replay.gnss, source:"diagnostic Ku branch"};
manifest.satellite_replay.inertial_comparison = {reference_independent_of_inertial_inputs:true};

function run(name, plan) {
  const path = out + name + ".timing.json";
  write(path, plan);
  const prepared = prepare(attitude, path, capture);
  const manifestPath = out + name + ".manifest.json";
  write(manifestPath, prepared);
  const native = cli(simulator, "gnss-ku", "reference", manifestPath);
  return {path, prepared, manifestPath, native};
}

const plain = run("no-recovery", timing);
const previousRejection = compareWithPreviousTool
  ? prepare(before, plain.path, capture).imu_preparation.reason
  : null;
if (compareWithPreviousTool) assert.equal(previousRejection, "imu_replay_timestamp_frames_not_contiguous");
assert.equal(plain.prepared.imu_preparation.replay_input_check.supported_intervals, 5);
assert.equal(plain.prepared.imu_preparation.replay_input_check.capture_segment_boundaries, 1);
assert.deepEqual(plain.prepared.raw_imu.samples.map(sample => sample.capture_segment), [0,0,0,0,1,1,1]);
assert.equal(plain.native.raw_imu.reason, "imu_capture_segment_discontinuity");
assert.equal(plain.native.inertial_replay.rows.find(row => row.source_byte_offset === 206).reason, "imu_capture_segment_discontinuity");
assert.equal(plain.native.inertial_replay.available_endpoints, 3);

const restart = structuredClone(timing);
restart.reference_manifest.inertial_replay.reinitializations = [init];
const resumed = run("independent-recovery", restart);
assert.equal(resumed.native.inertial_replay.available_endpoints, 5);
assert.equal(resumed.native.inertial_replay.rows.find(row => row.source_byte_offset === 206).status, "unavailable");
assert.equal(resumed.native.inertial_replay.rows.find(row => row.source_byte_offset === 258).status, "available");
assert.equal(resumed.native.inertial_replay.reinitializations.length, 1);
const web = calculateSimulationCore("satellite_position_replay", {manifest_json:readFileSync(resumed.manifestPath, "utf8")});
assert.deepEqual(web.imu_preparation.capture_continuity, resumed.prepared.imu_preparation.capture_continuity);

const omitted = structuredClone(timing);
omitted.timestamps.splice(1, 1);
const skipped = run("omitted-timestamp", omitted);
const continuity = skipped.prepared.imu_preparation.capture_continuity;
assert.equal(continuity.segments, 3);
assert.equal(continuity.breaks[0].capture_segment_break, false);
assert.equal(continuity.breaks[0].decoded_samples_without_timestamp_between, 1);
assert.equal(skipped.prepared.imu_preparation.replay_input_check.supported_intervals, 3);

const duplicate = structuredClone(timing);
duplicate.timestamps[1].source_byte_offset = duplicate.timestamps[0].source_byte_offset;
const duplicatePath = out + "duplicate.timing.json";
write(duplicatePath, duplicate);
const rejected = prepare(attitude, duplicatePath, capture);
assert.equal(rejected.raw_imu, undefined);
assert.equal(rejected.imu_preparation.reason, "imu_replay_timestamp_frames_not_in_capture_order");

const summary = item => ({
  audit: item.prepared.imu_preparation,
  query_imu: item.native.raw_imu,
  valid_endpoints: item.native.inertial_replay.available_endpoints,
  rows: item.native.inertial_replay.rows.map(({source_byte_offset, status, reason}) => ({source_byte_offset, status, reason})),
  manifest: evidence(item.manifestPath),
});
write(out + "comparison.json", {
  diagnostic:true, recorded_hardware_imu:null, source_capture:evidence(originalCapture),
  overflow_fixture:evidence(capture), calibration:evidence(calibration),
  previous_tool:compareWithPreviousTool ? evidence(before) : null,
  production_wasm_sha256:await receiverModuleSha256(),
  unchanged_continuous_input:compareWithPreviousTool ? true : null,
  previous_overflow_rejection:previousRejection,
  no_recovery:summary(plain), independent_recovery:summary(resumed), omitted_timestamp:summary(skipped),
  duplicate_offset_rejected:rejected.imu_preparation.reason,
});
console.log({withoutRecovery:plain.native.inertial_replay.available_endpoints,
  withRecovery:resumed.native.inertial_replay.available_endpoints,
  omittedTimestampSupportedIntervals:skipped.prepared.imu_preparation.replay_input_check.supported_intervals});
