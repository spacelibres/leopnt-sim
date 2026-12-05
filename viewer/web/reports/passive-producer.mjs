import { loadOrbitIndex } from "./archived-replay.mjs";
import { preparePassiveFlight } from "./passive-flight.mjs?v=0.9.7";
import { streamPassiveFlight } from "./passive-stream.mjs?v=0.9.7";

self.onmessage = async ({ data: { base, source, windows, paced, useHfss, useHfssThrough, timing, plan, recording, stationary, satellites } }) => {
  try {
    self.postMessage({ kind: "stage", note: "读取并校验 OCM 档案" });
    if (plan) {
      await streamPassiveFlight({ base, source, useHfss, useHfssThrough, timing, plan, recording, stationary, satellites }, (data, transfer = []) =>
        self.postMessage(data, transfer));
      return;
    }
    const catalogue = await loadOrbitIndex();
    self.postMessage({ kind: "stage", note: "核对接收几何并初始化 HPOP 播发" });
    const trial = await preparePassiveFlight(base, catalogue, source, windows, {
      useHfss, useHfssThrough, timing, recording, stationary, satellites,
    });
    // Prepare virtual RF before starting the real-time replay clock. The
    // receiver still receives only one ADC span at each scheduled arrival.
    const buffered = [];
    if (paced) {
      for (let id = 0; id < windows; id++) {
        if (id % 5 === 0) self.postMessage({ kind: "stage", note: `准备虚拟 ADC ${id}/${windows}` });
        buffered.push(await trial.transmit(id));
      }
    }
    const wallStart = performance.now();
    self.postMessage({
      kind: "start", wallStart, origin: performance.timeOrigin,
      clock: trial.clock, firstTransmitTick: trial.firstTransmitTick,
      periodSamples: trial.periodSamples, endSample: trial.endSample,
      anchorUtc: trial.anchorUtc, emitters: trial.emitters,
      hfss: trial.hfss,
    });
    for (let id = 0; id < windows; id++) {
      const adc = paced ? buffered[id] : await trial.transmit(id);
      if (paced) {
        const wait = wallStart + adc.activity_ready_sample * 1000 / trial.clock.sample_rate_hz - performance.now();
        if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
      }
      self.postMessage({ kind: "adc", id, ...adc }, adc.bytes ? [adc.bytes.buffer] : []);
    }
    self.postMessage({ kind: "end" });
  } catch (error) {
    self.postMessage({ kind: "error", reason: error.message || String(error) });
  }
};
self.postMessage({ kind: "ready" });
