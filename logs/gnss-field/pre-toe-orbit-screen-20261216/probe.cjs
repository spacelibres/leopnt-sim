const assert = require("node:assert/strict");
const fs = require("node:fs");
const { gunzipSync } = require("node:zlib");

async function main() {
  const wasm = fs.readFileSync("viewer/web/reports/browser-receiver.wasm");
  let abi, event;
  const {instance} = await WebAssembly.instantiate(wasm, {receiver:{
    read_iq:() => -1,
    output_line(ptr, length) {
      event = JSON.parse(Buffer.from(abi.memory.buffer, ptr, length).toString());
    },
  }});
  abi = instance.exports;
  const record = JSON.parse(fs.readFileSync("logs/gnss-field/storm-2024132/jfng-2024132.json"));
  const rawObs = fs.readFileSync(record.inputs.find(row => row.path.endsWith(".rnx")).path, "utf8");
  const [header, ...epochs] = rawObs.split(/(?=^>)/m);
  const selected = epochs.filter(epoch => /^> 2024 05 11 (02 59|03 00|06 59|07 00|22 59|23 00)\b/.test(epoch));
  assert.equal(selected.length, 12);
  const nav = record.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"))
    .map(row => gunzipSync(fs.readFileSync(row.path)).toString("utf8"));
  const lines = nav[1].split(/\r?\n/);
  for (const index of [114941,115112]) assert.match(lines[index - 1], /^> EPH C05 D2/);
  const diagnostic = lines.filter((_, i) => ![114941,115112].some(n => i + 1 >= n && i + 1 < n + 9)).join("\n");
  function solve(navigation) {
    const request = Buffer.from(JSON.stringify({operation:"solve_gnss_rinex_observations", input:{
      navigation, observation:[header,...selected].join(""), minimum_elevation_deg:15,
      same_toe_orbit_limit_m:1000, compare_dual_frequency:true, static_reference:record.reference,
    }}));
    const ptr = abi.reserve_request(request.length);
    new Uint8Array(abi.memory.buffer, ptr, request.length).set(request);
    event = null;
    assert.equal(abi.calculate_simulation(),0,event?.reason);
    return event.value.epochs.map(row => ({
      time:row.original_time, error:row.reference_error?.spatial_m,
      satellites:row.ranges.filter(range => ["C04","C05"].includes(range.id)).map(range => ({
        id:range.id, used:range.used, reason:range.reason,
        emission:range.emission_gps_s, toe:range.ephemeris_toe_gps_s,
        position:range.satellite_ecef_at_emission_m,
      })),
    }));
  }
  const baseline = solve(nav);
  const exactRecordOmission = solve([nav[0], diagnostic]);
  const result = baseline.map((row, i) => ({
    time:row.time, error_before_after_m:[row.error,exactRecordOmission[i].error],
    selected:row.satellites,
    omitted_two_c05_archive_rows:exactRecordOmission[i].satellites,
  }));
  fs.writeFileSync("target/early-toe-may-probe.json",JSON.stringify(result,null,2)+"\n");
  for (const row of result) console.log(row.time,row.error_before_after_m,
    row.selected.map(sat=>[sat.id,sat.used,sat.toe-sat.emission,sat.reason]));
}
main().catch(e=>{ console.error(e); process.exitCode=1; });
