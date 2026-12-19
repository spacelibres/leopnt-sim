import assert from "node:assert/strict";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [beforeDir, afterDir] = process.argv.slice(2);
const read = (dir, name) => JSON.parse(readFileSync(join(dir, name), "utf8"));
const before = read(beforeDir, "comparison.json");
const after = read(afterDir, "comparison.json");
const cutoff = after.max_training_reference_residual_m;
const gpsOrigin = Date.UTC(1980, 0, 6);
const obsFiles = new Map();

function observationEpoch(source, record) {
  const path = source.find(file => file.path.endsWith(".rnx")).path;
  if (!obsFiles.has(path)) obsFiles.set(path, readFileSync(path, "utf8").split(/\r?\n/));
  const lines = obsFiles.get(path);
  let match = null;
  for (const [index, line] of lines.entries()) {
    if (line.startsWith(">")) {
      const [year, month, day, hour, minute, second] = line.slice(1).trim().split(/\s+/);
      const [whole, decimal = ""] = second.split(".");
      const gps = (Date.UTC(+year, +month - 1, +day, +hour, +minute, +whole) - gpsOrigin) / 1000;
      match = gps === record.observation_gps_seconds
        && Number(decimal.padEnd(12, "0")) === record.observation_gps_picoseconds
        ? {observation_path:path, epoch_line:index + 1, epoch:line} : null;
    } else if (match && line.startsWith(record.satellite)) {
      return {...match, satellite_line:index + 1};
    }
  }
  throw new Error(`Could not verify ${record.satellite} ${record.observation_gps_seconds} in ${path}`);
}

const training = [];
for (const file of readdirSync(beforeDir).filter(name => name.startsWith("training-"))) {
  const baseline = read(beforeDir, file);
  const screened = read(afterDir, file);
  assert.deepEqual(screened.source, baseline.source);
  assert.equal(screened.fit.calibration.training_observation_sha256,
    baseline.fit.calibration.training_observation_sha256);
  assert.equal(screened.fit.calibration.max_abs_reference_residual_m, cutoff);
  assert.equal(screened.fit.bins.length, baseline.fit.bins.length);
  const bins = [];
  for (const [index, bin] of screened.fit.bins.entries()) {
    const prior = baseline.fit.bins[index];
    assert.deepEqual(bin.elevation_deg, prior.elevation_deg);
    assert.deepEqual(bin.secondary_cn0_db_hz, prior.secondary_cn0_db_hz);
    assert.equal(bin.samples + bin.rejected_samples, prior.samples);
    assert.ok(bin.epochs <= prior.epochs);
    if (!bin.rejected_samples) {
      assert.equal(bin.sigma_m, prior.sigma_m);
      continue;
    }
    const rejected = bin.largest_rejected_residual;
    assert.ok(Math.abs(rejected.signed_reference_residual_m) > cutoff);
    bins.push({
      pair: bin.ionosphere_free_pair,
      elevation_deg: bin.elevation_deg,
      secondary_cn0_db_hz: bin.secondary_cn0_db_hz,
      samples_before_after: [prior.samples, bin.samples],
      sigma_m_before_after:[prior.sigma_m, bin.sigma_m],
      rejected_samples:bin.rejected_samples,
      largest_rejected_residual: {
        ...rejected,
        ...observationEpoch(screened.source, rejected),
      },
    });
  }
  assert.equal(bins.reduce((sum, bin) => sum + bin.rejected_samples, 0), screened.fit.rejected_samples);
  training.push({station:screened.station, profile:screened.profile, bins});
}

const holdouts = [];
for (const [i, evaluation] of after.holdouts.entries()) {
  assert.deepEqual(evaluation.source, before.holdouts[i].source);
  for (const [j, row] of evaluation.comparisons.entries()) {
    const earlier = before.holdouts[i].comparisons[j];
    assert.equal(earlier.trained_station, row.trained_station);
    assert.equal(earlier.profile, row.profile);
    const scores = [earlier.scoring, row.scoring];
    assert.deepEqual(scores[0].all_reference_errors.equal_weight,
      scores[1].all_reference_errors.equal_weight);
    assert.equal(scores[0].total_epochs, scores[1].total_epochs);
    holdouts.push({
      evaluation_station:evaluation.station,
      trained_station:row.trained_station, profile:row.profile,
      equal_fixes:scores[0].equal_weight_fixes,
      weighted_fixes_before_after:scores.map(score => score.calibrated_fixes),
      weighted_epochs_before_after:scores.map(score => score.calibrated_weight_epochs),
      paired_epochs_before_after:scores.map(score => score.common_epochs),
      equal_all_3d_p95_m:scores[0].all_reference_errors.equal_weight.p95_m[2],
      weighted_all_3d_p95_m_before_after:scores.map(score => score.all_reference_errors.calibrated.p95_m[2]),
      weighted_all_3d_rmse_m_before_after:scores.map(score => score.all_reference_errors.calibrated.rmse_m[2]),
    });
  }
}
const evidence = {
  baseline_wasm_sha256:before.runtime_wasm_sha256,
  screened_wasm_sha256:after.runtime_wasm_sha256,
  reference_training_cutoff_m:cutoff,
  training,
  holdouts,
};
writeFileSync(join(afterDir, "verified-outcomes.json"), JSON.stringify(evidence, null, 2) + "\n");
for (const run of training) {
  const summary = run.bins.sort((a, b) => Math.abs(b.largest_rejected_residual.signed_reference_residual_m)
    - Math.abs(a.largest_rejected_residual.signed_reference_residual_m));
  console.log(run.station, run.profile, summary.map(({samples_before_after, sigma_m_before_after,
    largest_rejected_residual:outlier}) => [samples_before_after, sigma_m_before_after,
    outlier.satellite, outlier.epoch, outlier.signed_reference_residual_m]));
}
for (const {evaluation_station, trained_station, profile, weighted_epochs_before_after,
  weighted_all_3d_p95_m_before_after, weighted_all_3d_rmse_m_before_after} of holdouts) {
  console.log(trained_station, "->", evaluation_station, profile,
    weighted_epochs_before_after, weighted_all_3d_p95_m_before_after.map(v => v.toFixed(2)),
    weighted_all_3d_rmse_m_before_after.map(v => v.toFixed(2)));
}
