import { calculateSimulationCore } from "./navigation-core.mjs";

const windowCycles = 5;

export function passiveRangeFit(stationary) {
  const history = new Map();
  let newest = -1;
  let seed;

  return function fit(step, group) {
    newest = Math.max(newest, step);
    const earliest = newest + 1 - windowCycles;
    // Older decoder results may supply history to a later window. Only the
    // publication queue decides whether an earlier result can still appear.
    for (const key of history.keys()) if (key < earliest) history.delete(key);
    if (step < earliest || group.reference_sample == null || group.observations.length < 2) {
      return { reason: "当前窗缺少可用伪距或已离开联合历史范围" };
    }
    if (group.position_ecef_m && (!seed || group.reference_sample < seed.sample)) {
      seed = { sample: group.reference_sample, position: group.position_ecef_m };
    }
    const ranges = group.observations.map(observation => ({
      satellite_m: observation.satellite_ecef_m,
      pseudorange_m: observation.pseudorange_m,
      sigma_m: observation.sigma_m,
    }));
    const current = { step, sample: group.reference_sample, ranges };
    history.set(step, current);
    if (step + 1 < windowCycles) return { reason: "等待首个五窗历史" };
    if (!seed || seed.sample > current.sample) return { reason: "缺少本历元或更早的卫星定位初值" };
    const epochs = [];
    for (let previous = step + 1 - windowCycles; previous < step; previous++) {
      const entry = history.get(previous);
      if (entry && entry.sample < current.sample) epochs.push(entry);
    }
    epochs.push(current);
    if (epochs.length < 3) return { reason: "近五窗内有效观测历元少于三个" };
    try {
      const solution = stationary
        ? calculateSimulationCore("pseudorange_static_fit", {
          origin_ecef_m: seed.position, epochs: epochs.map(epoch => epoch.ranges), robust: true,
        })
        : calculateSimulationCore("pseudorange_moving_fit", {
          origin_ecef_m: seed.position, epochs, step,
        });
      return { solution, cycles: epochs.map(epoch => epoch.step + 1), reason: solution.reason };
    } catch (error) {
      return { reason: error.message };
    }
  };
}
