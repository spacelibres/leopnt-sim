import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [station, profile, codeGate, day = "075"] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(station));
assert(["075", "132"].includes(day));
const cases = { "120s-05m": [120, 0.5], "120s-2m": [120, 2], "300s-2m": [300, 2] };
assert(Object.hasOwn(cases, profile));
const [window, limit] = cases[profile];
assert(codeGate === undefined || codeGate === "off" || codeGate === "20");
const codeLimit = codeGate === "20" ? Number(codeGate) : null;
const storm = day === "132";
const outputDir = `logs/gnss-field/${storm ? "storm-2024132" : "carrier-2024075"}/`;
const referencePath = storm ? `${outputDir}${station}-2024132.json` :
  `logs/gnss-field/${station}-2024075/reference-and-weather.json`;
const get = path => readFileSync(path, "utf8");
const reference = JSON.parse(get(referencePath));
const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");
const runtime = await receiverModuleSha256();
const observationPath = storm ? reference.inputs.find(row => row.path.endsWith(".rnx")).path :
  `target/gnss-field-${station}-2024075/observation.rnx`;
const navPaths = storm ? reference.inputs.filter(row => row.path.endsWith("_MN.rnx.gz")).map(row => row.path) :
  ["074", "075"].map(d => `logs/gnss-field/bds-2024075/input/BRD400DLR_S_2024${d}0000_01D_MN.rnx.gz`);
const staticReference = storm ? reference.reference : reference.reference_arp;
if (storm) {
  assert.equal(runtime, reference.runtime_wasm_sha256);
  for (const { path, sha256 } of reference.inputs) assert.equal(hash(path), sha256);
}
const result = calculateSimulationCore("solve_gnss_rinex_observations", {
  runtime_wasm_sha256: runtime,
  input: {
    observation: get(observationPath), navigation: navPaths.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
    static_reference: staticReference, minimum_elevation_deg: 15,
    compare_dual_frequency: true, dual_phase_doppler_limit_m: limit, dual_carrier_smoothing_window_s: window,
    code_residual_limit_m: codeLimit,
  },
});
const compare = result.dual_frequency_comparison;
assert(compare && compare.total_epochs === 2880);
const {
  rows, code_multipath, ionosphere_free_carrier_smoothing: smoothing, ...rawComparison
} = compare;
assert(smoothing && smoothing.window_s === window);
const { satellites, ...multipath } = code_multipath;
const historicalSamples = {};
const perPair = {};
const integrity = { regular: {}, dual: {}, smoothed: {} };
const outliers = { regular: [], dual: [], smoothed: [] };
const summarizePosition = (kind, epochIndex, fix, error, time) => {
  if (!fix) return;
  const decision = fix.code_quality;
  if (decision) {
    integrity[kind][decision.status] = (integrity[kind][decision.status] ?? 0) + 1;
  }
  if (error > 100 || decision?.status === "excluded" || decision?.status === "withheld") {
    outliers[kind].push({ epoch_index: epochIndex, time_gps: time, position_error_3d_m: error,
      pdop: fix.pdop, code_quality: decision, source_observations: fix.rinex_observations ?? null });
  }
};
const maxError = { regular: null, dual: null, smoothed: null };
function trackPeak(kind, error) {
  if (Number.isFinite(error)) maxError[kind] = Math.max(maxError[kind] ?? error, error);
}
for (const [index, row] of result.epochs.entries()) {
  const error = row.reference_error?.spatial_m ?? null;
  summarizePosition("regular", index, row, error, [row.gps_seconds, row.gps_picoseconds]);
  trackPeak("regular", error);
}
const epochIndexes = new Map(result.epochs.map((row, index) => [`${row.gps_seconds}/${row.gps_picoseconds}`, index]));
for (const row of rows) {
  const stamp = [row.gps_seconds, row.gps_picoseconds];
  const index = epochIndexes.get(stamp.join("/"));
  assert(index !== undefined);
  const rawFix = row.ionosphere_free_fix;
  const smoothFix = row.ionosphere_free_smoothed_fix;
  for (const [kind, fix] of [["dual", rawFix], ["smoothed", smoothFix]]) {
    const error = fix?.reference_error_3d_m ?? null;
    summarizePosition(kind, index, fix, error, stamp);
    trackPeak(kind, error);
  }
  for (const pair of row.pairs) {
    const key = pair.codes.join("/");
    perPair[key] ??= { decoded: 0, raw_position_used: 0, smoothed_history_present: 0 };
    perPair[key].decoded++;
    if (pair.ionosphere_free_used) perPair[key].raw_position_used++;
    const value = pair.smoothed_ionosphere_free;
    if (!value) continue;
    assert(value.sample_count >= 2 && value.history_age_s <= window);
    perPair[key].smoothed_history_present++;
    historicalSamples[value.sample_count] = (historicalSamples[value.sample_count] ?? 0) + 1;
  }
}
const summary = {
  station, date_gpst: storm ? reference.observation_day_gpst : "2024-03-15",
  runtime_wasm_sha256: runtime, profile, provenance: "derived",
  files: [observationPath, referencePath, ...navPaths].map(path => ({ path, sha256: hash(path) })),
  minimum_elevation_deg: 15, metric_code_sigma_limit_m: codeLimit,
  raw_dual_comparison: rawComparison, carrier_smoothing: smoothing,
  regular_fixes: result.available_epochs, regular_position_errors: result.field_validation.position_errors,
  maximum_3d_error_m: maxError, integrity, outlier_or_rejected_fixes: outliers,
  multipath, code_pairs: perPair, possible_history_sample_counts: historicalSamples,
};
const name = codeLimit === null ? `${station}-${profile}` : `${station}-${profile}-code20m`;
writeFileSync(`${outputDir}${name}.json`, JSON.stringify(summary, null, 2) + "\n");
console.log(station, profile, JSON.stringify({
  raw_fixes: compare.ionosphere_free_available_epochs, smoothing, doppler_screening: multipath.doppler_screening,
  maximum_3d_error_m: maxError, integrity,
}));
