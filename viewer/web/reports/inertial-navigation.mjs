import { calculateNavigationCore } from "./navigation-core.mjs";

const vector = (values, size) =>
  Array.isArray(values) && values.length === size && values.every(Number.isFinite);
const covariance = (value, size) =>
  Array.isArray(value) && value.length === size && value.every(row => vector(row, size))
    ? value : null;

export function initialInertialCovariance({
  horizontalSigma: horizontal,
  verticalSigma: vertical,
  velocitySigma: velocity,
}) {
  if (![horizontal, vertical, velocity].every(Number.isFinite)) return null;
  return calculateNavigationCore("initial_covariance", { horizontal, vertical, velocity });
}

export function propagateInertialCovariance(p, dt) {
  const prior = covariance(p, 6);
  if (!prior || !Number.isFinite(dt)) return null;
  return calculateNavigationCore("propagate_covariance", { prior, dt });
}

export function conditionOnPosition(p, innovation, r) {
  const prior = covariance(p, 6);
  const noise = covariance(r, 3);
  if (!prior || !noise || !vector(innovation, 3)) return null;
  return calculateNavigationCore("condition_on_position", { prior, innovation, noise });
}

export function receiverCorrection(input) {
  return calculateNavigationCore("receiver_correction", {
    input: {
      ...input,
      prior_covariance: covariance(input.prior_covariance, 6),
      measurement_covariance: covariance(input.measurement_covariance, 3),
    },
  });
}
