import { code5PortSettings } from "./code5-port.mjs?v=0.9.7";
import { phaseSpeedBoundMps } from "./passive-flight.mjs?v=0.9.7";
import { calculateSimulationCore } from "./navigation-core.mjs";

function synthesisPool(input, plan, { lookAhead, workers: capacity }) {
  const idle = [], workers = [], slots = new Map();
  let cursor = 0, next = 0, arcIndex = 0, failure;
  function slot(id) {
    if (!slots.has(id)) slots.set(id, {});
    return slots.get(id);
  }
  function pump() {
    next = Math.max(next, cursor);
    const limit = Math.min(plan.windows, cursor + lookAhead);
    while (!failure && idle.length && next < limit) {
      const arc = plan.arcs[arcIndex];
      if (next >= arc.first_window + arc.windows) {
        arcIndex++;
        continue;
      }
      slot(next);
      idle.pop().postMessage({ id: next++, arc });
    }
  }
  function onError(reason) {
    failure = { error: reason, fatal: true, readyAt: performance.now() };
    for (const entry of slots.values()) entry.resolve?.(failure);
  }
  try {
    for (let i = 0; i < capacity; i++) {
      const worker = new Worker(new URL("./passive-synthesizer.mjs?v=0.9.7", import.meta.url), { type: "module" });
      workers.push(worker);
      worker.onerror = event => onError(event.message || "虚拟 IQ 合成线程不可用");
      worker.onmessage = ({ data }) => {
        if (data.kind === "ready") {
          worker.postMessage({ ...input, kind: "configure", plan });
        } else {
          const entry = slots.get(data.id);
          if (entry) {
            entry.result = { ...data, readyAt: performance.now() };
            entry.resolve?.(entry.result);
          }
        }
        idle.push(worker);
        pump();
      };
    }
    pump();
  } catch (error) {
    workers.forEach(worker => worker.terminate());
    throw error;
  }
  return {
    async take(id, deadline = Infinity) {
      const entry = slot(id);
      const ready = failure ?? entry.result;
      if (ready || deadline <= performance.now()) return ready ?? null;
      return new Promise(resolve => {
        const timer = Number.isFinite(deadline)
          ? setTimeout(() => resolve(null), Math.ceil(deadline - performance.now())) : null;
        entry.resolve = result => {
          if (timer !== null) clearTimeout(timer);
          resolve(result);
        };
      });
    },
    advance(id) {
      slots.delete(id);
      cursor = id + 1;
      pump();
    },
    close() {
      workers.forEach(worker => worker.terminate());
    },
  };
}

export async function streamPassiveFlight({ base, source, useHfss, useHfssThrough, timing, plan, recording, stationary, satellites }, send) {
  const hfss = useHfss ? calculateSimulationCore("hfss_info", {}) : null;
  const expanded = satellites > 5;
  const prefill = expanded ? 45 : 30;
  const lookAhead = expanded ? 75 : 45;
  // Expanded IQ needs more synthesis ahead of the ADC deadline, especially
  // when the OCM arc or active emitters change. Leave CPU capacity for decoding.
  const workers = expanded && navigator.hardwareConcurrency >= 12 ? 6 : 4;
  const pool = synthesisPool({ base, source, useHfss, useHfssThrough, timing, recording, stationary, satellites }, plan, { lookAhead, workers });
  try {
    for (let id = 0; id < prefill; id++) {
      if (id % 5 === 0) send({ kind: "stage", note: `准备滚动 IQ 缓冲 ${id}/${prefill}` });
      const result = await pool.take(id);
      if (result.error) throw Error(result.error);
    }
    const wallStart = performance.now();
    const sampleWallTime = sample => wallStart + sample * 1000 / plan.sample_rate_hz;
    send({
      kind: "start", wallStart, origin: performance.timeOrigin, hfss,
      clock: {
        gps_origin_ns: plan.adc_gps_origin_ns,
        sample_rate_hz: plan.sample_rate_hz,
        delay_sigma_m: code5PortSettings.sigma,
        phase_speed_bound_m_s: phaseSpeedBoundMps,
        fractional_timing: timing !== "integer",
      },
      firstTransmitTick: plan.first_transmit_sample,
      periodSamples: plan.period_samples, endSample: plan.end_sample,
    });
    for (let id = 0; id < plan.windows; id++) {
      const transmitTick = plan.first_transmit_sample + id * plan.period_samples;
      const deadline = sampleWallTime(transmitTick + plan.adc_support_samples);
      const result = await pool.take(id, deadline);
      if (result?.fatal) throw Error(result.error);
      if (!result || result.readyAt > deadline || result.error) {
        await waitUntil(deadline);
        send({ kind: "adc-unavailable", id, reason: result?.error ?? "合成 IQ 未在 ADC 截止前就绪" });
      } else {
        const { bytes, first_sample, activity_ready_sample, simulated_emitters } = result;
        await waitUntil(sampleWallTime(activity_ready_sample));
        send({ kind: "adc", id, bytes, first_sample, activity_ready_sample, simulated_emitters }, bytes ? [bytes.buffer] : []);
      }
      pool.advance(id);
    }
    send({ kind: "end" });
  } finally {
    pool.close();
  }
}

async function waitUntil(deadline) {
  for (let delay = deadline - performance.now(); delay > 0; delay = deadline - performance.now())
    await new Promise(resolve => setTimeout(resolve, Math.ceil(delay)));
}
