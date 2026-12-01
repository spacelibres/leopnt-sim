import { mountedModel, mountTrajectory } from "./antenna-fem.mjs";
import { code5PortSettings } from "./code5-port.mjs";
import { passiveFlightWindows, scorePassiveGroup } from "./passive-flight.mjs";
import { flightSeconds, taiNanoseconds } from "./ocm-clock.mjs";
import { tangentFrame } from "./navigation.mjs";
import { passiveQueue } from "./passive-queue.mjs";

const maxAge = 1000;
const c = 299792458;

export function passiveFlightView(panel, refresh, jump) {
  if (!panel) return null;
  const el = name => panel.querySelector("[data-passive=" + name + "]");
  let run;
  function close(current) {
    current.producer.terminate();
    for (const worker of current.consumers) worker.terminate();
  }
  function stop() {
    if (run) close(run);
    run = null;
    panel.hidden = true;
  }

  function start(base, source, aircraft, paced, useHfss, timing) {
    stop();
    panel.hidden = false;
    const producer = new Worker(new URL("./passive-producer.mjs", import.meta.url), { type: "module" });
    const consumers = Array.from({ length: useHfss ? 4 : 3 }, () =>
      new Worker(new URL("./passive-consumer.mjs", import.meta.url), { type: "module" }));
    const idle = [];
    const active = new Map();
    const q = passiveQueue(paced ? maxAge : null, paced ? 5 : passiveFlightWindows);
    const at = mountTrajectory(aircraft, mountedModel(code5PortSettings.antenna));
    const frame = tangentFrame(base.anchor_ecef_m);
    const anchor = flightSeconds(taiNanoseconds(base.epochs[1].utc) - taiNanoseconds(base.epochs[0].utc));
    const current = run = {
      producer, consumers, paced, useHfss, timing, anchor, q, frame, rows: [], note: "核验 OCM 锚点并准备发射机",
      captured: 0, processed: 0, dropped: 0, expired: 0, older: 0, empty: 0, highWater: 0, errors: 0,
    };
    function timeOf(sample) {
      const rate = current.clock.sample_rate_hz;
      return anchor + (sample - current.firstTransmitTick) / rate;
    }
    function wallOf(sample) {
      return current.wallStart + sample * 1000 / current.clock.sample_rate_hz;
    }
    function finishWhenIdle() {
      if (!current.inputDone || active.size || q.size) return;
      current.note = "试验完成";
      close(current);
    }
    function pump() {
      while (idle.length) {
        const { job, expired } = q.take(performance.now());
        current.dropped += expired.length;
        if (!job) break;
        const worker = idle.pop();
        active.set(worker, job);
        const { id, bytes, first_sample } = job;
        worker.postMessage({ id, bytes, firstSample: first_sample, clock: current.clock }, [bytes.buffer]);
      }
      finishWhenIdle();
    }
    function fail(reason) {
      current.note = reason;
      close(current);
      refresh();
    }
    producer.onerror = event => fail(event.message || "虚拟 ADC 未完成");
    producer.onmessage = ({ data }) => {
      if (run !== current) return;
      if (data.kind === "ready") {
        producer.postMessage({ base, source, windows: passiveFlightWindows, paced, useHfss, timing });
      } else if (data.kind === "start") {
        current.clock = data.clock;
        current.hfss = data.hfss;
        current.firstTransmitTick = data.firstTransmitTick;
        current.wallStart = data.origin + data.wallStart - performance.timeOrigin;
        current.note = paced ? "按虚拟 ADC 时钟限龄回放" : "离线采集与解码并行运行";
      } else if (data.kind === "adc") {
        current.captured++;
        if (!data.bytes) current.empty++;
        else {
          const readyAt = wallOf(data.activity_ready_sample);
          const ingestedAt = performance.now();
          const { dropped } = q.add({ ...data, readyAt, ingestedAt }, ingestedAt);
          current.dropped += dropped.length;
          current.highWater = Math.max(current.highWater, q.size);
          pump();
        }
      } else if (data.kind === "end") {
        current.inputDone = true;
        finishWhenIdle();
      } else if (data.kind === "stage") current.note = data.note;
      else if (data.kind === "error") fail(data.reason);
      refresh();
    };
    for (const worker of consumers) {
      worker.onerror = event => fail(event.message || "被动解码后台任务不可用");
      worker.onmessage = ({ data }) => {
        if (run !== current) return;
        if (data.kind === "ready") {
          idle.push(worker);
          pump();
          return;
        }
        const job = active.get(worker);
        if (job?.id !== data.id) return;
        active.delete(worker);
        idle.push(worker);
        current.processed++;
        if (data.kind === "decoded") {
          const publishedAt = performance.now();
          for (const group of data.report.groups) {
            let disposition = group.status;
            if (group.position_ecef_m) disposition = paced
              ? q.admit(group.reference_sample, wallOf(group.reference_sample), publishedAt) : "published";
            if (disposition === "expired") current.expired++;
            if (disposition === "older") current.older++;
            const row = {
              ...group,
              time: group.reference_sample == null ? null : timeOf(group.reference_sample),
              coordinates: scorePassiveGroup(group, s => frame.toECEF(at(timeOf(s) - code5PortSettings.bias / c).position)),
              disposition,
              latencyMs: paced && group.reference_sample != null ? publishedAt - wallOf(group.reference_sample) : null,
              queueMs: Math.max(0, data.startedAt - performance.timeOrigin - job.ingestedAt),
              receiveMs: data.report.receive_ms,
              geometryMs: data.report.geometry_ms,
            };
            current.rows.push(row);
          }
          current.rows.sort((a, b) => (a.time ?? Infinity) - (b.time ?? Infinity));
          if (!data.report.groups.length) current.empty++;
        } else {
          current.errors++;
          current.lastError = data.reason;
        }
        pump();
        refresh();
      };
    }
    el("jump").onclick = () => {
      const latest = run?.rows.findLast(r => r.disposition === "published");
      if (latest) jump(latest.time);
    };
  }

  function inspect(time) {
    if (!run) return null;
    const published = run.rows.filter(r => r.disposition === "published");
    const latest = published.findLast(r => r.time <= time);
    const snapshot = run.rows.findLast(r => r.time != null && r.time <= time);
    const age = latest ? Math.max(0, time - latest.time) : null;
    const expired = run.paced && age > maxAge / 1000;
    const row = expired ? null : latest;
    const coords = row?.coordinates;
    el("status").textContent = run.note;
    el("timing").textContent = run.timing === "fractional" ? "亚样点传播与测距" : "整数样点传播与测距";
    el("rf").textContent = run.hfss
      ? run.hfss.solver + " · 11.70 GHz 轴向实现增益 " + run.hfss.boresight_dbi.toFixed(2) + " dBi · 仿真方向图"
      : run.useHfss ? "准备 HFSS 仿真方向图" : "TE₁₀ 解析方向响应";
    const delays = published.map(r => r.latencyMs).filter(Number.isFinite);
    el("counters").textContent = [
      "ADC 周期 " + run.captured + "/" + passiveFlightWindows, "已处理 " + run.processed, "解码线程 " + run.consumers.length,
      "唯一解 " + published.length, "等待 " + run.q.size, "丢弃 " + run.dropped,
      "队列峰值 " + run.highWater, "迟到解 " + run.expired, "乱序解 " + run.older,
      delays.length ? "最大发布延迟 " + Math.max(...delays).toFixed(1) + " ms" : null,
      "无有效报文 " + run.empty, "处理异常 " + run.errors,
    ].filter(Boolean).join(" · ");
    el("jump").disabled = !published.length;
    el("age").textContent = !latest ? "当前时刻暂无已发布卫星解"
      : (expired ? "已超时 · " : "最近卫星解 · ") + "飞行 " + latest.time.toFixed(3) + " s · 数据龄 " + age.toFixed(3) + " s";
    const show = (value, decimals, suffix) => Number.isFinite(value) ? value.toFixed(decimals) + suffix : "—";
    el("latency").textContent = row ? [
      row.latencyMs == null ? null : "观测至发布 " + show(row.latencyMs, 1, " ms"),
      "排队与派发 " + show(row.queueMs, 1, " ms"),
      "信号处理 " + show(row.receiveMs, 1, " ms"),
      "位置求解 " + show(row.geometryMs, 1, " ms"),
    ].filter(Boolean).join(" · ") : "";
    for (const key of ["estimate", "truth"]) {
      const p = coords?.[key];
      el(key).textContent = [show(p?.longitude_deg, 7, "°"), show(p?.latitude_deg, 7, "°"),
        show(p?.ellipsoid_height_m, 2, " m")].join(" / ");
    }
    el("error").textContent = show(coords?.error?.spatial_m, 2, " m");
    el("quality").textContent = snapshot ? (snapshot.utc ?? "") + " · " +
      snapshot.observations.length + " 条独立伪距 · 秩 " + (snapshot.rank ?? "—") + "/4 · " +
      (snapshot.disposition === "expired" ? "结果超时" : snapshot.reason ?? snapshot.disposition)
      : (run.lastError ?? "");
    return row ? { position: run.frame(row.position_ecef_m), historical: age > 0.025 } : null;
  }
  return { start, stop, inspect };
}
