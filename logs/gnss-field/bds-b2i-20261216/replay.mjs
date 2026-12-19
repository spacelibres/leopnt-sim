import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gunzipSync } from "node:zlib";
import * as current from "../../../viewer/web/reports/navigation-core.mjs";

const [output, previousLoaderPath] = process.argv.slice(2);
assert(output, "provide the output JSON path");
const previous = previousLoaderPath ? await import(pathToFileURL(resolve(previousLoaderPath))) : null;
const load = path => JSON.parse(readFileSync(path, "utf8"));
const hash = content => createHash("sha256").update(content).digest("hex");
const checked = item => {
  const bytes = readFileSync(item.path);
  assert.equal(hash(bytes), item.sha256, item.path);
  return bytes;
};

function report(branch, codes) {
  let observed = 0;
  let delayAvailable = 0;
  let used = 0;
  let unavailableB2iDelay = 0;
  const satellites = new Set();
  for (const row of branch.rows) for (const pair of row.pairs) {
    if (pair.codes.join("/") !== codes) continue;
    observed++;
    satellites.add(pair.satellite);
    if (pair.ionosphere_free_group_delay_s != null) delayAvailable++;
    if (pair.ionosphere_free_used) used++;
    if (pair.ionosphere_free_reason === "北斗 B1I/B2I 组合缺少广播 TGD2") unavailableB2iDelay++;
  }
  return {
    codes, observed_satellite_epochs: observed, raw_satellites: [...satellites].sort(),
    satellite_epochs_with_broadcast_group_delay: delayAvailable,
    satellite_epochs_used: used, satellite_epochs_missing_b2i_tgd2: unavailableB2iDelay,
    available_paired_primary_epochs: branch.mono_available_epochs,
    available_ionosphere_free_epochs: branch.ionosphere_free_available_epochs,
    common_reference_epochs: branch.common_reference_epochs,
    paired_primary_reference_p95_m: branch.mono_reference_p95_m,
    ionosphere_free_reference_p95_m: branch.ionosphere_free_reference_p95_m,
  };
}

const studies = [];
const runtimeHash = await current.receiverModuleSha256();
const previousHash = previous ? await previous.receiverModuleSha256() : null;
for (const site of ["brux", "jfng"]) {
  const source = load(`logs/gnss-field/storm-2024132/${site}-2024132.json`);
  const windows = load(`logs/gnss-field/velocity-2024132/${site}-1hz-inputs.json`);
  const { source_member, observation } = windows.windows[0];
  checked(source_member);
  const nav = source.inputs.filter(row => row.path.endsWith("_MN.rnx.gz"));
  assert.equal(nav.length, 2);
  const settings = { compare_dual_frequency: true, minimum_elevation_deg: 15, code_residual_limit_m: 20 };
  const input = { ...settings, observation: checked(observation).toString("utf8"),
    navigation: nav.map(row => gunzipSync(checked(row)).toString("utf8")), static_reference: source.reference };
  const solve = (runtime, digest, options) => runtime.calculateSimulationCore("solve_gnss_rinex_observations", {
    input: { ...input, ...options }, runtime_wasm_sha256: digest,
  });
  const baseline = solve(current, runtimeHash, {});
  const b2i = solve(current, runtimeHash, { bds_dual_secondary: "b2i" });
  assert.equal(baseline.available_epochs, b2i.available_epochs);
  assert.deepEqual(baseline.reference_rmse_m, b2i.reference_rmse_m);
  if (previous) {
    const old = solve(previous, previousHash, {});
    assert.deepEqual(baseline.dual_frequency_comparison, old.dual_frequency_comparison);
    assert.deepEqual(baseline.reference_rmse_m, old.reference_rmse_m);
  }
  const b2iReport = report(b2i.dual_frequency_comparison, "C2I/C7I");
  assert(b2iReport.satellite_epochs_used > 0);
  assert(b2iReport.common_reference_epochs > 0);
  const smoothingSettings = {
    bds_dual_secondary: "b2i", dual_carrier_smoothing_window_s: 120, dual_phase_doppler_limit_m: 2,
    observation_archive_name: basename(source_member.path),
  };
  const smoothed = solve(current, runtimeHash, smoothingSettings).dual_frequency_comparison;
  const b2iSmoothed = smoothed.rows.flatMap(row => row.pairs).filter(pair =>
    pair.codes.join("/") === "C2I/C7I" && pair.smoothed_ionosphere_free != null).length;
  assert(b2iSmoothed > 0);
  studies.push({ station: source.station, site_scope: "fixed surveyed antenna reference point",
    source_member, observation, nav, reference: source.reference, settings,
    recorded_epochs: baseline.dual_frequency_comparison.total_epochs,
    default_comparison_identical_to_previous: previous ? true : null,
    bds_b1i_b3i: report(baseline.dual_frequency_comparison, "C2I/C6I"), bds_b1i_b2i: b2iReport,
    bds_b1i_b2i_carrier_smoothing: { settings: smoothingSettings, b2i_smoothed_satellite_epochs: b2iSmoothed,
      ...smoothed.ionosphere_free_carrier_smoothing } });
}
writeFileSync(output, JSON.stringify({ provenance: "derived", current_wasm_sha256: runtimeHash,
  previous_wasm_sha256: previousHash, error_order: ["horizontal", "vertical_absolute", "spatial"],
  dynamic_position_errors: null, reason: "fixed-station observations and reference points", studies }, null, 2) + "\n");
