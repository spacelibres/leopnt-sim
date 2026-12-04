import { mountedModel } from "./antenna-fem.mjs";
import { passiveRig } from "./usb-attitude.mjs";
import { code5PortSettings } from "./code5-port.mjs?v=0.9.6";
import { passiveFlightWindows, scorePassiveGroup } from "./passive-flight.mjs?v=0.9.6";
import { passiveRangeFit } from "./passive-fit.mjs?v=0.9.6";
import { flightSeconds, formatLocalMilliseconds, localTimeFields, taiNanoseconds } from "./ocm-clock.mjs?v=0.9.6";
import { tangentFrame } from "./navigation.mjs";
import { passiveQueue } from "./passive-queue.mjs";
import { inReceiveFrame } from "./light-time.mjs";
import { passivePlaybackTime, passiveTimelineFrame } from "./passive-timeline.mjs?v=0.9.6";
import { calculateSimulationCore } from "./navigation-core.mjs";
import { sample as sampleAircraft } from "./flight-model.mjs";

const maxAge = 1000;
const c = 299792458;

const windowStatus = {
  published: "已发布", underdetermined: "无唯一解", unavailable: "定位不可用",
  expired: "结果超时", older: "结果乱序", dropped: "采样窗丢弃",
  empty: "无有效报文", error: "解码异常", missing_adc: "虚拟 ADC 未就绪",
};

export function passiveFlightView(panel, inset, refresh, jump, reportWindow = () => {}) {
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
    inset.hidden = true;
  }

  function selectWindow(id) {
    if (!run?.windows[id]) return false;
    run.selected = id;
    el("window").value = String(id);
    jump(run.windows[id].time);
    refresh();
    return true;
  }

  function start(base, source, aircraft, { paced, useHfss, timing, plan, recording, stationary, solver, solverName, satellites, frontEnd }) {
    stop();
    el("position-date").textContent = localTimeFields(base.epochs[plan ? 0 : 1].utc)?.date ?? "—";
    el("position-time").textContent = "—";
    panel.hidden = false;
    const producer = new Worker(new URL("./passive-producer.mjs?v=0.9.6", import.meta.url), { type: "module" });
    const consumers = Array.from({ length: plan ? 6 : useHfss ? 4 : 3 }, () =>
      new Worker(new URL("./passive-consumer.mjs?v=0.9.6", import.meta.url), { type: "module" }));
    const idle = [];
    const active = new Map();
    const q = passiveQueue(paced ? maxAge : null, paced ? 5 : passiveFlightWindows);
    const fit = solver === "single" ? null : passiveRangeFit(stationary, solver);
    const frame = tangentFrame(base.anchor_ecef_m);
    const anchor = plan ? 0 : flightSeconds(taiNanoseconds(base.epochs[1].utc) - taiNanoseconds(base.epochs[0].utc));
    const { mount: at, attitude } = passiveRig(aircraft, mountedModel(code5PortSettings.antenna), recording, anchor);
    const takeoffHeight = sampleAircraft(aircraft, 0).position[2];
    const bodyAt = time => frame.toECEF(sampleAircraft(aircraft, time).position);
    const antennaHeightAt = time => {
      try {
        return at(time).position[2] - takeoffHeight;
      } catch {
        return null;
      }
    };
    const windows = Array(plan?.windows ?? passiveFlightWindows).fill(null);
    const options = windows.map((_, id) => {
      const option = new Option((id + 1) + " · 等待", String(id));
      option.disabled = true;
      return option;
    });
    const select = el("window");
    select.replaceChildren(new Option("选择接收窗", ""), ...options);
    select.disabled = true;
    const current = run = {
      producer, consumers, paced, useHfss, timing, anchor, q, rows: [], windows, attitude,
      recording, solver, solverName, satellites, bodyAt, antennaHeightAt, frontEnd,
      following: paced, selected: null, note: "核验 OCM 锚点并准备发射机",
      captured: 0, processed: 0, dropped: 0, expired: 0, older: 0, empty: 0, highWater: 0, errors: 0,
      missingAdc: 0, completed: 0, publishedWindows: 0, jointPublished: 0, rmsCount: 0, squaredError: 0,
      duration: plan ? (plan.end_sample - plan.first_transmit_sample) / plan.sample_rate_hz : 10,
    };
    const emitterCounts = new Map();
    function timeOf(sample) {
      const rate = current.clock.sample_rate_hz;
      return anchor + (sample - current.firstTransmitTick) / rate;
    }
    function wallOf(sample) {
      return current.wallStart + sample * 1000 / current.clock.sample_rate_hz;
    }
    const timeAtWall = stamp => anchor + (stamp - current.wallAnchor) / 1000;
    const truthTime = sample => timeOf(sample) - code5PortSettings.bias / c;
    const truthAt = sample => at(truthTime(sample)).position;
    function completeWindow(id, status, stamp, row = null, detail = null) {
      const time = row?.time ?? anchor + id * current.period;
      current.completed++;
      if (status === "published") {
        current.publishedWindows++;
        if (row.method === "joint") current.jointPublished++;
        const error = row.coordinates?.error?.spatial_m;
        if (Number.isFinite(error)) {
          current.rmsCount++;
          current.squaredError += error * error;
        }
      }
      windows[id] = {
        id, status, time, row, detail,
        availableAt: paced ? Math.max(time, timeAtWall(stamp)) : time,
        fix: status === "published" ? row : null,
      };
      options[id].textContent = (id + 1) + " · " + (windowStatus[status] ?? "定位不可用");
      options[id].disabled = false;
      const method = status === "published" ? row.method : null;
      reportWindow({
        cycle: id + 1, epoch: time, status,
        reference_utc: status === "published" ? row.reference_utc ?? null : null,
        message: "第 " + (id + 1) + " 窗 · " + (method === "joint" ? "联合定位"
          : method === "single" ? "单窗定位" : windowStatus[status] ?? "定位不可用"),
        kind: status === "published" ? "fix" : status === "error" ? "warning" : "missing",
        latency_ms: row?.latencyMs ?? null,
        published_flight_s: row?.publishedAt ?? null,
        position_method: method,
        solver: current.solver,
        joint_window_s: row?.jointWindowS ?? null,
        window_screening: row?.screening ?? null,
        rejected_cycle: row?.rejectedCycle ?? null,
        epoch_weights: row?.epochWeights ?? null,
        quality_estimator: row?.qualityEstimator ?? null,
        quality_factors: row?.qualityFactors ?? null,
        recovery_trigger: row?.recoveryTrigger ?? null,
        joint_cycles: method === "joint" ? row.jointCycles : [],
        joint_observations: method === "joint" ? row.jointObservations : null,
        joint_reason: row?.jointReason ?? null,
        joint_compute_ms: row?.jointMs ?? null,
        simulation_error_3d_m: row?.coordinates?.error?.spatial_m ?? null,
        diagnostic: true,
        ...(current.frontEnd && { front_end: current.frontEnd }),
        simulated_emitter_capacity: satellites,
        simulated_emitters: emitterCounts.get(id) ?? null,
        decoded_ranges: row?.observations.length ?? null,
        reason: detail ?? row?.reason ?? null,
        used_fleets: row?.links?.map(link => link.fleet) ?? [],
        seek: () => run === current && selectWindow(id),
      });
      emitterCounts.delete(id);
    }
    function drop(jobs, stamp) {
      current.dropped += jobs.length;
      for (const job of jobs) completeWindow(job.id, "dropped", stamp);
    }
    function finishWhenIdle() {
      if (!current.inputDone || active.size || q.size || current.finishedAt != null) return;
      current.finishedAt = performance.now();
      current.note = "试验完成";
      close(current);
    }
    function pump() {
      while (idle.length) {
        const now = performance.now();
        const { job, expired } = q.take(now);
        drop(expired, now);
        if (!job) break;
        const worker = idle.pop();
        active.set(worker, job);
        const { id, bytes, first_sample } = job;
        worker.postMessage({ id, bytes, firstSample: first_sample, clock: current.clock }, [bytes.buffer]);
      }
      finishWhenIdle();
    }
    function fail(reason) {
      if (current.finishedAt != null) return;
      current.note = reason;
      current.finishedAt = performance.now();
      current.failed = true;
      current.following = false;
      close(current);
      refresh();
    }
    producer.onerror = event => fail(event.message || "虚拟 ADC 未完成");
    producer.onmessage = ({ data }) => {
      if (run !== current || current.failed) return;
      if (data.kind === "ready") {
        producer.postMessage({
          base, source, windows: windows.length, paced, useHfss, timing, plan, recording, stationary, satellites,
          useHfssThrough: Boolean(frontEnd),
        });
      } else if (data.kind === "start") {
        current.clock = data.clock;
        current.hfss = data.hfss;
        current.firstTransmitTick = data.firstTransmitTick;
        current.wallStart = data.origin + data.wallStart - performance.timeOrigin;
        current.wallAnchor = wallOf(current.firstTransmitTick);
        current.period = data.periodSamples / data.clock.sample_rate_hz;
        current.end = timeOf(data.endSample);
        select.disabled = false;
        current.note = paced ? "按虚拟 ADC 时钟限龄回放" : "离线采集与解码并行运行";
      } else if (data.kind === "adc") {
        current.captured++;
        emitterCounts.set(data.id, data.simulated_emitters);
        if (!data.bytes) {
          current.empty++;
          completeWindow(data.id, "empty", performance.now());
        }
        else {
          const readyAt = wallOf(data.activity_ready_sample);
          const ingestedAt = performance.now();
          const { dropped } = q.add({ ...data, readyAt, ingestedAt }, ingestedAt);
          drop(dropped, ingestedAt);
          current.highWater = Math.max(current.highWater, q.size);
          pump();
        }
      } else if (data.kind === "adc-unavailable") {
        current.missingAdc++;
        completeWindow(data.id, "missing_adc", performance.now(), null, data.reason);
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
        if (run !== current || current.failed) return;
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
          let instant = null;
          const groups = data.report.groups;
          for (const decoded of groups) {
            let group = decoded;
            const fitStart = performance.now();
            const jointResult = fit && decoded === groups.at(-1) ? fit(job.id, decoded) : null;
            const solved = jointResult?.solution;
            const useJoint = solved?.status === "available" && Number.isFinite(solved.latest_clock_bias_m);
            const rejected = solved?.screening === "rejected_current";
            if (useJoint || rejected) {
              group = {
                ...decoded,
                status: solved.status,
                rank: solved.rank,
                uncertainty: solved.uncertainty,
                missing_inputs: solved.missing_inputs,
                reason: solved.reason,
                position_ecef_m: solved.position_ecef_m,
                clock_bias_m: solved.latest_clock_bias_m,
                used: useJoint ? decoded.observations.map(observation => observation.name) : [],
              };
            }
            const publishedAt = performance.now();
            let disposition = group.status;
            if (group.position_ecef_m) disposition = paced
              ? q.admit(group.reference_sample, wallOf(group.reference_sample), publishedAt) : "published";
            if (disposition === "expired") current.expired++;
            if (disposition === "older") current.older++;
            const truth = group.reference_sample == null ? null : truthAt(group.reference_sample);
            const body = truth ? bodyAt(truthTime(group.reference_sample)) : null;
            const geometry = disposition === "published" && truth ? {
              position: frame(group.position_ecef_m),
              truth,
              links: group.observations.filter(o => group.used.includes(o.name)).map(o => ({
                fleet: o.fleet_number,
                antenna: truthAt(o.receive_sample + (timing === "fractional" ? o.receive_sample_fraction : 0)),
                satellite: frame(inReceiveFrame(o.satellite_ecef_m, (o.pseudorange_m - group.clock_bias_m) / c)),
              })),
            } : null;
            const row = {
              ...group,
              ...geometry,
              time: group.reference_sample == null ? null : timeOf(group.reference_sample),
              coordinates: truth ? scorePassiveGroup(
                geometry ? group : { ...group, position_ecef_m: null },
                () => frame.toECEF(truth), body,
              ) : null,
              antennaUp: truth ? truth[2] - takeoffHeight : null,
              publishedAt: paced && disposition === "published" ? timeAtWall(publishedAt) : null,
              disposition,
              latencyMs: paced && disposition === "published" ? publishedAt - wallOf(group.reference_sample) : null,
              method: group.position_ecef_m ? useJoint ? "joint" : "single" : null,
              rankRequired: rejected || useJoint ? (stationary ? 3 : 6) : 4,
              jointCycles: jointResult?.cycles ?? [],
              jointObservations: solved?.observations ?? null,
              jointReason: jointResult?.reason ?? null,
              jointWindowS: solved?.window_s ?? (useJoint && stationary ? 1 : null),
              screening: solved?.screening ?? null,
              rejectedCycle: solved?.rejected_step == null ? null : solved.rejected_step + 1,
              epochWeights: solved?.epoch_weights ?? null,
              qualityEstimator: jointResult?.qualityEstimator ?? null,
              qualityFactors: jointResult?.qualityFactors ?? null,
              recoveryTrigger: jointResult?.recoveryTrigger ?? null,
              jointMs: jointResult ? publishedAt - fitStart : null,
              queueMs: Math.max(0, data.startedAt - performance.timeOrigin - job.ingestedAt),
              receiveMs: data.report.receive_ms,
              geometryMs: data.report.geometry_ms,
            };
            current.rows.push(row);
            if (!instant || (row.time ?? -Infinity) >= (instant.time ?? -Infinity)) instant = row;
          }
          if (!instant) current.empty++;
          completeWindow(job.id, instant?.disposition ?? "empty", performance.now(), instant);
        } else {
          current.errors++;
          current.lastError = data.reason;
          completeWindow(job.id, "error", performance.now());
        }
        pump();
        refresh();
      };
    }
    select.onchange = () => {
      if (select.value !== "") selectWindow(Number(select.value));
      else current.selected = null;
      refresh();
    };
    el("jump").onclick = () => {
      const id = windows.findLastIndex(window => window?.fix);
      if (id >= 0) selectWindow(id);
    };
  }

  function setFollowing(value, clearSelection = false) {
    if (!run) return;
    run.following = value && run.paced;
    if (value || clearSelection) {
      run.selected = null;
      el("window").value = "";
    }
  }

  function playback(now) {
    if (!run) return null;
    return {
      ...passivePlaybackTime(run.anchor, run.end, run.wallAnchor, run.failed ? run.finishedAt : now, run.finishedAt, maxAge),
      anchor: run.anchor, end: run.end ?? run.anchor, period: run.period ?? null,
      duration: run.duration,
      following: run.following, ready: run.wallAnchor != null, failed: run.failed,
      playable: run.paced,
    };
  }

  function inspect(time, showTrail) {
    if (!run) return null;
    const published = run.rows.filter(r => r.disposition === "published");
    const result = passiveTimelineFrame(run.windows, time, run.selected, run.paced ? maxAge / 1000 : null, showTrail);
    const { current, fix: row, age, expired, historical } = result;
    const snapshot = current?.row;
    const coords = row?.coordinates;
    const frameTime = snapshot?.time ?? current?.time ?? time;
    const body = snapshot?.coordinates?.body ?? calculateSimulationCore("flight_position", {
      body_ecef_m: run.bodyAt(frameTime),
    }).body;
    const antennaUp = snapshot?.antennaUp ?? run.antennaHeightAt(frameTime);
    el("status").textContent = run.note;
    el("timing").textContent = run.timing === "fractional" ? "亚样点传播与测距" : "整数样点传播与测距";
    const antennaResponse = run.hfss
      ? run.hfss.solver + " · 11.70 GHz 轴向实现增益 " + run.hfss.boresight_dbi.toFixed(2) + " dBi · 仿真方向图"
      : run.useHfss ? "准备 HFSS 仿真方向图" : "TE₁₀ 解析方向响应";
    el("rf").textContent = antennaResponse + (run.frontEnd
      ? " · HFSS 波导试件 S21 · 11.70 GHz 群时延 " + run.frontEnd.center_group_delay_ns.toFixed(3) + " ns"
      : "");
    const delays = published.map(r => r.latencyMs).filter(Number.isFinite);
    el("counters").textContent = [
      "仿真发射容量 " + run.satellites + " 颗",
      "ADC 周期 " + (run.captured + run.missingAdc) + "/" + run.windows.length, "已处理 " + run.processed, "解码线程 " + run.consumers.length,
      "唯一解 " + published.length, "等待 " + run.q.size, "丢弃 " + run.dropped,
      "队列峰值 " + run.highWater, "迟到解 " + run.expired, "乱序解 " + run.older,
      delays.length ? "最大发布延迟 " + Math.max(...delays).toFixed(1) + " ms" : null,
      "无有效报文 " + run.empty, run.duration > 10 ? "IQ 未就绪 " + run.missingAdc : null,
      "处理异常 " + run.errors,
    ].filter(Boolean).join(" · ");
    el("coverage").textContent = run.completed ? [
      "定位覆盖率 " + (100 * run.publishedWindows / run.completed).toFixed(1) + "%（"
        + run.publishedWindows + "/" + run.completed + " 已结束周期）",
      run.solver !== "single" ? run.solverName + " · 联合 " + run.jointPublished + " 解 · 单窗 "
        + (run.publishedWindows - run.jointPublished) + " 解" : null,
      run.rmsCount ? "已发布同历元三维误差 RMS "
        + Math.sqrt(run.squaredError / run.rmsCount).toFixed(2) + " m" : null,
    ].filter(Boolean).join(" · ") : "";
    el("jump").disabled = !published.length;
    const show = (value, decimals, suffix) => Number.isFinite(value) ? value.toFixed(decimals) + suffix : "—";
    el("age").textContent = [
      historical ? "回看第 " + (run.selected + 1) + " 窗" : run.following ? "跟随实时回放" : "时间轴检查",
      expired ? "最新解已超时" : row ? (row.method === "joint" ? run.solverName : "单窗定位")
        + " · 当前历元 " + row.links.length + " 颗参解" : "当前窗暂无卫星解",
    ].join(" · ");
    el("observation").textContent = row ? [
      "观测飞行 " + show(row.time, 3, " s"),
      row.publishedAt != null ? "发布飞行 " + show(row.publishedAt, 3, " s") : null,
      !historical ? "数据龄 " + show(age, 3, " s") : null,
    ].filter(Boolean).join(" · ") : "仿真时刻 " + show(frameTime, 3, " s");
    const observedTime = localTimeFields(snapshot?.reference_utc);
    const date = el("position-date"), epoch = el("position-time");
    if (observedTime && date.textContent !== observedTime.date) date.textContent = observedTime.date;
    const epochText = row ? observedTime?.time ?? "—" : "—";
    if (epoch.textContent !== epochText) epoch.textContent = epochText;
    el("latency").textContent = row ? [
      row.latencyMs == null ? null : "观测至发布 " + show(row.latencyMs, 1, " ms"),
      "排队与派发 " + show(row.queueMs, 1, " ms"),
      "信号处理 " + show(row.receiveMs, 1, " ms"),
      "单窗求解 " + show(row.geometryMs, 1, " ms"),
      row.jointMs == null ? null : "联合处理 " + show(row.jointMs, 1, " ms"),
    ].filter(Boolean).join(" · ") : "";
    for (const [key, p] of [
      ["estimate", coords?.estimate], ["truth", snapshot?.coordinates?.truth], ["body", body],
    ]) {
      const values = [show(p?.longitude_deg, 7, "°"), show(p?.latitude_deg, 7, "°"),
        show(p?.ellipsoid_height_m, 2, " m")];
      const cells = el(key).cells;
      values.forEach((value, i) => { cells[i + 1].textContent = value; });
    }
    el("antenna-height").textContent = show(antennaUp, 2, " m");
    el("error").textContent = show(coords?.error?.spatial_m, 2, " m");
    el("horizontal").textContent = show(coords?.error?.horizontal_m, 2, " m");
    const height = coords?.error?.height_difference_m;
    el("height").textContent = (height > 0 ? "+" : "") + show(height, 2, " m");
    el("quality").textContent = snapshot ? "第 " + (current.id + 1) + " 窗 · 报文发射（本地） " +
      (formatLocalMilliseconds(snapshot.utc) ?? "—") + " · " +
      snapshot.observations.length + " 条当窗独立伪距 · 秩 " + (snapshot.rank ?? "—") + "/" + snapshot.rankRequired + " · " +
      ([windowStatus[snapshot.disposition], snapshot.reason].filter(Boolean).join(" · ")) +
      (snapshot.method === "joint" ? " · 联合 " + snapshot.jointCycles.length + " 历元／" + snapshot.jointObservations + " 条伪距"
        + (snapshot.jointWindowS == null ? "" : " · 窗口 " + snapshot.jointWindowS + " 秒")
        : snapshot.jointReason ? " · 联合暂不可用 · " + snapshot.jointReason : "") +
      (snapshot.rejectedCycle == null ? "" : " · 筛除第 " + snapshot.rejectedCycle + " 窗") +
      (snapshot.recoveryTrigger ? " · 扩窗回退" : "") +
      (row?.links.length ? " · 仿真通道 " + row.links.map(link => link.fleet).join("、") : "")
      : (current ? "第 " + (current.id + 1) + " 窗 · " + windowStatus[current.status]
        + (current.detail ? " · " + current.detail : "") : run.lastError ?? "");
    showErrorInset(inset, row);
    return { fix: row, segments: result.segments };
  }
  return { start, stop, inspect, playback, setFollowing, selectWindow,
    attitude: time => run?.attitude?.(time),
    get recording() { return run?.recording ?? null; },
  };
}

function showErrorInset(inset, fix) {
  inset.hidden = !fix;
  if (!fix || inset.reference === fix) return;
  inset.reference = fix;
  const canvas = inset.querySelector("canvas");
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const [east, north, up] = fix.position.map((x, i) => x - fix.truth[i]);
  const range = Math.max(1, Math.ceil(Math.max(Math.abs(east), Math.abs(north))));
  const scale = 41 / range, x = 100, y = 51;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.font = "11px system-ui";
  ctx.strokeStyle = "#598086";
  ctx.fillStyle = "#c9dedb";
  ctx.beginPath();
  ctx.moveTo(x - 46, y); ctx.lineTo(x + 46, y);
  ctx.moveTo(x, y + 46); ctx.lineTo(x, y - 46);
  ctx.stroke();
  ctx.fillText("东", x + 50, y + 3);
  ctx.fillText("北", x + 7, y + 2 - 41);
  ctx.fillText(range + " m", x + 32, y + 16);
  ctx.strokeStyle = "#ffc968";
  ctx.beginPath();
  ctx.moveTo(x, y); ctx.lineTo(x + east * scale, y - north * scale);
  ctx.stroke();
  for (const [px, py, color] of [[x, y, "#6de5cc"], [x + east * scale, y - north * scale, "#ffc968"]]) {
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.arc(px, py, 3.3, 0, 2 * Math.PI);
    ctx.fill();
  }
  inset.querySelector("output").textContent =
    "东 " + east.toFixed(2) + " · 北 " + north.toFixed(2) + " · 上 " + up.toFixed(2) + " m";
}
