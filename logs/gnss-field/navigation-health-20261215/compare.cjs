const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const zlib = require("node:zlib");

const [oldWasm, newWasm, output, mode = "standard"] = process.argv.slice(2);
assert(["standard", "low-elevation"].includes(mode));
const lowElevation = mode === "low-elevation";
const hash = value => crypto.createHash("sha256").update(value).digest("hex");
const json = file => JSON.parse(fs.readFileSync(file,"utf8"));
const pretty = value => JSON.stringify(value,null,2)+"\n";
const shared = path.join("logs","gnss-field","storm-2024132");
const settings = {
  minimum_elevation_deg:lowElevation?5:15,
  code_residual_limit_m:20,
  gps_ionosphere:true,
  bds_ionosphere:true,
};
function errorMetrics(samples) {
  if (!samples.length) return {count:0,p95_m:null,rmse_m:null};
  samples.sort((a,b)=>a-b);
  return {count:samples.length,p95_m:samples[Math.ceil(.95*samples.length)-1],
    rmse_m:Math.sqrt(samples.reduce((acc,n)=>acc+n*n,0)/samples.length)};
}

async function engine(file) {
  const bytes=fs.readFileSync(file);
  const sha=hash(bytes);
  let api, result;
  const {instance}=await WebAssembly.instantiate(bytes,{
    receiver:{
      read_iq:()=>-1,
      output_line(pointer,length){
        result=JSON.parse(new TextDecoder().decode(new Uint8Array(api.memory.buffer,pointer,length)));
      },
    },
  });
  api=instance.exports;
  return {sha,solve(input){
    const payload=new TextEncoder().encode(JSON.stringify({
      operation:"solve_gnss_rinex_observations",input,runtime_wasm_sha256:sha,
    }));
    const pointer=api.reserve_request(payload.length);
    new Uint8Array(api.memory.buffer,pointer,payload.length).set(payload);
    result=undefined;
    const status=api.calculate_simulation();
    assert.equal(status,0,result?.reason);
    const report=result.value;
    return {availability:report.field_validation.availability,errors:report.field_validation.position_errors,
      rows:report.epochs.map(epoch=>({
        time:epoch.original_time,position:epoch.position_ecef_m,
        spatial:epoch.reference_error?.spatial_m??null,
        ranges:epoch.ranges.map(range=>({id:range.id,used:range.used,code:range.code,
          health:range.broadcast_health_exclusion??null,
          corrected:range.corrected_pseudorange_m,
          toe:range.ephemeris_toe_gps_s,
          reason:range.reason??null,
          elevation:range.elevation_at_screen_deg??null,
        })),
      }))};
  }};
}
(async()=>{
  fs.mkdirSync(output,{recursive:true});
  const engines=await Promise.all([engine(oldWasm),engine(newWasm)]);
  const arms=[];
  for(const station of ["brux","delft","jfng"]) {
    for(const doy of (lowElevation?["075"]:["075","132"])) {
      const name=station+"-2024"+doy;
      const prefix=path.join(shared,name);
      const prior=json(prefix+"-elevation-fallback.json");
      const source=json(prefix+".json");
      for(const item of prior.inputs) assert.equal(hash(fs.readFileSync(item.path)),item.sha256);
      const obs=prior.inputs.find(item=>item.path.endsWith(".rnx"));
      const nav=prior.inputs.filter(item=>item.path.endsWith("_MN.rnx.gz"));
      assert.equal(nav.length,2);
      const input={...settings,observation:fs.readFileSync(obs.path,"utf8"),
        navigation:nav.map(item=>zlib.gunzipSync(fs.readFileSync(item.path)).toString("utf8")),
        static_reference:source.reference};
      const [before,after]=engines.map(model=>model.solve(input));
      assert.equal(before.rows.length,2880);
      assert.equal(after.rows.length,before.rows.length);
      if (!lowElevation) assert.deepEqual(before.availability,source.modes.both.coverage);
      let beforeCommon=[],afterCommon=[],beforeAffected=[],afterAffected=[];
      const matched=[];
      let lost=0,gained=0,maxPositionChange=0;
      for(const [i,initial] of before.rows.entries()){
        const candidate=after.rows[i];
        assert.equal(candidate.time,initial.time);
        if (initial.position&&!candidate.position) lost++;
        if (!initial.position&&candidate.position) gained++;
        let wasUsed=false;
        for(const range of candidate.ranges.filter(range=>range.health)){
          assert(!range.used);
          assert.equal(range.corrected,null);
          assert(range.health.health_code > 0);
          assert.equal(range.health.file_available_gps_s,null);
          const original=initial.ranges.find(item=>item.id===range.id&&item.code===range.code);
          assert(original);
          assert(!original.health);
          wasUsed||=original.used;
          matched.push({time:candidate.time,satellite:range.id,code:range.code,used_before:original.used,
            reason_before:original.reason,elevation_at_screen_before_deg:original.elevation,
            orbit_toe_before_gps_s:original.toe,broadcast:range.health});
        }
        if (initial.spatial!==null&&candidate.spatial!==null){
          beforeCommon.push(initial.spatial);
          afterCommon.push(candidate.spatial);
          if(wasUsed){beforeAffected.push(initial.spatial);afterAffected.push(candidate.spatial);}
          maxPositionChange=Math.max(maxPositionChange,Math.hypot(...candidate.position
            .map((coordinate,axis)=>coordinate-initial.position[axis])));
        }
      }
      const oldOrbit=matched.filter(item=>item.orbit_toe_before_gps_s!==null);
      const screenedBySatellite={};
      for (const {satellite} of matched) screenedBySatellite[satellite]=(screenedBySatellite[satellite]??0)+1;
      const report={station:source.station,observation_day_gpst:source.observation_day_gpst,inputs:prior.inputs,
        engine_sha256:{before:engines[0].sha,after:engines[1].sha},settings,
        settings_provenance:lowElevation?"diagnostic 5-degree primary mask on March observations where earlier orbits overlapped health notices":
          "existing same-station, same-day replay configuration",
        navigation_receipts_available:null,navigation_policy:"archived transmitted epochs, no observed receiver-side receipt times",
        baseline:{availability:before.availability,position_errors:before.errors},
        candidate:{availability:after.availability,position_errors:after.errors},
        lost_fixes:lost,gained_fixes:gained,max_position_change_m:maxPositionChange,
        baseline_common:errorMetrics(beforeCommon),candidate_common:errorMetrics(afterCommon),
        baseline_affected_common:errorMetrics(beforeAffected),candidate_affected_common:errorMetrics(afterAffected),
        screened_ranges:matched.length,screened_previously_used:matched.filter(item=>item.used_before).length,
        epochs_with_screened_previously_used:new Set(matched.filter(item=>item.used_before).map(item=>item.time)).size,
        screened_by_satellite:screenedBySatellite,screened_with_previous_orbit:oldOrbit.length,
        excluded_ranges_with_previous_orbit:oldOrbit,
      };
      fs.writeFileSync(path.join(output,name+".json"),pretty(report));
      const {excluded_ranges_with_previous_orbit,inputs,...summary}=report;
      arms.push(summary);
      console.log(name,JSON.stringify({screened:report.screened_ranges,used:report.screened_previously_used,
        lost,gained,p95Before:before.errors.p95_m[2],p95After:after.errors.p95_m[2],
        affectedBefore:report.baseline_affected_common,affectedAfter:report.candidate_affected_common}));
    }
  }
  fs.writeFileSync(path.join(output,"comparison.json"),pretty({
    scope:"same authorized IGS fixed-station observations and broadcast products before and after applying transmitted unhealthy notices",
    data_provenance:"decoded RINEX fields and derived replay scores",
    receiver_navigation_receipt:null,hardware_flight_performance:null,arms,
  }));
})().catch(error=>{console.error(error);process.exitCode=1;});
