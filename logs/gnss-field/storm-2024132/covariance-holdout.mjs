import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/storm-2024132/";
const read = path => JSON.parse(readFileSync(path, "utf8"));
const evidence = path => ({ path, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") });
const runtime = await receiverModuleSha256();
assert.match(runtime, /^[a-f0-9]{64}$/);
const stations = ["brux", "delft", "jfng"];
// NIST/SEMATECH table for 3 degrees of freedom, 0.95 cumulative probability.
const threshold = 7.815;
const settings = {
  minimum_elevation_deg: 15, fallback_elevation_deg: 5, code_residual_limit_m: 20,
  gps_ionosphere: true, bds_ionosphere: true,
};

function mahalanobisSquared(error, covariance) {
  // Solve L y = error for the lower Cholesky factor of the formal covariance.
  const lower = Array.from({ length: 3 }, () => [0, 0, 0]);
  const white = [];
  for (let i = 0; i < 3; i++) {
    for (let j = 0; j <= i; j++) {
      assert(Math.abs(covariance[i][j] - covariance[j][i]) <= 1e-10);
      const value = covariance[i][j] - lower[i].slice(0, j)
        .reduce((sum, aik, k) => sum + aik * lower[j][k], 0);
      lower[i][j] = i === j ? Math.sqrt(value) : value / lower[j][j];
    }
    const rest = white.reduce((sum, wi, j) => sum + lower[i][j] * wi, 0);
    white.push((error[i] - rest) / lower[i][i]);
  }
  return white.every(Number.isFinite) ? white.reduce((sum, value) => sum + value * value, 0) : null;
}

function p95(values) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.ceil(values.length * 0.95) - 1] ?? null;
}

function coverage(scores, factor = 1) {
  const inside = scores.filter(score => score <= factor * threshold).length;
  return {
    scored_epochs: scores.length,
    covariance_multiplier: factor,
    inside_nominal_95_percent_ellipsoid: inside,
    coverage: scores.length ? inside / scores.length : null,
    ellipse_axis_multiplier: Math.sqrt(factor),
    normalized_squared_error_p95: scores.length ? p95(scores) / factor : null,
    mean_normalized_squared_error: scores.length ?
      scores.reduce((sum, score) => sum + score, 0) / (scores.length * factor) : null,
  };
}

function scalarFit(scores) {
  assert(scores.length > 0);
  return Math.max(1, p95(scores) / threshold);
}

function consecutiveCorrelation(rows) {
  const pairs = rows.slice(1).flatMap((row, i) => {
    const prior = rows[i];
    return prior.marginal_up != null && row.marginal_up != null && row.gps_s - prior.gps_s === 30
      ? [[prior.marginal_up, row.marginal_up]] : [];
  });
  if (pairs.length < 3) return { pair_count: pairs.length, pearson_local_up: null };
  const means = [0, 1].map(col => pairs.reduce((sum, pair) => sum + pair[col], 0) / pairs.length);
  const va = pairs.reduce((sum, [a]) => sum + (a - means[0]) ** 2, 0);
  const vb = pairs.reduce((sum, [, b]) => sum + (b - means[1]) ** 2, 0);
  const cross = pairs.reduce((sum, [a, b]) => sum + (a - means[0]) * (b - means[1]), 0);
  return { pair_count: pairs.length, pearson_local_up: va > 0 && vb > 0 ? cross / Math.sqrt(va * vb) : null };
}

function run(station, day, weather = null) {
  const prefix = `${archive}${station}-2024${day}`;
  const sourcePath = prefix + ".json";
  const priorPath = prefix + "-elevation-fallback-production.json";
  const source = read(sourcePath);
  const prior = read(priorPath);
  for (const row of source.inputs) assert.equal(evidence(row.path).sha256, row.sha256);
  assert.equal(source.station, prior.station);
  const obs = source.inputs.find(input => input.path.endsWith(".rnx")).path;
  const nav = source.inputs.filter(input => input.path.endsWith("_MN.rnx.gz")).map(input => input.path);
  assert.equal(nav.length, 2);
  const result = calculateSimulationCore("solve_gnss_rinex_observations", {
    input: {
      ...settings, observation: readFileSync(obs, "utf8"),
      navigation: nav.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
      static_reference: source.reference,
      troposphere: weather?.input ?? null,
    },
    runtime_wasm_sha256: runtime,
  });
  assert.equal(result.epochs.length, 2880);
  const report = result.field_validation;
  assert.equal(report.reference_source, "surveyed_static");
  if (weather) {
    assert(result.troposphere.hydrostatic_epochs > 0);
    assert.equal(result.troposphere.wet_epochs > 0, weather.includeWet);
  } else {
    assert.deepEqual(report.availability, prior.with_fallback.coverage);
    assert.equal(report.position_errors.p95_m[2], prior.with_fallback.errors.p95_m[2]);
  }
  const lat = source.reference.latitude_deg * Math.PI / 180;
  const lon = source.reference.longitude_deg * Math.PI / 180;
  const up = [Math.cos(lat) * Math.cos(lon), Math.cos(lat) * Math.sin(lon), Math.sin(lat)];
  const availability = { no_position: 0, no_reference: 0, no_formal_covariance: 0, numerical_failure: 0 };
  const rows = result.epochs.map(row => {
    const base = { gps_s: row.gps_seconds, score: null, marginal_up: null };
    if (!row.position_ecef_m) {
      availability.no_position++;
      return base;
    }
    if (!row.reference_error) {
      availability.no_reference++;
      return base;
    }
    const covariance = row.uncertainty.formal_position_covariance_ecef_m2;
    if (!covariance) {
      availability.no_formal_covariance++;
      return base;
    }
    const error = row.position_ecef_m.map((value, i) => value - row.reference_error.reference_ecef_m[i]);
    assert(Math.abs(Math.hypot(...error) - row.reference_error.spatial_m) < 1e-6);
    const score = mahalanobisSquared(error, covariance);
    const upSigma = Math.sqrt(up.reduce((sum, ui, i) => sum + up.reduce(
      (rowSum, uj, j) => rowSum + ui * covariance[i][j] * uj, 0), 0));
    const normalizedUp = row.reference_error.up_m / upSigma;
    if (score == null || !Number.isFinite(normalizedUp)) {
      availability.numerical_failure++;
      return base;
    }
    return {
      ...base, score, marginal_up: normalizedUp, signed_up_error_m: row.reference_error.up_m,
      formal_up_sigma_m: upSigma, fallback: row.elevation_fallback?.recovered === true,
    };
  });
  const scores = rows.filter(row => row.score != null).map(row => row.score);
  assert.equal(scores.length + Object.values(availability).reduce((sum, value) => sum + value, 0), 2880);
  const scoredRows = rows.filter(row => row.score != null);
  const fallbackRows = scoredRows.filter(row => row.fallback);
  const mean = property => scoredRows.length ?
    scoredRows.reduce((sum, row) => sum + row[property], 0) / scoredRows.length : null;
  const baseline = coverage(scores);
  const wasmAudit = report.static_covariance_audit ?? null;
  if (wasmAudit) {
    assert.equal(wasmAudit.scored_epochs, baseline.scored_epochs);
    assert.equal(wasmAudit.inside_nominal_95_percent_ellipsoid, baseline.inside_nominal_95_percent_ellipsoid);
    assert(Math.abs(wasmAudit.normalized_squared_error_p95 - baseline.normalized_squared_error_p95) < 1e-8);
  }
  return {
    scores,
    summary: {
      station: source.station, observation_day_gpst: source.observation_day_gpst,
      sources: [sourcePath, priorPath, obs, ...nav, ...(weather ? [weather.path] : [])].map(evidence),
      scored_epoch_set_sha256: createHash("sha256")
        .update(JSON.stringify(scoredRows.map(row => row.gps_s))).digest("hex"),
      position_fixes: report.availability.position_fixes, reasons_unscored: availability,
      raw_formal_covariance: baseline,
      three_dimensional_p95_m: report.position_errors.p95_m?.[2] ?? null,
      troposphere: result.troposphere,
      fallback_epochs: coverage(fallbackRows.map(row => row.score)),
      mean_signed_local_up_error_m: mean("signed_up_error_m"),
      mean_reported_local_up_sigma_m: mean("formal_up_sigma_m"),
      adjacent_30s_correlation: consecutiveCorrelation(rows),
      wasm_audit: wasmAudit,
    },
  };
}

const march = Object.fromEntries(stations.map(site => [site, run(site, "075")]));
const may = Object.fromEntries(stations.map(site => [site, run(site, "132")]));
const weatherPath = archive + "delft-2024132-weather.json";
const weatherRecords = read(weatherPath).weather.map(row => row.model_input);
assert.equal(weatherRecords.length, 26);
const delftPressure = run("delft", "132", {
  path: weatherPath, includeWet: false,
  input: weatherRecords.map(({ temperature_k, vapor_pressure_hpa, ...pressure }) => pressure),
}).summary;
const delftFull = run("delft", "132", { path: weatherPath, includeWet: true, input: weatherRecords }).summary;
const result = {
  provenance: "derived",
  runtime_wasm_sha256: runtime,
  settings,
  covariance_score: {
    dimensions: 3, nominal_probability: 0.95, threshold,
    scope: "Fixed surveyed antenna reference point treated as nominal. Reference covariance and joint error correlation are unavailable.",
    conditional_report: "Epoch-level ellipsoid coverage and adjacent error correlation, no independent-trial confidence intervals.",
  },
  unavailable: ["dynamic reference", "navigation product reception time", "independent reference covariance"],
  fit: {
    provenance: "fitted_nuisance",
    source_day_gpst: "2024-03-15",
    recipe: "Inflate-only scalar from nearest-rank training P95 of squared Mahalanobis error divided by threshold",
  },
  evaluation_day_gpst: "2024-05-11",
  delft_troposphere: {
    pressure_only: delftPressure,
    pressure_temperature_humidity: delftFull,
    scored_epochs_match_no_troposphere:
      [delftPressure, delftFull].every(row => row.scored_epoch_set_sha256 === may.delft.summary.scored_epoch_set_sha256),
  },
  march: Object.fromEntries(stations.map(site => [site, march[site].summary])),
  may: Object.fromEntries(stations.map(site => {
    const otherScores = stations.filter(otherSite => otherSite !== site).flatMap(otherSite => march[otherSite].scores);
    return [site, {
      ...may[site].summary,
      same_station_covariance_multiplier: coverage(may[site].scores, scalarFit(march[site].scores)),
      other_stations_covariance_multiplier: coverage(may[site].scores, scalarFit(otherScores)),
    }];
  })),
};
writeFileSync(archive + "covariance-holdout.json", JSON.stringify(result, null, 2) + "\n");
for (const site of stations) {
  const trained = result.march[site];
  const held = result.may[site];
  console.log(site, "covariance coverage", [
    trained.raw_formal_covariance.coverage, held.raw_formal_covariance.coverage,
    held.same_station_covariance_multiplier.coverage, held.other_stations_covariance_multiplier.coverage,
    held.adjacent_30s_correlation.pearson_local_up,
  ]);
}
console.log("delft weather coverage", ["pressure_only", "pressure_temperature_humidity"]
  .map(key => result.delft_troposphere[key].raw_formal_covariance.coverage));
