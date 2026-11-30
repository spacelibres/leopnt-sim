// Vacuum propagation from a known transmit ECEF state. The antenna callback
// evaluates a modeled receiver, in ECEF at its own epoch, after the given delay.
const c = 299792458;
const omega = 7.292115e-5; // WGS 84 nominal angular velocity, rad/s
const vector = (p) =>
  Array.isArray(p) && p.length === 3 && p.every(Number.isFinite);
const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);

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
  const angle = omega * delaySeconds,
    cs = Math.cos(angle),
    sn = Math.sin(angle);
  return [
    cs * satellite[0] + sn * satellite[1],
    -sn * satellite[0] + cs * satellite[1],
    satellite[2],
  ];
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
  const s = path.emission_in_receive_frame_ecef_m;
  const los = s.map(
    (v, i) => (v - path.receiver_at_arrival_ecef_m[i]) / path.range_m,
  );
  const vs = inReceiveFrame(emissionVelocity, path.transit_s);
  const rotation = [omega * s[1], -omega * s[0], 0];
  const projectDifference = (a, b) =>
    los.reduce((sum, d, i) => sum + d * (a[i] - b[i]), 0);
  const denominator = 1 + projectDifference(vs, rotation) / c;
  const rate = projectDifference(vs, receptionVelocity) / denominator;
  return denominator > 0 && Number.isFinite(rate) && Math.abs(rate) < c
    ? rate
    : null;
}

// The transmit state in the receive frame depends on range itself. Implicit
// differentiation of r=|x-R(omega*r/c)s| gives dr/dx below.
export function stationaryRange(satellite, receiver) {
  const path = vacuumPath(satellite, () => receiver);
  if (path.range_m === null) return null;
  const emitted = path.emission_in_receive_frame_ecef_m;
  const u = receiver.map((v, i) => (v - emitted[i]) / path.range_m);
  const denominator = 1 + (omega / c) * (u[0] * emitted[1] - u[1] * emitted[0]);
  if (!Number.isFinite(denominator) || denominator <= 0) return null;
  return { range: path.range_m, gradient: u.map((v) => v / denominator) };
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
    const emitted = inReceiveFrame(satellite, tau);
    const range = distance(emitted, receiver);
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
