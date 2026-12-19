import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gunzipSync } from "node:zlib";
import * as current from "../../../viewer/web/reports/navigation-core.mjs";

const [output, beforeModule = "target/before-weather-availability/navigation-core.mjs"] = process.argv.slice(2);
assert(output, "provide a report output path");
const previous = await import(pathToFileURL(resolve(beforeModule)));
const runtimeWasmSha256 = await current.receiverModuleSha256();
const previousWasmSha256 = await previous.receiverModuleSha256();
assert(runtimeWasmSha256 && previousWasmSha256);
assert.notEqual(runtimeWasmSha256, previousWasmSha256);

const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
function readArchive(path) {
  const bytes = readFileSync(path);
  return { content: JSON.parse(bytes), receipt: { path, sha256: sha256(bytes) } };
}
function checked(file) {
  const bytes = readFileSync(file.path);
  assert.equal(sha256(bytes), file.sha256, file.path);
  return bytes;
}
const solve = (module, digest, input) => module.calculateSimulationCore("solve_gnss_rinex_observations", {
  input,
  runtime_wasm_sha256: digest,
});

function position(row) {
  return [row.gps_seconds, row.gps_picoseconds, row.reference_epoch, row.position_ecef_m,
    row.reference_error, row.ranges.filter(range => range.used).map(range => [range.id, range.code,
      range.ephemeris_toe_gps_s, range.satellite_ecef_at_emission_m, range.tropospheric_delay])];
}

function comparePositions(result, reference, agreement) {
  assert.deepEqual([result.gps_seconds, result.gps_picoseconds, result.reference_epoch],
    [reference.gps_seconds, reference.gps_picoseconds, reference.reference_epoch]);
  assert.equal(Boolean(result.position_ecef_m), Boolean(reference.position_ecef_m));
  if (!result.position_ecef_m) return;
  const geometry = row => row.ranges.filter(range => range.used)
    .map(range => [range.id, range.code, range.ephemeris_toe_gps_s]);
  if (JSON.stringify(geometry(result)) !== JSON.stringify(geometry(reference))) {
    agreement.different_geometry_epochs++;
    return;
  }
  const distance = Math.hypot(...result.position_ecef_m.map((value, i) => value - reference.position_ecef_m[i]));
  agreement.common_geometry_epochs++;
  agreement.max_position_difference_m = Math.max(agreement.max_position_difference_m ?? 0, distance);
}

function p95(values) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.ceil(sorted.length * 0.95) - 1] ?? null;
}

function score(rows) {
  const errors = rows.flatMap(row => row.reference_error ?? []);
  return { available_epochs: rows.filter(row => row.position_ecef_m).length, scored_epochs: errors.length,
    horizontal_p95_m: p95(errors.map(error => error.horizontal_m)),
    absolute_vertical_p95_m: p95(errors.map(error => Math.abs(error.up_m))),
    spatial_p95_m: p95(errors.map(error => error.spatial_m)) };
}

const days = [
  ["2024-03-15", "logs/gnss-field/delft-2024075/static-comparison.json",
    "logs/gnss-field/delft-2024075/reference-and-weather.json"],
  ["2024-05-11", "logs/gnss-field/storm-2024132/delft-2024132.json",
    "logs/gnss-field/storm-2024132/delft-2024132-weather.json"],
];
const results = [];
for (const [date, sitePath, weatherPath] of days) {
  const site = readArchive(sitePath);
  const weatherArchive = readArchive(weatherPath);
  const files = site.content.inputs ?? site.content.input_files;
  const archives = [...new Map([...files, ...(weatherArchive.content.input_files ?? [])]
    .map(file => [file.path, file])).values()];
  archives.forEach(checked);
  const observation = files.find(file => file.path.endsWith(".rnx"));
  const navigation = files.filter(file => /_(MN|GN)\.rnx\.gz$/.test(file.path));
  assert.equal(navigation.length, 2);
  const input = {
    observation: checked(observation).toString("utf8"),
    navigation: navigation.map(file => gunzipSync(checked(file)).toString("utf8")),
    gps_ionosphere: true, bds_ionosphere: true, minimum_elevation_deg: 15, code_residual_limit_m: 20,
    same_toe_orbit_limit_m: 1000, pre_toe_orbit_limit_m: 1000,
    static_reference: site.content.reference ?? weatherArchive.content.reference_arp,
  };
  const weather = weatherArchive.content.weather.map(({ model_input }) => model_input);
  assert.equal(weather.length, 26);
  const noWeather = solve(current, runtimeWasmSha256, input);
  const archiveInput = { ...input, troposphere: weather };
  const baseline = solve(current, runtimeWasmSha256, archiveInput);
  const before = solve(previous, previousWasmSha256, archiveInput);
  assert.equal(baseline.epochs.length, 2880);
  assert.equal(baseline.troposphere.records_expired_at_arrival, 0);
  assert.deepEqual(baseline.epochs.map(position), before.epochs.map(position));

  const midpoint = baseline.epochs[Math.floor(baseline.epochs.length / 2)].gps_seconds;
  const expiredIndex = weather.findIndex(record =>
    record.valid_from_gps_s <= midpoint && midpoint < record.valid_until_gps_s);
  assert(expiredIndex >= 0);
  // These arrival times are deliberate scenario settings. All measured weather values and validity intervals are reused.
  const delaySeconds = 900;
  const delayed = weather.map((record, index) => ({ ...record, available_gps_s: index === expiredIndex
    ? record.valid_until_gps_s : record.available_gps_s + delaySeconds }));
  const expectedExpired = delayed.filter(record => record.available_gps_s >= record.valid_until_gps_s).length;
  const lateInput = { ...input, troposphere: delayed };
  assert.throws(() => solve(previous, previousWasmSha256, lateInput), /气象记录需要来源/);
  const replay = solve(current, runtimeWasmSha256, lateInput);
  assert.equal(replay.troposphere.records_expired_at_arrival, expectedExpired);
  const rejections = {};
  let retainedEpochs = 0;
  let fallbackEpochs = 0;
  const positionAgreement = () => ({ common_geometry_epochs: 0, different_geometry_epochs: 0, max_position_difference_m: null });
  const retainedAgreement = positionAgreement();
  const fallbackAgreement = positionAgreement();
  for (const [index, result] of replay.epochs.entries()) {
    const epoch = result.reference_epoch;
    assert(epoch, "Delft observation should have an independent reception epoch");
    const reached = threshold => threshold - epoch.gps_seconds <= epoch.gps_picoseconds * 1e-12;
    const intervals = delayed.filter(record => reached(record.valid_from_gps_s) && !reached(record.valid_until_gps_s));
    const available = intervals.filter(record => reached(record.available_gps_s));
    if (available.length !== 1) {
      const reason = intervals.length === 0 ? "缺少覆盖本历元的气象有效时段" : available.length === 0
        ? "覆盖本历元的气象记录尚未到达" : "到达且覆盖本历元的气象记录有多条";
      rejections[reason] = (rejections[reason] ?? 0) + 1;
      assert.equal(result.troposphere.weather_selection_rejection, reason);
      assert.equal(result.troposphere.hydrostatic_satellites, 0);
      assert.equal(result.troposphere.wet_satellites, 0);
      assert(result.ranges.every(range => range.tropospheric_delay == null));
      comparePositions(result, noWeather.epochs[index], fallbackAgreement);
      fallbackEpochs++;
    } else {
      assert.equal(result.troposphere.weather_available_gps_s, available[0].available_gps_s);
      comparePositions(result, baseline.epochs[index], retainedAgreement);
      retainedEpochs++;
    }
  }
  assert(retainedEpochs > 0 && fallbackEpochs > 0);
  assert.deepEqual(replay.troposphere.weather_selection_rejections, rejections);
  const report = { date_gpst: date, source_archives: [site.receipt, weatherArchive.receipt, ...archives],
    delay_scenario: { ordinary_records_added_delay_seconds: delaySeconds, expired_record_index: expiredIndex,
      expired_record_original: weather[expiredIndex], expired_record_scenario_arrival_gps_s: delayed[expiredIndex].available_gps_s },
    previous_build_rejected_late_input: true, default_position_and_geometry_identical_to_previous: true,
    epochs_with_selected_weather: retainedEpochs, epochs_without_selected_weather: fallbackEpochs,
    common_geometry_position_agreement: { original_weather: retainedAgreement, no_weather: fallbackAgreement },
    troposphere: replay.troposphere,
    position_metrics: { no_weather: score(noWeather.epochs), archive_weather: score(baseline.epochs),
      diagnostic_delayed_arrival: score(replay.epochs) } };
  results.push(report);
  console.log(date, "retained", retainedEpochs, "weather unavailable", fallbackEpochs,
    "expired at arrival", expectedExpired, JSON.stringify(report.position_metrics));
}
writeFileSync(output, JSON.stringify({ schema: "leopnt.weather_availability_replay/v1", diagnostic: true,
  station: "DLF100NLD", runtime_wasm_sha256: runtimeWasmSha256, previous_wasm_sha256: previousWasmSha256,
  weather_source: "previously verified KNMI Rotterdam Airport observations from NOAA ISD archive",
  timing_scope: "archived observation validity with scenario arrival times",
  actual_live_weather_receipt_times: null, dynamic_accuracy: null, results }, null, 2) + "\n");
