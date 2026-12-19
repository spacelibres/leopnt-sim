import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/bds-2024075/";
const [station, profile = "broadcast", suffix] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(station));
assert(["broadcast", "masked", "weather"].includes(profile));
assert(profile !== "weather" || station === "delft");
const obsPath = `target/gnss-field-${station}-2024075/observation.rnx`;
const referencePath = `logs/gnss-field/${station}-2024075/reference-and-weather.json`;
const reference = JSON.parse(readFileSync(referencePath));
const observation = readFileSync(obsPath, "utf8");
const navigationFiles = ["074", "075"].map(day => `${archive}input/BRD400DLR_S_2024${day}0000_01D_MN.rnx.gz`);
const navigation = navigationFiles.map(file => gunzipSync(readFileSync(file)).toString("utf8"));
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const signature = file => ({ path: file, sha256: hash(readFileSync(file)) });
const day = "2024-03-15";
const gpsEpoch = Date.UTC(1980, 0, 6);

function sourceRecords(text, fileIndex) {
  const lines = text.split(/\r?\n/);
  assert.match(lines[0], /^\s+4\.00\s+NAVIGATION DATA/);
  assert.match(lines[1], /BCEmerge.*GMT\s+PGM \/ RUN BY \/ DATE/);
  assert(text.includes("https://doi.org/10.57677/BRD400DLR"));
  return lines.flatMap((line, index) => {
    const identified = /^> ION C(\d{2}) D1D2\s*$/.exec(line);
    if (!identified) return [];
    const calendar = lines[index + 1].slice(4, 23).trim().split(/\s+/).map(Number);
    const [year, month, date, hour, minute, second] = calendar;
    const gps = (Date.UTC(year, month - 1, date, hour, minute, second) - gpsEpoch) / 1000 + 14;
    return [{ source_file_index: fileIndex, record_line: index + 1, prn: Number(identified[1]),
      broadcast_time_bdt: lines[index + 1].slice(4, 23), broadcast_time_gps_s: gps }];
  });
}

const inputRecords = navigation.flatMap(sourceRecords);
assert.equal(inputRecords.length, 24);
const inputKeys = new Set(inputRecords.map(row => `${row.prn}/${row.broadcast_time_gps_s}`));
const runtimeHash = await receiverModuleSha256();
const masked = profile !== "broadcast";
const shared = {
  observation, navigation, static_reference: reference.reference_arp,
  gps_ionosphere: masked,
  minimum_elevation_deg: masked ? 15 : null,
  troposphere: profile === "weather" ? reference.weather.map(row => row.model_input) : null,
};
const solve = bds_ionosphere => calculateSimulationCore("solve_gnss_rinex_observations", {
  input: { ...shared, bds_ionosphere }, runtime_wasm_sha256: runtimeHash,
});

function epochRows(solution) {
  return solution.epochs.map(row => ({
    time: [row.gps_seconds, row.gps_picoseconds],
    scoring_time: row.reference_epoch ?? null,
    reference_error: row.reference_error,
    bds_status: row.bds_ionosphere,
    dof: row.residual_degrees_of_freedom,
    used: row.ranges.filter(range => range.used).map(range => ({
      key: [range.id, range.code, range.ephemeris_toe_gps_s, range.emission_gps_s],
      elevation_deg: range.elevation_deg,
      residual_m: range.residual_m,
      ionospheric_delay_m: range.ionospheric_delay_m,
    })),
  }));
}

const runSummary = result => ({
  counts: result.field_validation.availability,
  nominal_errors: result.field_validation.position_errors,
  gps_ionosphere: result.gps_ionosphere,
  bds_ionosphere: result.bds_ionosphere,
  troposphere: result.troposphere,
  navigation_availability: result.navigation_availability,
});
const off = solve(false);
const baseline = runSummary(off);
const baselineRows = epochRows(off);
const on = solve(true);
const corrected = runSummary(on);
const correctedRows = epochRows(on);
assert.equal(baselineRows.length, correctedRows.length);

const errors = [[], []];
const bdsResiduals = [[], []];
const lowResiduals = [[], []];
const modelUsage = [];
const ageSamples = [];
const mismatches = [];
const reasons = {};
let correctedSatelliteEpochs = 0;
for (const [i, current] of correctedRows.entries()) {
  const previous = baselineRows[i];
  assert.deepEqual(current.time, previous.time);
  const bds = current.bds_status;
  reasons[bds.reason] = (reasons[bds.reason] ?? 0) + 1;
  const usedBdsCorrections = current.used.filter(row => row.key[0].startsWith("C") && row.ionospheric_delay_m != null);
  if (!usedBdsCorrections.length) continue;
  correctedSatelliteEpochs += usedBdsCorrections.length;
  assert(usedBdsCorrections.every(row => row.key[1] === "C2I"));
  const modelKey = `${bds.source_prn}/${bds.transmitted_gps_s}`;
  assert(inputKeys.has(modelKey), `Unverified model ${modelKey}`);
  const age = (current.scoring_time?.gps_seconds ?? current.time[0]) - bds.transmitted_gps_s;
  assert(age >= 0 && age < 86400);
  ageSamples.push(age);
  modelUsage.push(modelKey);
  if (!current.reference_error || !previous.reference_error) continue;
  if (JSON.stringify(current.used.map(row => row.key)) !== JSON.stringify(previous.used.map(row => row.key))) {
    mismatches.push(current.time);
    continue;
  }
  for (const [side, fix] of [previous, current].entries()) {
    const error = fix.reference_error;
    errors[side].push([error.horizontal_m, Math.abs(error.up_m), error.spatial_m]);
  }
  if (!(previous.dof > 0 && current.dof > 0)) continue;
  for (const [n, single] of previous.used.entries()) {
    const modified = current.used[n];
    if (!single.key[0].startsWith("C") || modified.ionospheric_delay_m == null) continue;
    if (!Number.isFinite(single.residual_m) || !Number.isFinite(modified.residual_m)) continue;
    bdsResiduals[0].push(Math.abs(single.residual_m));
    bdsResiduals[1].push(Math.abs(modified.residual_m));
    if (single.elevation_deg != null && single.elevation_deg >= 0 && single.elevation_deg < 15) {
      lowResiduals[0].push(Math.abs(single.residual_m));
      lowResiduals[1].push(Math.abs(modified.residual_m));
    }
  }
}

const p95 = values => values.sort((a, b) => a - b)[Math.ceil(0.95 * values.length) - 1] ?? null;
const positionP95 = errors.map(points => [0, 1, 2].map(axis => p95(points.map(point => point[axis]))));
const summary = {
  station, observation_day_gpst: day, profile, provenance: "derived", runtime_wasm_sha256: runtimeHash,
  observation_and_reference: [obsPath, referencePath].map(signature), nav_inputs: navigationFiles.map(signature),
  recorded_epochs: correctedRows.length, gps_ionosphere: shared.gps_ionosphere,
  minimum_elevation_deg: shared.minimum_elevation_deg, weather: shared.troposphere != null,
  broadcast_records_decoded: inputRecords, baseline, corrected,
  bds_applied_epochs: ageSamples.length, bds_applied_satellite_epochs: correctedSatelliteEpochs,
  unmatched_geometry_epochs: mismatches.length, epochs_paired_for_position: errors[0].length,
  used_model_records: Object.fromEntries(Object.entries(Object.groupBy(modelUsage, key => key)).map(([key, rows]) => [key, rows.length])),
  applied_age_p95_s: p95(ageSamples.slice()), applied_age_max_s: ageSamples.length ? Math.max(...ageSamples) : null,
  bds_status_epochs: reasons,
  position_axes: ["horizontal", "absolute_up", "spatial"],
  baseline_p95_m: positionP95[0], corrected_p95_m: positionP95[1],
  bds_residuals: { common_satellite_epochs: bdsResiduals[0].length, p95_abs_m: bdsResiduals.map(p95) },
  bds_residuals_0_15_deg: { common_satellite_epochs: lowResiduals[0].length, p95_abs_m: lowResiduals.map(p95) },
};
const name = [station, profile, suffix].filter(Boolean).join("-");
writeFileSync(`${archive}${name}.json`, JSON.stringify(summary, null, 2) + "\n");
console.log(name, JSON.stringify({
  coverage: [summary.bds_applied_epochs, summary.bds_applied_satellite_epochs], paired: summary.epochs_paired_for_position,
  p95: positionP95, residuals: summary.bds_residuals, low: summary.bds_residuals_0_15_deg, age: summary.applied_age_max_s,
  fixes: [baseline.counts.position_fixes, corrected.counts.position_fixes], reasons,
}));
