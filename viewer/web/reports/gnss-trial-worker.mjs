import { calculateSimulationCore, inspectGnssSerial, receiverModuleSha256 } from "./navigation-core.mjs?rinex-acceptance=1&serial-evidence=1";

let plan, windowEpochs, stationary, moving, previousMoving, previousTracking;
const history = [];
self.onmessage = async ({ data }) => {
  const rinexInput = data.rinexAcceptanceInputs ?? data.rinexPosition;
  if (data.serialObservationFile || typeof data.replayLog === "string" || typeof data.observationFile === "string" || rinexInput) {
    try {
      const offlineReport = data.serialObservationFile
        ? inspectGnssSerial(new Uint8Array(await data.serialObservationFile.arrayBuffer()))
        : typeof data.replayLog === "string"
        ? calculateSimulationCore("compare_gnss_observations", { jsonl: data.replayLog })
        : rinexInput
        ? calculateSimulationCore(data.rinexAcceptanceInputs
          ? "capture_gnss_rinex_acceptance_inputs" : "solve_gnss_rinex_observations", {
          input: rinexInput,
          runtime_wasm_sha256: data.rinexAcceptanceInputs || rinexInput.field_acceptance_plan
            ? await receiverModuleSha256() : null,
        })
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
    previousMoving = undefined;
    previousTracking = undefined;
    self.postMessage({ ready: true });
    return;
  }
  const { step, input } = data;
  const start = performance.now();
  try {
    const historyEpochs = moving.adaptive ? 15 : moving.recover_short ? 8 : windowEpochs;
    const earliest = step + 1 - historyEpochs;
    while (history.length && history[0].step < earliest) history.shift();
    const quality = moving.quality;
    const preceding_range_quality = quality ? history.map(window => ({
      elapsed_s: window.step / 5,
      residuals: window.ranges.map(({ id, single_residual_m }) => ({ id, single_residual_m })),
    })) : undefined;
    const result = calculateSimulationCore("gnss_trial_epoch", {
      input: {
        ...input, plan, include_corrected_ranges: windowEpochs > 0, record_observations: true,
        preceding_range_quality, tracking_aid: moving.tracking ? previousTracking : undefined,
      },
    });
    if (windowEpochs) {
      let ranges = result.corrected_ranges;
      if (quality) {
        result.quality_factors = ranges.map(range => [range.id, range.quality ?? null]);
      }
      if (ranges.length > 1) {
        history.push({ step, ranges });
        if (step + 1 >= windowEpochs) {
          const request = {
            origin_ecef_m: plan.origin_ecef_m, epochs: history, step, ...moving,
            fixed_position: stationary,
            window_steps: stationary && !moving.adaptive && !moving.recover_short
              ? windowEpochs : undefined,
          };
          if (quality) {
            Object.assign(result, calculateSimulationCore("gnss_quality_fit", {
              ...request, previous_moving: stationary ? undefined : previousMoving,
            }));
            if (result.isolated_satellite) {
              ranges = ranges.filter(range => range.id !== result.isolated_satellite.id);
              history.at(-1).ranges = ranges;
            }
          } else {
            result.joint_fit = calculateSimulationCore("gnss_moving_fit", request);
          }
          const fix = result.joint_fit;
          if (!stationary && fix.position_ecef_m && fix.velocity_ecef_m_s) {
            previousMoving = { step, position_ecef_m: fix.position_ecef_m, velocity_ecef_m_s: fix.velocity_ecef_m_s };
            if (moving.tracking) {
              const used = new Set(ranges.map(range => range.id));
              previousTracking = {
                previous: previousMoving,
                ranges: result.observation_replay.ranges.filter(range => used.has(range.id)),
              };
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
