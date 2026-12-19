const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const fs = require("node:fs");

const [beforePath, afterPath, output] = process.argv.slice(2);
assert(beforePath && afterPath && output, "Expected baseline WASM, candidate WASM and audit JSON");
const regularPath = "logs/gnss-5hz/fusion-paced-replay-20261215/regular.manifest.json";
const reinitPath = "logs/gnss-5hz/fusion-imu-reinitialization-20261215/gap-with-restart.manifest.json";
const digest = bytes => crypto.createHash("sha256").update(bytes).digest("hex");
const readJson = path => JSON.parse(fs.readFileSync(path, "utf8"));
const source = readJson(regularPath);
const reinitializations = readJson(reinitPath).inertial_replay.reinitializations;
const origin = BigInt(source.satellite_replay.schedule.first_epoch_gps.gps_ns);
const originUtcMs = Date.parse(source.inertial_replay.initial.utc);
const tickOffset = 1000n;

function tick(utc) {
  return String(BigInt(Date.parse(utc) - originUtcMs) * 1000n + tickOffset);
}

function manifest(lostPps, restart) {
  const input = structuredClone(source);
  const edges = Array.from({length: 61}, (_, second) => ({
    tick: String(BigInt(second) * 1000000n + tickOffset),
    gps_ns: String(origin + BigInt(second) * 1000000000n),
  }));
  if (lostPps) edges.splice(20, 1);
  input.raw_imu.samples = input.raw_imu.samples.map(({utc, available_utc, ...sample}) => ({
    ...sample,
    acquisition_tick: tick(utc),
    available_tick: tick(available_utc),
  }));
  input.raw_imu.clock_transfer = {
    clock_id: "synthetic 1 MHz sensor clock",
    latch_scope: "hardware_common_edge",
    pps_evidence_source: "synthetic PPS pairs on the existing diagnostic timeline",
    interpolation_bound_source: "fixture-declared interpolation budget",
    nominal_tick_rate_hz: 1000000,
    rate_limit_ppm: 10,
    holdout_limit_ns: 3000,
    edge_uncertainty_ns: 50000,
    interpolation_error_bound_ns: 250000,
    diagnostic: true,
    edges,
  };
  if (restart) input.inertial_replay.reinitializations = reinitializations;
  return JSON.stringify(input);
}

async function engine(file) {
  const wasm = fs.readFileSync(file);
  const decoder = new TextDecoder();
  let api, result;
  const {instance} = await WebAssembly.instantiate(wasm, {receiver: {
    read_iq: () => -1,
    output_line(pointer, length) {
      result = JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer, pointer, length)));
    },
  }});
  api = instance.exports;
  return {
    sha256: digest(wasm),
    replay(manifest_json) {
      const request = new TextEncoder().encode(JSON.stringify({operation: "satellite_position_replay", manifest_json}));
      const pointer = api.reserve_request(request.length);
      new Uint8Array(api.memory.buffer, pointer, request.length).set(request);
      result = undefined;
      assert.equal(api.calculate_simulation(), 0, result?.reason);
      return result.value;
    },
  };
}

function inspect(report) {
  const clock = report.imu_clock_transfer;
  const comparison = report.inertial_comparison;
  assert.equal(comparison.hardware_publication, null);
  const periods = comparison.rows.filter(row => row.inertial?.status === "available").map(row => row.period);
  assert.equal(periods.length, comparison.overview.inertial_aided.admitted_fixes);
  let longest = 0;
  let previous = -1;
  for (const period of [...periods, comparison.rows.length]) {
    longest = Math.max(longest, period - previous - 1);
    previous = period;
  }
  return {
    clock_status: clock.status,
    clock_reason: clock.reason,
    clock_bound_ns: clock.transfer_bound_ns,
    supported_segments: clock.supported_segments ?? (clock.status === "available" ? 1 : 0),
    segments: clock.segments ?? null,
    mapped_sensor_samples: clock.mapped_acquisition_count ?? 0,
    unmapped_acquisitions: clock.acquisition_ticks_outside_bracket ?? null,
    unmapped_availability: clock.availability_ticks_outside_bracket ?? null,
    planned_windows: comparison.rows.length,
    admitted_windows: periods.length,
    first_admitted_after_gap_window: periods.find(period => period >= 105) ?? null,
    longest_without_admitted_endpoint_s: longest * source.satellite_replay.schedule.period_ns / 1e9,
    periods,
  };
}

(async () => {
  const models = await Promise.all([engine(beforePath), engine(afterPath)]);
  const arms = [
    {name:"full_pps_control", lostPps:false, restart:false},
    {name:"lost_one_pps_edge", lostPps:true, restart:false},
    {name:"lost_one_pps_edge_with_independent_restart", lostPps:true, restart:true},
  ].map(scenario => {
    const text = manifest(scenario.lostPps, scenario.restart);
    const [before, after] = models.map(model => inspect(model.replay(text)));
    return {...scenario, input_sha256:digest(text), before, after};
  });
  assert.deepEqual(arms[0].after, arms[0].before);
  assert.equal(arms[0].before.admitted_windows, 300);
  for (const arm of arms.slice(1)) {
    assert.equal(arm.before.admitted_windows, 0);
    assert.equal(arm.before.clock_reason, "pps_edges_not_consecutive_and_monotonic");
    assert.equal(arm.after.supported_segments, 2);
    assert(arm.after.periods.every(period => period < 95 || period >= 105));
  }
  assert(arms[1].after.admitted_windows > 0);
  assert.equal(arms[1].after.first_admitted_after_gap_window, null);
  assert.equal(arms[2].after.first_admitted_after_gap_window, 105);
  assert(arms[2].after.admitted_windows > arms[1].after.admitted_windows);
  fs.writeFileSync(output, JSON.stringify({
    scope: "synthetic offline GNSS, Ku and 100 Hz IMU diagnostic on a 200 ms comparison schedule",
    lost_pps_edge_elapsed_s: 20,
    independent_reinitialization_elapsed_s: 21,
    hardware_publication: null,
    fixtures: [regularPath, reinitPath].map(path => ({path, sha256:digest(fs.readFileSync(path))})),
    wasm_sha256: {before:models[0].sha256, after:models[1].sha256},
    arms,
  }, null, 2) + "\n");
  for (const {name,before,after} of arms) {
    console.log(name, JSON.stringify({
      baseline_windows:before.admitted_windows,
      candidate_windows:after.admitted_windows,
      candidate_unmapped_acquisitions:after.unmapped_acquisitions,
      candidate_unmapped_availability:after.unmapped_availability,
      candidate_longest_outage_s:after.longest_without_admitted_endpoint_s,
      first_after_gap_window:after.first_admitted_after_gap_window,
    }));
  }
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
