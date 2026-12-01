// Vacuum propagation from a known transmit ECEF state. The antenna callback
// evaluates a modeled receiver, in ECEF at its own epoch, after the given delay.
import { calculateSimulationCore, lightTimeRate, lightTimeStep } from "./navigation-core.mjs";

const c = 299792458;
const vector = (p) =>
  Array.isArray(p) && p.length === 3 && p.every(Number.isFinite);
const distance = (a, b) => lightTimeStep(a, b, 0)[3];

export const rotatingEarth = "wgs84_rotating_earth";
export const movingPss = "common_pss_epoch_moving_phase_center";
export const commonPss = (model) =>
  model === "common_pss_epoch_frozen_geometry" || model === movingPss;
export function movingTimingDescription(equivalent) {
  return equivalent === true
    ? "同步峰时延和初相采用运动天线光路 · 模拟源声明与固定参考的整数到达样点一致"
    : "同步峰时延和初相采用运动天线光路 · 模拟源声明到达样点发生变化，共同历元定位缺少独立运动观测";
}

export function mountAtDelay(trajectory, emissionTime, duration) {
  return (delay) => {
    const t = emissionTime + delay;
    if (
      typeof trajectory !== "function" ||
      !Number.isFinite(emissionTime) ||
      emissionTime < 0 ||
      !Number.isFinite(duration) ||
      !Number.isFinite(delay) ||
      delay < 0 ||
      !Number.isFinite(t) ||
      t > duration
    )
      return null;
    return trajectory(t) ?? null;
  };
}

export function phaseCentreAt(trajectory, frame, emissionTime, duration) {
  const at = mountAtDelay(trajectory, emissionTime, duration);
  return (delay) => {
    const position = at(delay)?.position;
    return vector(position) && frame?.toECEF ? frame.toECEF(position) : null;
  };
}
export function inReceiveFrame(satellite, delaySeconds) {
  return lightTimeStep(satellite, [0, 0, 0], delaySeconds).slice(0, 3);
}

// Differentiate c*tau=|R(tau)*s(t_receive-tau)-x(t_receive)| with
// respect to reception time. Both velocity inputs are Earth-fixed vectors
// in the basis at their own event, with positive rate for increasing range.
export function arrivalRangeRate(path, emissionVelocity, receptionVelocity) {
  if (
    path?.status !== "available" ||
    !vector(emissionVelocity) ||
    !vector(receptionVelocity)
  )
    return null;
  const rate = lightTimeRate(
    path.emission_in_receive_frame_ecef_m, path.receiver_at_arrival_ecef_m,
    path.range_m, path.transit_s, emissionVelocity, receptionVelocity,
  );
  return Number.isFinite(rate) ? rate : null;
}

export function stationaryRange(satellite, receiver) {
  if (!vector(satellite) || !vector(receiver)) return null;
  return calculateSimulationCore("stationary_range", { satellite, receiver });
}

export function vacuumPath(satellite, antennaAt) {
  const missing = (reason) => ({
    status: "unavailable",
    diagnostic: true,
    provenance: "unavailable",
    reason,
    transit_s: null,
    range_m: null,
    earth_rotation_delta_m: null,
    receiver_motion_delta_m: null,
    receiver_at_arrival_ecef_m: null,
    emission_in_receive_frame_ecef_m: null,
  });
  if (!vector(satellite)) return missing("缺少发射历元的 Code 5 地固星位");
  const origin = typeof antennaAt === "function" && antennaAt(0);
  if (!vector(origin)) return missing("缺少发射历元的模拟天线相位中心");
  const frozen = distance(satellite, origin);
  if (!(frozen > 0) || !Number.isFinite(frozen))
    return missing("发射与接收几何无效");
  let tau = frozen / c;
  for (let i = 0; i < 12; i++) {
    const receiver = antennaAt(tau);
    if (!vector(receiver)) return missing("光传播到达时刻超出已建模的天线轨迹");
    // Passive rotation from the transmission ECEF basis into the receive basis.
    const [x, y, z, range] = lightTimeStep(satellite, receiver, tau);
    const emitted = [x, y, z];
    if (!(range > 0) || !Number.isFinite(range)) return missing("光路几何无效");
    if (Math.abs(range - c * tau) <= 1e-7) {
      const fixedReceiver = distance(emitted, origin);
      return {
        status: "available",
        diagnostic: true,
        provenance: "derived",
        reason: null,
        transit_s: tau,
        range_m: range,
        earth_rotation_delta_m: fixedReceiver - frozen,
        receiver_motion_delta_m: range - fixedReceiver,
        receiver_at_arrival_ecef_m: receiver,
        emission_in_receive_frame_ecef_m: emitted,
      };
    }
    tau = range / c;
  }
  return missing("真空传播时延迭代未闭合");
}
