const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const { join } = require("node:path");
const { gunzipSync } = require("node:zlib");

const [selection, candidatePath, output, baselinePath] = process.argv.slice(2);
assert(selection && candidatePath && output);
const archived = JSON.parse(fs.readFileSync("logs/gnss-field/same-toe-orbit-screen-20261216/comparison.json"));
const limit = 1000;
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const save = (name, value) => fs.writeFileSync(join(output, name), JSON.stringify(value,null,2)+"\n");

async function load(wasmPath) {
  const bytes = fs.readFileSync(wasmPath);
  const version = sha(bytes);
  let abi, event;
  const {instance} = await WebAssembly.instantiate(bytes, {receiver:{
    read_iq:() => -1,
    output_line(ptr, length) {
      event = JSON.parse(Buffer.from(abi.memory.buffer, ptr, length).toString());
    },
  }});
  abi = instance.exports;
  return {version, run(input) {
    const request = Buffer.from(JSON.stringify({
      operation:"solve_gnss_rinex_observations", runtime_wasm_sha256:version, input,
    }));
    const ptr = abi.reserve_request(request.length);
    new Uint8Array(abi.memory.buffer, ptr, request.length).set(request);
    event = null;
    const status = abi.calculate_simulation();
    assert.equal(status, 0, event?.reason);
    const result = event.value;
    event = null;
    return result;
  }};
}

function source(site, day) {
  const original = JSON.parse(fs.readFileSync(`logs/gnss-field/storm-2024132/${site}-2024${day}.json`));
  for (const file of original.inputs) assert.equal(sha(fs.readFileSync(file.path)), file.sha256);
  const obs = original.inputs.find(file => file.path.endsWith(".rnx"));
  return {original, input: {
    observation:fs.readFileSync(obs.path, "utf8"),
    navigation:original.inputs.filter(file => file.path.endsWith("_MN.rnx.gz"))
      .map(file => gunzipSync(fs.readFileSync(file.path)).toString()),
    static_reference:original.reference,
    same_toe_orbit_limit_m:limit, minimum_elevation_deg:15, compare_dual_frequency:true,
  }};
}

function stats(values) {
  const sorted = values.filter(value => value != null).sort((a,b)=>a-b);
  return {
    scored:sorted.length, p95_m:sorted[Math.ceil(0.95 * sorted.length)-1] ?? null,
    max_abs_m:sorted.at(-1) ?? null,
    rmse_m:sorted.length ? Math.sqrt(sorted.reduce((sum,value) => sum + value * value,0) / sorted.length) : null,
  };
}

function rows(report) {
  return report.epochs.map(row => ({
    time:row.original_time, position_error_3d_m:row.reference_error?.spatial_m ?? null,
    ranges:row.ranges.flatMap(range => {
      const flag = range.broadcast_orbit_exclusion;
      if (!flag?.earlier_toe_gps_s) return [];
      assert(flag.earlier_toe_gps_s <= flag.earlier_transmission_gps_s);
      assert(flag.earlier_transmission_gps_s < flag.selected_transmission_gps_s);
      assert(flag.selected_transmission_gps_s <= flag.emission_gps_s && flag.emission_gps_s < flag.toe_gps_s);
      assert(flag.separation_m > flag.limit_m);
      assert.equal(range.used,false);
      assert.equal(range.corrected_pseudorange_m,null);
      return [{satellite:range.id, ...flag}];
    }),
  }));
}

function summarize(report) {
  const primary = rows(report);
  const dual = report.dual_frequency_comparison;
  return {
    fixes:report.available_epochs,
    primary:stats(primary.map(row => row.position_error_3d_m)),
    primary_exclusions:primary.flatMap(row => row.ranges.map(range => ({time:row.time, ...range}))),
    dual_fixes:dual.ionosphere_free_available_epochs,
    dual:stats(dual.rows.map(row => row.ionosphere_free_fix.reference_error_3d_m)),
    dual_exclusions:dual.rows.flatMap(row => row.pairs
      .filter(pair => pair.ionosphere_free_reason === "新星历参考时刻前的两次广播星位超限")
      .map(pair => ({
        gps_seconds:row.gps_seconds, gps_picoseconds:row.gps_picoseconds, satellite:pair.satellite,
        position_error_3d_m:row.ionosphere_free_fix.reference_error_3d_m,
      }))),
  };
}

async function main() {
  fs.mkdirSync(output,{recursive:true});
  const candidate = await load(candidatePath);
  if (selection === "focus") {
    assert(baselinePath);
    const baseline = await load(baselinePath);
    assert.equal(baseline.version,archived.candidate_wasm_sha256);
    const {original,input} = source("jfng","132");
    const [header,...epochs] = input.observation.split(/(?=^>)/m);
    const selected = epochs.filter(epoch => /^> 2024 05 11 (02 59|03 00|06 59|07 00|22 59|23 00)\b/.test(epoch));
    assert.equal(selected.length,12);
    input.observation = [header,...selected].join("");
    const prior = baseline.run(input);
    const unchanged = candidate.run(input);
    assert.deepEqual(unchanged.epochs,prior.epochs);
    assert.deepEqual(unchanged.dual_frequency_comparison,prior.dual_frequency_comparison);
    const newReport = candidate.run({...input,pre_toe_orbit_limit_m:limit});
    const primary = rows(newReport);
    const handovers = primary.flatMap((row,index) => row.ranges.map(range=>({
      ...range,time:row.time,
      selected_in_baseline:prior.epochs[index].ranges.find(b=>b.id===range.satellite)?.used,
      primary_3d_error_before_after_m:[prior.epochs[index].reference_error?.spatial_m ?? null,row.position_error_3d_m],
      dual_3d_error_before_after_m:[prior,newReport].map(
        result=>result.dual_frequency_comparison.rows[index].ionosphere_free_fix.reference_error_3d_m,
      ),
    })));
    save("focus.json",{
      station:original.station, inputs:original.inputs, subset_observation_sha256:sha(input.observation),
      baseline:baseline.version,candidate:candidate.version, handovers,
    });
    console.log(handovers);
    return;
  }
  const [site,day,guarded] = selection.split("-");
  assert(["brux","delft","jfng"].includes(site) && ["075","132"].includes(day));
  const {original,input} = source(site,day);
  const code_residual_limit_m = guarded === "metric" ? 20 : null;
  const prior = archived.comparison.find(row => row.station===original.station && row.day===original.observation_day_gpst
    && row.settings.code_residual_limit_m===code_residual_limit_m);
  assert(prior);
  assert.deepEqual(prior.inputs.slice(1), original.inputs);
  const candidateReport = candidate.run({...input, code_residual_limit_m, pre_toe_orbit_limit_m:limit});
  assert.equal(candidateReport.epochs.length,2880);
  const screened = summarize(candidateReport);
  const record = {
    station:original.station,day:original.observation_day_gpst,code_residual_limit_m,inputs:prior.inputs,
    same_toe_orbit_limit_m:limit,pre_toe_orbit_limit_m:limit,
    baseline_version:archived.candidate_wasm_sha256,candidate_version:candidate.version,
    prior:{
      fixes:prior.fixes_before_after[1],primary:prior.primary_3d_error_before_after[1],
      dual_fixes:prior.dual_fixes_before_after[1],dual:prior.dual_3d_error_before_after[1],
      same_toe_exclusions:prior.flagged_primary_ranges.length,
    },
    screened,
  };
  save(selection+".json",record);
  console.log(record.station,record.day,code_residual_limit_m,
    screened.primary_exclusions.length,screened.dual_exclusions.length,
    [record.prior.dual_fixes,screened.dual_fixes],
    [record.prior.dual.rmse_m,screened.dual.rmse_m]);
}
main().catch(error=>{console.error(error);process.exitCode=1;});
