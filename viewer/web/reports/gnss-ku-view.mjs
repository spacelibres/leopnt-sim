import { broadcastFilesFor } from "./gnss-broadcast-view.mjs?v=0.9.7";
import { gnssRunLog } from "./gnss-run-log.mjs?v=0.2.5";
import { calculateSimulationCore } from "./navigation-core.mjs";
import { formatLocalMilliseconds } from "./ocm-clock.mjs?v=0.9.7";
import { passiveAircraft } from "./passive-flight.mjs?v=0.9.7";
import { passiveRig } from "./usb-attitude.mjs";
import { mountedModel } from "./antenna-fem.mjs";
import { code5PortSettings } from "./code5-port.mjs?v=0.9.7";
import { tangentFrame } from "./navigation.mjs";

const bridge = "http://127.0.0.1:8772";
const trial = "gnss_ku_code5_live";
const speedOfLight = 299792458;
// Keep a bounded lead between the independent transmitter and receivers.
const transmitterWorkers = Math.min(4, Math.max(2, Math.floor(navigator.hardwareConcurrency / 2) || 2));
const bufferPeriods = transmitterWorkers * 2;
const timingFields = [
  "scheduled_ms", "tx_requested_ms", "tx_worker_start_ms", "tx_worker_end_ms", "iq_ready_ms",
  "dispatch_ms", "rx_worker_start_ms", "rx_worker_end_ms", "result_received_ms", "decision_ms",
];
const stamp = () => performance.timeOrigin + performance.now();

function timingFor(run, period) {
  if (!run.timing.has(period)) run.timing.set(period, {});
  return run.timing.get(period);
}

function timingOffsets(run, period) {
  const timing = timingFor(run, period);
  const origin = performance.timeOrigin + run.started;
  return Object.fromEntries(timingFields.map(key => [
    key, Number.isFinite(timing[key]) ? timing[key] - origin : null,
  ]));
}

function p95(values) {
  values.sort((a, b) => a - b);
  return values[Math.ceil(values.length * .95) - 1] ?? null;
}

function compare(result, frame) {
  const expected = new Map(frame.timing.truth.source_receipts.map(row => [row.fleet_number, row]));
  const decoded = result.receiver.groups.flatMap(group => group.observations);
  const matched = new Set();
  let rangeCount = 0, squareErrorM2 = 0;
  const clockBiasNs = frame.timing.expected_clock_bias_ns;
  const diagnostics = decoded.map(row => {
    const tx = expected.get(row.fleet_number);
    const matches = tx && row.state_gps_ns === tx.transmit_gps_ns && row.allocation_sha256 === tx.allocation_sha256 &&
      row.satellite_ecef_m?.length === 3 &&
      row.satellite_ecef_m.every((axis, index) => axis === tx.satellite_ecef_m[index]);
    if (matches) matched.add(row.fleet_number);
    const ideal = matches ? tx.geometric_range_m + speedOfLight * clockBiasNs * 1e-9 : null;
    const residual = ideal == null ? null : row.pseudorange_m - ideal;
    if (Number.isFinite(residual)) {
      rangeCount++;
      squareErrorM2 += residual ** 2;
    }
    const {fleet_number, state_gps_ns, satellite_ecef_m, pseudorange_m} = row;
    return {fleet_number, state_gps_ns, satellite_ecef_m, pseudorange_m,
      ideal_pseudorange_m:ideal, pseudorange_error_m:residual};
  });
  const reference = frame.timing.receiver_reference_ecef_m;
  const ideal = frame.timing.ideal_solution;
  const clockBiasFitNs = Number.isFinite(result.solution.clock_bias_m)
    ? result.solution.clock_bias_m / speedOfLight * 1e9 : null;
  return {
    configured_clock_bias_ns:clockBiasNs, fitted_clock_bias_ns:clockBiasFitNs,
    clock_bias_error_ns:clockBiasFitNs == null ? null : clockBiasFitNs - clockBiasNs,
    frames:result.receiver.verified_packets, decoded_matching:matched.size,
    decoded:diagnostics, ranges:result.valid_range_count, solution:result.solution,
    antenna_reference_ecef_m:reference,
    antenna_velocity_ecef_m_s:frame.timing.antenna_velocity_ecef_m_s,
    drop_gnss_prn:frame.timing.drop_gnss_prn,
    ideal_solution_status:ideal.status,
    ideal_spatial_error_m:ideal.position_ecef_m
      ? Math.hypot(...ideal.position_ecef_m.map((axis, i) => axis - reference[i])) : null,
    range_comparisons:rangeCount, range_square_error_m2:squareErrorM2,
  };
}

function antennaTrack(recording, reference, periods) {
  if (!recording) return [];
  const aircraft = passiveAircraft();
  const frame = tangentFrame(reference);
  const rig = passiveRig(aircraft, mountedModel(code5PortSettings.antenna), recording, 0);
  return Array.from({length:periods}, (_, period) => {
    const antenna = rig.mount(period / 5);
    return {position_ecef_m:frame.toECEF(antenna.position),
      velocity_ecef_m_s:frame.vectorToECEF(antenna.velocity)};
  });
}

function locateSavedFix(text) {
  const rows = text.split(/\r?\n/).filter(line => line.trim()).map(line => JSON.parse(line));
  const info = rows.find(row => row.event === "ready" && row.details?.trial === trial)?.details;
  if (!info || !Number.isFinite(Date.parse(info.utc)) ||
      !Number.isFinite(info.period_ms) || info.period_ms <= 0 ||
      !Number.isInteger(info.periods) || info.periods <= 0)
    throw Error("请选择由 Ku Code 5 试验面板导出的日志");
  const windows = new Map();
  for (const {event, details} of rows) {
    if (event !== "epoch" || details?.trial !== trial || !Number.isInteger(details.period) ||
        details.period < 0 || details.period >= info.periods) continue;
    if (details.outcome === "fix") {
      const point = details.solution?.position_ecef_m;
      if (details.solution?.status !== "available" || !Array.isArray(point) ||
          point.length !== 3 || !point.every(Number.isFinite)) continue;
    } else if (details.outcome !== "missed") continue;
    windows.set(details.period, details);
  }
  const recorded = [...windows.values()];
  const last = recorded.reduce((latest, row) =>
    row.outcome === "fix" && (!latest || row.period > latest.period) ? row : latest, null);
  return {info, last, recorded};
}

function summarizeWindows(rows) {
  const fixes = rows.filter(row => row.outcome === "fix");
  const rmse = (key) => {
    const values = fixes.map(row => row[key]).filter(Number.isFinite);
    return values.length ? Math.sqrt(values.reduce((sum, value) => sum + value ** 2, 0) / values.length) : null;
  };
  const rangeCount = rows.reduce((sum, row) => sum + (row.range_comparisons ?? 0), 0);
  const squareRangeErrorM2 = rows.reduce((sum, row) => sum + (row.range_square_error_m2 ?? 0), 0);
  return {
    accounted:rows.length, fixes:fixes.length, missed:rows.length - fixes.length,
    processed:rows.filter(row => Number.isInteger(row.frames)).length,
    spatial_rmse_m:rmse("spatial_error_m"), height_rmse_m:rmse("height_error_m"),
    ideal_spatial_rmse_m:rmse("ideal_spatial_error_m"),
    clock_fit_rmse_ns:rmse("clock_bias_error_ns"),
    range_rmse_m:rangeCount ? Math.sqrt(squareRangeErrorM2 / rangeCount) : null,
  };
}

function comparePosition(estimate, reference) {
  return calculateSimulationCore("flight_position", {
    estimate_ecef_m:estimate, truth_ecef_m:reference,
  });
}

function meters(value, signed = false) {
  if (!Number.isFinite(value)) return "—";
  return (signed && value > 0 ? "+" : "") + value.toFixed(3) + " m";
}

function degrees(value) {
  return Number.isFinite(value) ? value.toFixed(7) + "°" : "—";
}

function coordinates(point) {
  return [
    degrees(point?.longitude_deg),
    degrees(point?.latitude_deg),
    Number.isFinite(point?.ellipsoid_height_m) ? point.ellipsoid_height_m.toFixed(2) + " m" : "—",
  ];
}

export function bindGnssKuTrial(panel, positionPanel, readFix, recordAttitude, openPosition) {
  const get = id => panel.querySelector("#gnss-ku-" + id);
  const start = get("start"), stop = get("stop"), download = get("download"), openLog = get("open-log");
  const motion = get("motion"), durationField = get("duration"), noise = get("noise");
  const doppler = get("doppler"), drop = get("drop");
  const clockBias = get("bias"), clockDrift = get("drift");
  const settings = [motion, durationField, noise, doppler, drop, clockBias, clockDrift];
  const status = positionPanel.querySelector("#gnss-ku-status");
  const result = positionPanel.querySelector("#gnss-ku-result");
  const fixFields = positionPanel.querySelectorAll("[data-ku-fix]");
  const totalFields = positionPanel.querySelectorAll("[data-ku-total]");
  const logNote = positionPanel.querySelector("#gnss-ku-log-note");
  let active, lastLog;

  function showFix(epoch, comparison = null, row = null) {
    const [longitude, latitude, height] = coordinates(comparison?.estimate);
    const [truthLongitude, truthLatitude, truthHeight] = coordinates(comparison?.truth);
    const values = {
      epoch, longitude, latitude, height,
      "truth-longitude":truthLongitude, "truth-latitude":truthLatitude, "truth-height":truthHeight,
      "error-3d":meters(row?.spatial_error_m),
      "error-horizontal":meters(row?.horizontal_error_m),
      "error-height":meters(row?.height_error_m, true),
    };
    positionPanel.hidden = false;
    for (const field of fixFields) field.textContent = values[field.dataset.kuFix];
  }

  function showPublishedFix(info, row, comparison) {
    if (!comparison.estimate) return false;
    const start = Date.parse(info.utc);
    const windowUtc = new Date(start + row.period * info.period_ms).toISOString();
    const ranges = Number.isInteger(row.ranges) ? " · " + row.ranges + " 星参解" : "";
    showFix("最近一次 Ku 仿真定位 · 第 " + (row.period + 1) + " 窗 · 窗口起点 " +
      (formatLocalMilliseconds(windowUtc) ?? windowUtc) + ranges, comparison, row);
    return true;
  }

  function showTotals(stats, planned = 50) {
    const values = {
      "rms-3d":meters(stats.spatial_rmse_m), "rms-height":meters(stats.height_rmse_m),
      "rms-ideal":meters(stats.ideal_spatial_rmse_m), "rms-range":meters(stats.range_rmse_m),
      "rms-clock":Number.isFinite(stats.clock_fit_rmse_ns) ? stats.clock_fit_rmse_ns.toFixed(3) + " ns" : "—",
      fixes:stats.fixes, windows:stats.accounted + " / " + planned,
      processed:stats.processed, missed:stats.missed,
    };
    for (const field of totalFields) field.textContent = values[field.dataset.kuTotal];
  }

  function finish(run, reason, message) {
    if (active !== run) return;
    active = null;
    run.abort.abort();
    clearTimeout(run.timer);
    clearTimeout(run.preparing);
    clearTimeout(run.timingGrace);
    clearTimeout(run.pending?.deadline);
    for (const tx of run.transmitters ?? []) tx.terminate();
    run.rx?.terminate();
    const counted = [...run.rows.values()];
    const fixes = counted.filter(row => row.outcome === "fix");
    const reasons = {};
    for (const row of counted.filter(row => row.outcome !== "fix"))
      reasons[row.reason] = (reasons[row.reason] ?? 0) + 1;
    const summary = {
      trial, reason, planned:run.periods,
      ...summarizeWindows(counted), missed_reasons:reasons,
      decoded_matching:counted.reduce((n, row) => n + (row.decoded_matching ?? 0), 0),
      p95_generation_ms:p95(run.generationTimes),
      p95_decode_ms:p95(counted.flatMap(row => row.decode_ms == null ? [] : [row.decode_ms])),
      p95_publication_delay_ms:p95(fixes.map(row => row.publication_delay_ms)),
      preparation_ms:run.origin == null ? null : run.origin - run.started,
      late_timing_rows:run.lateTimingRows,
    };
    run.log.finish(summary);
    status.textContent = message ?? ("试验完成 · " + fixes.length + " / " + summary.planned + " 窗按时定位");
    result.textContent = fixes.length
      ? "核对一致 " + summary.decoded_matching + " 条 · 发布延迟 P95 " +
        summary.p95_publication_delay_ms.toFixed(1) + " ms" : "";
    showTotals(summary, summary.planned);
    if (!fixes.length) showFix("本轮暂无 Ku 定位解");
    start.disabled = false;
    openLog.disabled = false;
    for (const input of settings) input.disabled = false;
    stop.hidden = true;
    download.hidden = false;
  }

  function record(run, period, row, comparison = null) {
    if (active !== run || run.rows.has(period)) return;
    timingFor(run, period).decision_ms = stamp();
    const details = {trial, period, ...row, timing_ms:timingOffsets(run, period)};
    run.rows.set(period, details);
    run.log.add("epoch", details);
    if (row.outcome === "fix") showPublishedFix(run.info, details, comparison);
    const stats = summarizeWindows([...run.rows.values()]);
    showTotals(stats, run.info.periods);
    status.textContent = "已统计 " + stats.accounted + " / " + run.info.periods + " 窗 · " + stats.fixes + " 窗按时定位";
    maybeFinish(run);
  }

  function maybeFinish(run) {
    if (active !== run || run.rows.size !== run.info?.periods) return;
    if (!run.pending && run.completedTransmissions === run.requested) {
      finish(run, "completed");
    } else if (run.timingGrace == null) {
      run.timingGrace = setTimeout(() => finish(run, "completed"), 2000);
    }
  }

  function logLateTiming(run, period, phase) {
    run.lateTimingRows++;
    run.log.add("gap", {trial, period, reason:"late_timing", phase, timing_ms:timingOffsets(run, period)});
  }

  function requestFrames(run) {
    const target = Math.min(run.info.periods, run.next + bufferPeriods);
    while (run.requested < target) {
      const period = run.requested++;
      timingFor(run, period).tx_requested_ms = stamp();
      run.transmitters[period % transmitterWorkers].postMessage({period});
    }
  }

  function release(run) {
    if (active !== run || run.next >= run.info.periods) return;
    const scheduled = run.origin + run.next * run.info.period_ms;
    const now = performance.now();
    if (now < scheduled) {
      run.timer = setTimeout(() => release(run), scheduled - now);
      return;
    }
    const period = run.next++;
    const timing = timingFor(run, period);
    timing.scheduled_ms = performance.timeOrigin + scheduled;
    const frame = run.waveforms.get(period);
    run.waveforms.delete(period);
    const due = scheduled + run.info.period_ms;
    const reason = now >= due ? "scheduler_late" : run.pending ? "receiver_busy" :
      !frame ? "transmitter_late" : frame.reason ? "generation_error" : null;
    if (reason) {
      record(run, period, {outcome:"missed", reason, detail:frame?.reason ?? null});
    } else {
      const pending = {frame, scheduled, due, period};
      run.pending = pending;
      pending.deadline = setTimeout(() => record(run, period, {
        outcome:"missed", reason:"publication_deadline", generation_ms:frame.generation_ms,
      }), Math.max(0, due - performance.now()));
      const {first_sample, clock_gps_ns} = frame.timing;
      timing.dispatch_ms = stamp();
      run.rx.postMessage({period, iq:frame.iq, first_sample, clock_gps_ns}, [frame.iq]);
    }
    if (active !== run) return;
    requestFrames(run);
    release(run);
  }

  function maybeStart(run) {
    if (run.prepared !== transmitterWorkers || !run.receiverReady || run.origin != null) return;
    requestFrames(run);
    if (run.waveforms.size < bufferPeriods) return;
    const first = [...run.waveforms.values()].find(frame => frame.iq);
    if (first && !run.receiverWarmed) {
      if (!run.receiverWarming) {
        run.receiverWarming = true;
        const iq = first.iq.slice(0);
        const {first_sample, clock_gps_ns} = first.timing;
        run.rx.postMessage({period:-1, iq, first_sample, clock_gps_ns}, [iq]);
      }
      return;
    }
    clearTimeout(run.preparing);
    run.origin = performance.now();
    run.log.add("ready", {
      trial, ...run.info, ...run.input, transmitter_workers:transmitterWorkers, playback_prebuffer_periods:bufferPeriods,
      receiver_warmup_ms:run.receiverWarmupMs ?? null, preparation_ms:run.origin - run.started,
      timing_reference:"browser_monotonic_ms_since_start_click",
    });
    release(run);
  }

  function bindWorkers(run, input) {
    const worker = role => new Worker(new URL("./gnss-ku-worker.mjs?timing=1&role=" + role, import.meta.url), {type:"module"});
    run.rx = worker("receiver");
    const fail = () => finish(run, "worker_failed", "Ku 试验模块加载失败，请刷新页面重试");
    run.transmitters = Array.from({length:transmitterWorkers}, () => worker("transmitter"));
    run.rx.onerror = fail;
    for (const tx of run.transmitters) {
      tx.onerror = fail;
      tx.onmessage = ({data}) => {
        if (active !== run) return;
        if (data.kind === "loaded") {
          tx.postMessage(input);
          return;
        }
        if (data.kind === "prepared") {
          run.info = data.info;
          run.prepared++;
        } else if (data.kind === "error" && data.period == null) {
          return finish(run, "start_failed", data.reason);
        } else {
          run.completedTransmissions++;
          const timing = timingFor(run, data.period);
          timing.tx_worker_start_ms = data.started_ms;
          timing.tx_worker_end_ms = data.finished_ms;
          timing.iq_ready_ms = data.iq ? stamp() : null;
          if (data.iq) {
            data.generation_ms = data.finished_ms - data.started_ms;
            run.generationTimes.push(data.generation_ms);
          }
          if (data.period >= run.next) run.waveforms.set(data.period, data);
          else if (run.rows.has(data.period)) logLateTiming(run, data.period, "transmitter");
          maybeFinish(run);
        }
        maybeStart(run);
      };
    }
    run.rx.onmessage = ({data}) => {
      if (active !== run) return;
      if (data.kind === "loaded") {
        run.receiverReady = true;
        return maybeStart(run);
      }
      if (data.period === -1) {
        run.receiverWarmed = true;
        run.receiverWarmupMs = data.finished_ms - data.started_ms;
        return maybeStart(run);
      }
      const pending = run.pending;
      if (!pending || pending.period !== data.period) return;
      run.pending = null;
      clearTimeout(pending.deadline);
      const timing = timingFor(run, data.period);
      timing.rx_worker_start_ms = data.started_ms;
      timing.rx_worker_end_ms = data.finished_ms;
      timing.result_received_ms = stamp();
      if (run.rows.has(data.period)) {
        logLateTiming(run, data.period, "receiver");
        return maybeFinish(run);
      }
      if (data.kind === "error")
        return record(run, data.period, {outcome:"missed", reason:"receiver_error", detail:data.reason});
      const score = compare(data.result, pending.frame);
      const comparison = comparePosition(score.solution.position_ecef_m, score.antenna_reference_ecef_m);
      const now = performance.now();
      const reason = now >= pending.due ? "publication_deadline" :
        score.solution.status !== "available" ? (score.solution.reason ?? "no_fix") : null;
      record(run, data.period, {
        outcome:reason ? "missed" : "fix", reason, ...score,
        spatial_error_m:comparison.error?.spatial_m ?? null,
        horizontal_error_m:comparison.error?.horizontal_m ?? null,
        height_error_m:comparison.error?.height_difference_m ?? null,
        generation_ms:pending.frame.generation_ms, decode_ms:data.finished_ms - data.started_ms,
        publication_delay_ms:now - pending.scheduled,
      }, comparison);
    };
  }

  start.onclick = async () => {
    if (active || [noise, clockBias, clockDrift].some(field =>
      !field.reportValidity() || !Number.isFinite(field.valueAsNumber))) return;
    const duration = Number(durationField.value);
    const moving = motion.value === "flight";
    const options = {periods:duration * 5, doppler:doppler.checked,
      noise_sigma_adc:noise.valueAsNumber, drop_one_link:drop.checked,
      clock:{bias_ns:clockBias.valueAsNumber, drift_ns_per_s:clockDrift.valueAsNumber}};
    const run = active = {periods:options.periods,
      started:performance.now(), abort:new AbortController(),
      rows:new Map(), waveforms:new Map(), timing:new Map(), generationTimes:[],
      prepared:0, requested:0, completedTransmissions:0, lateTimingRows:0, next:0,
      log:gnssRunLog(bridge, () => {}),
    };
    lastLog = run.log;
    start.disabled = true;
    openLog.disabled = true;
    for (const input of settings) input.disabled = true;
    stop.hidden = false;
    download.hidden = true;
    status.textContent = "正在读取 COM4 和广播星历…";
    result.textContent = "";
    logNote.hidden = true;
    showFix("等待 Ku 定位解");
    showTotals(summarizeWindows([]), run.periods);
    openPosition();
    run.log.add("start", {trial, diagnostic:true, duration_s:duration, cadence_hz:5,
      motion:moving ? "flight_with_com3_replay" : "stationary",
      doppler:options.doppler, thermal_noise_sigma_adc:options.noise_sigma_adc,
      drop_one_link:options.drop_one_link, clock:options.clock, publication_deadline_ms:200});
    run.preparing = setTimeout(() => finish(run, "start_timeout", "准备 Ku 试验超时"),
      55000 + (moving ? duration * 1000 : 0));
    try {
      const recording = moving ? await recordAttitude(duration, run.abort.signal, seconds => {
        status.textContent = "正在录制 COM3 姿态 · " + seconds.toFixed(1) + " / " + duration + " 秒";
      }) : null;
      if (active !== run) return;
      status.textContent = "正在读取 COM4 和广播星历…";
      const snapshot = await readFix();
      if (active !== run) return;
      const templatesFile = new URL("./four-code5-diagnostic.json", import.meta.url);
      const [rinex, response] = await Promise.all([
        broadcastFilesFor(snapshot.fix.utc, run.log),
        fetch(templatesFile, {signal:run.abort.signal}),
      ]);
      if (!response.ok) throw Error("无法读取已校验的 Code 5 模板");
      const [templates, observation] = await Promise.all([response.json(), readFix()]);
      if (active !== run) return;
      if (observation.fix.utc.slice(0, 10) !== snapshot.fix.utc.slice(0, 10))
        throw Error("UTC 日界已切换，请重新开始试验");
      if (!templates.diagnostic) throw Error("缺少诊断用 Code 5 模板");
      status.textContent = "正在准备五颗卫星的仿真 IQ…";
      run.input = {
        fix_selection:observation.selection, module_fix_age_us:observation.fix.age_us ?? null,
        rinex_files:rinex.length, template:templatesFile.pathname,
        attitude_source:recording ? "com3_recorded_attitude_replay" : null,
        attitude_sample_count:recording?.samples.length ?? null,
        attitude_recording_start_us:recording?.start_us ?? null,
      };
      options.antenna = antennaTrack(recording, observation.ecef, run.periods);
      bindWorkers(run, {templates, options, setup:{
        utc:observation.fix.utc, origin_ecef_m:observation.ecef, observed:observation.satellites,
        rinex, duration_s:duration + 0.2,
      }});
    } catch (error) {
      finish(run, "start_failed", error.message);
    }
  };

  openLog.onchange = async () => {
    const [file] = openLog.files;
    openLog.value = "";
    if (active || !file) return;
    start.disabled = true;
    openLog.disabled = true;
    status.textContent = "正在读取 Ku 试验日志…";
    result.textContent = "";
    logNote.hidden = true;
    showFix("等待读取 Ku 定位解");
    showTotals(summarizeWindows([]));
    openPosition();
    try {
      const {info, last, recorded} = locateSavedFix(await file.text());
      const summary = summarizeWindows(recorded);
      if (!last || !showPublishedFix(info, last,
        comparePosition(last.solution.position_ecef_m, last.antenna_reference_ecef_m ?? info.virtual_reference_ecef_m)))
        showFix("这份日志中没有可显示的 Ku 定位解");
      showTotals(summary, info.periods);
      logNote.hidden = !Number.isFinite(last?.spatial_error_m) || Number.isFinite(last?.height_error_m);
      status.textContent = "已打开 Ku 试验日志 · " + summary.fixes + " / " + info.periods + " 窗按时定位";
      result.textContent = file.name;
      download.hidden = true;
    } catch (error) {
      showFix("本次未读到 Ku 定位解");
      status.textContent = error instanceof SyntaxError ? "无法读取这份 JSONL 试验日志" : error.message;
    } finally {
      start.disabled = false;
      openLog.disabled = false;
    }
  };
  stop.onclick = () => active && finish(active, "stopped", "已停止 Ku 试验");
  download.onclick = () => lastLog?.download();
  window.addEventListener("pagehide", () => {
    if (active) finish(active, "page_closed");
    void lastLog?.flush();
  });
  return { get active() { return Boolean(active); } };
}
