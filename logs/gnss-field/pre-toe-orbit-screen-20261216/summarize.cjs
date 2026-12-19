const assert = require("node:assert/strict");
const fs = require("node:fs");
const { join } = require("node:path");

const [data, output] = process.argv.slice(2);
const read = name => JSON.parse(fs.readFileSync(join(data,name+".json"),"utf8"));
const names = ["brux-075","delft-075","jfng-075","brux-132","delft-132","jfng-132","jfng-132-metric"];
const trials = names.map(read);
const focus = read("focus");
const archive = JSON.parse(fs.readFileSync("logs/gnss-field/same-toe-orbit-screen-20261216/comparison.json"));
for (const result of trials) {
  assert.equal(result.baseline_version,focus.baseline);
  assert.equal(result.candidate_version,focus.candidate);
  assert.equal(result.same_toe_orbit_limit_m,1000);
  assert.equal(result.pre_toe_orbit_limit_m,1000);
  assert.equal(result.screened.primary.scored,result.screened.fixes);
  assert.equal(result.screened.dual.scored,result.screened.dual_fixes);
  assert(result.screened.primary_exclusions.every(row=>row.earlier_toe_gps_s <= row.emission_gps_s));
}
assert.equal(focus.baseline,archive.candidate_wasm_sha256);
assert.deepEqual(focus.handovers.map(row=>row.satellite),["C05","C05"]);
const jw = trials.find(row=>row.station==="JFNG00CHN" && row.day==="2024-05-11" && row.code_residual_limit_m===null);
for (const row of focus.handovers) {
  const match = jw.screened.primary_exclusions.find(f=>row.time===f.time && row.satellite===f.satellite);
  assert(match);
  assert.equal(match.separation_m,row.separation_m);
}
const metric = record => [record.prior.dual,record.screened.dual].map(
  row=>[row.p95_m,row.rmse_m,row.max_abs_m],
);
const report = {
  baseline_wasm_sha256:focus.baseline, updated_wasm_sha256:focus.candidate,
  existing_gate_for_both_m:1000, candidate_pre_toe_gate_m:1000,
  comparisons:trials.map(row=>({
    station:row.station,day:row.day,code_residual_limit_m:row.code_residual_limit_m,
    primary_fixes:[row.prior.fixes,row.screened.fixes],
    dual_fixes:[row.prior.dual_fixes,row.screened.dual_fixes],
    new_gate_primary_exclusions:row.screened.primary_exclusions.length,
    new_gate_dual_exclusions:row.screened.dual_exclusions.length,
    metrics_order:["p95_m","rmse_m","maximum_m"],
    dual_metrics_before_after:metric(row),
    primary_metrics_before_after:[row.prior.primary,row.screened.primary],
  })),
};
fs.writeFileSync(output,JSON.stringify(report,null,2)+"\n");
for (const row of report.comparisons) {
  console.log(row.station,row.day,row.code_residual_limit_m,row.dual_fixes,
    row.new_gate_dual_exclusions,row.dual_metrics_before_after.map(values=>values.map(n=>n.toFixed(3))));
}
