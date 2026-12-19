import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gunzipSync } from "node:zlib";
import * as current from "../../../viewer/web/reports/navigation-core.mjs";

const [target, oldLoader = "target/before-code-double-exclusion/navigation-core.mjs", mode = "screened"] = process.argv.slice(2);
assert(target, "provide a report path");
assert(["screened", "orbit-stress"].includes(mode));
const previous = await import(pathToFileURL(resolve(oldLoader)));
const aVersion = await previous.receiverModuleSha256();
const bVersion = await current.receiverModuleSha256();
assert.notEqual(aVersion,bVersion);
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const checked = entry => {
  const bytes = readFileSync(entry.path);
  assert.equal(sha(bytes),entry.sha256,entry.path);
  return bytes;
};
const run = (module, version, input) => module.calculateSimulationCore("solve_gnss_rinex_observations", {
  input, runtime_wasm_sha256:version,
});
const time = row => [row.gps_seconds,row.gps_picoseconds,row.reference_epoch];
const p95 = ascending => ascending.length ? ascending[Math.ceil(0.95*ascending.length)-1] : null;
function scores(values) {
  const sorted=values.filter(Number.isFinite).sort((a,b)=>a-b);
  return {scored_epochs:sorted.length, p95_3d_m:p95(sorted),
    rmse_3d_m:sorted.length ? Math.sqrt(sorted.reduce((sum,x)=>sum+x*x,0) / sorted.length) : null,
    maximum_3d_m:sorted.at(-1) ?? null};
}
const positionError = row => row.reference_error?.spatial_m ?? null;
const reduced = row => ({
  time:time(row), position:row.position_ecef_m, range_support:row.rinex_observations, quality:row.code_quality,
});

const runs = [];
const orbitFilters = mode === "screened" ? {same_toe_orbit_limit_m:1000,pre_toe_orbit_limit_m:1000} : {};
for (const site of mode === "screened" ? ["brux","delft","jfng"] : ["jfng"]) {
  for (const day of ["2024075","2024132"]) {
    const priorPath = "logs/gnss-field/storm-2024132/"+site+"-"+day+".json";
    const priorBytes = readFileSync(priorPath);
    const archive = JSON.parse(priorBytes);
    archive.inputs.forEach(checked);
    const observation = archive.inputs.find(row => row.path.endsWith(".rnx"));
    const nav = archive.inputs.filter(row => /_(MN|GN)\.rnx\.gz$/.test(row.path));
    assert.equal(nav.length,2);
    const navigation = nav.map(row => gunzipSync(checked(row)).toString("utf8"));
    const {latitude_deg,longitude_deg,ellipsoid_height_m} = archive.reference;
    const common = {
      observation: checked(observation).toString("utf8"), navigation,
      static_reference:{latitude_deg,longitude_deg,ellipsoid_height_m},
      minimum_elevation_deg:15, gps_ionosphere:true, bds_ionosphere:true,
      ...orbitFilters,
    };
    for (const threshold of day === "2024132" && mode === "screened" ? [20,2] : [20]) {
      const input = {...common, code_residual_limit_m:threshold};
      const a = run(current,bVersion,input);
      const legacyCompared = threshold === 20;
      if (legacyCompared) {
        const prior = run(previous,aVersion,input);
        assert.deepEqual(prior.code_quality,a.code_quality);
        assert.deepEqual(prior.epochs.map(reduced),a.epochs.map(reduced));
      }
      const b = run(current,bVersion,{...input,code_double_exclusion:true});
      assert.equal(a.epochs.length,2880);
      assert.equal(b.epochs.length,a.epochs.length);
      const recovered = [];
      const shared = [[],[]];
      const denied = [];
      for (const [i,newEpoch] of b.epochs.entries()) {
        const old = a.epochs[i];
        assert.deepEqual(time(newEpoch),time(old));
        const oldError=positionError(old), newError=positionError(newEpoch);
        if (oldError != null && newError != null) {
          assert(!newEpoch.code_quality.excluded_satellites);
          shared[0].push(oldError); shared[1].push(newError);
        }
        if (old.position_ecef_m == null && newEpoch.position_ecef_m != null) {
          assert.equal(old.code_quality.isolation_failure,"no_passing_candidate");
          const removed = newEpoch.code_quality.excluded_satellites;
          assert.equal(removed.length,2);
          assert(newEpoch.residual_degrees_of_freedom > 0);
          const actuallyRemoved=newEpoch.ranges.filter(row => removed.includes(row.id));
          assert.equal(actuallyRemoved.length,2);
          assert(actuallyRemoved.every(row => !row.used));
          recovered.push({epoch:time(newEpoch),removed,old_failure:old.code_quality.isolation_failure,
            residual_degrees_of_freedom:newEpoch.residual_degrees_of_freedom,reference_error_3d_m:newError});
        }
        if (old.position_ecef_m != null && newEpoch.position_ecef_m == null) {
          denied.push({epoch:time(newEpoch),reason:newEpoch.reason});
        }
      }
      assert.equal(recovered.length,b.code_quality.double_excluded_epochs);
      const row = {
        site,date_gpst:archive.observation_day_gpst,threshold_m:threshold,
        available_position_epochs:{single:a.available_epochs,single_or_double:b.available_epochs},
        input_files:[{path:priorPath,sha256:sha(priorBytes)},...archive.inputs],
        earlier_wasm_default_results_match:legacyCompared,
        paired_error:{single:scores(shared[0]),single_or_double:scores(shared[1])},
        all_error:{single:scores(a.epochs.map(positionError)),single_or_double:scores(b.epochs.map(positionError))},
        recovered_epochs:recovered, new_gaps:denied,
        summaries:{single:a.code_quality,single_or_double:b.code_quality},
      };
      console.log(site,day,threshold,a.available_epochs,b.available_epochs,
        "paired P95",row.paired_error.single.p95_3d_m,row.paired_error.single_or_double.p95_3d_m,
        "recoveries",recovered.length,"new gaps",denied.length);
      runs.push(row);
    }
  }
}
writeFileSync(target,JSON.stringify({
  scope:"authorized public IGS static position observations with a fixed reference and archived broadcast navigation",
  runtime_wasm_sha256:bVersion, previous_wasm_sha256:aVersion,
  orbit_filter_mode:mode,
  geometry_cutoffs:{minimum_elevation_deg:15,...orbitFilters},
  fault_labels:"unavailable for the archived observations",
  timing_acceptance:null,dynamic_accuracy:null,
  provenance:{observation_epochs:"decoded",counts_and_reference_errors:"derived",receiver_clock:"fitted_nuisance"},
  runs,
},null,2)+"\n");

