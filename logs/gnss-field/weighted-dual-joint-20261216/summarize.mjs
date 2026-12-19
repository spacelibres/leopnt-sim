import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [folder, output] = process.argv.slice(2);
const selections = ["brux-none","delft-none","jfng-none","delft-hydrostatic","delft-full"];
const records = selections.map(name => JSON.parse(readFileSync(join(folder,name+".json"),"utf8")));
const wasm = records[0].solver_wasm_sha256;
for (const record of records) {
  assert.equal(record.solver_wasm_sha256,wasm);
  assert.deepEqual(record.settings,records[0].settings);
  assert.equal(record.assessment.independent_comparison.status,"available");
  assert.equal(record.assessment.independent_comparison.total_epochs,2880);
}
assert.equal(records[1].primary_hydrostatic_applied_epochs,null);
assert.equal(records[3].primary_hydrostatic_applied_epochs,records[4].primary_hydrostatic_applied_epochs);
assert.equal(records[3].primary_wet_applied_epochs,0);
assert.equal(records[4].primary_hydrostatic_applied_epochs,records[4].primary_wet_applied_epochs);

const comparisons = records.map(record => {
  const {assessment} = record;
  const independent = assessment.independent_comparison;
  return {
    station:record.station, day_gpst:record.day, weather:record.weather,
    used_in_ionosphere_free_configured_branch:assessment.weighted_epochs,
    configured_equal_weight_fallback_epochs:assessment.equal_weight_fallback_epochs,
    all_fix_counts:[independent.equal_weight_fixes,assessment.available_epochs],
    all_reference_errors:independent.all_reference_errors,
    paired_reference_epochs:independent.common_epochs,
    paired_p95_m:[independent.equal_weight_p95_m,independent.calibrated_p95_m],
    primary_weather_applied:[record.primary_hydrostatic_applied_epochs,record.primary_wet_applied_epochs],
    only_one_branch_fixes:record.coverage,
  };
});
writeFileSync(output,JSON.stringify({
  runtime_wasm_sha256:wasm, scope:"actual_fixed_station_observations_with_independent_fixed_reference",
  code_settings:records[0].settings,
  comparisons,
},null,2)+"\n");
for (const row of comparisons) {
  const a=row.all_reference_errors.equal_weight,b=row.all_reference_errors.calibrated;
  console.log(row.station,row.weather,row.all_fix_counts,
    "weight/fallback",row.used_in_ionosphere_free_configured_branch,row.configured_equal_weight_fallback_epochs,
    "p95 3D",[a.p95_m[2],b.p95_m[2]],"RMSE 3D",[a.rmse_m[2],b.rmse_m[2]],
    "vertical p95",[a.p95_m[1],b.p95_m[1]],"horizontal p95",[a.p95_m[0],b.p95_m[0]]);
}
