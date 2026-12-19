const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const { gunzipSync } = require("node:zlib");

const [beforePath, afterPath, output] = process.argv.slice(2);
assert(beforePath && afterPath && output);
const selection = process.env.LEOPNT_NAV_SCREEN_FOCUS ?? "";
const focus = selection === "c05-march";
const limit = 1000;
const archive = "logs/gnss-field/storm-2024132";
const work = async wasmPath => {
  const bytes = fs.readFileSync(wasmPath);
  const sha256 = hash(bytes);
  let abi, event;
  const {instance} = await WebAssembly.instantiate(bytes, {receiver:{
    read_iq:() => -1,
    output_line(ptr, length) {
      event = JSON.parse(Buffer.from(abi.memory.buffer, ptr, length).toString("utf8"));
    },
  }});
  abi = instance.exports;
  return {sha256, solve(input) {
    const request = Buffer.from(JSON.stringify({
      operation:"solve_gnss_rinex_observations", input, runtime_wasm_sha256:sha256,
    }));
    const ptr = abi.reserve_request(request.length);
    new Uint8Array(abi.memory.buffer, ptr, request.length).set(request);
    event = null;
    const code = abi.calculate_simulation();
    assert.equal(code, 0, event?.reason);
    const report = event.value;
    event = null;
    return report;
  }};
};
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const json = file => JSON.parse(fs.readFileSync(file, "utf8"));
const ident = path => ({path, sha256:hash(fs.readFileSync(path))});

function dataset(site, day) {
  const referencePath = `${archive}/${site}-2024${day}.json`;
  const record = json(referencePath);
  for (const file of record.inputs) assert.equal(ident(file.path).sha256, file.sha256, file.path);
  return {
    station:record.station,
    day:record.observation_day_gpst,
    input:{
      observation:fs.readFileSync(record.inputs.find(file => file.path.endsWith(".rnx")).path, "utf8"),
      navigation:record.inputs.filter(file => file.path.endsWith("_MN.rnx.gz"))
        .map(file => gunzipSync(fs.readFileSync(file.path)).toString("utf8")),
      static_reference:record.reference,
      minimum_elevation_deg:15, compare_dual_frequency:true,
    },
    input_files:[ident(referencePath), ...record.inputs],
  };
}

function stats(rows) {
  const data = rows.filter(value => value != null).sort((a, b) => a - b);
  return {
    scored:data.length,
    p95_m:data[Math.ceil(data.length * 0.95) - 1] ?? null,
    max_abs_m:data.at(-1) ?? null,
    rmse_m:data.length ? Math.sqrt(data.reduce((sum, value) => sum + value * value, 0) / data.length) : null,
  };
}

function summarize(report) {
  assert.equal(report.epochs.length, focus ? 4 : 2880);
  const dual = report.dual_frequency_comparison;
  return {
    fixes:report.available_epochs,
    primary:report.epochs.map(row => ({
      time:row.original_time,
      error:row.reference_error?.spatial_m ?? null,
      used:new Set(row.ranges.filter(range => range.used).map(range => range.id)),
      flags:row.ranges.flatMap(range => {
        const flag = range.broadcast_orbit_exclusion;
        if (!flag) return [];
        assert(flag.separation_m > flag.limit_m);
        assert(flag.earlier_transmission_gps_s < flag.selected_transmission_gps_s);
        assert(flag.selected_transmission_gps_s <= flag.emission_gps_s);
        assert.equal(range.used, false);
        assert.equal(range.corrected_pseudorange_m, null);
        return [{satellite:range.id, ...flag}];
      }),
    })),
    dual_fixes:dual.ionosphere_free_available_epochs,
    dual:dual.rows.map(row => ({
      gps_seconds:row.gps_seconds,
      gps_picoseconds:row.gps_picoseconds,
      error:row.ionosphere_free_fix.reference_error_3d_m,
      flags:row.pairs.filter(pair => pair.ionosphere_free_reason === "相同轨道参考时刻的两次广播星位超限")
        .map(pair => pair.satellite),
      used:new Set(row.pairs.filter(pair => pair.ionosphere_free_used).map(pair => pair.satellite)),
    })),
  };
}

function compare(before, after, dataset, policy) {
  const input = {...dataset.input, ...policy};
  const earlier = summarize(before.solve(input));
  const screened = summarize(after.solve({...input, same_toe_orbit_limit_m:limit}));
  assert(earlier.primary.every(row => row.flags.length === 0));
  const affected = [];
  for (const [i, row] of screened.primary.entries()) {
    const prior = earlier.primary[i];
    assert.equal(row.time, prior.time);
    for (const flag of row.flags) {
      affected.push({
        observation_time:row.time,
        ...flag,
        used_in_baseline:prior.used.has(flag.satellite),
        position_error_3d_m_before_after:[prior.error, row.error],
      });
    }
  }
  const dualAffected = [];
  assert.equal(earlier.dual.length, screened.dual.length);
  for (const [i, row] of screened.dual.entries()) {
    const prior = earlier.dual[i];
    assert.deepEqual([row.gps_seconds, row.gps_picoseconds], [prior.gps_seconds, prior.gps_picoseconds]);
    for (const satellite of row.flags) {
      assert.equal(row.used.has(satellite), false);
      dualAffected.push({
        gps_seconds:row.gps_seconds, gps_picoseconds:row.gps_picoseconds, satellite,
        used_in_baseline:prior.used.has(satellite),
        position_error_3d_m_before_after:[prior.error, row.error],
      });
    }
  }
  return {
    station:dataset.station, day:dataset.day, inputs:dataset.input_files, settings:policy,
    fixes_before_after:[earlier.fixes, screened.fixes],
    primary_3d_error_before_after:[earlier,screened].map(x => stats(x.primary.map(row => row.error))),
    flagged_primary_ranges:affected,
    dual_fixes_before_after:[earlier.dual_fixes, screened.dual_fixes],
    dual_3d_error_before_after:[earlier,screened].map(x => stats(x.dual.map(row => row.error))),
    flagged_dual_ranges:dualAffected,
  };
}

async function main() {
  fs.mkdirSync(output, {recursive:true});
  const before = await work(beforePath);
  const after = await work(afterPath);
  if (focus) {
    const focused = dataset("jfng", "075");
    const [header, ...epochs] = focused.input.observation.split(/(?=^>)/m);
    const selected = epochs.filter(epoch => /^> 2024 03 15 (16 59|17 00)\b/.test(epoch));
    assert.equal(selected.length, 4);
    focused.input.observation = [header, ...selected].join("");
    const evidence = compare(before, after, focused, {code_residual_limit_m:null});
    evidence.observation_subset_sha256 = hash(focused.input.observation);
    evidence.subset_epochs = selected.map(epoch => epoch.split("\n", 1)[0].trimEnd());
    fs.writeFileSync(path.join(output, "focused-c05.json"), JSON.stringify(evidence, null, 2) + "\n");
    console.log(JSON.stringify(evidence.flagged_primary_ranges));
    return;
  }
  if (selection && selection !== "training") {
    assert.match(selection, /^(brux|delft|jfng)-(075|132)$/);
    const [site, day] = selection.split("-");
    const source = dataset(site, day);
    const rows = [compare(before, after, source, {code_residual_limit_m:null})];
    if (site === "jfng") {
      rows.push(compare(before, after, source, {code_residual_limit_m:20}));
    }
    fs.writeFileSync(path.join(output, `site-${selection}.json`), JSON.stringify({
      baseline_wasm_sha256:before.sha256, candidate_wasm_sha256:after.sha256, comparison:rows,
    }, null, 2) + "\n");
    for (const row of rows) console.log(row.station, row.day, row.settings.code_residual_limit_m,
      row.flagged_primary_ranges.length, row.flagged_dual_ranges.length, row.dual_fixes_before_after,
      row.dual_3d_error_before_after.map(m => m.rmse_m.toFixed(2)));
    return;
  }
  const rows = [];
  if (selection !== "training") {
    for (const day of ["075", "132"]) {
      for (const site of ["brux", "delft", "jfng"]) {
        const source = dataset(site, day);
        rows.push(compare(before, after, source, {code_residual_limit_m:null}));
        if (site === "jfng") rows.push(compare(before, after, source, {code_residual_limit_m:20}));
      }
    }
  }
  const datasetForTraining = dataset("jfng", "075");
  const config = json("logs/gnss-field/dual-weight-holdout-20261215/training-jfng-elevation.json").config;
  const trainingRequest = {...datasetForTraining.input, compare_dual_frequency:false, code_weight_training:config};
  const training = [
    before.solve(trainingRequest).code_weight_training,
    after.solve({...trainingRequest, same_toe_orbit_limit_m:limit}).code_weight_training,
  ];
  assert.equal(training[0].calibration.training_observation_sha256, training[1].calibration.training_observation_sha256);
  fs.writeFileSync(path.join(output, selection === "training" ? "training.json" : "comparison.json"), JSON.stringify({
    baseline_wasm_sha256:before.sha256, candidate_wasm_sha256:after.sha256,
    threshold_m:limit, comparison_time_scale:"GPST",
    scope:"archived_broadcast_products_without_receiver_availability_times",
    settings:{minimum_elevation_deg:15, gps_ionosphere:false, bds_ionosphere:false},
    comparison:rows, training_replay_before_after:training,
  }, null, 2) + "\n");
  for (const row of rows) {
    console.log(row.station, row.day, row.settings.code_residual_limit_m,
      row.flagged_primary_ranges.length, row.flagged_dual_ranges.length,
      row.dual_fixes_before_after, row.dual_3d_error_before_after.map(m => m.rmse_m.toFixed(2)));
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
