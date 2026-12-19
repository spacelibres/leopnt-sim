import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createWriteStream, readFileSync, writeFileSync } from "node:fs";
import { once } from "node:events";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [output] = process.argv.slice(2);
assert(output, "provide an existing output directory");
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const runtime = await receiverModuleSha256();
assert.match(runtime, /^[a-f0-9]{64}$/);
const archive = "logs/gnss-field/storm-2024132";
const settings = { minimum_elevation_deg: 15, fallback_elevation_deg: 5, code_residual_limit_m: 20,
  gps_ionosphere: true, bds_ionosphere: true };
const ledger = [];

for (const label of ["brux", "delft", "jfng"]) {
  for (const day of ["075", "132"]) {
    const sourcePath = join(archive, `${label}-2024${day}.json`);
    const sourceBytes = readFileSync(sourcePath);
    const source = JSON.parse(sourceBytes);
    const inputByPath = new Map(source.inputs.map(file => {
      const bytes = readFileSync(file.path);
      assert.equal(hash(bytes), file.sha256, file.path);
      return [file.path, bytes];
    }));
    const navFiles = source.inputs.filter(file => file.path.endsWith("_MN.rnx.gz"));
    assert.equal(navFiles.length, 2);
    const obs = source.inputs.find(file => file.path.endsWith(".rnx"));
    const report = calculateSimulationCore("solve_gnss_rinex_observations", { input: {
      ...settings,
      observation: inputByPath.get(obs.path).toString("utf8"),
      navigation: navFiles.map(file => gunzipSync(inputByPath.get(file.path)).toString("utf8")),
      static_reference: source.reference,
    }, runtime_wasm_sha256: runtime });
    assert.equal(report.epochs.length, 2880);
    assert.equal(report.field_validation.reference_source, "surveyed_static");
    const file = `${label}-${day}.csv`;
    const data = createWriteStream(join(output, file), { encoding: "utf8" });
    data.write("gps_s,latitude_deg,longitude_deg,position_x_m,position_y_m,position_z_m,reference_x_m,reference_y_m,reference_z_m,p_xx_m2,p_xy_m2,p_xz_m2,p_yx_m2,p_yy_m2,p_yz_m2,p_zx_m2,p_zy_m2,p_zz_m2\n");
    let scored = 0;
    for (const row of report.epochs) {
      const covariance = row.uncertainty.formal_position_covariance_ecef_m2;
      if (!row.position_ecef_m || !row.reference_error?.reference_ecef_m || !covariance) continue;
      const columns = [row.gps_seconds, source.reference.latitude_deg, source.reference.longitude_deg,
        ...row.position_ecef_m, ...row.reference_error.reference_ecef_m, ...covariance.flat()];
      assert.equal(columns.length, 18);
      assert(columns.every(Number.isFinite));
      if (!data.write(columns.join(",") + "\n")) await once(data, "drain");
      scored++;
    }
    const flushed = once(data, "finish");
    data.end();
    await flushed;
    const audit = report.field_validation.static_covariance_audit;
    assert.equal(audit.scored_epochs, scored);
    ledger.push({ site: label, station: source.station, date_gpst: source.observation_day_gpst,
      recorded_epochs: report.epochs.length, selected_epochs: scored,
      source_index: { path: sourcePath, sha256: hash(sourceBytes) }, original_inputs: source.inputs,
      formal_static_audit: audit, extracted: { path: file, sha256: hash(readFileSync(join(output, file))) } });
    console.log(source.station, source.observation_day_gpst, "formal covariance rows", scored);
  }
}
writeFileSync(join(output, "inputs.json"), JSON.stringify({ schema: "leopnt.covariance_directional_input/v1",
  diagnostic: true, runtime_wasm_sha256: runtime, settings, ledger }, null, 2) + "\n");
