import { calculateSimulationCore } from "./navigation-core.mjs";

let plan;
self.onmessage = ({ data }) => {
  if (data.plan) {
    plan = data.plan;
    self.postMessage({ ready: true });
    return;
  }
  const { step, input } = data;
  try {
    const start = performance.now();
    const result = calculateSimulationCore("gnss_trial_epoch", { input: { ...input, plan } });
    self.postMessage({ step, result, processingMs: performance.now() - start });
  } catch (error) {
    self.postMessage({ step, failure: error.message });
  }
};
self.postMessage({ loaded: true });
