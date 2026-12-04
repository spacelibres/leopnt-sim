import { loadOrbitIndex } from "./archived-replay.mjs";
import { preparePassiveFlight } from "./passive-flight.mjs?v=0.9.5";

let input, catalogue, trial, preparedArc;
self.onmessage = async ({ data }) => {
  if (data.kind === "configure") {
    input = data;
    catalogue = loadOrbitIndex();
    // Report inventory errors on the first job.
    void catalogue.catch(() => {});
    return;
  }
  const { id, arc } = data;
  try {
    if (preparedArc !== arc.anchor_index) {
      const { base, source, useHfss, useHfssThrough, timing, plan, recording, stationary, satellites } = input;
      trial = await preparePassiveFlight(base, await catalogue, source, arc.windows, {
        anchorIndex: arc.anchor_index, useHfss, useHfssThrough, timing, reselectWindows: plan.reselect_windows,
        recording, stationary, satellites,
      });
      const offset = BigInt(trial.clock.gps_origin_ns) - BigInt(plan.adc_gps_origin_ns);
      if (trial.clock.sample_rate_hz !== plan.sample_rate_hz ||
          trial.periodSamples !== plan.period_samples ||
          offset !== BigInt(arc.sample_offset) * (1_000_000_000n / BigInt(plan.sample_rate_hz)))
        throw Error("短弧与全程 ADC 时钟不一致");
      preparedArc = arc.anchor_index;
    }
    const adc = await trial.transmit(id - arc.first_window);
    if (!adc) throw Error("短弧缺少该播发周期");
    const { bytes, first_sample, activity_ready_sample, simulated_emitters } = adc;
    self.postMessage({
      id, bytes,
      first_sample: bytes ? first_sample + arc.sample_offset : null,
      activity_ready_sample: activity_ready_sample + arc.sample_offset,
      simulated_emitters,
    }, bytes ? [bytes.buffer] : []);
  } catch (error) {
    self.postMessage({ id, error: error.message || String(error) });
  }
};
self.postMessage({ kind: "ready" });
