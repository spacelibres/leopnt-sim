import { receivePassiveAdc } from "./navigation-core.mjs";
import { solveEarthEpoch } from "./navigation.mjs";

// The worker has no transmitter, OCM catalogue, or trajectory input.
export function decodePassiveFlight(bytes, firstSample, clock) {
  const started = performance.now();
  const result = receivePassiveAdc(bytes, firstSample, clock.gps_origin_ns,
    clock.delay_sigma_m, clock.phase_speed_bound_m_s, clock.fractional_timing);
  const decoded = performance.now();
  const groups = result.groups.map(group => {
    const solve = solveEarthEpoch(group.utc, group.observations, null, true);
    return {
      ...group,
      observations: group.observations.map(observation => ({
        ...observation,
        single_residual_m: solve.fit?.residuals.find(row => row.name === observation.name)?.residual_m ?? null,
      })),
      status: solve.status, rank: solve.rank, condition_number: solve.condition_number,
      observable_condition_number: solve.observable_condition_number,
      uncertainty: solve.uncertainty,
      missing_inputs: [...new Set([...group.missing_inputs, ...solve.missing_inputs])],
      reason: group.reason ?? solve.reason,
      position_ecef_m: solve.status === "available" ? solve.position_ecef_m : null,
      clock_bias_m: solve.status === "available" ? solve.clock_bias_m : null,
      used: solve.status === "available" ? solve.used : [],
    };
  });
  return { ...result, groups, receive_ms: decoded - started, geometry_ms: performance.now() - decoded };
}
