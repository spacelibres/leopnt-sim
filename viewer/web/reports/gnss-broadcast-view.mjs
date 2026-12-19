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
  const worker = new Worker(new URL("./gnss-trial-worker.mjs?v=0.9.7&rinex-acceptance=1&serial-evidence=1", import.meta.url), { type: "module" });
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
        + (signal.diagnostic_atmosphere_source ? " · 传播注入 " + signal.links.filter(link => link.diagnostic_atmosphere_injection?.delay).length + " 星" : "")
        + (result.diagnostic_atmosphere_corrections ? " · 接收端传播改正 " + result.diagnostic_atmosphere_corrections.filter(row => row.delay).length + " 星" : "")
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
      ...(signal.diagnostic_atmosphere_source && { diagnostic_atmosphere_injection: {
        source: signal.diagnostic_atmosphere_source,
        links: signal.links.map(link => ({ id: link.id, ...link.diagnostic_atmosphere_injection })),
      } }),
      ...(result.diagnostic_atmosphere_corrections && { diagnostic_atmosphere_corrections: result.diagnostic_atmosphere_corrections }),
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
  const serialObservationFile = el("serial-observation-file");
  const serialObservationStatus = el("serial-observation-status");
  const serialObservationExport = el("serial-observation-export");
  let serialObservationReport;
  const dualSignalCoverageText = summary => {
    const entries = Object.entries(summary?.dual_signal_coverage ?? {});
    return entries.length
      ? " · 双频同星码、相位及多普勒齐备历元 " + entries.map(([pair, coverage]) =>
        pair + " " + coverage.epochs_with_complete_satellite + "／" + summary.epochs).join("，")
      : " · 缺解算器支持的双频信号码对";
  };
  serialObservationFile.onchange = async () => {
    serialObservationReport = null;
    serialObservationExport.hidden = true;
    const file = serialObservationFile.files[0];
    serialObservationStatus.textContent = "";
    if (!file) return;
    serialObservationFile.disabled = true;
    serialObservationStatus.textContent = "正在检查串口原始观测";
    try {
      const report = await offlineReport({ serialObservationFile:file });
      const binary = [report.casic, report.ubx];
      const count = key => binary.reduce((total, protocol) => total + protocol.measurements[key], 0);
      const reasons = {
        no_raw_measurement_frames:"缺少原始测量帧",
        invalid_raw_measurement_payload:"原始测量帧的载荷无效",
        uninterpreted_raw_message_format:"录波中的原始测量格式尚未解码",
        no_receiver_epoch_with_valid_pseudorange:"缺少有有效伪距的接收机历元",
        no_checksum_valid_gnss_frames:"没有通过校验的 GNSS 报文",
      };
      const detail = reasons[report.reason] ??
        (count("valid_pseudoranges") + " 条有效伪距 · " + count("valid_carrier_phases") +
        " 条有效相位 · " + count("finite_dopplers_with_valid_tracking") + " 条跟踪有效时的有限多普勒");
      const firmware = report.nmea.reported_firmware.join("／");
      const gga = Object.entries(report.nmea.valid_sentences).reduce(
        (sum, [kind, n]) => sum + (kind.endsWith("GGA") ? n : 0), 0);
      const reportedPeriod = report.casic_reported_navigation_periods?.at(-1)?.navigation_period_ms;
      const cadence = reportedPeriod > 0 ? " · 导航周期末次回读 " + reportedPeriod + " ms" : "";
      const timing = report.casic_timing;
      const utc = timing?.valid_satellite_utc_packet_count ?? 0;
      const pulse = timing?.supported_next_pulse_packet_count ?? 0;
      const repeated = timing?.adjacent_gps_pulse_predictions?.repeated_prediction_count ?? 0;
      const repeatNote = repeated ? ` · 重复预报 ${repeated} 条` : "";
      const timingStatus = utc || pulse ? ` · 有效 UTC ${utc} 条 · 脉冲预报 ${pulse} 条${repeatNote} · PPS 边沿待测` : "";
      const navSol = report.casic_navigation_solutions;
      const binaryPosition = navSol?.records.length
        ? ` · NAV-SOL 三维解及 GPS 历元 ${navSol.standalone_3d_with_gps_epoch}／${navSol.records.length} 条`
        : "";
      const quality = report.receiver_position_quality;
      const qualityCounts = [quality?.gst.length ? `GST 配对 ${quality.nav_sol_gst_pairs}／${quality.gst.length}` : null,
        quality?.nav_pv.length ? `NAV-PV 配对 ${quality.nav_sol_nav_pv_pairs}／${quality.nav_pv.length}` : null].filter(Boolean);
      const qualityStatus = qualityCounts.length ? ` · ${qualityCounts.join(" · ")} · 融合协方差待标定` : "";
      const exported = report.rinex_input_preflight?.observation_coverage;
      const pairingStatus = exported ? dualSignalCoverageText(exported)
        : report.status === "available" ? " · 无可供定位器读取的 RINEX 观测" : "";
      serialObservationStatus.textContent = (firmware ? firmware + " · " : "") + detail + " · GGA " + gga + " 条" + binaryPosition + cadence + timingStatus + qualityStatus + pairingStatus;
      serialObservationReport = report;
      serialObservationExport.hidden = false;
    } catch (error) {
      serialObservationStatus.textContent = error.message;
      serialObservationFile.value = "";
    } finally {
      serialObservationFile.disabled = false;
    }
  };
  serialObservationExport.onclick = () => {
    if (serialObservationReport) exportReport(serialObservationReport, "gnss-serial-evidence.json");
  };

  const observationFile = el("observation-file");
  const originalObservationFile = el("observation-original");
  const observationNavigation = el("observation-navigation");
  const observationNavigationReceipts = el("observation-navigation-receipts");
  const observationRtk = el("observation-rtk");
  const observationVelocityReference = el("observation-velocity-reference");
  const observationReferenceBudget = el("observation-reference-budget");
  const acceptanceInputs = el("observation-acceptance-inputs");
  const acceptancePlan = el("observation-acceptance-plan");
  const acceptanceDigest = el("observation-acceptance-digest");
  const acceptanceSource = el("observation-acceptance-source");
  const observationIonosphere = el("observation-ionosphere");
  const observationBdsIonosphere = el("observation-bds-ionosphere");
  const observationWeather = el("observation-weather");
  const observationTroposphereMapping = el("observation-troposphere-mapping");
  const observationCompareAtmosphere = el("observation-compare-atmosphere");
  const observationCompareDual = el("observation-compare-dual-frequency");
  const observationGpsDualCivil = el("observation-gps-dual-civil");
  const observationBdsDualSecondary = el("observation-bds-dual-secondary");
  const observationDualDopplerLimit = el("observation-dual-phase-doppler-limit");
  const observationDualCommonMode = el("observation-dual-phase-doppler-common-mode");
  const observationDualSmoothingWindow = el("observation-dual-smoothing-window");
  const observationDualStartupLimit = el("observation-dual-smoothing-startup-limit");
  const observationDualCodeLimit = el("observation-dual-smoothing-code-limit");
  const observationDopplerAtmosphere = el("observation-doppler-atmosphere");
  const observationDopplerLimit = el("observation-doppler-limit");
  const observationDopplerCn0 = el("observation-compare-doppler-cn0");
  const observationApplyDopplerCn0 = el("observation-apply-doppler-cn0");
  const observationCompareDualDoppler = el("observation-compare-dual-doppler");
  const observationMinimumElevation = el("observation-minimum-elevation");
  const observationFallbackElevation = el("observation-fallback-elevation");
  const observationSameToeOrbitLimit = el("observation-same-toe-orbit-limit");
  const observationPreToeOrbitLimit = el("observation-pre-toe-orbit-limit");
  const observationCodeLimit = el("observation-code-limit");
  const observationDoubleExclusion = el("observation-code-double-exclusion");
  const observationCodeSolutionSeparation = el("observation-code-solution-separation");
  const observationWeightCalibration = el("observation-weight-calibration");
  const observationApplyDualWeights = el("observation-apply-dual-code-weights");
  const observationWeightTraining = el("observation-weight-training");
  const observationCompareWeights = el("observation-compare-weights");
  const observationStandardizedLimit = el("observation-standardized-limit");
  const observationTdcpLimit = el("observation-tdcp-limit");
  const observationTdcpDopplerLimit = el("observation-tdcp-doppler-limit");
  const observationTdcpEphemerisOverlap = el("observation-tdcp-ephemeris-overlap");
  const observationTdcpFaultExclusion = el("observation-tdcp-fault-exclusion");
  const observationVelocityExport = el("observation-velocity-export");
  const observationSmoothingWindow = el("observation-smoothing-window");
  const observationSolve = el("observation-solve");
  const referenceFields = ["longitude", "latitude", "height"].map(field => el("reference-" + field));
  let measuredReport;
  const formatMeters = value => value == null ? "—" : value.toFixed(2);
  const formatVelocity = value => value == null ? "—" : value.toFixed(4);
  const dopplerAtmosphereLabels = {
    missing_atmosphere_model: "未选择大气模型",
    no_previous_epoch: "缺上一历元",
    missing_code_position: "缺有效伪距位置",
    missing_paired_doppler: "缺参解信号的原始多普勒",
    missing_receiver_clock: "缺相邻历元接收机时标依据",
    missing_nominal_interval: "缺 RINEX 标称采样间隔",
    phase_break: "两历元间有相位中断",
    weather_product_change: "气象记录切换",
    unsupported_interval: "超出连续历元时距门限",
    no_continuous_atmosphere: "缺同信号、同星历的连续大气模型量",
    no_corrected_velocity: "模型变化率未用于有效速度解",
    applied: "已应用大气变化率",
  };
  function clearMeasuredReport() {
    measuredReport = null;
    el("observation-report").hidden = true;
    el("observation-solve-status").textContent = "";
  }
  observationNavigation.onchange = clearMeasuredReport;
  observationNavigationReceipts.onchange = clearMeasuredReport;
  observationRtk.onchange = clearMeasuredReport;
  observationVelocityReference.onchange = clearMeasuredReport;
  observationIonosphere.onchange = clearMeasuredReport;
  observationBdsIonosphere.onchange = clearMeasuredReport;
  observationWeather.onchange = clearMeasuredReport;
  observationTroposphereMapping.onchange = clearMeasuredReport;
  observationReferenceBudget.onchange = clearMeasuredReport;
  for (const control of [acceptancePlan, acceptanceDigest, acceptanceSource]) control.onchange = clearMeasuredReport;
  observationCompareAtmosphere.onchange = clearMeasuredReport;
  function syncDualDopplerControls() {
    observationDualDopplerLimit.disabled = !observationCompareDual.checked;
    observationBdsDualSecondary.disabled = !observationCompareDual.checked && !observationCompareDualDoppler.checked;
    observationGpsDualCivil.disabled = !observationCompareDual.checked && !observationCompareDualDoppler.checked;
    observationDualCommonMode.disabled = !observationCompareDual.checked;
    observationDualSmoothingWindow.disabled = !observationCompareDual.checked;
    observationDualStartupLimit.disabled = !observationCompareDual.checked;
    observationDualCodeLimit.disabled = !observationCompareDual.checked;
  }
  syncDualDopplerControls();
  observationCompareDual.onchange = () => {
    syncDualDopplerControls();
    clearMeasuredReport();
  };
  observationCompareDualDoppler.onchange = observationCompareDual.onchange;
  observationDualDopplerLimit.onchange = clearMeasuredReport;
  observationBdsDualSecondary.onchange = clearMeasuredReport;
  observationGpsDualCivil.onchange = clearMeasuredReport;
  observationDualCommonMode.onchange = clearMeasuredReport;
  observationDualSmoothingWindow.onchange = clearMeasuredReport;
  observationDualStartupLimit.onchange = clearMeasuredReport;
  observationDualCodeLimit.onchange = clearMeasuredReport;
  observationDopplerAtmosphere.onchange = clearMeasuredReport;
  observationDopplerLimit.onchange = clearMeasuredReport;
  observationDopplerCn0.onchange = clearMeasuredReport;
  observationApplyDopplerCn0.onchange = clearMeasuredReport;
  observationMinimumElevation.onchange = clearMeasuredReport;
  observationFallbackElevation.onchange = clearMeasuredReport;
  observationCodeLimit.onchange = clearMeasuredReport;
  observationDoubleExclusion.onchange = clearMeasuredReport;
  observationCodeSolutionSeparation.onchange = clearMeasuredReport;
  observationWeightCalibration.onchange = clearMeasuredReport;
  observationWeightTraining.onchange = clearMeasuredReport;
  observationCompareWeights.onchange = clearMeasuredReport;
  observationStandardizedLimit.onchange = clearMeasuredReport;
  observationTdcpLimit.onchange = clearMeasuredReport;
  observationTdcpDopplerLimit.onchange = clearMeasuredReport;
  observationTdcpEphemerisOverlap.onchange = clearMeasuredReport;
  observationTdcpFaultExclusion.onchange = clearMeasuredReport;
  observationVelocityExport.onchange = clearMeasuredReport;
  observationSmoothingWindow.onchange = clearMeasuredReport;
  originalObservationFile.onchange = clearMeasuredReport;
  referenceFields.forEach(input => { input.onchange = clearMeasuredReport; });
  observationFile.onchange = async () => {
    clearMeasuredReport();
    const file = observationFile.files[0];
    if (!file) return;
    const status = el("observation-status");
    status.textContent = "正在检查实测观测";
    observationFile.disabled = observationSolve.disabled = acceptanceInputs.disabled = true;
    try {
      const result = await offlineReport({ observationFile: await fileText(file) });
      const counts = (label, band) => label + " · " + band.pseudoranges + " 条伪距，"
        + band.doppler + " 条多普勒，" + band.carrier_phase + " 条载波相位，" + band.cn0 + " 条有单位的载噪比";
      status.textContent = "RINEX " + result.major_version + " · " + result.epochs + " 个历元 · "
        + result.time_scale + " 时标 " + result.first_epoch + " 至 " + result.last_epoch + " · "
        + (result.median_interval_s == null ? "" : "历元间隔中位数 " + result.median_interval_s.toFixed(3) + " s · ")
        + counts("GPS L1 C/A", result.gps) + " · " + counts("北斗 B1I", result.bds) + dualSignalCoverageText(result);
    } catch (error) {
      status.textContent = error.message;
      observationFile.value = "";
    } finally {
      observationFile.disabled = observationSolve.disabled = acceptanceInputs.disabled = false;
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
    const troposphereDetails = el("observation-troposphere-status");
    const codeQualityDetails = el("observation-code-quality");
    const rows = el("observation-ranges");
    rows.replaceChildren();
    if (!epoch) {
      details.textContent = "历元序号超出文件范围";
      velocityDetails.textContent = "";
      tdcpDetails.textContent = "";
      smoothingDetails.textContent = "";
      ionosphereDetails.textContent = "";
      troposphereDetails.textContent = "";
      codeQualityDetails.textContent = "";
      return;
    }
    const position = epoch.position_wgs84;
    details.textContent = "文件历元 " + epoch.original_time + " · " + epoch.reason
      + " · 空间秩 " + epoch.rank + "/3 · PDOP " + formatMeters(epoch.pdop)
      + (epoch.elevation_fallback ? " · 回退仰角 " + epoch.elevation_fallback.minimum_elevation_deg
        + "° · " + epoch.elevation_fallback.reason : "")
      + (position ? " · " + position.longitude_deg.toFixed(7) + "°，"
        + position.latitude_deg.toFixed(7) + "°，椭球高 " + formatMeters(position.ellipsoid_height_m) + " m" : "")
      + (epoch.reference_position_epoch?.absolute_separation_picoseconds
        ? " · 参考历元间隔 " + epoch.reference_position_epoch.absolute_separation_picoseconds + " ps" : "")
      + (epoch.reference_error ? " · 参考三维误差 " + formatMeters(epoch.reference_error.spatial_m) + " m"
        : (measuredReport.rtk_coverage || measuredReport.position_reference_coverage) && !epoch.reference_epoch_matched
          ? epoch.reference_epoch ? " · 缺可用的位置参考配对" : " · 缺接收机钟差依据，无法对齐位置参考" : "");
    const velocity = epoch.velocity;
    velocityDetails.textContent = velocity.ecef_m_s
      ? "多普勒三维速率 " + formatMeters(velocity.speed_m_s) + " m/s · ECEF 速度 "
        + velocity.ecef_m_s.map(formatMeters).join("，") + " m/s"
      : velocity.reason;
    if (velocity.residual_check?.excluded_satellite) {
      velocityDetails.textContent += " · 多普勒剔除 " + velocity.residual_check.excluded_satellite;
    }
    if (epoch.doppler_atmosphere) {
      const audit = epoch.doppler_atmosphere;
      velocityDetails.textContent += " · " + dopplerAtmosphereLabels[audit.status]
        + (audit.applied_rate_satellites ? "（" + audit.applied_rate_satellites + " 颗）" : "");
    }
    if (epoch.doppler_reference) {
      const score = epoch.doppler_reference;
      velocityDetails.textContent += " · 独立参考三维速度误差 "
        + formatVelocity(score.error_horizontal_signed_up_spatial_m_s[2]) + " m/s";
      if (score.reference_sample_epoch?.absolute_separation_picoseconds) {
        velocityDetails.textContent += " · 速度参考历元间隔 "
          + score.reference_sample_epoch.absolute_separation_picoseconds + " ps";
      }
    }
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
    ionosphereDetails.textContent = [["GPS L1", epoch.gps_ionosphere], ["北斗 B1I", epoch.bds_ionosphere]]
      .filter(([, state]) => state).map(([label, state]) => label + " · " + state.reason).join(" ／ ");
    const troposphere = epoch.troposphere;
    troposphereDetails.textContent = troposphere ? troposphere.reason
      + (troposphere.mapping === "chao" ? " · Chao 干湿映射" : "")
      + (troposphere.source ? " · " + troposphere.source : "")
      + " · 静力 " + troposphere.hydrostatic_satellites + " 星 · 湿项 " + troposphere.wet_satellites + " 星"
      + (troposphere.remaining_wet_bounded_satellites ? " · 剩余湿延迟有界 " + troposphere.remaining_wet_bounded_satellites
        + " 星 · " + troposphere.wet_budget_source : troposphere.remaining_wet_reason ? " · " + troposphere.remaining_wet_reason : "") : "";
    const quality = epoch.code_quality;
    const residualTest = quality?.residual_test;
    const excluded = quality?.excluded_satellites?.join("、") ?? quality?.excluded_satellite;
    codeQualityDetails.textContent = quality
      ? quality.reason + (excluded ? " · " + excluded : "")
        + (quality.baseline_residual_degrees_of_freedom == null ? ""
          : " · 基线残差自由度 " + quality.baseline_residual_degrees_of_freedom)
        + (residualTest ? " · " + (residualTest.scale === "meters" ? "残差 σ " : "标准化残差 σ ")
          + formatMeters(residualTest.sigma) + " / 门限 " + formatMeters(residualTest.limit)
          + (residualTest.scale === "meters" ? " m" : "") : "")
        + (quality.status === "excluded" && epoch.uncertainty.range_residual_sigma_m != null
          ? " · 剔除后 " + formatMeters(epoch.uncertainty.range_residual_sigma_m) + " m" : "")
      : "";
    if (epoch.code_weight_status) {
      codeQualityDetails.textContent = [codeQualityDetails.textContent, epoch.code_weight_status].filter(Boolean).join(" · ");
    }
    const separation = epoch.code_solution_separation;
    if (separation) {
      const detail = `逐星移除 ${separation.evaluated_satellites}／${separation.candidate_satellites} 星`
        + (separation.largest_tested_3d_m == null ? " · 无可复算子集"
          : ` · 已复算最大三维位移 ${formatMeters(separation.largest_tested_3d_m)} m · ${separation.largest_tested_3d_satellite}`)
        + (separation.blocked_constellation_clock.length ? ` · 缺星座钟差约束 ${separation.blocked_constellation_clock.join("、")}` : "")
        + (separation.blocked_geometry.length ? ` · 几何不足 ${separation.blocked_geometry.join("、")}` : "");
      codeQualityDetails.textContent = [codeQualityDetails.textContent, detail].filter(Boolean).join(" · ");
    }
    for (const range of epoch.ranges) {
      const row = document.createElement("tr");
      const rangeStatus = range.used ? "参与" : range.reason ?? "本历元无有效解";
      const healthCode = range.broadcast_health_exclusion?.health_code;
      const health = healthCode == null ? "" : ` · 健康码 ${healthCode}`;
      const orbitDisagreement = range.broadcast_orbit_exclusion?.separation_m;
      const orbitStatus = orbitDisagreement == null ? "" : ` · 星位差 ${formatMeters(orbitDisagreement)} m`;
      const screenAngle = range.elevation_at_screen_deg == null ? "" : ` · ${formatMeters(range.elevation_at_screen_deg)}°`;
      for (const value of [
        range.id, range.code, formatMeters(range.observed_pseudorange_m), formatMeters(range.corrected_pseudorange_m),
        formatMeters(range.ionospheric_delay_m),
        formatMeters(range.tropospheric_delay?.hydrostatic_m), formatMeters(range.tropospheric_delay?.wet_m),
        range.tropospheric_delay?.remaining_wet_delay_m?.map(formatMeters).join(" 至 ") ?? "—",
        formatMeters(range.residual_m), formatMeters(range.standardized_residual), rangeStatus + health + orbitStatus + screenAngle,
        formatMeters(range.observed_doppler_hz), range.doppler_used ? "参与" : range.doppler_reason ?? "—",
        range.observed_carrier_phase?.cycles.toFixed(3) ?? "—", range.observed_carrier_phase?.loss_of_lock_indicator ?? "—",
        range.tdcp_doppler_difference_m?.toFixed(3) ?? "—",
        (range.tdcp_residual_m?.toFixed(3) ?? range.tdcp_reason ?? "—")
          + (range.tdcp_ephemeris_overlap?.combined_difference_m == null ? ""
            : " · 星历重叠差 " + formatMeters(range.tdcp_ephemeris_overlap.combined_difference_m) + " m"),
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
  function exportReport(data, filename) {
    if (!data) return;
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([JSON.stringify(data)], { type: "application/json" }));
    link.download = filename;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }
  el("observation-export").onclick = () => exportReport(measuredReport, "gnss-rinex-position.json");
  el("observation-export-weights").onclick = () =>
    exportReport(measuredReport?.code_weight_training?.calibration, "gnss-code-weights.json");
  async function runObservation(captureOnly) {
    clearMeasuredReport();
    const status = el("observation-solve-status");
    const file = observationFile.files[0];
    const files = Array.from(observationNavigation.files);
    const navigationReceiptFile = observationNavigationReceipts.files[0];
    const original = originalObservationFile.files[0];
    const rtk = observationRtk.files[0];
    const velocityReference = observationVelocityReference.files[0];
    const referenceBudget = observationReferenceBudget.files[0];
    const weather = observationWeather.files[0];
    const calibration = observationWeightCalibration.files[0];
    const training = observationWeightTraining.files[0];
    if (!file || !files.length) {
      status.textContent = "请选择观测文件和覆盖其历元的广播星历";
      return;
    }
    let static_reference = null;
    if (referenceFields.some(field => field.value !== "")) {
      if (rtk) {
        status.textContent = "请选择静止参考坐标或位置参考轨迹";
        return;
      }
      if (referenceFields.some(field => !field.validity.valid || !Number.isFinite(field.valueAsNumber))) {
        status.textContent = "请完整填写独立参考点的经度、纬度与椭球高";
        return;
      }
      const [longitude_deg, latitude_deg, ellipsoid_height_m] = referenceFields.map(field => field.valueAsNumber);
      static_reference = { longitude_deg, latitude_deg, ellipsoid_height_m };
    }
    if ((training || observationCompareWeights.checked) && !static_reference && !rtk) {
      status.textContent = "标定训练和留出对照需要独立的静止参考点或 RTK 轨迹";
      return;
    }
    if (observationCompareWeights.checked && !calibration) {
      status.textContent = "请载入另一份录波生成的测距权重";
      return;
    }
    if (observationApplyDualWeights.checked && (!observationCompareDual.checked || !calibration)) {
      status.textContent = "输出加权双频位置需勾选双频对照并载入双频测距权重表";
      return;
    }
    const readLimit = input => input.value === "" && input.validity.valid ? null : input.valueAsNumber;
    const minimum_elevation_deg = readLimit(observationMinimumElevation);
    if (minimum_elevation_deg !== null && (!Number.isFinite(minimum_elevation_deg)
      || minimum_elevation_deg < 0 || minimum_elevation_deg > 90)) {
      status.textContent = "填写 0° 到 90° 的最低卫星仰角，或留空";
      return;
    }
    const code_residual_limit_m = readLimit(observationCodeLimit);
    const doppler_residual_limit_m_s = readLimit(observationDopplerLimit);
    const same_toe_orbit_limit_m = readLimit(observationSameToeOrbitLimit);
    const pre_toe_orbit_limit_m = readLimit(observationPreToeOrbitLimit);
    const fallback_elevation_deg = readLimit(observationFallbackElevation);
    const code_residual_standardized_limit = readLimit(observationStandardizedLimit);
    const code_double_exclusion = observationDoubleExclusion.checked;
    const tdcp_residual_limit_m = readLimit(observationTdcpLimit);
    const tdcp_doppler_limit_m = readLimit(observationTdcpDopplerLimit);
    const tdcp_ephemeris_overlap_limit_m = readLimit(observationTdcpEphemerisOverlap);
    const dual_phase_doppler_limit_m = observationCompareDual.checked
      ? readLimit(observationDualDopplerLimit) : null;
    const dual_phase_doppler_common_mode = observationCompareDual.checked && observationDualCommonMode.checked;
    const dual_carrier_smoothing_window_s = observationCompareDual.checked
      ? readLimit(observationDualSmoothingWindow) : null;
    const dual_smoothing_startup_limit_m = observationCompareDual.checked
      ? readLimit(observationDualStartupLimit) : null;
    const dual_smoothing_code_limit_m = observationCompareDual.checked
      ? readLimit(observationDualCodeLimit) : null;
    const carrier_smoothing_window_s = readLimit(observationSmoothingWindow);
    const validLimit = value => value === null || (Number.isFinite(value) && value > 0);
    if (!validLimit(doppler_residual_limit_m_s)) {
      status.textContent = "多普勒残差门限须大于 0 m/s，留空则关闭";
      return;
    }
    if (![code_residual_limit_m, tdcp_residual_limit_m, tdcp_doppler_limit_m, tdcp_ephemeris_overlap_limit_m,
      dual_phase_doppler_limit_m, same_toe_orbit_limit_m, pre_toe_orbit_limit_m].every(validLimit)) {
      status.textContent = "请填写大于 0 的残差门限（m），或留空关闭";
      return;
    }
    if (fallback_elevation_deg !== null && (minimum_elevation_deg === null
      || !(fallback_elevation_deg >= 0 && fallback_elevation_deg < minimum_elevation_deg)
      || code_residual_limit_m === null)) {
      status.textContent = "回退仰角须低于主仰角且不小于 0°，并填写米制伪距残差门限";
      return;
    }
    if (dual_phase_doppler_common_mode && dual_phase_doppler_limit_m === null) {
      status.textContent = "多星共模复核需要填写双频相位多普勒门限";
      return;
    }
    if (!validLimit(dual_carrier_smoothing_window_s)
      || (dual_carrier_smoothing_window_s !== null && dual_phase_doppler_limit_m === null)) {
      status.textContent = "双频载波平滑需要正的窗口秒数和双频相位多普勒门限";
      return;
    }
    if (!validLimit(dual_smoothing_startup_limit_m)
      || (dual_smoothing_startup_limit_m !== null && dual_carrier_smoothing_window_s === null)) {
      status.textContent = "平滑启动检验需要正的码与载波差值门限和双频平滑窗口";
      return;
    }
    if (!validLimit(dual_smoothing_code_limit_m)
      || (dual_smoothing_code_limit_m !== null && dual_carrier_smoothing_window_s === null)) {
      status.textContent = "平滑码突变筛查需要正的米制门限和双频平滑窗口";
      return;
    }
    if (!validLimit(code_residual_standardized_limit) || (code_residual_standardized_limit !== null
      && (!calibration || code_residual_limit_m !== null))) {
      status.textContent = "标准化门限需填写正数，提供权重标定并留空米制门限";
      return;
    }
    if (code_double_exclusion && code_residual_limit_m === null && code_residual_standardized_limit === null) {
      status.textContent = "双星剔除需要伪距残差门限";
      return;
    }
    if (tdcp_doppler_limit_m !== null && tdcp_residual_limit_m === null) {
      status.textContent = "使用多普勒检查时需同时填写相位差分残差门限";
      return;
    }
    if (tdcp_ephemeris_overlap_limit_m !== null && tdcp_residual_limit_m === null) {
      status.textContent = "使用星历重叠复核时需同时填写相位差分残差门限";
      return;
    }
    if (observationTdcpFaultExclusion.checked && tdcp_residual_limit_m === null) {
      status.textContent = "相位差分单星剔除需要填写相位差分残差门限";
      return;
    }
    if (!validLimit(carrier_smoothing_window_s) || (carrier_smoothing_window_s !== null && tdcp_doppler_limit_m === null)) {
      status.textContent = "载波相位平滑需填写大于 0 的窗口秒数，并启用相位差分与多普勒复核";
      return;
    }
    const controls = [observationFile, originalObservationFile, observationNavigation, observationNavigationReceipts, observationRtk, observationVelocityReference, observationIonosphere,
      observationTroposphereMapping,
      observationBdsIonosphere, observationWeather, observationReferenceBudget, observationCompareAtmosphere, observationCompareDual,
      observationDopplerAtmosphere, observationGpsDualCivil, observationBdsDualSecondary, observationDualDopplerLimit, observationDualCommonMode,
      observationDopplerLimit, observationDopplerCn0, observationApplyDopplerCn0,
      observationCompareDualDoppler,
      observationDualSmoothingWindow, observationDualStartupLimit, observationDualCodeLimit,
      observationWeightCalibration, observationApplyDualWeights, observationWeightTraining, observationCompareWeights, observationStandardizedLimit,
      observationMinimumElevation, observationFallbackElevation, observationSameToeOrbitLimit,
      observationPreToeOrbitLimit, observationCodeLimit, observationDoubleExclusion, observationCodeSolutionSeparation,
      observationTdcpLimit,
      observationTdcpDopplerLimit, observationTdcpEphemerisOverlap, observationTdcpFaultExclusion,
      observationVelocityExport, observationSmoothingWindow,
      observationSolve, acceptanceInputs, acceptancePlan, acceptanceDigest, acceptanceSource, ...referenceFields];
    for (const control of controls) control.disabled = true;
    status.textContent = captureOnly ? "正在生成验收输入摘要" : "正在按原始采样历元解算";
    try {
      const [observation, navigation, positionReferenceText, velocity_reference, referenceBudgetText, weatherText, calibrationText, trainingText, original_observation, navigationReceiptText] = await Promise.all([
        fileText(file), Promise.all(files.map(fileText)), rtk ? fileText(rtk) : null,
        velocityReference ? velocityReference.text() : null,
        referenceBudget ? referenceBudget.text() : null, weather ? weather.text() : null,
        calibration ? calibration.text() : null, training ? training.text() : null,
        original ? fileText(original) : null,
        navigationReceiptFile ? navigationReceiptFile.text() : null,
      ]);
      const troposphere = weatherText === null ? null : JSON.parse(weatherText);
      if (troposphere !== null && !Array.isArray(troposphere)) throw new Error("气象 JSON 须为按有效时段记录的数组");
      const navigation_receipts = navigationReceiptText === null ? undefined : JSON.parse(navigationReceiptText);
      if (navigationReceiptText !== null && (!navigation_receipts || typeof navigation_receipts !== "object"
        || Array.isArray(navigation_receipts))) throw new Error("星历收件清单须为 JSON 对象");
      const structuredReference = /\.json(?:\.gz)?$/i.test(rtk?.name ?? "")
        || positionReferenceText?.trimStart().startsWith("{");
      const input = {
        observation, original_observation, navigation, static_reference, velocity_reference, code_residual_limit_m, tdcp_residual_limit_m,
        navigation_receipts,
        observation_archive_name: (observationCompareDual.checked || observationDopplerAtmosphere.checked || tdcp_residual_limit_m != null)
          && /^[A-Z0-9]{9}_[RSU]_\d{11}_\d{2}[MHDYU]_\d{2}[CZSMHDU]_[MGC]O\.(?:crx|rnx)(?:\.(?:gz|bz2|zip))?$/.test(file.name)
          ? file.name : undefined,
        rtk_reference: structuredReference ? null : positionReferenceText,
        position_reference: structuredReference ? positionReferenceText : null,
        reference_error_budget: referenceBudgetText === null ? null : JSON.parse(referenceBudgetText),
        tdcp_doppler_limit_m, tdcp_ephemeris_overlap_limit_m, carrier_smoothing_window_s,
        tdcp_single_fault_exclusion: observationTdcpFaultExclusion.checked,
        export_velocity_observations: observationVelocityExport.checked,
        gps_ionosphere: observationIonosphere.checked,
        bds_ionosphere: observationBdsIonosphere.checked,
        troposphere, compare_atmosphere: observationCompareAtmosphere.checked,
        troposphere_mapping: troposphere ? observationTroposphereMapping.value || undefined : undefined,
        compare_dual_frequency: observationCompareDual.checked,
        compare_dual_doppler: observationCompareDualDoppler.checked,
        gps_dual_civil: (observationCompareDual.checked || observationCompareDualDoppler.checked) && observationGpsDualCivil.checked,
        bds_dual_secondary: (observationCompareDual.checked || observationCompareDualDoppler.checked)
          ? observationBdsDualSecondary.value || undefined : undefined,
        dual_phase_doppler_limit_m,
        dual_phase_doppler_common_mode,
        dual_carrier_smoothing_window_s,
        dual_smoothing_startup_limit_m,
        dual_smoothing_code_limit_m,
        correct_doppler_atmosphere: observationDopplerAtmosphere.checked,
        compare_doppler_cn0: observationDopplerCn0.checked,
        apply_doppler_cn0: observationApplyDopplerCn0.checked,
        doppler_residual_limit_m_s,
        minimum_elevation_deg,
        fallback_elevation_deg,
        same_toe_orbit_limit_m,
        pre_toe_orbit_limit_m,
        code_residual_standardized_limit,
        code_double_exclusion,
        compare_code_solution_separation: observationCodeSolutionSeparation.checked,
        code_weight_calibration: calibrationText === null ? null : JSON.parse(calibrationText),
        apply_dual_code_weights: observationApplyDualWeights.checked,
        code_weight_training: trainingText === null ? null : JSON.parse(trainingText),
        compare_code_weights: observationCompareWeights.checked,
      };
      if (captureOnly) {
        const snapshot = await offlineReport({ rinexAcceptanceInputs: input });
        exportReport(snapshot, "gnss-rinex-acceptance-inputs.json");
        status.textContent = snapshot.identity.runtime_wasm_sha256
          ? "已导出验收输入摘要" : "已导出输入摘要，当前页面环境缺少运行模块摘要";
        return;
      }
      if (acceptancePlan.files[0]) {
        const planJson = await acceptancePlan.files[0].arrayBuffer()
          .then(bytes => new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes))
          .catch(() => null);
        input.field_acceptance_plan = {
          plan_json: planJson,
          expected_plan_sha256: acceptanceDigest.value.trim() || null,
          prior_record_source: acceptanceSource.value.trim() || null,
        };
      }
      measuredReport = await offlineReport({ rinexPosition: input });
      const result = measuredReport;
      const coverage = result.rtk_coverage;
      const pairing = result.reference_trajectory_pairing;
      const ionosphere = result.gps_ionosphere;
      const quality = result.code_quality;
      const separation = result.code_solution_separation;
      const smoothing = result.carrier_smoothing;
      const rejectedWeatherEpochs = Object.values(result.troposphere?.weather_selection_rejections ?? {})
        .reduce((sum, count) => sum + count, 0);
      const fallback = result.epochs.flatMap(row => row.elevation_fallback ? [row.elevation_fallback] : []);
      const orbitExcluded = (earlierToe) => result.epochs.reduce((count, row) => count
        + row.ranges.filter(({broadcast_orbit_exclusion: exclusion}) =>
          exclusion && (exclusion.earlier_toe_gps_s != null) === earlierToe).length, 0);
      status.textContent = "有效位置 " + result.available_epochs + " / " + result.epochs.length
        + (result.navigation_receipts ? " · 缺星历收件时刻 " + result.navigation_receipts.excluded_files_without_receipt
          + " 份 · 缺接收时标 " + result.navigation_receipts.epochs_without_reception_time + " 历元" : "")
        + (result.rinex_observation_lineage ? " · 已核对原始 OBS " + result.rinex_observation_lineage.verified_epochs + " 个历元" : "")
        + (result.rinex_archive_cadence ? " · 档案采样间隔核实 " + result.rinex_archive_cadence.interval_s + " s" : "")
        + (same_toe_orbit_limit_m == null ? "" : " · 同参考时刻星历超限 " + orbitExcluded(false) + " 条")
        + (pre_toe_orbit_limit_m == null ? "" : " · 提前切换星历超限 " + orbitExcluded(true) + " 条")
        + (fallback_elevation_deg === null ? "" : " · 仰角回退恢复 "
          + fallback.filter(row => row.recovered).length + " / " + fallback.length + " 个历元")
        + " · 有效多普勒速度 " + result.velocity_epochs
        + (result.tdcp ? " · 相位差分速度 " + result.tdcp.available_intervals : "")
        + (result.tdcp?.ephemeris_overlap
          ? " · 跨星历复核后采用 " + result.tdcp.ephemeris_overlap.used_pairs
            + "／" + result.tdcp.ephemeris_overlap.checked_pairs + " 对相位" : "")
        + (result.tdcp?.fault_exclusion_outcomes
          ? " · 相位差分唯一剔除 " + (result.tdcp.fault_exclusion_outcomes.excluded ?? 0) + " 段" : "")
        + (result.tdcp?.reference_intervals ? " · 相位差分对照 " + result.tdcp.reference_intervals
          + " 段 · 速度 RMSE " + result.tdcp.reference_velocity_rmse_m_s.toFixed(3) + " m/s" : "")
        + (smoothing ? " · 相位平滑位置 " + smoothing.available_epochs : "")
        + (smoothing?.paired_reference_epochs ? " · 平滑同批 " + smoothing.paired_reference_epochs + " 历元三维 RMSE "
          + formatMeters(smoothing.baseline_rmse_3d_m) + " → " + formatMeters(smoothing.smoothed_rmse_3d_m)
          + " m · 高度 RMSE " + formatMeters(smoothing.baseline_up_rmse_m)
          + " → " + formatMeters(smoothing.smoothed_up_rmse_m) + " m" : "")
        + (coverage ? " · RTK 固定解 " + coverage.fixed_epochs + (pairing ? " 个 · 历元匹配 " : " 个 · 同历元匹配 ")
          + coverage.matched_observation_epochs + " 个 · 跳过非固定记录 " + coverage.nonfixed_rows + " 条"
          + (coverage.conflicting_quality_epochs ? " · RTK 质量冲突 " + coverage.conflicting_quality_epochs + " 历元" : "")
          + " · 缺接收时标依据 " + coverage.epochs_without_clock_reference + " 个" : "")
        + (result.position_reference_coverage ? (pairing ? " · 位置参考历元匹配 " : " · 位置参考同历元匹配 ")
          + result.position_reference_coverage.matched_observation_epochs + " 个 · 参考记录排除 "
          + result.position_reference_coverage.rejected_reference_epochs + " 个 · 缺接收时标依据 "
          + result.position_reference_coverage.epochs_without_clock_reference + " 个"
          + (result.position_reference_coverage.epochs_without_antenna_alignment
            ? " · 参考杆臂对齐缺失 " + result.position_reference_coverage.epochs_without_antenna_alignment + " 个" : "")
          + (result.position_reference_coverage.status === "shared_raw_observations" ? " · 参考声明共享原始观测" : "") : "")
        + (pairing ? " · 容差配对 " + pairing.nonexact_matches + " 个 · 多候选排除 "
          + pairing.ambiguous_observation_epochs + " 个"
          + (pairing.unusable_reference_in_window_epochs
            ? " · 参考不可用 " + pairing.unusable_reference_in_window_epochs + " 历元" : "") : "")
        + (result.reference_rmse_m ? " · 对比 " + result.compared_epochs + " 个历元 · 三维 RMSE "
          + formatMeters(result.reference_rmse_m[2]) + " m · P95 " + formatMeters(result.reference_p95_3d_m) + " m" : "")
        + (ionosphere ? " · GPS 电离层改正 " + ionosphere.applied_epochs + " 个历元" : "")
        + (result.bds_ionosphere ? " · 北斗电离层改正 " + result.bds_ionosphere.applied_epochs + " 个历元" : "")
        + (result.troposphere ? " · 对流层改正 " + result.troposphere.hydrostatic_epochs + " 个历元" : "")
        + (rejectedWeatherEpochs ? " · 气象未采用 " + rejectedWeatherEpochs + " 个历元" : "")
        + (ionosphere?.paired_reference_epochs ? " · 同批 " + ionosphere.paired_reference_epochs + " 历元三维 RMSE "
          + formatMeters(ionosphere.baseline_rmse_3d_m) + " → " + formatMeters(ionosphere.corrected_rmse_3d_m) + " m" : "")
        + (quality ? " · 伪距检验 " + (quality.tested_epochs ??
          quality.consistent_epochs + quality.excluded_epochs + quality.withheld_epochs)
          + " / " + result.epochs.length + " · 超限 " + (quality.detected_anomaly_epochs ??
          quality.excluded_epochs + quality.withheld_epochs)
          + " · 唯一单星剔除 " + (quality.excluded_epochs - (quality.double_excluded_epochs ?? 0))
          + (quality.double_excluded_epochs == null ? "" : " · 唯一双星剔除 " + quality.double_excluded_epochs)
          + " · 超限未出解 " + quality.withheld_epochs + " · 未检验出解 " + quality.unchecked_epochs : "")
        + (quality?.paired_reference_epochs ? " · 伪距检查同批 " + quality.paired_reference_epochs + " 历元三维 P95 "
          + formatMeters(quality.baseline_p95_3d_m) + " → " + formatMeters(quality.filtered_p95_3d_m) + " m" : "")
        + (separation ? ` · 逐星移除完整 ${separation.complete_epochs}／${result.epochs.length} 历元`
          + (separation.complete_epoch_max_3d_p95_m == null ? ""
            : ` · 完整历元最大三维位移的 P95 ${formatMeters(separation.complete_epoch_max_3d_p95_m)} m`) : "");
      const validation = result.field_validation;
      const errorPair = (errors, axis) => formatMeters(errors?.p50_m?.[axis])
        + " / " + formatMeters(errors?.p95_m?.[axis]);
      const appendCells = values => {
        const row = document.createElement("tr");
        for (const value of values) {
          const cell = document.createElement("td");
          cell.textContent = value;
          row.append(cell);
        }
        return row;
      };
      const acceptance = result.acceptance;
      el("observation-acceptance-result").hidden = !acceptance;
      if (acceptance) {
        const states = {
          unavailable: "无法核对", insufficient_coverage: "评分覆盖不足", indeterminate: "无法判定",
          criteria_met: "满足指标门槛", criteria_not_met: "未达指标门槛",
        };
        const inputLabels = {
          input_schema: "摘要格式", package_version: "软件版本", runtime_wasm_sha256: "运行模块",
          observation_sha256: "OBS", navigation_sha256: "NAV 内容或顺序", rtk_reference_sha256: "RTK 参考",
          position_reference_sha256: "位置参考轨迹",
          velocity_reference_sha256: "瞬时速度参考",
          settings_sha256: "解算设置",
        };
        const scope = acceptance.scenario ? " · " + acceptance.scenario : "";
        const mismatches = acceptance.differing_inputs.map(field => inputLabels[field]);
        el("observation-acceptance-status").textContent = states[acceptance.status] + scope + " · " + acceptance.reason
          + (mismatches.length ? " · 差异项为" + mismatches.join("、") : "");
        el("observation-acceptance-record").textContent = acceptance.plan_digest_matches === true
          ? "约定文件摘要与所填记录相符，存证时间由记录方核验。" : "";
        const scheduled = acceptance.scheduled_coverage;
        el("observation-acceptance-coverage").textContent = scheduled
          ? "计划 " + scheduled.schedule.epoch_count + " 历元 · 唯一匹配 " + scheduled.unique_observation_slots
            + " · 无匹配记录 " + scheduled.empty_observation_slots + " · 多记录冲突 " + scheduled.ambiguous_observation_slots
            + " · 计划外记录 " + scheduled.observations_outside_schedule + " · 无参考时标 "
            + scheduled.observations_without_reference_time
          : acceptance.coverage_basis === "recorded_epochs" ? "v1 约定按文件内记录历元计算覆盖率。" : "";
        const metrics = {
          recorded_fix_fraction: ["记录历元出解覆盖率", "%"],
          scored_reference_fraction: ["记录历元参考评分覆盖率", "%"],
          scheduled_fix_fraction: ["计划历元出解覆盖率", "%"],
          scheduled_scored_reference_fraction: ["计划历元参考评分覆盖率", "%"],
          scored_epochs: ["有效参考评分历元", ""],
          horizontal_p95_m: ["水平误差 P95", "m"], absolute_up_p95_m: ["垂直绝对误差 P95", "m"],
          spatial_p95_m: ["三维误差 P95", "m"], longest_no_fix_gap_s: ["最长断解", "s"],
          longest_unserved_schedule_s: ["最长连续未满足计划时长", "s"],
        };
        const criteria = { met: "达到", not_met: "未达到", undetermined: "无法判定", unavailable: "无证据" };
        el("observation-acceptance-table").hidden = !acceptance.criteria.length;
        el("observation-acceptance-criteria").replaceChildren(...acceptance.criteria.map(result => {
          const [label, unit] = metrics[result.metric];
          const display = value => value == null ? "—" : (unit === "%" ? value * 100 : value).toLocaleString("zh-CN", {
            maximumSignificantDigits: 6,
          }) + unit;
          const observed = result.lower === result.upper ? display(result.lower)
            : result.upper == null ? "≥ " + display(result.lower) : display(result.lower) + " 至 " + display(result.upper);
          return appendCells([label, (result.comparison === "at_least" ? "≥ " : "≤ ") + display(result.limit),
            observed, criteria[result.status]]);
        }));
      }
      el("observation-validation").hidden = !validation;
      if (validation) {
        const availability = validation.availability;
        const errors = validation.position_errors;
        el("observation-validation-coverage").textContent =
          "出解 " + availability.position_fixes + " / " + availability.recorded_epochs
          + " · 参考匹配 " + validation.matched_reference_epochs + " · 可评分 " + errors.epochs
          + " · 最长连续未解 " + availability.longest_failed_run_epochs + " 个观测历元"
          + (availability.recorded_gap_count == null ? " · " + availability.continuity_reason
            : " · 记录缺口 " + availability.recorded_gap_count
              + (availability.longest_recorded_gap_s == null ? ""
                : " · 最长缺口 " + formatMeters(availability.longest_recorded_gap_s) + " s")
              + " · 未闭合断解段 " + availability.unclosed_failed_runs
              + " · 最长闭合断解 " + formatMeters(availability.longest_closed_no_fix_gap_s) + " s");
        const referenceResult = errors.epochs
          ? "水平／垂直／三维 P50 / P95（m） · " + [0, 1, 2].map(axis => errorPair(errors, axis)).join(" · ")
            + " · 平均垂直偏差 " + formatMeters(errors.mean_signed_up_m) + " m"
          : validation.reference_reason;
        const covarianceAudit = validation.static_covariance_audit;
        el("observation-validation-reference").textContent = referenceResult + (covarianceAudit?.scored_epochs
          ? " · 静止参考的形式协方差 95% 椭球覆盖 "
            + covarianceAudit.inside_nominal_95_percent_ellipsoid + " / " + covarianceAudit.scored_epochs
            + "（" + (covarianceAudit.nominal_95_percent_coverage * 100).toFixed(1) + "%）"
            + (covarianceAudit.missing_covariance_epochs ? " · 缺形式协方差 "
              + covarianceAudit.missing_covariance_epochs + " 个历元" : "")
          : covarianceAudit ? " · " + covarianceAudit.reason : "");
        const referenceDigest = el("observation-validation-reference-digest");
        referenceDigest.hidden = !validation.reference_binding?.sha256;
        referenceDigest.textContent = validation.reference_binding?.sha256
          ? "参考轨迹 SHA-256 " + validation.reference_binding.sha256 : "";
        const referenceBudgetResult = el("observation-validation-reference-budget");
        const budget = validation.reference_budget;
        referenceBudgetResult.hidden = !budget;
        if (budget) {
          const dependence = {
            declared_distinct: "声明观测、基站与时标来源均无共享",
            declared_shared: "声明有共享来源",
            unconfirmed: "共享来源未核实",
          };
          const intervals = budget.position_error_intervals;
          const formatInterval = interval => interval.lower_m
            .map((lower, i) => formatMeters(lower) + " 至 " + formatMeters(interval.upper_m[i])).join(" / ");
          referenceBudgetResult.textContent = budget.reason + " · " + dependence[budget.dependence]
            + (intervals ? " · 水平／垂直／三维 P50（m） " + formatInterval(intervals.p50_m)
              + " · P95（m） " + formatInterval(intervals.p95_m) : "");
        }
        const speed = [];
        const dynamic = validation.doppler_dynamic_reference;
        if (dynamic) {
          const coverage = dynamic.coverage;
          const p95 = dynamic.errors?.p95_m_s;
          speed.push(p95 ? "独立速度评分 " + coverage.scored_velocity_epochs + " / " + coverage.matched_reference_epochs
            + " 个匹配历元 · 水平／垂直／三维 P95 " + p95.map(formatVelocity).join(" / ") + " m/s" : dynamic.reason);
          if (coverage?.reference_samples_without_antenna_alignment) {
            speed.push("速度参考杆臂对齐缺失 " + coverage.reference_samples_without_antenna_alignment + " 个");
          }
          const pairing = dynamic.trajectory_pairing;
          if (pairing) {
            speed.push("速度参考容差配对 " + pairing.nonexact_matches + " 个 · 多候选排除 "
              + pairing.ambiguous_observation_epochs + " 个");
            if (pairing.unusable_reference_in_window_epochs) {
              speed.push("速度参考不可用 " + pairing.unusable_reference_in_window_epochs + " 历元");
            }
          }
          const speedInterval = dynamic.applied_timing_budget?.spatial_speed_error_p95_interval_m_s;
          if (speedInterval) {
            speed.push("三维速度 P95 范围 " + speedInterval.map(formatVelocity).join(" 至 ") + " m/s");
          }
          const paired = dynamic.atmosphere_comparison;
          if (paired?.paired_epochs) {
            speed.push("大气变化率同批 " + paired.paired_epochs + " 历元 · 三维速度 P95 "
              + formatVelocity(paired.before.p95_m_s[2]) + " → " + formatVelocity(paired.after.p95_m_s[2]) + " m/s");
            const interval = paired.spatial_p95_gain_interval;
            if (interval) {
              speed.push("参考预算内的 P95 改善范围 " + formatVelocity(interval.lower_m_s) + " 至 "
                + formatVelocity(interval.upper_m_s) + " m/s");
            }
          } else if (paired) {
            speed.push("大气变化率缺少同批可评分历元");
          }
        }
        if (validation.doppler_static_reference_epochs) {
          speed.push("静止参考多普勒速度 P95 "
            + formatMeters(validation.doppler_static_reference_speed_p95_m_s) + " m/s");
        }
        const dopplerScreen = result.doppler_residual_screen?.epoch_status_counts;
        if (dopplerScreen) {
          const unresolved = (dopplerScreen.insufficient_redundancy_to_isolate ?? 0)
            + (dopplerScreen.ambiguous_exclusion ?? 0) + (dopplerScreen.no_passing_exclusion ?? 0);
          speed.push("多普勒残差检验 · 通过 " + (dopplerScreen.consistent ?? 0) + " 历元 · 隔离 "
            + (dopplerScreen.excluded ?? 0) + " 历元 · 超限未解 " + unresolved + " 历元");
        }
        const cn0Comparison = result.doppler_cn0_comparison;
        if (cn0Comparison) {
          const counts = cn0Comparison.epoch_status_counts;
          speed.push("载噪比加权出解 " + (counts.available ?? 0) + " 历元 · 缺载噪比 "
            + (counts.missing_declared_cn0 ?? 0) + " 历元");
          if (cn0Comparison.scored_epochs) {
            speed.push("共同参考 " + cn0Comparison.scored_epochs + " 历元 · 三维速度 P95 "
              + cn0Comparison.p95_3d_m_s.map(formatVelocity).join(" → ") + " m/s");
          }
          const selection = cn0Comparison.primary_selection_counts;
          if (selection) {
            const fallback = (selection.missing_declared_cn0 ?? 0) + (selection.uniform_cn0_weights ?? 0)
              + (selection.weighted_velocity_unavailable ?? 0) + (selection.weighted_insufficient_redundancy ?? 0)
              + (selection.weighted_residual_exceeds_limit ?? 0) + (selection.weighted_exclusion_unconfirmed ?? 0);
            speed.push("主测速采用载噪比权重 " + (selection.applied ?? 0) + " 历元 · 保留等权 " + fallback + " 历元");
          }
        }
        const dualDoppler = result.dual_doppler_comparison;
        if (dualDoppler) {
          speed.push("双频测速共同出解 " + dualDoppler.paired_velocity_fixes + " / "
            + dualDoppler.observation_epochs + " 历元");
          const pairedScreen = dualDoppler.residual_status_counts;
          if (pairedScreen) {
            const withheld = (pairedScreen.insufficient_redundancy_to_isolate ?? 0)
              + (pairedScreen.ambiguous_exclusion ?? 0) + (pairedScreen.no_passing_exclusion ?? 0);
            speed.push("双路同步隔离 " + (pairedScreen.excluded ?? 0) + " 历元 · 超限未解 " + withheld + " 历元");
          }
          if (dualDoppler.scores) {
            speed.push("共同参考 " + dualDoppler.scores.epochs + " 历元 · 三维速度 P95 "
              + dualDoppler.scores.p95_3d_m_s.map(formatVelocity).join(" → ") + " m/s");
          }
        }
        const rateAudit = result.doppler_atmosphere;
        if (rateAudit) {
          speed.push("大气变化率实际应用 " + rateAudit.applied_velocity_epochs + " / " + rateAudit.assessed_epochs
            + " 历元 · " + rateAudit.applied_satellite_epochs + " 个卫星历元");
          const skipped = Object.entries(rateAudit.epoch_status_counts)
            .filter(([status]) => status !== "applied")
            .sort(([, left], [, right]) => right - left)
            .slice(0, 2);
          for (const [status, count] of skipped) speed.push(dopplerAtmosphereLabels[status] + " " + count + " 历元");
          const paired = rateAudit.static_reference;
          if (paired?.paired_epochs) speed.push("静止参考同批 " + paired.paired_epochs + " 历元 · 三维速度 P95 "
            + formatVelocity(paired.speed_p95_before_m_s) + " → " + formatVelocity(paired.speed_p95_after_m_s) + " m/s");
        }
        if (result.tdcp?.reference_intervals) {
          speed.push("相位差分平均速度误差 P50 / P95 "
            + formatMeters(result.tdcp.reference_velocity_p50_m_s) + " / "
            + formatMeters(result.tdcp.reference_velocity_p95_m_s) + " m/s");
        }
        el("observation-validation-velocity").hidden = !speed.length;
        el("observation-validation-velocity").textContent = speed.join(" · ");
        el("observation-validation-residuals").replaceChildren(...validation.postfit_code_residual_bands.map(band =>
          appendCells([band.elevation_range_deg.join("–"), band.satellite_epochs, band.contributing_epochs,
            formatMeters(band.p50_abs_m), formatMeters(band.p95_abs_m), formatMeters(band.mean_signed_m)])));
      }
      const atmospheric = result.atmosphere_comparison;
      const weightSummary = holdout => {
        const parts = [holdout.reason];
        if (holdout.calibrated_weight_epochs != null) {
          parts.push("权重覆盖 " + holdout.calibrated_weight_epochs + " / " + holdout.total_epochs);
        }
        if (holdout.status === "available") {
          parts.push("共同 " + holdout.common_epochs + " 历元",
            "水平／垂直／三维 P95（m）等权 " + holdout.equal_weight_p95_m.map(formatMeters).join(" / "),
            "加权 " + holdout.calibrated_p95_m.map(formatMeters).join(" / "));
        }
        const all = holdout.all_reference_errors;
        if (all?.equal_weight.epochs || all?.calibrated.epochs) {
          const equal = all.equal_weight, weighted = all.calibrated;
          const arrow = key => formatMeters(equal[key]?.[2]) + " → " + formatMeters(weighted[key]?.[2]);
          parts.push("全批有参考的出解 等权 " + equal.epochs + "／加权 " + weighted.epochs,
            "三维 P95 " + arrow("p95_m") + " m", "三维 RMSE " + arrow("rmse_m") + " m");
        }
        return parts.join(" · ");
      };
      const dual = result.dual_frequency_comparison;
      const dualResult = el("observation-dual-frequency-result");
      dualResult.hidden = !dual;
      if (dual) {
        const applied = dual.ionosphere_free_applied_weights;
        dualResult.textContent = "双频码覆盖 " + dual.paired_code_epochs + " / " + dual.total_epochs
          + " 历元 · 单频解 " + dual.mono_available_epochs + " · 双频解 " + dual.ionosphere_free_available_epochs
          + " · 共同参考 " + dual.common_reference_epochs
          + (dual.status === "available"
            ? " · 水平／垂直／三维 P95（m）单频 " + dual.mono_reference_p95_m.map(formatMeters).join(" / ")
              + " · 双频 " + dual.ionosphere_free_reference_p95_m.map(formatMeters).join(" / ")
            : " · " + dual.reason)
          + (dual.ionosphere_free_weight_holdout
            ? "。双频权重留出 · " + weightSummary(dual.ionosphere_free_weight_holdout) : "")
          + (applied ? "。加权双频位置 · 出解 " + applied.available_epochs + " / " + dual.total_epochs
            + " · 实际加权 " + applied.weighted_epochs + " · 等权回退 " + applied.equal_weight_fallback_epochs
            + " · " + weightSummary(applied.independent_comparison) : "");
      }
      const multipath = dual?.code_multipath;
      const dualSmoothing = dual?.ionosphere_free_carrier_smoothing;
      const dualSmoothingResult = el("observation-dual-smoothing-result");
      dualSmoothingResult.hidden = !dualSmoothing;
      if (dualSmoothing) {
        const startup = dualSmoothing.startup_check;
        const codeScreen = dualSmoothing.code_screen;
        dualSmoothingResult.textContent = "双频载波平滑 · 出解 " + dualSmoothing.available_epochs
          + " / " + dualSmoothing.total_epochs + " 历元 · 共同参考 " + dualSmoothing.common_reference_epochs
          + (dualSmoothing.status === "available"
            ? " · 水平／垂直／三维 P95（m）原始 " + dualSmoothing.raw_p95_m.map(formatMeters).join(" / ")
              + " · 平滑 " + dualSmoothing.smoothed_p95_m.map(formatMeters).join(" / ")
              + " · 三维 RMSE（m）" + formatMeters(dualSmoothing.raw_3d_rmse_m) + " → "
              + formatMeters(dualSmoothing.smoothed_3d_rmse_m)
            : " · " + dualSmoothing.reason)
          + (startup ? " · 等待第三样本 " + startup.awaiting_third_sample
            + " · 排除首样本 " + startup.excluded_initial_samples
            + " · 首样本过窗 " + startup.expired_initial_samples : "")
          + (codeScreen ? " · 暂缓码样本 " + codeScreen.held_code_samples
            + " · 持续偏移后重启 " + codeScreen.persistent_shift_restarts : "");
      }
      el("observation-code-multipath").hidden = !multipath;
      if (multipath) {
        const formatChange = value => value == null ? "—" : value.toFixed(3);
        const screening = multipath.doppler_screening;
        const commonMode = screening?.common_mode;
        const cadence = result.rinex_archive_cadence;
        el("observation-code-multipath-status").textContent = multipath.reason
          + " · 有效差分 " + multipath.continuous_changes + " / " + multipath.paired_code_samples
          + (cadence ? " · 档案采样间隔核实 " + cadence.interval_s + " s" : "")
          + (screening ? " · 多普勒复核通过 " + screening.passed + " · 超限 " + screening.over_limit
            + " · 缺多普勒 " + screening.missing_doppler : "")
          + (commonMode ? " · 扣除共模后通过 " + commonMode.passed_after_centering
            + " · 仍超限 " + commonMode.over_limit_after_centering
            + " · 共模缺少码连续佐证 " + commonMode.code_continuity_unconfirmed : "");
        el("observation-code-multipath-rows").replaceChildren(...multipath.satellites.map(satellite => {
          const row = document.createElement("tr");
          for (const value of [satellite.satellite, satellite.codes.join(" / "), satellite.changes,
            formatChange(satellite.rms_change_m?.[0]), formatChange(satellite.rms_change_m?.[1])]) {
            const cell = document.createElement("td");
            cell.textContent = value;
            row.append(cell);
          }
          return row;
        }));
      }
      const trained = result.code_weight_training;
      const holdout = result.code_weight_holdout;
      el("observation-export-weights").hidden = !trained?.calibration;
      const weightResult = el("observation-weight-result");
      weightResult.hidden = !trained && !holdout;
      const parts = [];
      if (trained) parts.push(trained.reason + (trained.calibration
        ? " · 已标定 " + trained.calibration.bins.length + " / " + trained.bins.length + " 个区间" : ""));
      if (trained?.max_abs_reference_residual_m != null) {
        parts.push("训练残差门限 " + formatMeters(trained.max_abs_reference_residual_m) + " m"
          + " · 超限剔除 " + trained.rejected_samples + " 条");
      }
      if (holdout) parts.push("单频权重留出 · " + weightSummary(holdout));
      weightResult.textContent = parts.join("。 ");
      el("observation-atmosphere-result").hidden = !atmospheric;
      if (atmospheric) {
        el("observation-atmosphere-paired").textContent = "共同参考、同参与星及星历且改正已应用 "
          + atmospheric.common_corrected_reference_epochs + " / " + atmospheric.total_epochs + " 历元";
        const labels = { baseline: "基线", ionosphere: "仅电离层", troposphere: "仅对流层", both: "两项都开" };
        const gainLabels = {
          improvement_exceeds_bound: "改善超过预算",
          degradation_exceeds_bound: "退化超过预算",
          unresolved_within_bound: "预算内无法判定",
        };
        const hasGainBounds = atmospheric.runs.some(run => run.p95_gain_vs_baseline);
        el("observation-atmosphere-gain-header").hidden = !hasGainBounds;
        el("observation-atmosphere-runs").replaceChildren(...atmospheric.runs.map(run => {
          const cells = [labels[run.mode], run.available_epochs + " / " + atmospheric.total_epochs,
            run.ionosphere_applied_epochs + " / " + run.ionosphere_applied_satellite_epochs,
            run.troposphere_applied_epochs + " / " + run.troposphere_applied_satellite_epochs,
            errorPair(run.common_position_errors, 0), errorPair(run.common_position_errors, 1),
            errorPair(run.common_position_errors, 2),
            formatMeters(run.common_postfit_code_residual_bands?.[0]?.p95_abs_m),
            formatMeters(run.availability?.longest_closed_no_fix_gap_s)];
          if (hasGainBounds) {
            const gain = run.p95_gain_vs_baseline;
            cells.push(gain
              ? formatMeters(gain.lower_m[2]) + " 至 " + formatMeters(gain.upper_m[2])
                + " · " + gainLabels[gain.conclusion[2]] : "—");
          }
          return appendCells(cells);
        }));
      }
      const selector = el("observation-epoch");
      selector.max = result.epochs.length;
      selector.value = Math.max(1, 1 + result.epochs.findIndex(epoch => epoch.position_wgs84));
      showMeasuredEpoch();
      el("observation-report").hidden = false;
    } catch (error) {
      status.textContent = error.message;
    } finally {
      for (const control of controls) control.disabled = false;
      syncDualDopplerControls();
    }
  }
  observationSolve.onclick = () => runObservation(false);
  acceptanceInputs.onclick = () => runObservation(true);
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

  async function startTrial(duration, initial, stationary, windowSeconds, moving, files, log, thermalNoise, integrationMs, atmosphere, measured = false) {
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
      utc: fix.utc, origin_ecef_m: ecef, duration_s: duration, observed: satellites, rinex, atmosphere,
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
      const readAtmosphere = async id => {
        const file = el(id).files[0];
        if (!file) return null;
        const settings = JSON.parse(await file.text());
        if (settings === null) throw Error("虚拟传播文件的内容为空");
        return settings;
      };
      const [inject, weather] = await Promise.all([
        readAtmosphere("iq-atmosphere-inject"), readAtmosphere("iq-atmosphere-weather"),
      ]);
      if (weather !== null && !Array.isArray(weather)) throw Error("虚拟接收端气象需要 JSON 数组");
      const gps = el("iq-atmosphere-gps").checked;
      const bds = el("iq-atmosphere-bds").checked;
      const correct = gps || bds || weather !== null ? { gps_ionosphere: gps, bds_ionosphere: bds, troposphere: weather } : null;
      const atmosphere = inject !== null || correct ? { inject, correct } : null;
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
        ...(atmosphere && { diagnostic_atmosphere: atmosphere }),
      });
      void log.flush();
      try {
        await startTrial(duration, initial, stationary, windowSeconds, moving, files, log, thermalNoise, integrationMs, atmosphere, measured);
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
