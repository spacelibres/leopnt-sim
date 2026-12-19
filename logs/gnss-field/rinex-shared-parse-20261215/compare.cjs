const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const zlib = require("node:zlib");
const { performance } = require("node:perf_hooks");

const [baselinePath, candidatePath, outputPath] = process.argv.slice(2);
assert(baselinePath && candidatePath && outputPath, "Expected baseline WASM, candidate WASM and output JSON");
const sha256 = bytes => crypto.createHash("sha256").update(bytes).digest("hex");
const json = path => JSON.parse(fs.readFileSync(path, "utf8"));
const readVerified = evidence => {
  const bytes = fs.readFileSync(evidence.path);
  assert.equal(sha256(bytes), evidence.sha256, evidence.path);
  return bytes;
};

const storm = "logs/gnss-field/storm-2024132";
const date = json(storm + "/delft-2024132.json");
const weather = json(storm + "/delft-2024132-weather.json");
const daily = date.inputs.find(item => item.path.endsWith(".rnx"));
const products = date.inputs.filter(item => item.path.endsWith("_MN.rnx.gz"));
const highRate = json("logs/gnss-field/velocity-2024132/delft-1hz-inputs.json").windows[0].observation;
const navigation = products.map(item => zlib.gunzipSync(readVerified(item)).toString("utf8"));
const fullDay = readVerified(daily).toString("utf8");
const firstHighRateEpochs = readVerified(highRate).toString("utf8").split(/(?=^> )/m).slice(0, 61).join("");
const shared = {
  navigation,
  static_reference: date.reference,
  troposphere: weather.weather.map(record => record.model_input),
  gps_ionosphere: true,
  bds_ionosphere: true,
  minimum_elevation_deg: 15,
  fallback_elevation_deg: 5,
  code_residual_limit_m: 20,
};
const cases = [
  {name: "full_day_four_arms", obs: fullDay, source: daily, epochs: 2880, compare: true},
  {name: "sixty_observed_1_hz_epochs_four_arms", obs: firstHighRateEpochs, source: highRate, epochs: 60, compare: true},
  {name: "sixty_observed_1_hz_epochs_single_run", obs: firstHighRateEpochs, source: highRate, epochs: 60, compare: false},
];

async function openEngine(file) {
  const bytes = fs.readFileSync(file);
  let api, response;
  const decoder = new TextDecoder();
  const {instance} = await WebAssembly.instantiate(bytes, {receiver: {
    read_iq: () => -1,
    output_line(pointer, length) {
      response = decoder.decode(new Uint8Array(api.memory.buffer, pointer, length));
    },
  }});
  api = instance.exports;
  return {
    sha256: sha256(bytes),
    run(request) {
      const start = performance.now();
      const pointer = api.reserve_request(request.length);
      new Uint8Array(api.memory.buffer, pointer, request.length).set(request);
      response = undefined;
      const status = api.calculate_simulation();
      const engineAndOutputMs = performance.now() - start;
      assert.equal(status, 0, response);
      const result = JSON.parse(response).value;
      return {
        engineAndOutputMs,
        decodedReportMs: performance.now() - start,
        report: result,
        payloadSha256: sha256(response),
      };
    },
  };
}

function compareReports(before, after) {
  if (before.payloadSha256 === after.payloadSha256) return {json_bytes_equal: true, numeric_differences: 0};
  let differences = 0;
  let maxAbsoluteDifference = 0;
  function compare(left, right, path) {
    if (left === right) return;
    if (typeof left === "number" && typeof right === "number") {
      assert(!Number.isInteger(left) || !Number.isInteger(right), "Integer mismatch at " + path);
      const delta = Math.abs(left - right);
      assert(delta <= 2e-7, "Difference exceeds comparison tolerance at " + path + ": " + delta);
      differences++;
      maxAbsoluteDifference = Math.max(maxAbsoluteDifference, delta);
      return;
    }
    if (left === null || right === null || typeof left !== "object" || typeof right !== "object") {
      assert.equal(left, right, path);
    }
    const keys = Object.keys(left);
    assert.deepEqual(keys, Object.keys(right), path);
    for (const key of keys) compare(left[key], right[key], path + "." + key);
  }
  compare(before.report, after.report, "report");
  return {json_bytes_equal: false, numeric_differences: differences, max_absolute_difference: maxAbsoluteDifference};
}

function times(values) {
  const sorted = values.slice().sort((a, b) => a - b);
  return {
    samples_ms: values,
    p50_ms: sorted[Math.ceil(sorted.length * 0.5) - 1],
    p95_ms: sorted[Math.ceil(sorted.length * 0.95) - 1],
  };
}

(async () => {
  const engines = await Promise.all([openEngine(baselinePath), openEngine(candidatePath)]);
  const results = [];
  for (const scenario of cases) {
    const payload = Buffer.from(JSON.stringify({operation: "solve_gnss_rinex_observations", input: {
      ...shared,
      observation: scenario.obs,
      compare_atmosphere: scenario.compare,
    }}));
    // Warm each engine, and establish a fixed output digest before timing.
    const reference = engines.map(engine => engine.run(payload));
    for (const output of reference) {
      assert.equal(output.report.epochs.length, scenario.epochs);
      assert.equal(output.report.atmosphere_comparison?.runs.length ?? 0, scenario.compare ? 4 : 0);
    }
    const equivalence = compareReports(...reference);
    const measurements = engines.map(() => ({engineAndOutputMs: [], decodedReportMs: []}));
    for (let pair = 0; pair < 5; pair++) {
      for (const index of (pair % 2 ? [1, 0] : [0, 1])) {
        const output = engines[index].run(payload);
        assert.equal(output.payloadSha256, reference[index].payloadSha256, "unstable results in " + scenario.name);
        for (const key of Object.keys(measurements[index])) measurements[index][key].push(output[key]);
      }
    }
    const [before, after] = measurements.map(set => ({
      engine_and_output: times(set.engineAndOutputMs),
      decoded_report: times(set.decodedReportMs),
    }));
    const result = {
      scenario: scenario.name,
      compare_atmosphere: scenario.compare,
      observations: scenario.source,
      observation_text_sha256: sha256(scenario.obs),
      epochs: scenario.epochs,
      position_fixes: reference[1].report.available_epochs,
      spatial_p95_m: reference[1].report.reference_p95_3d_m,
      outputs: {
        baseline_sha256: reference[0].payloadSha256,
        candidate_sha256: reference[1].payloadSha256,
        ...equivalence,
      },
      before,
      after,
    };
    results.push(result);
    console.log(scenario.name, JSON.stringify({
      position_fixes: result.position_fixes, equivalence,
      before_median_ms: before.decoded_report.p50_ms, after_median_ms: after.decoded_report.p50_ms,
      before_p95_ms: before.decoded_report.p95_ms, after_p95_ms: after.decoded_report.p95_ms,
    }));
  }
  const output = {
    scope: "host batch replay of recorded stationary observations using the production WASM solver",
    clock: "Node performance.now monotonic milliseconds",
    hardware_publication_timing: null,
    machine: {cpu: os.cpus()[0]?.model, os: os.platform(), node: process.version},
    wasm_sha256: {before: engines[0].sha256, after: engines[1].sha256},
    navigation: products,
    weather_sha256: sha256(fs.readFileSync(storm + "/delft-2024132-weather.json")),
    replications: 5,
    order: "one warm-up per engine, alternating baseline/candidate order in measured pairs",
    results,
  };
  fs.writeFileSync(outputPath, JSON.stringify(output, null, 2) + "\n");
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
