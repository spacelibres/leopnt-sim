import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [directory] = process.argv.slice(2);
assert(directory, "provide a covariance experiment directory");
const bytesAt = file => readFileSync(join(directory, file));
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const inputs = JSON.parse(bytesAt("inputs.json"));
assert.equal(inputs.ledger.length, 6);
const scoreBytes = bytesAt("scores.csv");
const [header, ...body] = scoreBytes.toString("utf8").trim().split(/\r?\n/);
const keys = header.split(",");
assert.equal(body.length, 48);
const textFields = new Set(["site", "holdout_doy", "training_scope", "training_doy", "model"]);
const rows = body.map(line => {
  const fields = line.split(",");
  assert.equal(fields.length, keys.length);
  return Object.fromEntries(keys.map((key, index) => {
    if (textFields.has(key)) return [key, fields[index]];
    const value = Number(fields[index]);
    assert(Number.isFinite(value));
    return [key, value];
  }));
});
const folds = [];
for (const input of inputs.ledger) {
  assert.equal(hash(bytesAt(input.extracted.path)), input.extracted.sha256);
  const doi = input.extracted.path.match(/-(\d{3})\.csv$/)[1];
  for (const scope of ["same_station", "other_two_stations"]) {
    const entries = rows.filter(row => row.site === input.site && row.holdout_doy === doi && row.training_scope === scope);
    const [formal, scalar, directional, sameVolume] = entries;
    assert.deepEqual(entries.map(row => row.model), ["formal", "scalar", "directional_enu", "directional_equal_volume"]);
    assert(Math.abs(sameVolume.volume_multiplier / scalar.volume_multiplier - 1) < 1e-12);
    const donors = inputs.ledger.filter(other => other.date_gpst !== input.date_gpst
      && (other.site === input.site) === (scope === "same_station"));
    assert.equal(donors.length, scope === "same_station" ? 1 : 2);
    for (const entry of entries) {
      assert.notEqual(entry.holdout_doy, entry.training_doy);
      assert.equal(entry.training_rows, donors.reduce((sum, donor) => sum + donor.selected_epochs, 0));
      assert.equal(entry.holdout_rows, input.selected_epochs);
    }
    assert.equal(formal.holdout_covered, input.formal_static_audit.inside_nominal_95_percent_ellipsoid);
    const expectedP95 = input.formal_static_audit.normalized_squared_error_p95;
    assert(Math.abs(formal.holdout_normalized_squared_error_p95 - expectedP95) <= 1e-10 * Math.max(1, expectedP95));
    const pack = row => ({ covered_epochs: row.holdout_covered,
      coverage: row.holdout_covered / row.holdout_rows, training_coverage: row.training_covered / row.training_rows,
      p95_squared_normalized_error: row.holdout_normalized_squared_error_p95,
      ellipsoid_volume_relative_to_formal: row.volume_multiplier,
      relative_enu_sigma_factors: [row.relative_east_sigma, row.relative_north_sigma, row.relative_up_sigma],
      common_variance_multiplier: row.common_variance_multiplier });
    folds.push({ site: input.station, held_out_date_gpst: input.date_gpst, training_scope: scope,
      training_sets: donors.map(donor => ({ site: donor.station, date_gpst: donor.date_gpst })),
      scored_epochs: input.selected_epochs, formal: pack(formal), scalar: pack(scalar), directional_enu: pack(directional),
      directional_equal_volume: pack(sameVolume),
      directional_minus_scalar_coverage_percentage_points: 100 * (directional.holdout_covered - scalar.holdout_covered) / formal.holdout_rows,
      directional_to_scalar_ellipsoid_volume_ratio: directional.volume_multiplier / scalar.volume_multiplier });
  }
}
const summary = {
  paired_folds: folds.length,
  smaller_directional_volume_folds: folds.filter(fold => fold.directional_to_scalar_ellipsoid_volume_ratio < 1).length,
  absolute_coverage_error_reduced_folds: folds.filter(fold =>
    Math.abs(fold.directional_enu.coverage - 0.95) < Math.abs(fold.scalar.coverage - 0.95)).length,
  scalar_folds_reaching_nominal_coverage: folds.filter(fold => fold.scalar.coverage >= 0.95).length,
  directional_folds_reaching_nominal_coverage: folds.filter(fold => fold.directional_enu.coverage >= 0.95).length,
  directional_equal_volume_folds_reaching_nominal_coverage: folds.filter(fold => fold.directional_equal_volume.coverage >= 0.95).length,
  worst_directional_minus_scalar_coverage_percentage_points: Math.min(...folds.map(fold =>
    fold.directional_minus_scalar_coverage_percentage_points)),
  worst_equal_volume_minus_scalar_coverage_percentage_points: 100 * Math.min(...folds.map(fold =>
    fold.directional_equal_volume.coverage - fold.scalar.coverage)),
};
writeFileSync(join(directory, "comparison.json"), JSON.stringify({ schema: "leopnt.covariance_directional_comparison/v1",
  diagnostic: true, provenance: "derived", reference_scope: "nominal_surveyed_fixed_station_antenna",
  nominal_coverage_probability: 0.95, squared_normalized_error_threshold: 7.815,
  covariance_scale_provenance: "fitted_nuisance", position_changes: null, empirical_dynamic_covariance: null,
  independent_epoch_confidence_intervals: null, raw_observation_evidence: inputs,
  scores: { path: "scores.csv", sha256: hash(scoreBytes) }, summary, folds }, null, 2) + "\n");
console.log(JSON.stringify(summary, null, 2));
