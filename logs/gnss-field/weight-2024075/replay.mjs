import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const dir = "logs/gnss-field/weight-2024075/";
const planText = readFileSync(`${dir}plan.json`);
const plan = JSON.parse(planText);
const json = path => JSON.parse(readFileSync(path, "utf8"));
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const save = (file, value) => writeFileSync(`${dir}${file}.json`, `${JSON.stringify(value, null, 2)}\n`);
const [stage, station, method, evaluationStation] = process.argv.slice(2);
assert(["baseline", "train", "holdout", "screen", "mask", "mask-weather"].includes(stage));
assert(Object.hasOwn(plan.stations, station));
if (stage === "holdout" || stage === "train") assert(Object.hasOwn(plan.cn0_bins_db_hz, method));
if (stage === "holdout") assert(Object.hasOwn(plan.stations, evaluationStation));

const navFiles = plan.nav_files;
const rawNavigation = navFiles.map(path => readFileSync(path));
const navigation = rawNavigation.map(bytes => gunzipSync(bytes).toString("utf8"));
const runtimeHash = await receiverModuleSha256();
const planHash = sha(planText);
const origin = Date.UTC(1980, 0, 6);
const firstGpsSecond = (Date.UTC(2024, 2, 15) - origin) / 1000;

function readWindow(site, window) {
  const source = plan.stations[site];
  const original = readFileSync(source.decoded_obs, "utf8");
  const stationRecord = readFileSync(source.reference);
  const lines = original.split(/\r?\n/);
  const headerEnd = lines.findIndex(line => line.slice(60).trim() === "END OF HEADER");
  assert(headerEnd > 0);
  const epochRows = [];
  for (let index = headerEnd + 1; index < lines.length; index++) {
    if (!lines[index].startsWith(">")) continue;
    const fields = lines[index].slice(1).trim().split(/\s+/);
    const [year, month, day, hour, minute, second, event] = fields.map(Number);
    assert.deepEqual([year, month, day, event], [2024, 3, 15, 0]);
    const localSecond = 3600 * hour + 60 * minute + second;
    assert.equal(localSecond, epochRows.length * 30);
    epochRows.push({ index, fields, localSecond });
  }
  assert.equal(epochRows.length, 2880);
  const [start, end] = plan.windows_seconds_from_midnight_gpst[window];
  const first = epochRows.findIndex(epoch => epoch.localSecond === start);
  const last = epochRows.findIndex(epoch => epoch.localSecond === end - 30);
  assert(first >= 0 && last >= first);
  const firstEpoch = epochRows[first];
  const lastEpoch = epochRows[last];
  const timestamp = ({ fields }) => `${fields.slice(0, 5).map(x => x.padStart(6)).join("")}${fields[5].padStart(13)}`;
  const header = lines.slice(0, headerEnd + 1).flatMap(line => {
    const label = line.slice(60).trim();
    if (label === "TIME OF FIRST OBS") return [timestamp(firstEpoch) + line.slice(43)];
    if (label === "TIME OF LAST OBS") return [timestamp(lastEpoch) + line.slice(43)];
    if (["# OF SATELLITES", "PRN / # OF OBS"].includes(label)) return [];
    return [line];
  });
  const after = epochRows[last + 1]?.index ?? lines.length;
  const subset = [...header, ...lines.slice(firstEpoch.index, after)].join("\n");
  const observation = subset.endsWith("\n") ? subset : `${subset}\n`;
  return {
    input: { observation, navigation, static_reference: JSON.parse(stationRecord).reference_arp,
      gps_ionosphere: true, bds_ionosphere: false },
    binding: { station: site, parent_obs_sha256: sha(original), subset_obs_sha256: sha(observation),
      reference_file_sha256: sha(stationRecord), recorded_epochs: last - first + 1,
      gps_seconds_inclusive: [firstGpsSecond + firstEpoch.localSecond, firstGpsSecond + lastEpoch.localSecond] },
  };
}

const metadata = {
  plan_sha256: planHash,
  runtime_wasm_sha256: runtimeHash,
  broadcast_inputs: navFiles.map((path, index) => ({ path, sha256: sha(rawNavigation[index]) })),
};
const solve = input => calculateSimulationCore("solve_gnss_rinex_observations", {
  input, runtime_wasm_sha256: runtimeHash,
});
const fold = stage === "holdout" ? `${station}-to-${evaluationStation}-${method}` : `${station}-${method}`;

function compactRows(rows) {
  return rows.map(row => ({
    t: [row.gps_seconds, row.gps_picoseconds],
    dof: row.residual_degrees_of_freedom,
    reference_error: row.reference_error != null,
    applied: row.ranges.some(range => range.used && range.code_sigma_m != null),
    used: row.ranges.filter(range => range.used).map(range => ({
      key: [range.id, range.code, range.ephemeris_toe_gps_s, range.emission_gps_s],
      elevation_deg: range.elevation_deg,
      residual_m: range.residual_m,
    })),
  }));
}

function compareLowElevation(base, weighted) {
  const residuals = [[], []];
  let pairedEpochs = 0;
  assert.equal(base.length, weighted.length);
  for (const [index, candidate] of weighted.entries()) {
    const original = base[index];
    assert.deepEqual(original.t, candidate.t);
    if (!candidate.applied || !original.reference_error || !candidate.reference_error) continue;
    if (JSON.stringify(original.used.map(range => range.key)) !== JSON.stringify(candidate.used.map(range => range.key))) continue;
    pairedEpochs++;
    if (!(original.dof > 0 && candidate.dof > 0)) continue;
    for (const [i, range] of original.used.entries()) {
      const after = candidate.used[i];
      if (range.elevation_deg == null || range.elevation_deg < 0 || range.elevation_deg >= 15) continue;
      if (!Number.isFinite(range.residual_m) || !Number.isFinite(after.residual_m)) continue;
      residuals[0].push(Math.abs(range.residual_m));
      residuals[1].push(Math.abs(after.residual_m));
    }
  }
  const p95 = values => values.length ? values.sort((a, b) => a - b)[Math.ceil(0.95 * values.length) - 1] : null;
  return { paired_epochs: pairedEpochs, common_satellite_epochs: residuals[0].length,
    equal_weight_p95_m: p95(residuals[0]), calibrated_p95_m: p95(residuals[1]) };
}

function screenObservation(observation, trace, cutoff) {
  const blocks = observation.split(/\n(?=>)/);
  assert.equal(blocks.length, trace.length + 1);
  let removed = 0;
  let affected = 0;
  const filtered = blocks.slice(1).map((block, index) => {
    const [epoch, ...values] = block.trimEnd().split("\n");
    const low = trace[index].used.filter(range => range.elevation_deg != null && range.elevation_deg < cutoff);
    const ids = new Set(low.map(range => range.key[0]));
    const kept = values.filter(line => !ids.has(line.slice(0, 3)));
    const removedHere = values.length - kept.length;
    assert.equal(removedHere, ids.size);
    assert.equal(Number(epoch.slice(32, 35)), values.length);
    removed += removedHere;
    affected += Number(removedHere > 0);
    const epochLine = epoch.slice(0, 32) + String(kept.length).padStart(3) + epoch.slice(35);
    return [epochLine, ...kept].join("\n");
  });
  return { observation: [blocks[0], ...filtered].join("\n") + "\n", removed, affected };
}

function pairedErrors(baseline, candidate) {
  const errors = [[], []];
  assert.equal(baseline.length, candidate.length);
  for (const [index, row] of candidate.entries()) {
    const original = baseline[index];
    assert.deepEqual([original.gps_seconds, original.gps_picoseconds], [row.gps_seconds, row.gps_picoseconds]);
    if (!original.reference_error || !row.reference_error) continue;
    for (const [side, error] of [original.reference_error, row.reference_error].entries()) {
      errors[side].push([error.horizontal_m, Math.abs(error.up_m), error.spatial_m]);
    }
  }
  const scores = errors.map(side => [0, 1, 2].map(axis => {
    const sorted = side.map(row => row[axis]).sort((a, b) => a - b);
    return sorted[Math.ceil(0.95 * sorted.length) - 1] ?? null;
  }));
  return { paired_epochs: errors[0].length, baseline_p95_m: scores[0], screened_p95_m: scores[1] };
}

if (stage === "baseline") {
  const window = readWindow(station, "evaluation");
  const result = solve(window.input);
  const rows = compactRows(result.epochs);
  const tracePath = `target/gnss-field-${station}-2024075/weight-baseline-rows.json`;
  const trace = JSON.stringify(rows);
  writeFileSync(tracePath, trace);
  save(`baseline-${station}`, { ...metadata, evaluation: window.binding, trace_path: tracePath,
    trace_sha256: sha(trace), all_errors: result.field_validation.position_errors,
    fixes: result.available_epochs, gps_ionosphere: result.gps_ionosphere });
} else if (stage === "train") {
  const window = readWindow(station, "training");
  const bins = ["GPS", "BDS"].flatMap(system => plan.elevation_bins_deg.flatMap(elevation =>
    plan.cn0_bins_db_hz[method].map(strength => ({ system, elevation_deg: elevation, cn0_db_hz: strength }))));
  const result = solve({ ...window.input, code_weight_training: {
    source: `${station} 2024-03-15 AM ${method}`,
    minimum_epochs: plan.minimum_epochs, minimum_samples: plan.minimum_samples, bins,
  }});
  const training = result.code_weight_training;
  assert.equal(training.status, "available");
  assert.equal(training.calibration.training_observation_sha256, window.binding.subset_obs_sha256);
  assert.deepEqual(training.calibration.training_gps_seconds, window.binding.gps_seconds_inclusive);
  save(`training-${fold}`, { ...metadata, training: window.binding, profile: method, report: training });
} else if (stage === "holdout") {
  const window = readWindow(evaluationStation, "evaluation");
  const trained = json(`${dir}training-${station}-${method}.json`);
  const baseline = json(`${dir}baseline-${evaluationStation}.json`);
  const baselineTrace = readFileSync(baseline.trace_path);
  assert.equal(sha(baselineTrace), baseline.trace_sha256);
  assert(trained.training.gps_seconds_inclusive[1] < window.binding.gps_seconds_inclusive[0]);
  for (const manifest of [baseline, trained]) {
    for (const [key, value] of Object.entries(metadata)) assert.deepEqual(manifest[key], value);
  }
  assert.deepEqual(baseline.evaluation, window.binding);
  const result = solve({ ...window.input, code_weight_calibration: trained.report.calibration, compare_code_weights: true });
  const holdout = result.code_weight_holdout;
  assert.equal(holdout.evaluation_observation_sha256, window.binding.subset_obs_sha256);
  assert.equal(baseline.fixes, holdout.equal_weight_fixes);
  const fallback = {};
  for (const row of result.epochs) {
    const state = row.code_weight_status ?? (row.position_ecef_m == null ? "无有效解" : "状态缺失");
    fallback[state] = (fallback[state] ?? 0) + 1;
  }
  const lowElevation = compareLowElevation(JSON.parse(baselineTrace), compactRows(result.epochs));
  assert.equal(lowElevation.paired_epochs, holdout.common_epochs);
  save(`holdout-${fold}`, { ...metadata, training: trained.training, evaluation: window.binding, profile: method,
    holdout, all_errors: result.field_validation.position_errors, low_elevation_0_15_deg: lowElevation,
    code_weight_status_epochs: fallback });
  console.log(fold, JSON.stringify({ holdout, lowElevation, fallback }));
} else if (stage === "screen") {
  const cutoff = Number(method);
  assert([5, 15].includes(cutoff), "Use 5° (weather mapping minimum) or 15° (low-elevation residual band)");
  const window = readWindow(station, "evaluation");
  const original = solve(window.input);
  const filtered = screenObservation(window.input.observation, compactRows(original.epochs), cutoff);
  const result = solve({ ...window.input, observation: filtered.observation });
  const report = { ...metadata, diagnostic: true, evaluation: window.binding, cutoff_deg: cutoff,
    independent_reference_scope: "Same nominal fixed reference scores both runs; elevation screen uses the baseline receiver solution.",
    screened_obs_sha256: sha(filtered.observation), removed_satellite_epochs: filtered.removed,
    epochs_with_observations_removed: filtered.affected, baseline_fixes: original.available_epochs,
    screened_fixes: result.available_epochs, paired: pairedErrors(original.epochs, result.epochs),
    baseline_availability: original.field_validation.availability, screened_availability: result.field_validation.availability };
  save(`screen-${station}-${cutoff}`, report);
  console.log(station, cutoff, JSON.stringify({ ...report.paired, fixes: [report.baseline_fixes, report.screened_fixes] }));
} else {
  const cutoff = Number(method);
  assert([5, 15].includes(cutoff));
  const window = readWindow(station, "evaluation");
  if (stage === "mask-weather") {
    assert.equal(station, "delft");
    window.input.troposphere = json(plan.stations.delft.reference).weather.map(row => row.model_input);
  }
  const original = solve(window.input);
  const candidate = solve({ ...window.input, minimum_elevation_deg: cutoff });
  let totalExcluded = 0;
  let affectedEpochs = 0;
  for (const row of candidate.epochs) {
    const excluded = row.ranges.filter(range => range.reason === "低于设定的最低卫星仰角");
    totalExcluded += excluded.length;
    affectedEpochs += Number(excluded.length > 0);
    assert(excluded.every(range => !range.used && range.elevation_at_screen_deg < cutoff));
    assert(row.ranges.filter(range => range.used).every(range => range.elevation_at_screen_deg >= cutoff));
  }
  assert(totalExcluded > 0);
  const baselineInputs = calculateSimulationCore("capture_gnss_rinex_acceptance_inputs", {
    input: window.input, runtime_wasm_sha256: runtimeHash,
  });
  const maskInputs = calculateSimulationCore("capture_gnss_rinex_acceptance_inputs", {
    input: { ...window.input, minimum_elevation_deg: cutoff }, runtime_wasm_sha256: runtimeHash,
  });
  assert.equal(baselineInputs.settings.minimum_elevation_deg, undefined);
  assert.equal(maskInputs.settings.minimum_elevation_deg, cutoff);
  const { minimum_elevation_deg, ...otherSettings } = maskInputs.settings;
  assert.deepEqual(otherSettings, baselineInputs.settings);
  const report = { ...metadata, evaluation: window.binding, cutoff_deg: cutoff,
    settings_baseline: baselineInputs.identity, settings_mask: maskInputs.identity,
    removed_satellite_epochs: totalExcluded, epochs_with_observations_removed: affectedEpochs,
    baseline_fixes: original.available_epochs, screened_fixes: candidate.available_epochs,
    baseline_availability: original.field_validation.availability, screened_availability: candidate.field_validation.availability,
    baseline_troposphere: original.troposphere, screened_troposphere: candidate.troposphere,
    paired: pairedErrors(original.epochs, candidate.epochs) };
  save(`${stage}-${station}-${cutoff}`, report);
  console.log(stage, station, cutoff, JSON.stringify({ ...report.paired, fixes: [report.baseline_fixes, report.screened_fixes] }));
}
