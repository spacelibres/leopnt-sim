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
  function stop() {
    run?.producer.terminate();
    run?.consumer.terminate();
    run = null;
    panel.hidden = true;
  }

  function start(base, source, aircraft, paced) {
    stop();
    panel.hidden = false;
    const producer = new Worker(new URL("./passive-producer.mjs", import.meta.url), { type: "module" });
    const consumer = new Worker(new URL("./passive-consumer.mjs", import.meta.url), { type: "module" });
    const q = passiveQueue(paced ? maxAge : null, paced ? 5 : passiveFlightWindows);
    const at = mountTrajectory(aircraft, mountedModel(code5PortSettings.antenna));
    const frame = tangentFrame(base.anchor_ecef_m);
    const anchor = flightSeconds(taiNanoseconds(base.epochs[1].utc) - taiNanoseconds(base.epochs[0].utc));
    const current = run = {
      producer, consumer, paced, anchor, q, frame, rows: [], note: "核验 OCM 锚点并准备发射机",
      captured: 0, processed: 0, dropped: 0, expired: 0, empty: 0, highWater: 0, errors: 0,
    };
    function timeOf(sample) {
      const rate = current.clock.sample_rate_hz;
      return anchor + (sample - current.firstTransmitTick) / rate;
    }
    function wallOf(sample) {
      return current.wallStart + sample * 1000 / current.clock.sample_rate_hz;
    }
    function finishWhenIdle() {
      if (!current.inputDone || current.active || q.size) return;
      current.note = "试验完成";
      producer.terminate();
      consumer.terminate();
    }
    function pump() {
      if (!current.receiverReady || current.active) return;
      const { job, expired } = q.take(performance.now());
      current.dropped += expired.length;
      if (!job) {
        finishWhenIdle();
        return;
      }
      current.active = job;
      const { id, bytes, first_sample } = job;
      consumer.postMessage({ id, bytes, firstSample: first_sample, clock: current.clock }, [bytes.buffer]);
    }
    function fail(reason) {
      current.note = reason;
      producer.terminate();
      consumer.terminate();
      refresh();
    }
    producer.onerror = event => fail(event.message || "虚拟 ADC 未完成");
    consumer.onerror = event => fail(event.message || "被动解码后台任务不可用");
    producer.onmessage = ({ data }) => {
      if (run !== current) return;
      if (data.kind === "ready") {
        producer.postMessage({ base, source, windows: passiveFlightWindows, paced });
      } else if (data.kind === "start") {
        current.clock = data.clock;
        current.firstTransmitTick = data.firstTransmitTick;
        current.wallStart = data.origin + data.wallStart - performance.timeOrigin;
        current.note = paced ? "按虚拟 ADC 时钟限龄回放" : "离线采集与解码并行运行";
      } else if (data.kind === "adc") {
        current.captured++;
        if (!data.bytes) current.empty++;
        else {
          const readyAt = wallOf(data.activity_ready_sample);
          const { dropped } = q.add({ ...data, readyAt }, performance.now());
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
    consumer.onmessage = ({ data }) => {
      if (run !== current) return;
      if (data.kind === "ready") {
        current.receiverReady = true;
        pump();
        return;
      }
      if (current.active?.id !== data.id) return;
      current.active = null;
      current.processed++;
      if (data.kind === "decoded") {
        const publishedAt = performance.now();
        for (const group of data.report.groups) {
          const disposition = group.position_ecef_m
            ? q.admit(group.reference_sample, wallOf(group.reference_sample), publishedAt)
            : group.status;
          if (disposition === "expired") current.expired++;
          const row = {
            ...group,
            time: group.reference_sample == null ? null : timeOf(group.reference_sample),
            coordinates: scorePassiveGroup(group, s => frame.toECEF(at(timeOf(s) - code5PortSettings.bias / c).position)),
            disposition, decodeMs: data.decodeMs,
          };
          current.rows.push(row);
        }
        if (!data.report.groups.length) current.empty++;
      } else {
        current.errors++;
        current.lastError = data.reason;
      }
      pump();
      finishWhenIdle();
      refresh();
    };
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
    el("counters").textContent = [
      "ADC 周期 " + run.captured + "/" + passiveFlightWindows, "已处理 " + run.processed,
      "唯一解 " + published.length, "等待 " + run.q.size, "丢弃 " + run.dropped,
      "队列峰值 " + run.highWater, "迟到解 " + run.expired,
      "无有效报文 " + run.empty, "处理异常 " + run.errors,
    ].join(" · ");
    el("jump").disabled = !published.length;
    el("age").textContent = !latest ? "当前时刻暂无已发布卫星解"
      : (expired ? "已超时 · " : "最近卫星解 · ") + "飞行 " + latest.time.toFixed(3) + " s · 数据龄 " + age.toFixed(3) + " s";
    const show = (value, decimals, suffix) => Number.isFinite(value) ? value.toFixed(decimals) + suffix : "—";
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
