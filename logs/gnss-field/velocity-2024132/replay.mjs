import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [station, profile = "30s", outputPath, cadenceMode = "header"] = process.argv.slice(2);
assert(["brux", "delft", "jfng"].includes(station));
assert(["30s", "1hz"].includes(profile));
assert(["header", "archive"].includes(cadenceMode));
const archive = "logs/gnss-field/velocity-2024132/";
const sourcePath = `logs/gnss-field/storm-2024132/${station}-2024132.json`;
const load = path => JSON.parse(readFileSync(path, "utf8"));
const evidence = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
const source = load(sourcePath);
for (const item of source.inputs) assert.equal(evidence(item.path).sha256, item.sha256);
const runtimeHash = await receiverModuleSha256();
assert.match(runtimeHash, /^[a-f0-9]{64}$/);
const nav = source.inputs.filter(row => row.path.endsWith("_MN.rnx.gz")).map(row => row.path);
assert.equal(nav.length, 2);
const processedManifest = profile === "1hz" ? archive + `${station}-1hz-inputs.json` : null;
const weatherPath = station === "delft" && profile === "1hz"
  ? "logs/gnss-field/storm-2024132/delft-2024132-weather.json" : null;
const weatherRecords = weatherPath ? load(weatherPath).weather.map(row => row.model_input) : null;
const windows = processedManifest
  ? load(processedManifest).windows
  : [{ name: "all", observation: source.inputs.find(row => row.path.endsWith(".rnx")), cadence_s: 30 }];
for (const window of windows) {
  assert.equal(evidence(window.observation.path).sha256, window.observation.sha256);
  if (window.source_member) assert.equal(evidence(window.source_member.path).sha256, window.source_member.sha256);
}

const settings = {
  gps_ionosphere: true, bds_ionosphere: true, minimum_elevation_deg: 15, fallback_elevation_deg: 5,
  code_residual_limit_m: 20, tdcp_residual_limit_m: 0.15,
};
const shared = {
  ...settings, static_reference: source.reference,
  navigation: nav.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
};
const rad = Math.PI / 180;
const latitude = source.reference.latitude_deg * rad;
const longitude = source.reference.longitude_deg * rad;
const up = [Math.cos(latitude) * Math.cos(longitude), Math.cos(latitude) * Math.sin(longitude), Math.sin(latitude)];
function components(vector) {
  if (!vector) return null;
  const speed = Math.hypot(...vector);
  const vertical = vector.reduce((sum, value, i) => sum + value * up[i], 0);
  return [Math.sqrt(Math.max(0, speed ** 2 - vertical ** 2)), Math.abs(vertical), speed];
}

function stats(values) {
  if (!values.length) return null;
  const sorted = values.slice().sort((a, b) => a - b);
  return {
    n: values.length, p50: sorted[Math.ceil(values.length * 0.5) - 1],
    p95: sorted[Math.ceil(values.length * 0.95) - 1],
    rmse: Math.sqrt(values.reduce((sum, value) => sum + value ** 2, 0) / values.length),
    max: sorted.at(-1),
  };
}
function score(vectors) {
  const usable = vectors.filter(Boolean);
  return {
    horizontal_m_s: stats(usable.map(row => row[0])),
    vertical_absolute_m_s: stats(usable.map(row => row[1])),
    spatial_m_s: stats(usable.map(row => row[2])),
  };
}
function countsBy(rows, reason) {
  const counts = {};
  for (const row of rows) {
    const key = reason(row);
    counts[key] = (counts[key] ?? 0) + 1;
  }
  return counts;
}
function solve(observation, correctDoppler, dopplerGate, troposphere = null, observation_archive_name) {
  const result = calculateSimulationCore("solve_gnss_rinex_observations", {
    input: {
      ...shared, observation, correct_doppler_atmosphere: correctDoppler,
      tdcp_doppler_limit_m: dopplerGate, troposphere, observation_archive_name,
    },
    runtime_wasm_sha256: runtimeHash,
  });
  const rows = result.epochs.map(epoch => {
    const velocity = epoch.ranges.filter(range => range.doppler_used);
    return {
      time: [epoch.gps_seconds, epoch.gps_picoseconds],
      clock: epoch.reference_epoch?.source ?? null,
      position: epoch.position_ecef_m,
      observation_counts: {
        doppler: epoch.ranges.filter(range => range.observed_doppler_hz != null).length,
        phase: epoch.ranges.filter(range => range.observed_carrier_phase != null).length,
      },
      corrected_rates: epoch.velocity.ecef_m_s
        ? velocity.flatMap(range => range.atmospheric_range_rate_m_s != null ? [range.atmospheric_range_rate_m_s] : [])
        : [],
      doppler_geometry: JSON.stringify(velocity.map(range =>
        [range.id, range.code, range.ephemeris_toe_gps_s, range.emission_gps_s, range.satellite_ecef_at_emission_m])),
      doppler: components(epoch.velocity.ecef_m_s),
      doppler_status: [epoch.velocity.status, epoch.velocity.reason],
      tdcp: components(epoch.tdcp?.average_velocity_ecef_m_s),
      tdcp_geometry: JSON.stringify(epoch.ranges.filter(range => range.tdcp_residual_m != null)
        .map(range => [range.id, range.code, range.ephemeris_toe_gps_s, range.emission_gps_s])),
      tdcp_status: [epoch.tdcp.status, epoch.tdcp.reason],
      tdcp_interval_s: epoch.tdcp.interval_s,
    };
  });
  const diagnostic = result.field_validation;
  assert.equal(diagnostic.reference_source, "surveyed_static");
  assert.equal(result.velocity_epochs, rows.filter(row => row.doppler != null).length);
  assert.equal(result.tdcp.available_intervals, rows.filter(row => row.tdcp != null).length);
  assert.equal(result.tdcp.reference_intervals, result.tdcp.available_intervals);
  return { rows, availability: diagnostic.availability, tdcp: result.tdcp, troposphere: result.troposphere,
    archiveCadence: result.rinex_archive_cadence ?? null,
    atmosphereAudit: result.doppler_atmosphere ?? null };
}

function compareDelftPhaseWeather(observation, original) {
  const alternatives = {
    pressure_only: weatherRecords.map(({ temperature_k, vapor_pressure_hpa, ...pressure }) => pressure),
    pressure_temperature_humidity: weatherRecords,
  };
  return Object.fromEntries(Object.entries(alternatives).map(([mode, weather]) => {
    const branch = solve(observation, false, null, weather);
    assert(branch.troposphere.hydrostatic_epochs > 0);
    assert.equal(branch.rows.length, original.rows.length);
    const pairs = [[], []];
    let changedGeometry = 0;
    for (const [index, row] of branch.rows.entries()) {
      const before = original.rows[index];
      assert.deepEqual(row.time, before.time);
      if (!row.tdcp || !before.tdcp) continue;
      if (row.tdcp_geometry !== before.tdcp_geometry
        || row.tdcp_interval_s !== before.tdcp_interval_s) {
        changedGeometry++;
        continue;
      }
      pairs[0].push(before.tdcp);
      pairs[1].push(row.tdcp);
    }
    return [mode, {
      troposphere: branch.troposphere, tdcp: branch.tdcp,
      changed_geometry_intervals: changedGeometry, common_compared_intervals: pairs[0].length,
      matched_no_weather: score(pairs[0]), matched_with_weather: score(pairs[1]),
    }];
  }));
}

function compareWindow(window) {
  const observation = readFileSync(window.observation.path, "utf8");
  const originalFilename = cadenceMode === "archive" && window.source_member ? basename(window.source_member.path) : undefined;
  const plain = solve(observation, false, null, null, originalFilename);
  const corrected = solve(observation, true, null, null, originalFilename);
  const guarded = profile === "1hz" ? solve(observation, false, 0.15, null, originalFilename) : null;
  assert.equal(plain.rows.length, corrected.rows.length);
  if (guarded) assert.equal(guarded.rows.length, plain.rows.length);
  const ratePairs = [[], []];
  const tdcpPairs = [[], []];
  let changedRateGeometry = 0;
  for (const [index, before] of plain.rows.entries()) {
    const after = corrected.rows[index];
    assert.deepEqual(before.time, after.time);
    assert.deepEqual(before.position, after.position);
    if (before.doppler && after.doppler && after.corrected_rates.length) {
      if (before.doppler_geometry !== after.doppler_geometry) changedRateGeometry++;
      else {
        ratePairs[0].push(before.doppler);
        ratePairs[1].push(after.doppler);
      }
    }
    if (guarded) {
      const screened = guarded.rows[index];
      assert.deepEqual(before.time, screened.time);
      assert.deepEqual(before.position, screened.position);
      if (before.tdcp && screened.tdcp) {
        tdcpPairs[0].push(before.tdcp);
        tdcpPairs[1].push(screened.tdcp);
      }
    }
  }
  const applied = corrected.rows.flatMap(row => row.corrected_rates);
  const audit = corrected.atmosphereAudit;
  if (audit) {
    assert.equal(audit.assessed_epochs, corrected.rows.length);
    assert.equal(Object.values(audit.epoch_status_counts).reduce((count, epochs) => count + epochs, 0),
      audit.assessed_epochs);
    assert.equal(audit.applied_satellite_epochs, applied.length);
    assert.equal(audit.static_reference.paired_epochs, ratePairs[0].length);
  }
  const interval = plain.rows.filter(row => row.tdcp_interval_s != null).map(row => row.tdcp_interval_s);
  const summary = {
    window_name: window.name, cadence_s: window.cadence_s, recorded_epochs: plain.rows.length,
    ...(cadenceMode === "archive" ? { verified_archive_cadence: corrected.archiveCadence } : {}),
    first_gps: plain.rows[0].time, last_gps: plain.rows.at(-1).time,
    clock_source_epochs: countsBy(plain.rows, row => row.clock ?? "unavailable"),
    epochs_with_recorded_doppler: plain.rows.filter(row => row.observation_counts.doppler > 0).length,
    epochs_with_recorded_phase: plain.rows.filter(row => row.observation_counts.phase > 0).length,
    availability: plain.availability,
    broadcast_atmosphere_rate: {
      epochs_with_applied_rate: corrected.rows.filter(row => row.corrected_rates.length).length,
      applied_satellite_epochs: applied.length, absolute_rate_m_s: stats(applied.map(Math.abs)),
      changed_geometry_epochs: changedRateGeometry,
      native_eligibility: audit,
      common_compared_epochs: ratePairs[0].length,
      matched_before: score(ratePairs[0]), matched_after: score(ratePairs[1]),
    },
    instantaneous_doppler: {
      before: score(plain.rows.map(row => row.doppler)), after: score(corrected.rows.map(row => row.doppler)),
      status_reasons: countsBy(plain.rows, row => row.doppler_status.join("/")),
    },
    tdcp: {
      intervals_s: stats(interval),
      intervals_greater_than_one_second: interval.filter(seconds => seconds > 1).length,
      sub_microsecond_overshoot_intervals: plain.rows
        .filter(row => row.tdcp_interval_s > 1 && row.tdcp_interval_s <= 1.000001)
        .map(row => ({ time_gps: row.time, interval_s: row.tdcp_interval_s, tdcp_status: row.tdcp_status,
          spatial_speed_m_s: row.tdcp?.[2] ?? null })),
      original: plain.tdcp, doppler_guard: guarded?.tdcp ?? null,
      original_status_reasons: countsBy(plain.rows, row => row.tdcp_status.join("/")),
      doppler_guard_status_reasons: guarded ? countsBy(guarded.rows, row => row.tdcp_status.join("/")) : null,
      common_compared_intervals: tdcpPairs[0].length,
      matched_without_guard: score(tdcpPairs[0]), matched_with_guard: score(tdcpPairs[1]),
      weather_configurations: weatherRecords ? compareDelftPhaseWeather(observation, plain) : null,
    },
  };
  return summary;
}

const results = windows.map(compareWindow);
const paths = [sourcePath, ...nav, ...(processedManifest ? [processedManifest] : []), ...(weatherPath ? [weatherPath] : []),
  ...windows.flatMap(window => [window.observation.path, ...(window.source_member ? [window.source_member.path] : [])])];
const output = {
  station: source.station, observation_day_gpst: source.observation_day_gpst,
  provenance: "derived", runtime_wasm_sha256: runtimeHash, source_files: paths.map(evidence),
  reference: "Nominal motionless surveyed antenna point in ECEF. No independent dynamic velocity or reference covariance.",
  settings: { ...settings, tdcp_doppler_comparison_limit_m: profile === "1hz" ? 0.15 : null, navigation_received_at: null },
  windows: results,
};
writeFileSync(outputPath ?? `${archive}${station}-${profile}.json`, JSON.stringify(output, null, 2) + "\n");
for (const row of results) console.log(station, row.window_name, "epochs", row.recorded_epochs,
  "Doppler", row.instantaneous_doppler.before.spatial_m_s, "TDCP", row.tdcp.original.available_intervals,
  row.tdcp.doppler_guard?.available_intervals, "rates", row.broadcast_atmosphere_rate.epochs_with_applied_rate);
