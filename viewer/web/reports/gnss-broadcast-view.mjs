import { calculateSimulationCore } from "./navigation-core.mjs";
import { tangentFrame } from "./navigation.mjs";
import { gnssRunLog } from "./gnss-run-log.mjs?v=0.2.5";

const bridge = "http://127.0.0.1:8772";

function dayKey(date) {
  const start = Date.UTC(date.getUTCFullYear(), 0, 1);
  return String(date.getUTCFullYear()) + String(1 + Math.floor((date.getTime() - start) / 86400000)).padStart(3, "0");
}

async function archive(day, report) {
  let response;
  try {
    response = await fetch(bridge + "/gnss-broadcast?day=" + day, {
      signal: AbortSignal.timeout(38000), cache: "no-store",
    });
  } catch (error) {
    if (error.name === "TimeoutError")
      throw Error("等待 BKG 广播星历超时（UTC 年／年积日 " + day + "）。可以重试或选取本地 RINEX 文件。");
    throw Error("无法连接本地 USB 数据桥获取广播星历。请检查串口数据服务后重试。");
  }
  report.http_status = response.status;
  if (!response.ok)
    throw Error("BKG 暂无可下载的广播星历（UTC 年／年积日 " + day + "）。可以重试或选取本地 RINEX 文件。");
  try {
    return await new Response(response.body.pipeThrough(new DecompressionStream("gzip"))).text();
  } catch {
    throw Error("BKG 广播星历文件解压失败（UTC 年／年积日 " + day + "）。可以重试或选取本地 RINEX 文件。");
  }
}

async function filesFor(utc, log) {
  const request = async day => {
    const start = performance.now();
    const details = { day, http_status: null, reason: null };
    try {
      return await archive(day, details);
    } catch (error) {
      details.reason = error.message;
      throw error;
    } finally {
      log.add("ephemeris", { ...details, elapsed_ms: performance.now() - start });
    }
  };
  const date = new Date(utc);
  const current = request(dayKey(date));
  if (date.getUTCHours() >= 4) return [await current];
  const yesterday = new Date(date.getTime() - 86400000);
  const results = await Promise.allSettled([current, request(dayKey(yesterday))]);
  const available = results.filter(r => r.status === "fulfilled").map(r => r.value);
  if (!available.length) throw results[0].reason;
  return available;
}

async function fileText(file) {
  return file.name.toLowerCase().endsWith(".gz")
    ? new Response(file.stream().pipeThrough(new DecompressionStream("gzip"))).text()
    : file.text();
}

function download(band, utc, elapsed) {
  const data = new DataView(new ArrayBuffer(band.iq.length * 2));
  band.iq.forEach((x, i) => data.setInt16(i * 2, x, true));
  const url = URL.createObjectURL(new Blob([data.buffer], { type: "application/octet-stream" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = band.system + "_" + band.center_hz + "Hz_" + band.sample_rate_hz +
    "sps_" + utc.replace(/[:.]/g, "-") + "_" + elapsed.toFixed(1) + "s.iq16le";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 500);
}

export function gnssBroadcastView(panel, readFix, moduleFixAt, invalidate) {
  const el = id => panel.querySelector("#usb-hybrid-" + id);
  let run, lastLog;
  const preview = el("iq");
  const ctx = preview.getContext("2d");

  function draw(band) {
    const w = preview.width, h = preview.height;
    ctx.fillStyle = "#10222a";
    ctx.fillRect(0, 0, w, h);
    ctx.strokeStyle = "#3c5962";
    ctx.beginPath();
    ctx.moveTo(0, h / 2);
    ctx.lineTo(w, h / 2);
    ctx.stroke();
    if (!band) return;
    const n = 100;
    for (const [component, color] of [[0, "#5ad9ff"], [1, "#ffc470"]]) {
      ctx.strokeStyle = color;
      ctx.beginPath();
      for (let i = 0; i < n; i++) {
        const x = w * i / (n - 1), y = h / 2 - band.iq[2 * i + component] / 32767 * (h / 2 - 4);
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.stroke();
    }
  }

  function showBand() {
    const band = run?.signal?.bands.find(b => b.system === el("band").value);
    draw(band);
    el("export").disabled = !band;
    el("band-status").textContent = band
      ? (band.system === "GPS" ? "GPS L1 C/A" : "北斗 B1I") + " · "
        + (band.center_hz / 1e6).toFixed(3) + " MHz · " + (band.sample_rate_hz / 1e6).toFixed(3)
        + " MS/s · 1 ms 测距码样段 · I 蓝／Q 橙"
      : "当前频段无有效仿真链路";
  }
  function renderResult(result, processingMs) {
    const { signal, position, reference_ecef_m } = result;
    const joint = result.joint_fit?.position_ecef_m ? result.joint_fit : null;
    const screening = result.joint_fit?.screening ?? null;
    const rejectedCurrent = screening === "rejected_current";
    const published = joint ?? (rejectedCurrent ? result.joint_fit : position);
    const estimateEcef = published.position_ecef_m;
    run.signal = signal;
    run.processed++;
    const { estimate, truth, error, gga_geoid_undulation_m } = calculateSimulationCore("flight_position", {
      truth_ecef_m: reference_ecef_m, estimate_ecef_m: estimateEcef,
      gga_height_reference: run.ggaHeightReference,
    });
    if (error) {
      run.unique++;
      run.squares += error.spatial_m ** 2;
      run.heightSquares += error.height_difference_m ** 2;
    }
    if (run.windowSeconds) {
      el("joint").textContent = joint
        ? (joint.window_s ?? run.windowSeconds) + (run.stationary ? " 秒联合解" : " 秒末端联合解")
          + " · " + joint.epochs + " 个历元 · " + joint.observations + " 条伪距"
          + (run.moving.robust && !run.stationary ? " · 降权 " + joint.downweighted_observations + " 条" : "")
          + (result.quality_estimator === "robust_fallback" ? " · 回退鲁棒解" : "")
          + (screening === "rejected_historical" ? " · 排除第 " + (joint.rejected_step + 1) + " 窗" : "")
        : result.joint_fit
          ? "联合解暂不可用 · " + result.joint_fit.reason
          : "等待 " + run.windowSeconds + " 秒联合观测就绪";
      if (joint && result.error && error) {
        const paired = run.paired;
        paired.count++;
        paired.single += result.error.spatial_m ** 2;
        paired.joint += error.spatial_m ** 2;
        el("joint-rms").textContent = "同历元三维 RMSE · " + paired.count + " 窗 · 单窗 "
          + Math.sqrt(paired.single / paired.count).toFixed(3) + " m · 联合 "
          + Math.sqrt(paired.joint / paired.count).toFixed(3) + " m";
      }
    }
    el("epoch").textContent = (run.stationary ? "静止 " : "飞行 ") + signal.elapsed_s.toFixed(1)
      + " s · " + signal.links.length + " 路信号 · 秩 " + published.rank + (joint ? (run.stationary ? "/3" : "/6") : "/4")
      + " · 处理 " + processingMs.toFixed(0) + " ms";
    const coordinate = value => value ? value.longitude_deg.toFixed(7) + "° / "
      + value.latitude_deg.toFixed(7) + "° / " + value.ellipsoid_height_m.toFixed(2) + " m" : "—";
    const heightDifference = value => (value > 0 ? "+" : "") + value.toFixed(2) + " m";
    el("reference").textContent = "仿真天线真值（WGS84 椭球高） " + coordinate(truth);
    el("position").textContent = "IQ 解算（WGS84 椭球高） " + coordinate(estimate);
    if (run.stationary) {
      const utc = run.utcMs + Math.round(signal.elapsed_s * 1000);
      const module = moduleFixAt(utc);
      const comparison = module ? calculateSimulationCore("flight_position", {
        truth_ecef_m: module.ecef, estimate_ecef_m: estimateEcef,
        gga_height_reference: run.ggaHeightReference,
      }) : null;
      el("module").textContent = comparison?.error
        ? "COM4 对照（WGS84 椭球高） " + coordinate(comparison.truth) + " · 模块 UTC " + new Date(module.utc).toISOString()
          + " · IQ 历元 " + new Date(utc).toISOString() + " · 历元间隔 "
          + ((utc - module.utc) / 1000).toFixed(1) + " s · 水平差 "
          + comparison.error.horizontal_m.toFixed(2) + " m · 三维差 " + comparison.error.spatial_m.toFixed(2)
          + " m · 高度差 " + heightDifference(comparison.error.height_difference_m)
        : "COM4 对照暂不可用 · 需要有效 IQ 定位及不超过 2 s 的模块三维解";
      const msl = point => Number.isFinite(point?.gga_msl_height_m) ? point.gga_msl_height_m.toFixed(2) + " m" : "—";
      el("msl").textContent = Number.isFinite(gga_geoid_undulation_m)
        ? "同基准海拔高（起点 GGA，N = " + heightDifference(gga_geoid_undulation_m) + "）"
          + " · 仿真天线 " + msl(truth) + " · IQ 解算 " + msl(estimate) + " · COM4 对照 " + msl(comparison?.truth)
        : "同基准海拔高暂不可用 · 缺少起点 GGA 高程信息";
    }
    const used = new Set(rejectedCurrent ? [] : joint ? result.joint_current_ids : position.pseudoranges.filter(p => p.used).map(p => p.id));
    if (estimate && error) {
      el("solution").textContent = (joint ? "IQ 伪距联合定位" : "IQ 伪距单窗定位")
        + " · 本窗 " + used.size + " 颗参与 · 同刻仿真天线三维误差 " + error.spatial_m.toFixed(2)
        + " m · 水平 " + error.horizontal_m.toFixed(2) + " m · 高度差 "
        + heightDifference(error.height_difference_m);
    } else {
      el("solution").textContent = published.reason;
      el("position").textContent = "—";
    }
    run.scene = {
      antenna: run.antenna,
      estimate: estimateEcef ? run.anchor(estimateEcef) : null,
      links: signal.links.map(link => ({
        name: link.id,
        point: run.anchor(link.emission_in_receive_frame_ecef_m),
        used: used.has(link.id),
      })),
    };
    el("rows").replaceChildren(...signal.links.map(link => {
      const tr = document.createElement("tr");
      for (const value of [link.id, link.elevation_deg.toFixed(1), link.propagation_ms.toFixed(3),
        link.doppler_hz.toFixed(1), used.has(link.id) ? "参与" : "—"]) {
        const td = document.createElement("td");
        td.textContent = value;
        tr.append(td);
      }
      return tr;
    }));
    showBand();
    const jointResiduals = new Map((result.joint_current_ids ?? []).map((id, index) =>
      [id, joint?.latest_residuals_m?.[index] ?? null]));
    const qualityFactors = new Map(result.quality_factors ?? []);
    return {
      outcome: estimate && error ? "fix" : "no_fix",
      reason: estimate && error ? null : published.reason,
      method: rejectedCurrent ? null : joint ? "joint" : "single", rank: published.rank,
      link_count: signal.links.length, used_satellites: [...used],
      window_s: joint ? (joint.window_s ?? run.windowSeconds) : null,
      joint_epochs: joint?.epochs ?? null,
      joint_reason: result.joint_fit?.reason ?? null,
      spatial_error_m: error?.spatial_m ?? null,
      horizontal_error_m: error?.horizontal_m ?? null,
      height_error_m: error?.height_difference_m ?? null,
      condition_number: published.uncertainty?.condition_number ?? null,
      vertical_sigma_m: published.uncertainty?.vertical_sigma_m ?? null,
      downweighted_observations: joint?.downweighted_observations ?? null,
      quality_estimator: result.quality_estimator ?? null,
      quality_rejection_reason: result.quality_rejection_reason ?? null,
      screening,
      rejected_step: result.joint_fit?.rejected_step ?? null,
      epoch_weights: joint?.epoch_weights ?? null,
      satellite_diagnostics: (result.channel_diagnostics ?? []).map(satellite => ({
        ...satellite, joint_residual_m: jointResiduals.get(satellite.id) ?? null,
        quality_factors: qualityFactors.get(satellite.id) ?? null,
      })),
    };
  }

  function counters() {
    el("counters").textContent = "5 Hz · " + (run.step + 1) + "/" + run.windows
      + " 周期 · " + run.processed + " 已处理 · " + run.unique + " 唯一解 · "
      + run.missed + " 缺测或未及时处理";
    el("rms").textContent = run.unique
      ? "已解算三维 RMSE " + Math.sqrt(run.squares / run.unique).toFixed(2) + " m"
        + " · 高度 RMSE " + Math.sqrt(run.heightSquares / run.unique).toFixed(2) + " m"
      : "—";
  }
  el("band").onchange = showBand;
  el("export").onclick = () => {
    const band = run?.signal?.bands.find(b => b.system === el("band").value);
    if (band) download(band, run.plan.utc, run.signal.elapsed_s);
  };
  el("log-export").onclick = () => lastLog?.download();

  function logEpoch(step, details) {
    run.log.add("epoch", {
      step, epoch_utc: new Date(run.utcMs + step * 200).toISOString(),
      processing_ms: null, dispatch_to_result_ms: null, publication_delay_ms: null,
      imu_age_ms: null, observed_count: null, ...details,
    });
  }

  function finish(reason) {
    if (run.finished) return;
    if (run.inFlight) {
      logEpoch(run.inFlight.step, { outcome: "missed", reason: "stopped_before_result" });
      run.missed++;
    }
    run.finished = true;
    run.log.finish({
      reason, scheduled: run.step + 1, planned: run.windows,
      processed: run.processed, fixes: run.unique, missed: run.missed,
      spatial_rmse_m: run.unique ? Math.sqrt(run.squares / run.unique) : null,
      height_rmse_m: run.unique ? Math.sqrt(run.heightSquares / run.unique) : null,
    });
  }
  window.addEventListener("pagehide", event => {
    if (!event.persisted) {
      if (run) finish("page_closed");
      else lastLog?.finish({ reason: "page_closed" });
    }
    void lastLog?.flush();
  });

  async function startTrial(duration, initial, stationary, windowSeconds, moving, files, log) {
    const snapshot = await readFix();
    const rinex = files.length ? await Promise.all(files.map(fileText)) : await filesFor(snapshot.fix.utc, log);
    const { fix, satellites, ecef } = await readFix();
    if (!files.length && dayKey(new Date(snapshot.fix.utc)) !== dayKey(new Date(fix.utc)))
      throw Error("UTC 日界已切换，请按新历元重新开始");
    const plan = calculateSimulationCore("prepare_gnss_broadcast", { input: {
      utc: fix.utc, origin_ecef_m: ecef, duration_s: duration, observed: satellites, rinex,
    }});
    const worker = new Worker(new URL("./gnss-trial-worker.mjs?v=0.2.5", import.meta.url), { type: "module" });
    try {
      await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(Error("5 Hz 接收机加载超时")), 12000);
        worker.onmessage = ({ data }) => {
          if (data.loaded) worker.postMessage({ plan, windowEpochs: windowSeconds * 5, stationary, moving });
          if (!data.ready) return;
          clearTimeout(timer);
          resolve();
        };
        worker.onerror = () => {
          clearTimeout(timer);
          reject(Error("5 Hz 接收机加载失败"));
        };
      });
    } catch (error) {
      worker.terminate();
      throw error;
    }
    const ggaHeightReference = stationary && Number.isFinite(fix.msl_m)
      ? { ellipsoid_m: fix.ellipsoid_m, msl_m: fix.msl_m } : null;
    run = { plan, anchor: tangentFrame(ecef), utcMs: Date.parse(plan.utc), stationary, windowSeconds, ggaHeightReference,
      signal: null, initial, worker, log, moving, step: -1,
      windows: Math.round(duration * 5), processed: 0, unique: 0, missed: 0, squares: 0,
      heightSquares: 0, inFlight: null, paired: { count: 0, single: 0, joint: 0 } };
    log.add("ready", {
      start_epoch_utc: plan.utc, planned: run.windows, input_satellites: satellites.length, rinex_files: rinex.length,
      matched_satellites: plan.tracks.map(track => (track.eph.system === "GPS" ? "G" : "C") + String(track.eph.prn).padStart(2, "0")),
      unmatched_satellites: plan.missing,
    });
    const current = run;
    worker.onmessage = ({ data }) => {
      if (run !== current || run.finished || run.inFlight?.step !== data.step) return;
      const { step, dispatched, scheduled, imuAge, observedCount } = run.inFlight;
      run.inFlight = null;
      let result;
      if (data.result && step === run.step) {
        result = renderResult(data.result, data.processingMs);
      } else {
        run.missed++;
        result = { outcome: "missed", reason: step === run.step ? "worker_failure" : "late_result",
          error: data.failure ?? null };
        if (step === run.step) clearEpoch(step, data.failure ?? "本周期缺测");
      }
      const now = performance.now();
      logEpoch(step, { ...result, imu_age_ms: imuAge, observed_count: observedCount,
        processing_ms: data.processingMs ?? null, dispatch_to_result_ms: now - dispatched,
        publication_delay_ms: result.outcome === "fix" ? now - scheduled : null });
      counters();
      if (run.reachedEnd) finish("completed");
      invalidate();
    };
    worker.onerror = () => {
      if (run !== current || run.finished) return;
      run.workerFailed = true;
      if (run.inFlight) {
        logEpoch(run.inFlight.step, { outcome: "missed", reason: "worker_crashed" });
        run.missed++;
        run.inFlight = null;
      }
      clearEpoch(run.step, "接收机线程异常");
      counters();
      if (run.reachedEnd) finish("completed");
    };
    el("source").textContent = (stationary ? "仿真固定起点 " : "实测起点 ") + fix.longitude_deg.toFixed(7) + "°, "
      + fix.latitude_deg.toFixed(7) + "° · WGS84 椭球高 " + fix.ellipsoid_m.toFixed(2) + " m"
      + (ggaHeightReference ? " · 起点 GGA 海拔高 " + fix.msl_m.toFixed(2) + " m" : "")
      + " · " + plan.utc + " · " + (files.length ? "本地 RINEX" : "BKG RINEX");
    const stats = ["GPS", "BDS"].map(system =>
      system + " " + plan.tracks.filter(t => t.eph.system === system).length + " 颗");
    const max = Math.max(...plan.tracks.map(t => t.angular_residual_deg));
    el("matched").textContent = stats.join(" · ") + " · 最大实测天空方向差 " + max.toFixed(2) + "°";
    el("missing").textContent = plan.missing.map(row => row.id + " " + row.reason).join(" · ");
    el("report").hidden = false;
    el("solution").textContent = "等待首个有效 ADC 窗";
    el("position").textContent = "—";
    el("reference").textContent = "—";
    el("module").hidden = !stationary;
    el("module").textContent = "等待同一试验时段的 COM4 三维解";
    el("msl").hidden = !stationary;
    el("msl").textContent = "等待本周期同基准海拔高";
    el("joint").hidden = !windowSeconds;
    el("joint").textContent = windowSeconds ? "等待联合观测就绪" : "";
    el("joint-rms").hidden = !windowSeconds;
    el("joint-rms").textContent = "";
    el("epoch").textContent = "";
    el("attitude").textContent = "";
    el("rows").replaceChildren();
    showBand();
    counters();
    invalidate();
  }

  return {
    get active() { return !!run; },
    get stationary() { return run?.stationary === true; },
    get duration() { return run?.plan.duration_s; },
    get sky() { return run?.signal?.links ?? []; },
    get scene() { return run?.scene; },
    async start(duration, initial, stationary, windowSeconds, moving) {
      el("source").textContent = "正在核验模块 UTC 和广播星历";
      const files = Array.from(el("file").files);
      const log = gnssRunLog(bridge, ({ name, saved, pending, failed }) => {
        if (lastLog !== log) return;
        el("log").textContent = (failed ? "日志落盘暂不可用，可导出浏览器副本 · " : "")
          + "logs/gnss-5hz/" + name + " · 已写入 " + saved + " 条"
          + (pending ? " · 待写入 " + pending + " 条" : "");
      });
      lastLog = log;
      el("log").hidden = false;
      el("log").textContent = "正在创建运行日志";
      el("log-export").disabled = false;
      log.add("start", {
        schema_version: 2, viewer_version: "0.2.5",
        mode: stationary ? "stationary" : "flight", duration_s: duration,
        cadence_hz: 5, window_s: windowSeconds, ...(!stationary ? moving : {
          adaptive: false, robust: false, screen: false, age_weight: false, quality: false,
        }),
        ephemeris_source: files.length ? "local_rinex" : "bkg",
      });
      void log.flush();
      try {
        await startTrial(duration, initial, stationary, windowSeconds, moving, files, log);
      } catch (error) {
        log.finish({ reason: "start_failed", error: error.message });
        throw error;
      }
    },
    stop() {
      if (run) {
        finish("stopped");
        run.worker.terminate();
      }
      run = null;
      el("report").hidden = true;
      el("source").textContent = "";
    },
    position(state) {
      return run.stationary ? [0, 0, 0] : state.position.map((x, i) => x - run.initial.position[i]);
    },
    update(time, at, measurePose, observedIds, started) {
      if (!run || run.finished) return;
      if (time >= run.plan.duration_s) run.reachedEnd = true;
      const step = Math.min(run.windows - 1, Math.floor(Math.max(0, time) * 5 + 1e-8));
      if (step <= run.step) {
        if (run.reachedEnd && !run.inFlight) finish("completed");
        return;
      }
      if (step > run.step + 1) {
        run.log.add("gap", { first_step: run.step + 1, last_step: step - 1, reason: "browser_skipped_epoch" });
      }
      run.missed += step - run.step - 1;
      run.step = step;
      const t = step / 5;
      const state = at(t);
      const pose = measurePose(this.position(state), run.stationary ? null : state.velocity);
      const ids = observedIds();
      const hasPose = run.stationary ? pose?.mount : pose?.mount?.velocity;
      if (run.inFlight || run.workerFailed || !hasPose || !ids?.length) {
        run.missed++;
        el("attitude").textContent = run.workerFailed ? "接收机线程异常"
          : run.inFlight ? "接收机仍在处理上一窗"
          : !ids?.length ? "本周期模块可追踪星表缺失"
          : "本周期缺少连续有效的 IMU 姿态";
        const reason = run.workerFailed ? "worker_crashed" : run.inFlight ? "worker_busy"
          : !ids?.length ? "missing_satellite_observations" : "missing_imu";
        logEpoch(step, { outcome: "missed", reason, imu_age_ms: pose?.ageMs ?? null,
          observed_count: ids?.length ?? null });
        clearEpoch(step, "本周期缺测");
        counters();
        if (run.reachedEnd && !run.inFlight) finish("completed");
        return;
      }
      run.antenna = run.stationary ? [0, 0, 0] : pose.mount.position;
      const receiver_ecef_m = run.anchor.toECEF(run.antenna);
      const receiver_velocity_ecef_m_s = run.stationary ? [0, 0, 0] : run.anchor.vectorToECEF(pose.mount.velocity);
      run.inFlight = { step, dispatched: performance.now(), scheduled: started + step * 200,
        imuAge: pose.ageMs, observedCount: ids.length };
      el("attitude").textContent = "机顶天线跟随实测 IMU · 用于本周期的样本龄 " + pose.ageMs.toFixed(0) + " ms";
      run.worker.postMessage({ step, input: {
        elapsed_s: t, receiver_ecef_m, receiver_velocity_ecef_m_s, observed_ids: ids,
      }});
      counters();
    },
  };

  function clearEpoch(step, reason) {
    run.signal = null;
    run.scene = null;
    el("epoch").textContent = "飞行 " + (step / 5).toFixed(1) + " s · " + reason;
    el("solution").textContent = "本周期无定位";
    el("position").textContent = "—";
    el("reference").textContent = "—";
    el("module").textContent = "COM4 对照暂不可用 · 本周期无 IQ 定位";
    el("msl").textContent = "同基准海拔高暂不可用 · 本周期缺测";
    el("joint").textContent = "本周期缺少新观测";
    el("rows").replaceChildren();
    showBand();
  }
}
