import { calculateSimulationCore } from "./navigation-core.mjs";
import { tangentFrame } from "./navigation.mjs";
import { factorSPD } from "./matrix.mjs";
import { gnssRunLog } from "./gnss-run-log.mjs?v=0.2.5";
import { formatLocalMilliseconds, localTimeFields } from "./ocm-clock.mjs?v=0.9.7";

const localEpoch = milliseconds => formatLocalMilliseconds(new Date(milliseconds).toISOString());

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

export async function broadcastFilesFor(utc, log) {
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

async function offlineReport(input) {
  const worker = new Worker(new URL("./gnss-trial-worker.mjs?v=0.9.7", import.meta.url), { type: "module" });
  try {
    return await new Promise((resolve, reject) => {
      worker.onerror = () => reject(Error("离线解算模块未能加载"));
      worker.onmessage = ({ data }) => {
        if (data.loaded) worker.postMessage(input);
        else if (data.offlineReport) resolve(data.offlineReport);
        else reject(Error(data.failure ?? "离线处理没有结果"));
      };
    });
  } finally {
    worker.terminate();
  }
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

export function gnssBroadcastView(readFix, moduleFixAt, invalidate, onLogEntry, extras = {}) {
  const el = id => document.getElementById("usb-hybrid-" + id);
  // Same live sources the flight-deck run log uses, so one merged trial log
  // carries the aircraft telemetry and the module reference per epoch.
  const aircraftAt = extras.aircraft ?? (() => null);
  const moduleAt = extras.module ?? (() => null);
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
        + (band.thermal_noise ? " · 热噪声参考 " + band.thermal_noise.reference_cn0_db_hz.toFixed(1) + " dB-Hz" : "")
      : "当前频段无有效仿真链路";
  }

  const meters = value => Number.isFinite(value) ? value.toFixed(2) + " m" : "—";
  const heightDifference = value => (value > 0 ? "+" : "") + meters(value);
  function coordinates(point) {
    return point ? [point.longitude_deg.toFixed(7) + "°", point.latitude_deg.toFixed(7) + "°",
      meters(point.ellipsoid_height_m)] : ["—", "—", "—"];
  }

  function showEpoch(epoch, historical = false) {
    el("solution").textContent = epoch.status;
    el("epoch-time").textContent = epoch.step == null ? "" : [
      (historical ? "回看第 " : "第 ") + (epoch.step + 1) + " 窗",
      (run.stationary ? "静止 " : "飞行 ") + (epoch.step / 5).toFixed(3) + " s",
    ].join(" · ");
    const observedTime = localTimeFields(new Date(run.utcMs + (epoch.step ?? 0) * 200).toISOString());
    for (const [id, value] of [["position-date", observedTime?.date],
      ["position-time", epoch.estimate ? observedTime?.time : null]]) {
      const field = el(id), text = value ?? "—";
      if (field.textContent !== text) field.textContent = text;
    }
    for (const [id, point] of [["position", epoch.estimate], ["reference", epoch.truth], ["body", epoch.body]]) {
      const values = coordinates(point);
      const cells = el(id).cells;
      values.forEach((value, i) => { cells[i + 1].textContent = value; });
    }
    el("antenna-height").textContent = meters(epoch.antennaUp);
    el("error-3d").textContent = meters(epoch.error?.spatial_m);
    el("error-horizontal").textContent = meters(epoch.error?.horizontal_m);
    el("error-height").textContent = heightDifference(epoch.error?.height_difference_m);
    el("epoch").textContent = epoch.diagnostics ?? "—";
    el("attitude").textContent = epoch.attitude ?? "—";
    el("joint").textContent = epoch.joint ?? "";
    el("module").textContent = epoch.module ?? "COM4 对照暂不可用";
    el("msl").textContent = epoch.msl ?? "同基准海拔高暂不可用";
  }

  function setEpoch(epoch) {
    run.latest = epoch;
    if (!run.reviewing) showEpoch(epoch);
  }

  function renderResult(result, processingMs, reference) {
    const { signal, position, reference_ecef_m } = result;
    const joint = result.joint_fit?.position_ecef_m ? result.joint_fit : null;
    const screening = result.joint_fit?.screening ?? null;
    const rejectedCurrent = screening === "rejected_current";
    const published = joint ?? (rejectedCurrent ? result.joint_fit : position);
    const gatedFallback = !joint && !rejectedCurrent && !run.stationary && run.windowSeconds > 0
      && result.single_fallback_uncertain;
    const estimateEcef = gatedFallback ? null : published.position_ecef_m;
    run.signal = signal;
    run.processed++;
    const { estimate, truth, error, body, gga_geoid_undulation_m } = calculateSimulationCore("flight_position", {
      truth_ecef_m: reference_ecef_m, estimate_ecef_m: estimateEcef,
      body_ecef_m: reference.body_ecef_m,
      gga_height_reference: run.ggaHeightReference,
    });
    if (error) {
      run.unique++;
      run.squares += error.spatial_m ** 2;
      run.heightSquares += error.height_difference_m ** 2;
    }
    const epoch = { step: run.step, estimate, truth, error, body, antennaUp: reference.antennaUp, attitude: run.attitude,
      diagnostics: signal.links.length + " 路信号"
        + (result.tracking ? " · 跨窗 " + result.tracking.followed.length
          + " · 重捕获 " + result.tracking.reacquired.length : "")
        + " · 秩 " + published.rank
        + (joint || rejectedCurrent ? (run.stationary ? "/3" : "/6") : "/4") + " · 处理 " + processingMs.toFixed(0) + " ms" };
    if (run.windowSeconds) {
      epoch.joint = joint
        ? (joint.window_s ?? run.windowSeconds) + (run.stationary ? " 秒联合解" : " 秒末端联合解")
          + " · " + joint.epochs + " 个历元 · " + joint.observations + " 条伪距"
          + (joint.downweighted_observations == null ? "" : " · 降权 " + joint.downweighted_observations + " 条")
          + (result.quality_estimator === "robust_fallback" ? " · 回退鲁棒解" : "")
          + (result.recovery_trigger ? " · 扩窗回退（" + result.recovery_trigger + "）" : "")
          + (result.isolated_satellite ? " · 排除 " + result.isolated_satellite.id + " 本窗伪距" : "")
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
    if (run.stationary) {
      const utc = run.utcMs + Math.round(signal.elapsed_s * 1000);
      const module = moduleFixAt(utc);
      const comparison = module ? calculateSimulationCore("flight_position", {
        truth_ecef_m: module.ecef, estimate_ecef_m: estimateEcef,
        gga_height_reference: run.ggaHeightReference,
      }) : null;
      epoch.module = comparison?.error
        ? "COM4 对照（WGS84 椭球高） " + coordinates(comparison.truth).join(" / ") + " · 模块时间（本地） " + localEpoch(module.utc)
          + " · IQ 历元（本地） " + localEpoch(utc) + " · 历元间隔 "
          + ((utc - module.utc) / 1000).toFixed(1) + " s · 水平差 "
          + comparison.error.horizontal_m.toFixed(2) + " m · 三维差 " + comparison.error.spatial_m.toFixed(2)
          + " m · 高度差 " + heightDifference(comparison.error.height_difference_m)
        : "COM4 对照暂不可用 · 需要有效 IQ 定位及不超过 2 s 的模块三维解";
      const msl = point => meters(point?.gga_msl_height_m);
      epoch.msl = Number.isFinite(gga_geoid_undulation_m)
        ? "同基准海拔高（起点 GGA，N = " + heightDifference(gga_geoid_undulation_m) + "）"
          + " · 仿真天线 " + msl(truth) + " · IQ 解算 " + msl(estimate) + " · COM4 对照 " + msl(comparison?.truth)
        : "同基准海拔高暂不可用 · 缺少起点 GGA 高程信息";
    }
    const used = new Set(!estimateEcef ? [] : joint ? result.joint_current_ids : position.pseudoranges.filter(p => p.used).map(p => p.id));
    epoch.status = estimate && error
      ? (joint ? "IQ 伪距联合定位" : "IQ 伪距单窗定位") + " · 本窗 " + used.size + " 颗参解"
      : "本窗无定位 · " + (gatedFallback ? "单窗回退的位置不确定度超限" : published.reason);
    setEpoch(epoch);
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
        link.doppler_hz.toFixed(1), used.has(link.id) ? "参与" :
          result.isolated_satellite?.id === link.id ? "本窗排除" : "—"]) {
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
    const solutionSats = position?.pseudoranges ?? [];
    const usedResiduals = solutionSats.filter(sat => sat.used && Number.isFinite(sat.postfit_residual_m))
      .map(sat => sat.postfit_residual_m);
    const residualRms = usedResiduals.length
      ? Math.sqrt(usedResiduals.reduce((sum, value) => sum + value * value, 0) / usedResiduals.length) : null;
    const satById = new Map(solutionSats.map(sat => [sat.id, sat]));
    const linkById = new Map(signal.links.map(link => [link.id, link]));
    const trackById = new Map((run.plan?.tracks ?? []).map(track => [
      (track.eph.system === "BDS" ? "C" : "G") + String(track.eph.prn).padStart(2, "0"), track]));
    const epochGps = run.plan?.gps_seconds != null ? run.plan.gps_seconds + run.step / 5 : null;
    const dop = geometryDop(estimateEcef, signal.links, used);
    const clockBias = published.clock_bias_m ?? published.latest_clock_bias_m ?? null;
    return {
      outcome: estimate && error ? "fix" : "no_fix",
      reason: estimate && error ? null : gatedFallback ? "single_fallback_uncertainty" : published.reason,
      method: estimate ? (joint ? "joint" : "single") : null, rank: published.rank,
      link_count: signal.links.length, used_satellites: [...used],
      window_s: joint ? (joint.window_s ?? run.windowSeconds) : null,
      joint_epochs: joint?.epochs ?? null,
      joint_reason: result.joint_fit?.reason ?? null,
      spatial_error_m: error?.spatial_m ?? null,
      horizontal_error_m: error?.horizontal_m ?? null,
      height_error_m: error?.height_difference_m ?? null,
      // Error-budget chain (see log schema task): solver output, ENU error
      // decomposition against the module truth, geometry, covariance and clock.
      estimate_ecef_m: estimateEcef,
      velocity_ecef_m_s: joint?.velocity_ecef_m_s ?? null,
      solution_type: estimate ? (joint ? "joint" : "single") : null,
      residual_rms_m: residualRms,
      clock_bias_m: clockBias,
      clock_drift_m_s: null,
      error_e_m: error?.east_m ?? null,
      error_n_m: error?.north_m ?? null,
      error_u_m: error?.up_m ?? null,
      error_h_m: error?.horizontal_m ?? null,
      dop,
      sigma_major_m: published.uncertainty?.axes?.[0] ?? null,
      sigma_vertical_m: published.uncertainty?.vertical_sigma_m ?? null,
      sigma_horizontal_m: published.uncertainty?.axes?.[0] ?? null,
      vertical_sigma_m: published.uncertainty?.vertical_sigma_m ?? null,
      major_sigma_m: published.uncertainty?.axes?.[0] ?? null,
      condition_number: published.uncertainty?.condition_number ?? null,
      single_fallback_withheld: gatedFallback,
      downweighted_observations: joint?.downweighted_observations ?? null,
      isolated_satellite: result.isolated_satellite ?? null,
      tracking: result.tracking ?? null,
      quality_estimator: result.quality_estimator ?? null,
      quality_rejection_reason: result.quality_rejection_reason ?? null,
      recovery_trigger: result.recovery_trigger ?? null,
      screening,
      rejected_step: result.joint_fit?.rejected_step ?? null,
      epoch_weights: joint?.epoch_weights ?? null,
      satellite_diagnostics: (result.channel_diagnostics ?? []).map(satellite => {
        const link = linkById.get(satellite.id);
        const track = trackById.get(satellite.id);
        const solution = satById.get(satellite.id);
        // Per-satellite error-budget row: geometry, decode/link quality,
        // residual with the solver's used/rejected decision, ephemeris age.
        return {
          ...satellite,
          joint_residual_m: jointResiduals.get(satellite.id) ?? null,
          quality_factors: qualityFactors.get(satellite.id) ?? null,
          sv: satellite.id,
          az_deg: link?.azimuth_deg ?? null,
          el_deg: satellite.elevation_deg ?? link?.elevation_deg ?? null,
          cno: track?.observed_cn0_db_hz ?? null,
          used: solution?.used ?? null,
          residual_m: solution?.postfit_residual_m ?? null,
          rejected_reason: solution?.rejection_reason ?? null,
          peak_ratio: satellite.peak_ratio ?? null,
          doppler_obs_hz: null,
          doppler_exp_hz: link?.doppler_hz ?? null,
          doppler_res_hz: null,
          range_err_m: satellite.simulation_range_error_m ?? null,
          toe_age_s: track && epochGps != null ? Math.abs(epochGps - track.eph.toe) : null,
          fit_half_s: track?.eph.fit_half_s ?? null,
        };
      }),
    };
  }

  function counters() {
    el("cycles").textContent = (run.step + 1) + " / " + run.windows;
    el("processed").textContent = String(run.processed);
    el("fixes").textContent = String(run.unique);
    el("missed").textContent = String(run.missed);
    el("rms-3d").textContent = run.unique ? meters(Math.sqrt(run.squares / run.unique)) : "—";
    el("rms-height").textContent = run.unique ? meters(Math.sqrt(run.heightSquares / run.unique)) : "—";
  }
  el("band").onchange = showBand;
  el("export").onclick = () => {
    const band = run?.signal?.bands.find(b => b.system === el("band").value);
    if (band) download(band, run.plan.utc, run.signal.elapsed_s);
  };
  el("log-export").onclick = () => lastLog?.download();
  el("receiver-noise").onchange = () => {
    el("noise-seed-label").hidden = el("receiver-noise").value === "ideal";
  };
  const observationFile = el("observation-file");
  const observationNavigation = el("observation-navigation");
  const observationRtk = el("observation-rtk");
  const observationIonosphere = el("observation-ionosphere");
  const observationCodeLimit = el("observation-code-limit");
  const observationTdcpLimit = el("observation-tdcp-limit");
  const observationTdcpDopplerLimit = el("observation-tdcp-doppler-limit");
  const observationSmoothingWindow = el("observation-smoothing-window");
  const observationSolve = el("observation-solve");
  const referenceFields = ["longitude", "latitude", "height"].map(field => el("reference-" + field));
  let measuredReport;
  const formatMeters = value => value == null ? "—" : value.toFixed(2);
  function clearMeasuredReport() {
    measuredReport = null;
    el("observation-report").hidden = true;
    el("observation-solve-status").textContent = "";
  }
  observationNavigation.onchange = clearMeasuredReport;
  observationRtk.onchange = clearMeasuredReport;
  observationIonosphere.onchange = clearMeasuredReport;
  observationCodeLimit.onchange = clearMeasuredReport;
  observationTdcpLimit.onchange = clearMeasuredReport;
  observationTdcpDopplerLimit.onchange = clearMeasuredReport;
  observationSmoothingWindow.onchange = clearMeasuredReport;
  referenceFields.forEach(input => { input.onchange = clearMeasuredReport; });
  observationFile.onchange = async () => {
    clearMeasuredReport();
    const file = observationFile.files[0];
    if (!file) return;
    const status = el("observation-status");
    status.textContent = "正在检查实测观测";
    observationFile.disabled = observationSolve.disabled = true;
    try {
      const result = await offlineReport({ observationFile: await fileText(file) });
      const counts = (label, band) => label + " · " + band.pseudoranges + " 条伪距，"
        + band.doppler + " 条多普勒，" + band.carrier_phase + " 条载波相位，" + band.cn0 + " 条有单位的载噪比";
      status.textContent = "RINEX " + result.major_version + " · " + result.epochs + " 个历元 · "
        + result.time_scale + " 时标 " + result.first_epoch + " 至 " + result.last_epoch + " · "
        + (result.median_interval_s == null ? "" : "历元间隔中位数 " + result.median_interval_s.toFixed(3) + " s · ")
        + counts("GPS L1 C/A", result.gps) + " · " + counts("北斗 B1I", result.bds);
    } catch (error) {
      status.textContent = error.message;
      observationFile.value = "";
    } finally {
      observationFile.disabled = observationSolve.disabled = false;
    }
  };
  function showMeasuredEpoch() {
    const index = el("observation-epoch").valueAsNumber - 1;
    const epoch = measuredReport?.epochs[index];
    const details = el("observation-fix");
    const velocityDetails = el("observation-velocity");
    const tdcpDetails = el("observation-tdcp");
    const smoothingDetails = el("observation-smoothing");
    const ionosphereDetails = el("observation-ionosphere-status");
    const codeQualityDetails = el("observation-code-quality");
    const rows = el("observation-ranges");
    rows.replaceChildren();
    if (!epoch) {
      details.textContent = "历元序号超出文件范围";
      velocityDetails.textContent = "";
      tdcpDetails.textContent = "";
      smoothingDetails.textContent = "";
      ionosphereDetails.textContent = "";
      codeQualityDetails.textContent = "";
      return;
    }
    const position = epoch.position_wgs84;
    details.textContent = "文件历元 " + epoch.original_time + " · " + epoch.reason
      + " · 空间秩 " + epoch.rank + "/3 · PDOP " + formatMeters(epoch.pdop)
      + (position ? " · " + position.longitude_deg.toFixed(7) + "°，"
        + position.latitude_deg.toFixed(7) + "°，椭球高 " + formatMeters(position.ellipsoid_height_m) + " m" : "")
      + (epoch.reference_error ? " · 参考三维误差 " + formatMeters(epoch.reference_error.spatial_m) + " m"
        : measuredReport.rtk_coverage && !epoch.reference_epoch_matched ? " · 缺同历元 RTK 固定解" : "");
    const velocity = epoch.velocity;
    velocityDetails.textContent = velocity.ecef_m_s
      ? "多普勒三维速率 " + formatMeters(velocity.speed_m_s) + " m/s · ECEF 速度 "
        + velocity.ecef_m_s.map(formatMeters).join("，") + " m/s"
      : velocity.reason;
    const phase = epoch.tdcp;
    tdcpDetails.textContent = phase ? phase.reason
      + (phase.interval_s == null ? "" : " · 历元间隔 " + phase.interval_s.toFixed(3) + " s")
      + (phase.average_velocity_ecef_m_s ? " · ECEF " + phase.average_velocity_ecef_m_s.map(formatMeters).join("，") + " m/s" : "")
      + (phase.residual_sigma_m == null ? "" : " · 相位差分残差 σ " + phase.residual_sigma_m.toFixed(3) + " m") : "";
    const smoothed = epoch.carrier_smoothing;
    const smoothedPosition = smoothed?.position_wgs84;
    smoothingDetails.textContent = smoothed ? smoothed.reason
      + (smoothedPosition ? " · " + smoothed.smoothed_satellites + " 颗星应用平滑 · "
        + smoothedPosition.longitude_deg.toFixed(7) + "°，" + smoothedPosition.latitude_deg.toFixed(7)
        + "°，椭球高 " + formatMeters(smoothedPosition.ellipsoid_height_m) + " m" : "")
      + (smoothed.reference_error_3d_m == null ? "" : " · 参考三维误差 " + formatMeters(smoothed.reference_error_3d_m)
        + " m · 高度差 " + formatMeters(smoothed.reference_up_error_m) + " m") : "";
    ionosphereDetails.textContent = epoch.gps_ionosphere?.reason ?? "";
    const quality = epoch.code_quality;
    codeQualityDetails.textContent = quality
      ? quality.reason + (quality.excluded_satellite ? " · " + quality.excluded_satellite : "")
        + (quality.baseline_residual_sigma_m == null ? ""
          : " · 基线残差 σ " + formatMeters(quality.baseline_residual_sigma_m) + " m")
        + (quality.status === "excluded" && epoch.uncertainty.range_residual_sigma_m != null
          ? " · 剔除后 " + formatMeters(epoch.uncertainty.range_residual_sigma_m) + " m" : "")
      : "";
    for (const range of epoch.ranges) {
      const row = document.createElement("tr");
      for (const value of [
        range.id, range.code, formatMeters(range.observed_pseudorange_m), formatMeters(range.corrected_pseudorange_m),
        formatMeters(range.ionospheric_delay_m),
        formatMeters(range.residual_m), range.used ? "参与" : range.reason ?? "本历元无有效解",
        formatMeters(range.observed_doppler_hz), range.doppler_used ? "参与" : range.doppler_reason ?? "—",
        range.observed_carrier_phase?.cycles.toFixed(3) ?? "—", range.observed_carrier_phase?.loss_of_lock_indicator ?? "—",
        range.tdcp_doppler_difference_m?.toFixed(3) ?? "—",
        range.tdcp_residual_m?.toFixed(3) ?? range.tdcp_reason ?? "—",
        formatMeters(range.carrier_smoothing?.pseudorange_m), range.carrier_smoothing?.sample_count ?? "—",
      ]) {
        const cell = document.createElement("td");
        cell.textContent = value;
        row.append(cell);
      }
      rows.append(row);
    }
  }
  el("observation-epoch").oninput = showMeasuredEpoch;
  el("observation-export").onclick = () => {
    if (!measuredReport) return;
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([JSON.stringify(measuredReport)], { type: "application/json" }));
    link.download = "gnss-rinex-position.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  };
  observationSolve.onclick = async () => {
    clearMeasuredReport();
    const status = el("observation-solve-status");
    const file = observationFile.files[0];
    const files = Array.from(observationNavigation.files);
    const rtk = observationRtk.files[0];
    if (!file || !files.length) {
      status.textContent = "请选择观测文件和覆盖其历元的广播星历";
      return;
    }
    let static_reference = null;
    if (referenceFields.some(field => field.value !== "")) {
      if (rtk) {
        status.textContent = "请选择静止参考坐标或 RTK 参考轨迹";
        return;
      }
      if (referenceFields.some(field => !field.validity.valid || !Number.isFinite(field.valueAsNumber))) {
        status.textContent = "请完整填写独立参考点的经度、纬度与椭球高";
        return;
      }
      const [longitude_deg, latitude_deg, ellipsoid_height_m] = referenceFields.map(field => field.valueAsNumber);
      static_reference = { longitude_deg, latitude_deg, ellipsoid_height_m };
    }
    const readLimit = input => input.value === "" && input.validity.valid ? null : input.valueAsNumber;
    const code_residual_limit_m = readLimit(observationCodeLimit);
    const tdcp_residual_limit_m = readLimit(observationTdcpLimit);
    const tdcp_doppler_limit_m = readLimit(observationTdcpDopplerLimit);
    const carrier_smoothing_window_s = readLimit(observationSmoothingWindow);
    const validLimit = value => value === null || (Number.isFinite(value) && value > 0);
    if (![code_residual_limit_m, tdcp_residual_limit_m, tdcp_doppler_limit_m].every(validLimit)) {
      status.textContent = "请填写大于 0 的残差门限（m），或留空关闭";
      return;
    }
    if (tdcp_doppler_limit_m !== null && tdcp_residual_limit_m === null) {
      status.textContent = "使用多普勒检查时需同时填写相位差分残差门限";
      return;
    }
    if (!validLimit(carrier_smoothing_window_s) || (carrier_smoothing_window_s !== null && tdcp_doppler_limit_m === null)) {
      status.textContent = "载波相位平滑需填写大于 0 的窗口秒数，并启用相位差分与多普勒复核";
      return;
    }
    const controls = [observationFile, observationNavigation, observationRtk, observationIonosphere,
      observationCodeLimit, observationTdcpLimit, observationTdcpDopplerLimit, observationSmoothingWindow,
      observationSolve, ...referenceFields];
    for (const control of controls) control.disabled = true;
    status.textContent = "正在按原始采样历元解算";
    try {
      const [observation, navigation, rtk_reference] = await Promise.all([
        fileText(file), Promise.all(files.map(fileText)), rtk ? fileText(rtk) : null,
      ]);
      measuredReport = await offlineReport({ rinexPosition: {
        observation, navigation, static_reference, rtk_reference, code_residual_limit_m, tdcp_residual_limit_m,
        tdcp_doppler_limit_m, carrier_smoothing_window_s,
        gps_ionosphere: observationIonosphere.checked,
      } });
      const result = measuredReport;
      const coverage = result.rtk_coverage;
      const ionosphere = result.gps_ionosphere;
      const quality = result.code_quality;
      const smoothing = result.carrier_smoothing;
      status.textContent = "有效位置 " + result.available_epochs + " / " + result.epochs.length
        + " · 有效多普勒速度 " + result.velocity_epochs
        + (result.tdcp ? " · 相位差分速度 " + result.tdcp.available_intervals : "")
        + (result.tdcp?.reference_intervals ? " · 相位差分对照 " + result.tdcp.reference_intervals
          + " 段 · 速度 RMSE " + result.tdcp.reference_velocity_rmse_m_s.toFixed(3) + " m/s" : "")
        + (smoothing ? " · 相位平滑位置 " + smoothing.available_epochs : "")
        + (smoothing?.paired_reference_epochs ? " · 平滑同批 " + smoothing.paired_reference_epochs + " 历元三维 RMSE "
          + formatMeters(smoothing.baseline_rmse_3d_m) + " → " + formatMeters(smoothing.smoothed_rmse_3d_m)
          + " m · 高度 RMSE " + formatMeters(smoothing.baseline_up_rmse_m)
          + " → " + formatMeters(smoothing.smoothed_up_rmse_m) + " m" : "")
        + (coverage ? " · RTK 固定解 " + coverage.fixed_epochs + " 个 · 同历元匹配 "
          + coverage.matched_observation_epochs + " 个 · 跳过非固定记录 " + coverage.nonfixed_rows + " 条" : "")
        + (result.reference_rmse_m ? " · 对比 " + result.compared_epochs + " 个历元 · 三维 RMSE "
          + formatMeters(result.reference_rmse_m[2]) + " m · P95 " + formatMeters(result.reference_p95_3d_m) + " m" : "")
        + (ionosphere ? " · GPS 电离层改正 " + ionosphere.applied_epochs + " 个历元" : "")
        + (ionosphere?.paired_reference_epochs ? " · 同批 " + ionosphere.paired_reference_epochs + " 历元三维 RMSE "
          + formatMeters(ionosphere.baseline_rmse_3d_m) + " → " + formatMeters(ionosphere.corrected_rmse_3d_m) + " m" : "")
        + (quality ? " · 伪距检查通过 " + quality.consistent_epochs + " · 单星剔除 " + quality.excluded_epochs
          + " · 超限无解 " + quality.withheld_epochs + " · 无冗余 " + quality.unchecked_epochs : "")
        + (quality?.paired_reference_epochs ? " · 伪距检查同批 " + quality.paired_reference_epochs + " 历元三维 P95 "
          + formatMeters(quality.baseline_p95_3d_m) + " → " + formatMeters(quality.filtered_p95_3d_m) + " m" : "");
      const selector = el("observation-epoch");
      selector.max = result.epochs.length;
      selector.value = Math.max(1, 1 + result.epochs.findIndex(epoch => epoch.position_wgs84));
      showMeasuredEpoch();
      el("observation-report").hidden = false;
    } catch (error) {
      status.textContent = error.message;
    } finally {
      for (const control of controls) control.disabled = false;
    }
  };
  el("replay-file").onchange = async () => {
    const file = el("replay-file").files[0];
    if (!file) return;
    el("replay-results").replaceChildren();
    const status = el("replay-status");
    if (file.size > 40 * 1024 * 1024) {
      status.textContent = "运行日志超过 40 MiB";
      return;
    }
    status.textContent = "正在重算逐星观测";
    el("replay-file").disabled = true;
    try {
      const replayLog = await file.text();
      const report = await offlineReport({ replayLog });
      status.textContent = "仿真 ADC 观测 · 计划 " + report.planned_epochs + " 窗 · 可比较 "
        + report.publication_eligible_epochs + " 窗 · 原运行迟到 " + report.late_observation_epochs + " 窗";
      const formatM = value => value == null ? "—" : value.toFixed(3);
      const labels = {
        single: "单窗", moving_robust: "1 秒鲁棒", moving_quality: "1 秒质量加权",
        moving_quality_gated: "质量加权与单窗门限", static_robust: "静止鲁棒联合",
        moving_quality_isolation: "质量加权与逐星复核",
        moving_quality_recovery: "扩窗 · 匀速",
        moving_acceleration_recovery: "扩窗 · 估计加速度",
      };
      for (const row of report.methods) {
        const line = document.createElement("tr");
        for (const value of [
          labels[row.method], row.recovery_window_s ?? "—", row.single_max_major_sigma_m ?? "—", row.fixes, row.joint_fixes,
          row.withheld_single_fixes, formatM(row.spatial_rmse_m), formatM(row.spatial_p95_m),
          formatM(row.spatial_p99_m), formatM(row.height_p99_m), row.above_3m ?? "—",
          row.isolated_observations ?? "—",
        ]) {
          const column = document.createElement("td");
          column.textContent = value;
          line.append(column);
        }
        el("replay-results").append(line);
      }
    } catch (error) {
      status.textContent = error.message;
    } finally {
      el("replay-file").value = "";
      el("replay-file").disabled = false;
    }
  };

  // Standard ENU dilution of precision from the same used-satellite line of
  // sight vectors the fit built at the published position.  Returns all-null
  // when fewer than four ranges participate (never a fabricated DOP).
  function geometryDop(estimate, links, used) {
    const missing = { hdop: null, vdop: null, pdop: null, gdop: null };
    if (!estimate || !run?.anchor) return missing;
    const rows = [];
    for (const link of links) {
      if (!used.has(link.id) || !Array.isArray(link.emission_in_receive_frame_ecef_m)) continue;
      const enu = run.anchor.vectorToENU(link.emission_in_receive_frame_ecef_m.map((v, i) => v - estimate[i]));
      const range = Math.hypot(...enu);
      if (!(range > 0)) continue;
      rows.push([-enu[0] / range, -enu[1] / range, -enu[2] / range, 1]);
    }
    if (rows.length < 4) return missing;
    const gram = [[0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]];
    for (const row of rows)
      for (let i = 0; i < 4; i++)
        for (let j = 0; j < 4; j++) gram[i][j] += row[i] * row[j];
    let solve;
    try {
      solve = factorSPD(gram);
    } catch {
      return missing;
    }
    const diagonal = [0, 1, 2, 3].map(i => {
      const unit = [0, 0, 0, 0];
      unit[i] = 1;
      return solve(unit)[i];
    });
    const sqrt = value => Math.sqrt(Math.max(0, value));
    return {
      hdop: sqrt(diagonal[0] + diagonal[1]),
      vdop: sqrt(diagonal[2]),
      pdop: sqrt(diagonal[0] + diagonal[1] + diagonal[2]),
      gdop: sqrt(diagonal[0] + diagonal[1] + diagonal[2] + diagonal[3]),
    };
  }

  // Compact snapshot of the module NMEA fix already parsed by the device view.
  function moduleSnapshot(fix) {
    return {
      lat: fix.latitude_deg ?? null,
      lon: fix.longitude_deg ?? null,
      hgt_m: fix.ellipsoid_m ?? null,
      hdop: fix.hdop ?? null,
      vdop: fix.vdop ?? null,
      n_sats: fix.used_count ?? null,
      fix_type: fix.dimension ?? null,
      utc: fix.utc ?? null,
    };
  }

  function logEpoch(step, details) {
    const epochUtc = new Date(run.utcMs + step * 200).toISOString();
    const module = moduleAt();
    const moduleUtc = module?.utc ? Date.parse(module.utc) : null;
    run.log.add("epoch", {
      step, epoch_utc: epochUtc,
      processing_ms: null, dispatch_to_result_ms: null, publication_delay_ms: null,
      imu_age_ms: null, observed_count: null, ...details,
      // Merge the flight-deck run-log telemetry so one trial log = one row per
      // epoch with every error-budget input.  Null when the source is stale.
      aircraft: aircraftAt() ?? null,
      module: module ? moduleSnapshot(module) : null,
      time_offset: {
        module_vs_epoch_ms: Number.isFinite(moduleUtc) ? Date.parse(epochUtc) - moduleUtc : null,
        imu_vs_epoch_ms: details.imu_age_ms ?? null,
      },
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

  async function startTrial(duration, initial, stationary, windowSeconds, moving, files, log, thermalNoise, integrationMs, measured = false) {
    // Measured mode drives the receiver and the error reference from the real
    // GNSS position instead of the simulated flight plan.  The stationary
    // choice still applies on a real fix, so 「静止定点」 stays a static point
    // rather than being forced into flight.
    const effectiveStationary = stationary;
    const snapshot = await readFix();
    const rinex = files.length ? await Promise.all(files.map(fileText)) : await broadcastFilesFor(snapshot.fix.utc, log);
    const { fix, satellites, ecef, selection } = await readFix();
    if (!files.length && dayKey(new Date(snapshot.fix.utc)) !== dayKey(new Date(fix.utc)))
      throw Error("UTC 日界已切换，请按新历元重新开始");
    const plan = calculateSimulationCore("prepare_gnss_broadcast", { input: {
      utc: fix.utc, origin_ecef_m: ecef, duration_s: duration, observed: satellites, rinex,
    }});
    const worker = new Worker(new URL("./gnss-trial-worker.mjs?v=0.9.7", import.meta.url), { type: "module" });
    try {
      await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(Error("5 Hz 接收机加载超时")), 12000);
        worker.onmessage = ({ data }) => {
          if (data.loaded) worker.postMessage({ plan, windowEpochs: windowSeconds * 5, stationary: effectiveStationary, moving });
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
    const ggaHeightReference = effectiveStationary && Number.isFinite(fix.msl_m)
      ? { ellipsoid_m: fix.ellipsoid_m, msl_m: fix.msl_m } : null;
    run = { plan, anchor: tangentFrame(ecef), utcMs: Date.parse(plan.utc), stationary: effectiveStationary, windowSeconds, ggaHeightReference,
      signal: null, initial: measured === true ? { position: [0, 0, 0], velocity: [0, 0, 0] } : initial,
      measured: measured === true, livePosition: null, liveVelocity: null,
      worker, log, moving, thermalNoise, integrationMs, step: -1, history: new Map(),
      windows: Math.round(duration * 5), processed: 0, unique: 0, missed: 0, squares: 0,
      heightSquares: 0, inFlight: null, paired: { count: 0, single: 0, joint: 0 } };
    log.add("ready", {
      start_epoch_utc: plan.utc, planned: run.windows, input_satellites: satellites.length, rinex_files: rinex.length,
      module_fix_selection: selection ?? null,
      module_fix: moduleSnapshot(fix),
      module_fix_age_us: fix.age_us ?? null, module_timing: fix.timing ?? null,
      replay_origin_ecef_m: plan.origin_ecef_m.map(value => Math.sign(value) * Math.round(Math.abs(value) / 10000) * 10000),
      replay_ephemerides: plan.tracks.map(({ eph }) => ({
        system: eph.system, prn: eph.prn, toe_s: eph.toe, toc_s: eph.toc, fit_half_s: eph.fit_half_s ?? null,
      })),
      matched_satellites: plan.tracks.map(track => (track.eph.system === "GPS" ? "G" : "C") + String(track.eph.prn).padStart(2, "0")),
      unmatched_satellites: plan.missing,
    });
    const current = run;
    worker.onmessage = ({ data }) => {
      if (run !== current || run.finished || run.inFlight?.step !== data.step) return;
      const { step, dispatched, scheduled, imuAge, observedCount, pose, reference } = run.inFlight;
      run.inFlight = null;
      let result;
      if (data.result && step === run.step) {
        result = renderResult(data.result, data.processingMs, reference);
      } else {
        run.missed++;
        result = { outcome: "missed", reason: step === run.step ? "worker_failure" : "late_result",
          error: data.failure ?? null };
        if (step === run.step) clearEpoch(step, data.failure ?? "本周期缺测");
      }
      const now = performance.now();
      run.history.set(step, {
        step, pose, scene: result.outcome === "fix" || step === run.step && data.result ? run.scene : null,
        epoch: step === run.step ? run.latest : missingEpoch(step, "结果超过本周期", reference),
        status: result.outcome === "fix" ? "IQ 定位" : "本窗无定位",
      });
      logEpoch(step, { ...result, imu_age_ms: imuAge, observed_count: observedCount,
        observation_replay: data.result?.observation_replay ?? null,
        thermal_noise: thermalNoise && data.result ? data.result.signal.bands
          .filter(band => band.thermal_noise).map(band => ({ system: band.system, ...band.thermal_noise })) : null,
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
    el("source").textContent = (measured ? "实测固定起点 " : effectiveStationary ? "仿真固定起点 " : "实测起点 ") + fix.longitude_deg.toFixed(7) + "°, "
      + fix.latitude_deg.toFixed(7) + "° · WGS84 椭球高 " + fix.ellipsoid_m.toFixed(2) + " m"
      + (ggaHeightReference ? " · 起点 GGA 海拔高 " + fix.msl_m.toFixed(2) + " m" : "")
      + " · " + (formatLocalMilliseconds(plan.utc) ?? "—") + " · " + (files.length ? "本地 RINEX" : "BKG RINEX");
    const stats = ["GPS", "BDS"].map(system =>
      system + " " + plan.tracks.filter(t => t.eph.system === system).length + " 颗");
    const max = Math.max(...plan.tracks.map(t => t.angular_residual_deg));
    el("matched").textContent = stats.join(" · ") + " · 最大实测天空方向差 " + max.toFixed(2) + "°";
    el("missing").textContent = plan.missing.length
      ? plan.missing.map(row => row.id + " " + row.reason).join(" · ") : "无";
    el("module-detail").hidden = !effectiveStationary;
    el("body").hidden = effectiveStationary;
    el("flight-reference").hidden = effectiveStationary;
    el("joint-detail").hidden = !windowSeconds;
    el("joint-rms-detail").hidden = !windowSeconds;
    el("joint-rms").textContent = "—";
    setEpoch({ status: "等待首个有效 ADC 窗", joint: "等待联合观测就绪" });
    el("report").hidden = false;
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
    get measured() { return run?.measured === true; },
    get anchor() { return run?.anchor ?? null; },
    get planUtcMs() { return run?.utcMs ?? null; },
    get livePosition() { return run?.livePosition ?? null; },
    get liveVelocity() { return run?.liveVelocity ?? null; },
    historyAt(step) { return run?.history.get(step); },
    review(snapshot) {
      if (!run) return;
      run.reviewing = Boolean(snapshot);
      showEpoch(snapshot?.epoch ?? run.latest, run.reviewing);
    },
    async start(duration, initial, stationary, windowSeconds, moving, measured = false) {
      const integrationMs = Number(el("integration-ms").value);
      const noiseMode = el("receiver-noise").value;
      const seed = el("noise-seed").valueAsNumber;
      if (noiseMode !== "ideal" && (!Number.isInteger(seed) || seed < 0 || seed > 4294967295))
        throw Error("噪声种子需要是 0 到 4294967295 的整数");
      const thermalNoise = noiseMode === "ideal" ? null : { seed, additional_loss_db: Number(noiseMode) };
      el("source").textContent = "正在核验模块 UTC 和广播星历";
      const files = Array.from(el("file").files);
      const log = gnssRunLog(bridge, ({ name, saved, pending, failed }) => {
        if (lastLog !== log) return;
        el("log").textContent = (failed ? "日志落盘暂不可用，可导出浏览器副本 · " : "")
          + "logs/gnss-5hz/" + name + " · 已写入 " + saved + " 条"
          + (pending ? " · 待写入 " + pending + " 条" : "");
      }, onLogEntry);
      lastLog = log;
      el("log-info").hidden = false;
      el("log").hidden = false;
      el("log").textContent = "正在创建运行日志";
      el("log-export").disabled = false;
      log.add("start", {
        schema_version: 4, viewer_version: "0.9.7",
        mode: stationary ? "stationary" : "flight", duration_s: duration,
        cadence_hz: 5, window_s: windowSeconds, ...moving,
        ephemeris_source: files.length ? "local_rinex" : "bkg",
        thermal_noise: thermalNoise,
        iq_integration_ms: integrationMs,
      });
      void log.flush();
      try {
        await startTrial(duration, initial, stationary, windowSeconds, moving, files, log, thermalNoise, integrationMs, measured);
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
        run.log.add("gap", { first_step: run.step + 1, last_step: step - 1,
        reason: "browser_skipped_epoch", page_visibility: document.visibilityState });
      }
      run.missed += step - run.step - 1;
      run.step = step;
      const t = step / 5;
      const state = at(t);
      if (run.measured && !state) {
        run.missed++;
        run.attitude = "本周期无实测定位（超过 2 秒保持窗）";
        run.reference = null;
        run.livePosition = run.liveVelocity = null;
        clearEpoch(step, "本周期缺测");
        counters();
        if (run.reachedEnd && !run.inFlight) finish("completed");
        return;
      }
      const body = this.position(state);
      if (run.measured) {
        run.livePosition = body;
        run.liveVelocity = state.velocity;
      }
      const pose = measurePose(body, run.stationary ? null : state.velocity);
      const antenna = run.measured ? body : run.stationary ? [0, 0, 0] : pose?.mount?.position;
      const reference = run.reference = {
        body_ecef_m: run.stationary ? null : run.anchor.toECEF(body),
        truth_ecef_m: antenna ? run.anchor.toECEF(antenna) : null,
        antennaUp: antenna?.[2] ?? null,
      };
      const ids = observedIds();
      const hasPose = run.stationary ? pose?.mount : pose?.mount?.velocity;
      if (run.inFlight || run.workerFailed || !hasPose || !ids?.length) {
        run.missed++;
        run.attitude = run.workerFailed ? "接收机线程异常"
          : run.inFlight ? "接收机仍在处理上一窗"
          : !ids?.length ? "本周期模块可追踪星表缺失"
          : "本周期缺少连续有效的 IMU 姿态";
        const reason = run.workerFailed ? "worker_crashed" : run.inFlight ? "worker_busy"
          : !ids?.length ? "missing_satellite_observations" : "missing_imu";
        clearEpoch(step, "本周期缺测");
        run.history.set(step, { step, pose, scene: null, epoch: run.latest, status: "本窗缺测" });
        logEpoch(step, { outcome: "missed", reason, imu_age_ms: pose?.ageMs ?? null,
          observed_count: ids?.length ?? null });
        counters();
        if (run.reachedEnd && !run.inFlight) finish("completed");
        return;
      }
      run.antenna = antenna;
      const receiver_ecef_m = reference.truth_ecef_m;
      const receiver_velocity_ecef_m_s = run.stationary ? [0, 0, 0] : run.anchor.vectorToECEF(pose.mount.velocity);
      run.inFlight = { step, dispatched: performance.now(), scheduled: started + step * 200,
        imuAge: pose.ageMs, observedCount: ids.length, pose, reference };
      run.attitude = "机顶天线跟随实测 IMU · 样本龄 " + pose.ageMs.toFixed(0) + " ms";
      run.worker.postMessage({ step, input: {
        elapsed_s: t, receiver_ecef_m, receiver_velocity_ecef_m_s, observed_ids: ids,
        thermal_noise: run.thermalNoise,
        diagnostic_integration_ms: run.integrationMs,
      }});
      counters();
    },
  };

  function missingEpoch(step, reason, reference) {
    const { body, truth } = reference ? calculateSimulationCore("flight_position", {
      body_ecef_m: reference.body_ecef_m, truth_ecef_m: reference.truth_ecef_m,
    }) : {};
    return { step, body, truth, antennaUp: reference?.antennaUp, status: "本窗无定位", diagnostics: reason,
      joint: "本周期缺少新观测" };
  }

  function clearEpoch(step, reason) {
    run.signal = null;
    run.scene = null;
    setEpoch({ ...missingEpoch(step, reason, run.reference), attitude: run.attitude });
    el("rows").replaceChildren();
    showBand();
  }
}
