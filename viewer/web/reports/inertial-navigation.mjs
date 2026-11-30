import { factorSPD } from "./matrix.mjs";

const matrix = (n, m, entry) =>
  Array.from({ length: n }, (_, i) =>
    Array.from({ length: m }, (_, j) => entry(i, j)),
  );
const transpose = (a) => matrix(a[0].length, a.length, (i, j) => a[j][i]);
const product = (a, b) =>
  matrix(a.length, b[0].length, (i, j) =>
    a[i].reduce((v, x, k) => v + x * b[k][j], 0),
  );
const finite = (a) => a.every((row) => row.every(Number.isFinite));

// ENU position and velocity error. The explicit virtual model has independent
// initial components, constant velocity error and ideal specific-force input.
export function initialInertialCovariance({
  horizontalSigma,
  verticalSigma,
  velocitySigma,
}) {
  const sigmas = [
    horizontalSigma,
    horizontalSigma,
    verticalSigma,
    velocitySigma,
    velocitySigma,
    velocitySigma,
  ];
  if (
    !sigmas.every((s) => Number.isFinite(s) && s >= 0 && Number.isFinite(s * s))
  )
    return null;
  return matrix(6, 6, (i, j) => (i === j ? sigmas[i] ** 2 : 0));
}

// F P F' with F = [I dt*I; 0 I]. No undocumented IMU process noise.
export function propagateInertialCovariance(p, dt) {
  if (!p || !Number.isFinite(dt) || dt < 0) return null;
  const next = matrix(
    6,
    6,
    (i, j) =>
      p[i][j] +
      (i < 3 ? dt * p[i + 3][j] : 0) +
      (j < 3 ? dt * p[i][j + 3] : 0) +
      (i < 3 && j < 3 ? dt * dt * p[i + 3][j + 3] : 0),
  );
  return finite(next) ? next : null;
}

// One independently timed, unique antenna fix, transferred to the body with
// its known simulated lever. R is the position marginal of the original
// four-state pseudorange solve, including its off-diagonal entries.
export function conditionOnPosition(prior, innovation, r) {
  if (
    !prior ||
    !Array.isArray(innovation) ||
    innovation.length !== 3 ||
    !innovation.every(Number.isFinite) ||
    !Array.isArray(r) ||
    r.length !== 3 ||
    !r.every((row) => Array.isArray(row) && row.length === 3) ||
    !finite(r)
  )
    return null;
  const tolerance = 128 * Number.EPSILON * Math.max(...r.flat().map(Math.abs));
  if (
    !r.every((row, i) =>
      row.every((v, j) => Math.abs(v - r[j][i]) <= tolerance),
    )
  )
    return null;
  const noise = matrix(3, 3, (i, j) => (r[i][j] + r[j][i]) / 2);
  let solve;
  try {
    factorSPD(noise);
    solve = factorSPD(matrix(3, 3, (i, j) => prior[i][j] + noise[i][j]));
  } catch {
    return null;
  }
  const gain = prior.map((row) => Array.from(solve(row.slice(0, 3))));
  const delta = gain.map((row) =>
    row.reduce((v, x, j) => v + x * innovation[j], 0),
  );
  // Joseph form retains positive semidefiniteness for strongly anisotropic fixes.
  const a = matrix(6, 6, (i, j) => Number(i === j) - (j < 3 ? gain[i][j] : 0));
  const prediction = product(product(a, prior), transpose(a));
  const measurement = product(product(gain, noise), transpose(gain));
  const covariance = matrix(
    6,
    6,
    (i, j) =>
      (prediction[i][j] +
        prediction[j][i] +
        measurement[i][j] +
        measurement[j][i]) /
      2,
  );
  return finite(covariance) && delta.every(Number.isFinite)
    ? { delta, covariance }
    : null;
}
