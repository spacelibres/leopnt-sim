import { calculateSimulationCore } from "./navigation-core.mjs";
import { mountTrajectory } from "./antenna-fem.mjs";
import { sample } from "./flight-model.mjs";

export const levelNorth = [[0, 1, 0], [1, 0, 0], [0, 0, -1]];

export function usbPose(reference, before, after, fraction, interval, basis, model, state) {
  return calculateSimulationCore("usb_attitude", { input: {
    reference, before, after, fraction, interval_s: interval, reference_basis: basis,
    mount: model && {
      position: state.position, velocity: state.velocity, axes: model.mountAxes,
      height: model.params.mountHeightM, span: model.params.spanM,
    },
  }});
}

export function passiveRig(aircraft, model, recording, anchor) {
  if (!recording) return { mount: mountTrajectory(aircraft, model), attitude: null };
  const basis = sample(aircraft, anchor).basis;
  const { reference, samples, start_us } = recording;
  let lastTime, previous;
  function at(time) {
    if (time === lastTime) return previous;
    const us = start_us + (time - anchor) * 1e6;
    if (!Number.isFinite(us) || us < samples[0][0] || us >= samples.at(-1)[0])
      throw Error("该试验历元缺少 USB 姿态覆盖");
    let lo = 0, hi = samples.length - 1;
    while (hi - lo > 1) {
      const mid = (lo + hi) >> 1;
      if (samples[mid][0] <= us) lo = mid;
      else hi = mid;
    }
    const [left, ...before] = samples[lo], [right, ...after] = samples[hi];
    const dt = right - left;
    previous = usbPose(reference, before, after, (us - left) / dt,
      dt / 1e6, basis, model, sample(aircraft, time));
    lastTime = time;
    return previous;
  }
  return { mount: time => at(time).mount, attitude: at };
}
