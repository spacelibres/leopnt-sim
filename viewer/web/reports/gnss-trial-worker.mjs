import { calculateSimulationCore } from "./navigation-core.mjs";

let plan, windowEpochs, stationary, moving;
const history = [];
self.onmessage = ({ data }) => {
  if (typeof data.replayLog === "string" || typeof data.observationFile === "string" || data.rinexPosition) {
    try {
      const offlineReport = typeof data.replayLog === "string"
        ? calculateSimulationCore("compare_gnss_observations", { jsonl: data.replayLog })
        : data.rinexPosition
        ? calculateSimulationCore("solve_gnss_rinex_observations", { input: data.rinexPosition })
        : calculateSimulationCore("inspect_gnss_rinex_observations", { text: data.observationFile });
      self.postMessage({ offlineReport });
    } catch (error) {
      self.postMessage({ failure: error.message });
    }
    return;
  }
  if (data.plan) {
    plan = data.plan;
    windowEpochs = data.windowEpochs;
    stationary = data.stationary;
    moving = data.moving ?? { adaptive: data.adaptive, robust: data.robust };
    history.length = 0;
    self.postMessage({ ready: true });
    return;
  }
  const { step, input } = data;
  const start = performance.now();
  try {
    const historyEpochs = !stationary && moving.adaptive ? 15 : moving.recover_short ? 8 : windowEpochs;
    const earliest = step + 1 - historyEpochs;
    while (history.length && history[0].step < earliest) history.shift();
    const quality = !stationary && moving.quality;
    const preceding_range_quality = quality ? history.map(window => ({
      elapsed_s: window.step / 5,
      residuals: window.ranges.map(({ id, single_residual_m }) => ({ id, single_residual_m })),
    })) : undefined;
    const result = calculateSimulationCore("gnss_trial_epoch", {
      input: { ...input, plan, include_corrected_ranges: windowEpochs > 0, record_observations: true, preceding_range_quality },
    });
    if (windowEpochs) {
      const ranges = result.corrected_ranges;
      if (quality) {
        result.quality_factors = ranges.map(range => [range.id, range.quality ?? null]);
      }
      if (ranges.length > 1) {
        history.push({ step, ranges });
        if (step + 1 >= windowEpochs) {
          const origin_ecef_m = plan.origin_ecef_m;
          if (stationary) {
            result.joint_fit = calculateSimulationCore("gnss_static_fit", {
              origin_ecef_m, epochs: history.map(window => window.ranges), robust: true,
            });
          } else {
            const fit = epochs => calculateSimulationCore("gnss_moving_fit", {
              origin_ecef_m, epochs, step, ...moving,
            });
            if (quality) {
              Object.assign(result, calculateSimulationCore("gnss_quality_fit", {
                origin_ecef_m, epochs: history, step, ...moving,
              }));
            } else {
              result.joint_fit = fit(history);
            }
          }
          if (result.joint_fit.rejected_step != null) {
            const rejected = history.findIndex(epoch => epoch.step === result.joint_fit.rejected_step);
            if (rejected >= 0) history.splice(rejected, 1);
          }
        }
      }
      result.joint_current_ids = ranges.map(range => range.id);
      delete result.corrected_ranges;
    }
    self.postMessage({ step, result, processingMs: performance.now() - start });
  } catch (error) {
    self.postMessage({ step, failure: error.message, processingMs: performance.now() - start });
  }
};
self.postMessage({ loaded: true });
