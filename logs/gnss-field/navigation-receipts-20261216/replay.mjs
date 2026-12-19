import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gunzipSync } from "node:zlib";
import * as current from "../../../viewer/web/reports/navigation-core.mjs";

const [output, previousPath = "target/before-navigation-receipts/navigation-core.mjs"] = process.argv.slice(2);
assert(output, "provide an output report path");
const previous = await import(pathToFileURL(resolve(previousPath)));
const currentHash = await current.receiverModuleSha256();
const previousHash = await previous.receiverModuleSha256();
assert(currentHash && previousHash && currentHash !== previousHash);
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const solve = (input, module = current, runtime_wasm_sha256 = currentHash) =>
  module.calculateSimulationCore("solve_gnss_rinex_observations", { input, runtime_wasm_sha256 });

function checked(file) {
  const bytes = readFileSync(file.path);
  assert.equal(hash(bytes), file.sha256, file.path);
  return bytes;
}

function load(station) {
  const indexPath = `logs/gnss-field/storm-2024132/${station}-2024075.json`;
  const indexBytes = readFileSync(indexPath);
  const index = JSON.parse(indexBytes);
  const files = index.inputs;
  files.forEach(checked);
  const observation = files.find(file => file.path.endsWith(".rnx"));
  const navigation = files.filter(file => /_MN\.rnx\.gz$/.test(file.path)).sort((a, b) => a.path.localeCompare(b.path));
  assert.equal(navigation.length, 2);
  const { latitude_deg, longitude_deg, ellipsoid_height_m } = index.reference;
  const input = {
    observation: checked(observation).toString("utf8"),
    navigation: navigation.map(file => gunzipSync(checked(file)).toString("utf8")),
    gps_ionosphere: true, bds_ionosphere: true, minimum_elevation_deg: 15, code_residual_limit_m: 20,
    same_toe_orbit_limit_m: 1000, pre_toe_orbit_limit_m: 1000,
    static_reference: { latitude_deg, longitude_deg, ellipsoid_height_m },
  };
  return { input, files: [{ path: indexPath, sha256: hash(indexBytes) }, ...files] };
}

function receipts(navigation, arrival) {
  return { schema: "leopnt.rinex-navigation-receipts/v1", diagnostic: true,
    time_source: "controlled input availability schedule; GNSS archives do not contain receiver arrival records",
    files: navigation.map((text, index) => ({ sha256: hash(text), available_gps_s: arrival[index] })) };
}

function scored(row) {
  return [row.gps_seconds, row.gps_picoseconds, row.reference_epoch, row.position_ecef_m,
    row.reference_error, row.gps_ionosphere, row.bds_ionosphere, row.ranges.filter(range => range.used)
      .map(range => [range.id, range.code, range.ephemeris_toe_gps_s, range.ephemeris_file_available_gps_s,
        range.satellite_ecef_at_emission_m, range.ionospheric_delay_m])];
}

function p95(rows) {
  const values = rows.flatMap(row => row.reference_error?.spatial_m ?? []).sort((a, b) => a - b);
  return values[Math.ceil(values.length * 0.95) - 1] ?? null;
}

const delft = load("delft");
const archive = solve(delft.input);
const old = solve(delft.input, previous, previousHash);
assert.equal(archive.epochs.length, 2880);
assert.deepEqual(archive.epochs.map(scored), old.epochs.map(scored));
const firstEpoch = archive.epochs[0].gps_seconds;
const boundaryEpoch = archive.epochs.find(row => {
  const time = row.reference_epoch;
  return time && row.gps_seconds >= firstEpoch + 3600 && row.gps_picoseconds === 0
    && time.gps_seconds === row.gps_seconds - 1 && time.gps_picoseconds > 999_999_900_000
    && time.gps_seconds + time.gps_picoseconds * 1e-12 === row.gps_seconds;
});
assert(boundaryEpoch, "no real RINEX clock correction crosses the floating-point receipt boundary");
const earlierFileArrival = firstEpoch - 1;
const laterFileArrival = boundaryEpoch.gps_seconds;
const priorOnly = { ...delft.input, navigation: delft.input.navigation.slice(0, 1) };
const noReceipt = solve({ ...delft.input,
  navigation_receipts: receipts(delft.input.navigation, [earlierFileArrival, null]) });
const earlier = solve({ ...priorOnly, navigation_receipts: receipts(priorOnly.navigation, [earlierFileArrival]) });
assert.equal(noReceipt.navigation_receipts.excluded_files_without_receipt, 1);
assert.deepEqual(noReceipt.epochs.map(scored), earlier.epochs.map(scored));
const arrival = receipts(delft.input.navigation, [earlierFileArrival, laterFileArrival]);
const delayed = solve({ ...delft.input, navigation_receipts: arrival });
assert.equal(delayed.navigation_receipts.epochs_without_reception_time, 0);
assert.equal(delayed.navigation_availability, "receipt_manifest_file_availability");
let preReceiptEpochs = 0;
let preReceiptFixes = 0;
let afterReceiptFixes = 0;
let fixesUsingCurrentFile = 0;
for (const [index, row] of delayed.epochs.entries()) {
  const time = row.reference_epoch;
  assert(time);
  const reached = timestamp => timestamp - time.gps_seconds <= time.gps_picoseconds * 1e-12;
  for (const range of row.ranges) {
    const available = range.ephemeris_file_available_gps_s;
    if (range.used) assert.equal(typeof available, "number");
    for (const evidence of [available, range.broadcast_health_exclusion?.file_available_gps_s,
      range.broadcast_orbit_exclusion?.selected_file_available_gps_s,
      range.broadcast_orbit_exclusion?.earlier_file_available_gps_s].filter(value => value != null)) {
      assert(reached(evidence));
    }
  }
  if (!reached(laterFileArrival)) {
    assert.deepEqual(scored(row), scored(earlier.epochs[index]));
    preReceiptEpochs++;
    preReceiptFixes += Number(row.position_ecef_m != null);
  } else {
    afterReceiptFixes += Number(row.position_ecef_m != null);
    fixesUsingCurrentFile += Number(row.ranges.some(range => range.used && range.ephemeris_file_available_gps_s === laterFileArrival));
  }
}
assert(preReceiptFixes > 0 && fixesUsingCurrentFile > 0);
const manifestWithWrongDigest = structuredClone(arrival);
manifestWithWrongDigest.files[1].sha256 = "0".repeat(64);
assert.throws(() => solve({ ...delft.input, navigation_receipts: manifestWithWrongDigest }), /SHA-256/);

const brux = load("brux");
const bruxArchive = solve(brux.input);
const bruxReceipt = solve({ ...brux.input, navigation_receipts: receipts(brux.input.navigation,
  [earlierFileArrival, earlierFileArrival]) });
assert.equal(bruxReceipt.navigation_receipts.epochs_without_reception_time, 2880);
assert.equal(bruxReceipt.available_epochs, 0);
assert(bruxReceipt.epochs.every(row => row.position_ecef_m === null && row.rank === 0
  && row.ranges.every(range => range.corrected_pseudorange_m === null)));
assert(bruxArchive.available_epochs > 0);

const result = {
  schema: "leopnt.navigation_receipt_replay/v1", diagnostic: true,
  runtime_wasm_sha256: currentHash, previous_wasm_sha256: previousHash, observation_day_gpst: "2024-03-15",
  actual_receipt_times: null, dynamic_accuracy: null,
  delft: { source_archives: delft.files, default_matches_previous: true, receipt_manifest: arrival,
    unknown_file_exclusion_matches_physically_omitting_file: true, digest_mismatch_rejected: true,
    recorded_epochs: archive.epochs.length, original_archive_fixes: archive.available_epochs,
    original_archive_spatial_p95_m: p95(archive.epochs), unknown_file_excluded_fixes: noReceipt.available_epochs,
    delayed_file_spatial_p95_m: p95(delayed.epochs), before_later_file_receipt_epochs: preReceiptEpochs,
    before_later_file_receipt_fixes: preReceiptFixes, after_later_file_receipt_fixes: afterReceiptFixes,
    fixes_using_current_file: fixesUsingCurrentFile,
    boundary_epoch: { nominal_gps_seconds: boundaryEpoch.gps_seconds, reference_epoch: boundaryEpoch.reference_epoch,
      picoseconds_before_input_availability: 1e12 - boundaryEpoch.reference_epoch.gps_picoseconds } },
  brux: { source_archives: brux.files, recorded_epochs: bruxReceipt.epochs.length,
    original_archive_fixes: bruxArchive.available_epochs, receipt_bound_fixes: bruxReceipt.available_epochs,
    epochs_without_reception_time: bruxReceipt.navigation_receipts.epochs_without_reception_time },
};
writeFileSync(output, JSON.stringify(result, null, 2) + "\n");
console.log("Delft", archive.available_epochs, "archive fixes", noReceipt.available_epochs,
  "with unknown file excluded", preReceiptFixes, afterReceiptFixes, "before/after current-file receipt",
  fixesUsingCurrentFile, "with current file; BRUX", bruxArchive.available_epochs, "archive fixes -> receipt-bound 0");
