import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gunzipSync } from "node:zlib";
import * as current from "../../../viewer/web/reports/navigation-core.mjs";

const [output, previousLoader] = process.argv.slice(2);
assert(output, "provide an output JSON path");
const previous = previousLoader ? await import(pathToFileURL(resolve(previousLoader))) : null;
const load = path => JSON.parse(readFileSync(path, "utf8"));
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const checked = input => {
  const bytes = readFileSync(input.path);
  assert.equal(sha(bytes), input.sha256, input.path);
  return bytes;
};

function gpsRecordsOnly(source) {
  const lines = source.trimEnd().split(/\r?\n/);
  const headerEnd = lines.findIndex(line => line.slice(60).trim() === "END OF HEADER");
  assert(headerEnd >= 0);
  const result = lines.slice(0, headerEnd + 1);
  for (let i = headerEnd + 1; i < lines.length;) {
    const epoch = lines[i++];
    assert(/^>/.test(epoch) && /[01]/.test(epoch[31]));
    const count = Number(epoch.slice(32, 35));
    const records = lines.slice(i, i + count);
    assert.equal(records.length, count);
    assert(records.every(line => /^[A-Z][0-9]{2}/.test(line)));
    const gps = records.filter(line => line.startsWith("G"));
    result.push(epoch.slice(0, 32) + String(gps.length).padStart(3) + epoch.slice(35), ...gps);
    i += count;
  }
  return result.join("\n") + "\n";
}

function originalCnavRecords(products) {
  const records = new Map();
  const field = (line, n) => {
    const raw = line.slice(4 + 19 * n, 23 + 19 * n).trim();
    return raw ? Number(raw.replace(/D/i, "e")) : null;
  };
  for (const text of products) {
    const lines = text.split(/\r?\n/);
    for (let i = 0; i < lines.length; ++i) {
      const id = /^> EPH (G\d{2}) CNAV\s*$/.exec(lines[i])?.[1];
      if (!id) continue;
      const [year, month, day, hour, minute, second] = lines[i + 1].slice(4, 23).split(/\s+/).map(Number);
      const toe = Date.UTC(year, month - 1, day, hour, minute, second) / 1000 - 315964800;
      const tx = Math.floor(toe / 604800) * 604800 + field(lines[i + 9], 0);
      const key = `${id}/${toe}/${tx}`;
      const metadata = [field(lines[i + 7], 1), field(lines[i + 7], 2), field(lines[i + 8], 0), field(lines[i + 8], 1)];
      records.set(key, [...(records.get(key) ?? []), metadata]);
    }
  }
  return records;
}

function summarize(civil, originals) {
  const branch = civil.dual_frequency_comparison;
  const cohorts = new Set();
  const satellites = new Set();
  const broadcasts = new Set();
  const reasons = {};
  let corrected = 0;
  let used = 0;
  let maxEquationResidual = 0;
  for (const row of branch.rows) for (const pair of row.pairs) {
    assert(pair.satellite.startsWith("G"));
    cohorts.add(pair.codes.join("/"));
    const evidence = pair.ionosphere_free_gps_cnav;
    if (!evidence) {
      const reason = pair.ionosphere_free_reason;
      reasons[reason] = (reasons[reason] ?? 0) + 1;
      continue;
    }
    const key = `${pair.satellite}/${evidence.toe_gps_s}/${evidence.transmission_gps_s}`;
    assert(evidence.transmission_gps_s <= row.gps_seconds + row.gps_picoseconds * 1e-12);
    assert(originals.get(key)?.some(([health, tgd, l1, l2]) => (health & 6) === 0
      && tgd === evidence.tgd_s && l1 === evidence.l1ca_isc_s && l2 === evidence.l2c_isc_s), key);
    const gamma = (77 / 60) ** 2;
    const expected = evidence.tgd_s - (evidence.l2c_isc_s - gamma * evidence.l1ca_isc_s) / (1 - gamma);
    maxEquationResidual = Math.max(maxEquationResidual, Math.abs(expected - pair.ionosphere_free_group_delay_s));
    broadcasts.add(key);
    corrected++;
    if (pair.ionosphere_free_used) {
      used++;
      satellites.add(pair.satellite);
    }
  }
  assert.equal(cohorts.size, 1);
  assert(used > 0 && branch.common_reference_epochs > 0);
  assert(maxEquationResidual < 1e-19, "civil clock correction differs from IS-GPS-200N");
  return {
    gps_pair: [...cohorts][0], recorded_epochs: branch.total_epochs, paired_epochs: branch.paired_code_epochs,
    mono_available_epochs: branch.mono_available_epochs, ionosphere_free_available_epochs: branch.ionosphere_free_available_epochs,
    common_reference_epochs: branch.common_reference_epochs,
    mono_reference_p95_m: branch.mono_reference_p95_m, ionosphere_free_reference_p95_m: branch.ionosphere_free_reference_p95_m,
    corrected_satellite_epochs: corrected, used_satellite_epochs: used, used_satellites: [...satellites].sort(),
    distinct_verified_cnav_records: broadcasts.size, max_is_gps_200n_equation_residual_s: maxEquationResidual,
    missing_correction_counts: reasons,
  };
}

const runtimeHash = await current.receiverModuleSha256();
const previousHash = previous ? await previous.receiverModuleSha256() : null;
const studies = [];
for (const site of ["brux", "jfng"]) {
  const source = load(`logs/gnss-field/storm-2024132/${site}-2024132.json`);
  const { source_member, observation } = load(`logs/gnss-field/velocity-2024132/${site}-1hz-inputs.json`).windows[0];
  checked(source_member);
  const nav = source.inputs.filter(input => input.path.endsWith("_MN.rnx.gz"));
  assert.equal(nav.length, 2);
  const navigation = nav.map(input => gunzipSync(checked(input)).toString("utf8"));
  const settings = { compare_dual_frequency: true, minimum_elevation_deg: 15, code_residual_limit_m: 20 };
  const recorded = checked(observation).toString("ascii");
  const input = { ...settings, observation: recorded, navigation, static_reference: source.reference };
  const solve = (runtime, digest, options) => runtime.calculateSimulationCore("solve_gnss_rinex_observations", {
    input: { ...input, ...options }, runtime_wasm_sha256: digest,
  });
  if (previous) {
    const legacy = solve(previous, previousHash, {});
    const defaultResult = solve(current, runtimeHash, {});
    assert.deepEqual(defaultResult.epochs, legacy.epochs);
    assert.deepEqual(defaultResult.dual_frequency_comparison, legacy.dual_frequency_comparison);
  }
  const gpsOnly = gpsRecordsOnly(recorded);
  const civil = solve(current, runtimeHash, { observation: gpsOnly, gps_dual_civil: true });
  const summary = summarize(civil, originalCnavRecords(navigation));
  studies.push({ station: source.station, source_member, observation, gps_only_observation_sha256: sha(gpsOnly), nav,
    reference: source.reference, settings, default_comparison_identical_to_previous: previous ? true : null, ...summary });
}
writeFileSync(output, JSON.stringify({ provenance: "derived", current_wasm_sha256: runtimeHash,
  previous_wasm_sha256: previousHash, error_order: ["horizontal", "vertical_absolute", "spatial"],
  dynamic_position_errors: null, reason: "fixed-station observations and reference points", studies }, null, 2) + "\n");
