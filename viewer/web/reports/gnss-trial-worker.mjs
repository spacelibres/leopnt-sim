import { calculateSimulationCore } from "./navigation-core.mjs";

let plan, windowEpochs, robust;
const history = [];
self.onmessage = ({ data }) => {
  if (data.plan) {
    plan = data.plan;
    windowEpochs = data.windowEpochs;
    robust = data.robust;
    history.length = 0;
    self.postMessage({ ready: true });
    return;
  }
  const { step, input } = data;
  try {
    const start = performance.now();
    const result = calculateSimulationCore("gnss_trial_epoch", {
      input: { ...input, plan, include_corrected_ranges: windowEpochs > 0 },
    });
    if (windowEpochs) {
      const earliest = step + 1 - windowEpochs;
      while (history.length && history[0].step < earliest) history.shift();
      const ranges = result.corrected_ranges;
      if (ranges.length > 1) {
        history.push({ step, ranges });
        if (earliest >= 0) {
          result.static_fit = calculateSimulationCore("gnss_static_fit", {
            origin_ecef_m: plan.origin_ecef_m, epochs: history.map(window => window.ranges), robust,
          });
        }
      }
      result.static_current_ids = ranges.map(range => range.id);
      delete result.corrected_ranges;
    }
    self.postMessage({ step, result, processingMs: performance.now() - start });
  } catch (error) {
    self.postMessage({ step, failure: error.message });
  }
};
self.postMessage({ loaded: true });
