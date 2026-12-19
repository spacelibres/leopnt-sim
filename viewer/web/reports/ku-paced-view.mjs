const profiles = {
  steady: { rover_delay_ms:25, reference_delay_ms:35, wait_ms:60,
    reference_burst_delay_ms:0, burst_every_periods:0 },
  burst: { rover_delay_ms:25, reference_delay_ms:35, wait_ms:60,
    reference_burst_delay_ms:450, burst_every_periods:5 },
};
const motionModels = {
  "1600cv": { window_ms:1600, acceleration:false },
  "1000ca": { window_ms:1000, acceleration:true },
  "400ca": { window_ms:400, acceleration:true },
  "3000ca": { window_ms:3000, acceleration:true },
  "5000ca": { window_ms:5000, acceleration:true },
};
const statusNames = {
  fit: "有解", no_current_observation: "本周期缺少配对观测",
  current_pairs_late: "本周期参考或移动端交付迟到",
  no_observations: "观测跨度不足", geometry_unresolved: "几何不足",
  weak_position_axis: "位置不确定度超限", inconsistent_observations: "量测残差超限",
  ambiguous_link_fault: "故障链路无法唯一确定",
  unstable_link_exclusion: "剔除后位置稳定性不足",
  motion_inconsistent: "位置或速度跳变超出运动范围",
  recovery_without_motion_reference: "隔离解缺少有效运动参考",
  motion_state_unavailable: "缺少位置与速度不确定度",
  motion_uncertainty_unavailable: "运动差异的不确定度不可用",
};

export function bindPacedView(panel, caseName) {
  const get = (id) => panel.querySelector("#" + id);
  const source = get("ku-paced-source"), track = get("ku-paced-track");
  const sats = get("ku-paced-sats"), profile = get("ku-paced-delivery");
  const duration = get("ku-paced-duration"), mode = get("ku-paced-mode");
  const motion = get("ku-paced-motion-model");
  const archive = get("ku-paced-archive"), selection = get("ku-paced-selection");
  const bias = get("ku-paced-bias"), weights = get("ku-paced-weights");
  const correlation = get("ku-paced-correlation");
  const fault = get("ku-paced-fault"), integrity = get("ku-paced-integrity");
  const preserveRanges = get("ku-paced-preserve-ranges"), rateFault = get("ku-paced-rate-fault");
  const rate = get("ku-paced-rate"), rateSigma = get("ku-paced-rate-sigma"), rateBias = get("ku-paced-rate-bias");
  const recordedRate = get("ku-paced-recorded-rate");
  const rateRoverDelay = get("ku-paced-rate-rover-delay"), rateReferenceDelay = get("ku-paced-rate-reference-delay");
  const rateBurst = get("ku-paced-rate-burst");
  const motionCheck = get("ku-paced-motion-check"), accelerationLimit = get("ku-paced-motion-acceleration");
  const motionAge = get("ku-paced-motion-age");
  const referenceLog = get("ku-paced-reference-log"), roverLog = get("ku-paced-rover-log");
  const start = get("ku-paced-start"), stop = get("ku-paced-stop"), wait = get("ku-paced-wait");
  const status = get("ku-paced-status"), latest = get("ku-paced-latest"), save = get("ku-paced-export");
  bindNativePaceLog(get("ku-native-pace-log"), get("ku-native-pace-status"), get("ku-native-pace-periods"));
  bindReferenceComparison(get("ku-reference"));
  let worker, plan, url;
  const controls = [source, track, sats, profile, wait, start, referenceLog, roverLog,
    duration, mode, motion, archive, selection, bias, weights, correlation, fault, integrity,
    motionCheck, accelerationLimit, motionAge, rate, rateSigma, rateBias, rateRoverDelay, rateReferenceDelay, rateBurst,
    recordedRate, preserveRanges, rateFault];
  const usesShortCase = () => archive.value === "sample" && duration.value === "15" && Number(sats.value) <= 4 && rate.value === "off";
  const selectedGroup = () => track.selectedOptions[0]?.dataset.tracks?.split(",").map(Number) ?? null;
  const hasRecordedRates = () => source.value === "recording" && plan?.recorded_rate_source &&
    (selectedGroup() ?? [Number(track.value)]).some(index =>
      plan.tracks[index]?.samples.some(sample => sample.rate && sample.rate_acquisition_ms));
  function updateSources() {
    source.options[2].disabled = !plan?.native_bindings || !plan.tracks.length ||
      !referenceLog.files[0] || !roverLog.files[0];
    if (source.value === "native" && source.options[2].disabled) {
      source.value = source.options[1].disabled ? "simulation" : "recording";
    }
    selections();
  }
  function selections() {
    const simulation = source.value === "simulation";
    const wholeCapture = !simulation && selectedGroup() !== null;
    if (wholeCapture) mode.value = "deadline";
    mode.disabled = !!worker || wholeCapture;
    get("ku-paced-track-label").hidden = source.value === "simulation";
    get("ku-paced-sats-label").hidden = !simulation;
    get("ku-paced-duration-label").hidden = !simulation;
    get("ku-paced-archive-label").hidden = !simulation;
    const shortSample = usesShortCase();
    get("ku-paced-selection-label").hidden = !simulation || shortSample;
    get("ku-paced-bias-label").hidden = !simulation || shortSample;
    get("ku-paced-weights-label").hidden = !simulation || shortSample;
    get("ku-paced-correlation-label").hidden = !simulation || shortSample || weights.value === "0";
    get("ku-paced-fault-label").hidden = !simulation || shortSample;
    get("ku-paced-rate-label").hidden = !simulation;
    get("ku-paced-rate-sigma-label").hidden = !simulation || rate.value === "off";
    get("ku-paced-rate-bias-label").hidden = !simulation || rate.value === "off";
    get("ku-paced-rate-fault-label").hidden = !simulation || rate.value === "off";
    get("ku-paced-preserve-ranges-label").hidden = !integrity.checked ||
      !(simulation && rate.value === "joint" || hasRecordedRates() && recordedRate.checked);
    get("ku-paced-recorded-rate-label").hidden = !hasRecordedRates();
    get("ku-paced-rate-delivery").hidden = !(simulation && rate.value !== "off" ||
      hasRecordedRates() && recordedRate.checked);
    for (const option of motion.querySelectorAll("[data-simulation]")) {
      if (!simulation && option.selected) motion.value = "default";
      option.disabled = option.hidden = !simulation;
    }
    get("ku-paced-motion-acceleration-label").hidden = !motionCheck.checked;
    get("ku-paced-motion-age-label").hidden = !motionCheck.checked;
    profile.disabled = !!worker || source.value === "native";
  }
  function close() {
    worker?.terminate();
    worker = null;
    for (const input of controls) input.disabled = false;
    selections();
    stop.hidden = true;
  }
  function setRecording(value) {
    if (source.value !== "simulation" && worker) {
      close();
      status.textContent = "录波已切换";
    }
    plan = value;
    recordedRate.checked = false;
    track.replaceChildren();
    const list = plan?.tracks ?? [];
    const groups = new Map();
    for (const [index, segment] of list.entries()) {
      const title = "参考 " + segment.segments[0] + " / 移动端 " + segment.segments[1];
      track.add(new Option(title + " · " + segment.samples.length + " 条候选", index));
      const group = groups.get(title) ?? [];
      group.push(index);
      groups.set(title, group);
    }
    for (const [title, group] of groups) {
      const declared = value?.assessment_schedule?.capture_segments;
      const sameCapture = declared?.length === 2
        && list[group[0]].segments.every((segment, axis) => segment === declared[axis]);
      if (group.length < 2 && !sameCapture) continue;
      const option = new Option("整段截止评估 · " + title, "whole-" + group[0]);
      option.dataset.tracks = group.join(",");
      track.add(option);
    }
    source.options[1].disabled = !list.length;
    if (source.options[1].disabled && source.value === "recording") source.value = "simulation";
    updateSources();
  }
  source.onchange = track.onchange = recordedRate.onchange = selections;
  duration.onchange = archive.onchange = weights.onchange = sats.onchange = rate.onchange = selections;
  motionCheck.onchange = selections;
  integrity.onchange = selections;
  referenceLog.onchange = roverLog.onchange = updateSources;
  stop.onclick = () => {
    close();
    status.textContent = "已停止回放";
  };
  start.onclick = () => {
    if (worker || !wait.reportValidity()) return;
    const waitMs = wait.valueAsNumber;
    if (!Number.isFinite(waitMs) || waitMs < 0) {
      status.textContent = "请输入非负的关窗等待时间";
      return;
    }
    if (motionCheck.checked && (!accelerationLimit.reportValidity() || !motionAge.reportValidity())) return;
    const simulateRate = source.value === "simulation" && rate.value !== "off";
    const useRecordedRate = !!hasRecordedRates() && recordedRate.checked;
    if (simulateRate && [rateSigma, rateBias].some(input => !input.reportValidity()))
      return;
    if ((simulateRate || useRecordedRate) && [rateRoverDelay, rateReferenceDelay].some(input => !input.reportValidity()))
      return;
    if (url) URL.revokeObjectURL(url);
    url = null;
    stop.hidden = false;
    save.hidden = true;
    for (const input of controls) input.disabled = true;
    status.textContent = "正在准备观测及交付节拍…";
    latest.textContent = "";
    const native = source.value === "native";
    const delivery = native ? { rover_delay_ms:0, reference_delay_ms:0,
      reference_burst_delay_ms:0, burst_every_periods:0 } : profiles[profile.value];
    const timingLabel = native ? "两端独立回放用时" :
      useRecordedRate ? "录波测距率诊断 · 模拟交付" : "模拟交付";
    const job = { plan: source.value === "simulation" ? null : plan, caseName: caseName(),
      referenceLog: native ? referenceLog.files[0] : null, roverLog: native ? roverLog.files[0] : null,
      satellites: Number(sats.value),
      track: source.value === "simulation" ? 0 : (selectedGroup()?.[0] ?? Number(track.value)),
      trackGroup: source.value === "simulation" ? null : selectedGroup(),
      durationS: Number(duration.value), mode: mode.value,
      archive: archive.value,
      selection: usesShortCase() ? null : selection.value,
      measurement: get("ku-paced-bias-label").hidden ? undefined : {
        bias_amplitude_m:Number(bias.value), zenith_sigma_m:Number(weights.value),
        correlate_link_bias:weights.value !== "0" && correlation.value === "link",
        faulted_links:Number(fault.value), step_fault_m:fault.value === "0" ? 0 : 40,
        range_rate_sigma_m_s:simulateRate ? rateSigma.valueAsNumber : null,
        rate_link_bias_amplitude_m_s:simulateRate ? rateBias.valueAsNumber : 0,
        rate_step_fault_m_s:simulateRate ? Number(rateFault.value) : 0,
      },
      useRangeRate: simulateRate && rate.value === "joint" || useRecordedRate,
      excludeOneLink: integrity.checked,
      preserveRangesOnRateFault: integrity.checked && preserveRanges.checked,
      motionLimits: motionCheck.checked ? {
        max_acceleration_m_s2:accelerationLimit.valueAsNumber,
        max_history_age_ms:motionAge.valueAsNumber,
      } : null,
      motionModel: motionModels[motion.value] ?? null,
      delivery: { ...delivery, wait_ms: waitMs,
        ...(simulateRate || useRecordedRate ? { rate:{
          rover_extra_ms:rateRoverDelay.valueAsNumber,
          reference_extra_ms:rateReferenceDelay.valueAsNumber,
          reference_burst_extra_ms:Number(rateBurst.value),
          burst_every_periods:5,
        } } : {}),
      }, maxAgeMs: 280 };
    worker = new Worker(new URL("./ku-paced-worker.mjs?timing=2", import.meta.url), { type:"module" });
    let total = 0, published = 0;
    worker.onerror = (event) => {
      close();
      status.textContent = event.message || "差分回放模块启动失败";
    };
    worker.onmessage = ({ data }) => {
      if (data.kind === "ready") worker.postMessage(job);
      if (data.kind === "prepared") {
        total = data.periodCount;
        status.textContent = timingLabel + " · " + total + " 个接收周期";
      }
      if (data.kind === "period") {
        const r = data.record;
        if (r.publication === "published") {
          published++;
          latest.textContent = "最近发布解 · 观测距回放起点 " + r.observation_ms.toFixed(1) +
            " ms · 发布时年龄 " + r.publish_age_ms.toFixed(1) + " ms";
        }
        status.textContent = timingLabel + " · 周期 " + (r.period + 1) + "/" + total +
          " · " + (r.publication === "expired" ? "解已超龄" : statusNames[r.status] ?? r.status) +
          " · 本窗伪距迟到 " + r.late_current_candidates + " · 已发布 " + published;
        if (job.useRangeRate) {
          status.textContent += " · 本窗测距率迟到 " + r.late_current_rate_candidates +
            " · 采用测距率 " + r.used_range_rates + " 条";
        }
      }
      if (data.kind === "error") {
        close();
        status.textContent = data.error;
      }
      if (data.kind === "complete") {
        close();
        const r = data.report;
        const age = r.p95_publish_age_ms;
        if (r.mode === "deadline_evaluation") {
          status.textContent = (r.track_intervals ? "整段离线截止评估" : "离线截止评估") +
            " · 截止时有解 " + r.fits_at_deadline + "/" + r.periods +
            " · 缺测 " + (r.status_counts.no_current_observation ?? 0) +
            " · 整窗迟到 " + (r.status_counts.current_pairs_late ?? 0);
          if (r.track_intervals) {
            status.textContent += (r.schedule_independently_declared ? " · 独立计划窗" : " · 采集段首末范围")
              + " · 缺标定观测 " + (r.status_counts.no_calibrated_track ?? 0)
              + " · 标定段重叠窗 " + (r.status_counts.overlapping_calibration_tracks ?? 0);
          }
          if (r.simulation_position_p95_m != null) {
            status.textContent += " · 仿真三维误差 P95 " + r.simulation_position_p95_m.toFixed(2) + " m";
          }
          if (r.simulation_velocity_p95_m_s != null) {
            status.textContent += " · 仿真三维速度误差 P95 " + r.simulation_velocity_p95_m_s.toFixed(2) + " m/s";
          }
          if (r.archive_candidate_provenance) {
            status.textContent += " · 归档候选 " + r.archive_candidate_provenance.candidate_objects + " 颗";
          }
        } else {
          status.textContent = "浏览器回放完成 · 发布 " + r.published + "/" + r.periods +
            " · 跳过 " + r.scheduler_skipped + " · 超龄 " + r.dropped_late_fits +
            " · 发布年龄 P95 " + (age == null ? "—" : age.toFixed(1) + " ms");
        }
        if (r.close_wait_ms != null) status.textContent += " · 关窗后等 " + r.close_wait_ms + " ms";
        const gap = r.longest_gap_without_publication_ms ?? r.longest_gap_without_deadline_fit_ms;
        if (gap != null) status.textContent += " · 最长连续缺解 " + gap + " ms";
        if (r.delivery_audit) {
          status.textContent += " · 绑定 " + r.timed_samples + " 对报文";
        }
        const tested = r.rows.filter(row => typeof row.initial_residual_test?.anomaly_detected === "boolean");
        const detected = tested.filter(row => row.initial_residual_test.anomaly_detected);
        if (r.rows.some(row => "initial_residual_test" in row)) {
          status.textContent += " · 残差检验 " + tested.length + "/" + r.periods
            + " · 超限 " + detected.length;
          if (r.exclude_one_link) {
            const unique = detected.filter(row => row.initial_residual_test.isolation_outcome === "unique_exclusion").length;
            status.textContent += " · 唯一隔离 " + unique;
          }
        }
        if (r.exclude_one_link) {
          const solved = r.rows.filter(row => row.publication === "published" || row.deadline_outcome === "fit_at_deadline");
          const isolated = solved.filter(row => row.integrity?.excluded_fleet != null).length;
          const rateIsolated = solved.filter(row => row.integrity?.excluded_rate_fleet != null).length;
          status.textContent += " · 隔离后出解 " + (isolated + rateIsolated);
          if (r.preserve_ranges_on_rate_fault) status.textContent += "（保留该星伪距 " + rateIsolated + "）";
        }
        if (r.motion_limits) {
          status.textContent += " · 运动检查停发 " + r.rows.filter(row => row.motion_check?.status === "withheld").length;
        }
        if (r.use_range_rate) {
          const readyWindows = r.rows.filter(row => row.used_range_rates > 0).length;
          const count = (key) => r.rows.reduce((total, row) => total + (row[key] ?? 0), 0);
          status.textContent += " · 使用测距率 " + readyWindows + " 窗 · 当窗测距率迟到 " +
            count("late_current_rate_candidates") + "/" + count("current_rate_candidates");
        }
        url = URL.createObjectURL(new Blob([JSON.stringify(r,null,2)], {type:"application/json"}));
        save.href = url;
        save.hidden = false;
      }
    };
  };
  setRecording(null);
  return { setRecording };
}

function bindReferenceComparison(panel) {
  const get = (name) => panel.querySelector("#ku-reference-" + name);
  const replay = get("replay"), reference = get("pos"), run = get("run");
  const candidate = get("candidate");
  const status = get("status"), save = get("export");
  const fields = [
    [get("skew"), "max_skew_ms"], [get("speed"), "max_speed_m_s"],
    [get("position"), "reference_position_bound_m"], [get("clock"), "relative_clock_bound_ms"],
  ];
  const controls = [replay, candidate, reference, run, ...fields.map(([input]) => input)];
  let url;
  function clear() {
    if (url) URL.revokeObjectURL(url);
    url = null;
    save.hidden = true;
    status.textContent = "";
  }
  for (const input of controls) input.onchange = clear;
  run.onclick = () => {
    clear();
    if (!replay.files[0] || !reference.files[0]) {
      status.textContent = "请选择 Ku 节拍发布日志及独立 RTKLIB POS 文件。";
      return;
    }
    if (fields.some(([input]) => !input.reportValidity())) return;
    const limits = Object.fromEntries(fields.map(([input, key]) => [key, input.valueAsNumber]));
    const worker = new Worker(new URL("./ku-paced-worker.mjs?timing=2", import.meta.url), { type:"module" });
    function finish() {
      worker.terminate();
      for (const input of controls) input.disabled = false;
    }
    for (const input of controls) input.disabled = true;
    status.textContent = "正在核对位置观测历元和参考时标…";
    worker.onerror = (event) => {
      status.textContent = event.message || "参考对照模块启动失败";
      finish();
    };
    worker.onmessage = ({ data }) => {
      if (data.kind === "ready") {
        worker.postMessage({ referenceComparison:{
          replay:replay.files[0], candidate:candidate.files[0], reference:reference.files[0], limits,
        } });
      } else if (data.kind === "error") {
        status.textContent = data.error;
        finish();
      } else if (data.kind === "reference_comparison") {
        const r = data.report;
        const bands = r.p95_position_error_bands_m;
        const formatBand = (values) => values ? values.map((v) => v.toFixed(3)).join("–") + " m" : "—";
        const count = r.mode === "wall_replay" ? "发布" : "截止有解";
        status.textContent = (r.diagnostic || r.candidate?.diagnostic ? "诊断 · " : "") + count + " " + r.admitted_fixes +
          "/" + r.periods + " · 有参考 " + r.scored_fixes + "/" + r.admitted_fixes +
          " · 水平 P95 " + formatBand(bands?.[0]) + " · 垂直 P95 " + formatBand(bands?.[1]) +
          " · 三维 P95 " + formatBand(r.p95_position_error_band_3d_m) +
          " · 最长连续无解 " + r.longest_run_without_admitted_fix_ms.toFixed(0) + " ms";
        if (r.candidate) {
          const trial = r.candidate.coverage;
          const paired = r.candidate.paired_comparison;
          const reasons = {
            replay_modes_or_sources_differ: "回放模式或来源不同",
            replay_schedules_or_range_delivery_differ: "分窗、伪距交付或截止设置不同",
            dual_recording_bindings_unavailable: "日志缺少双站录波绑定，请重新导出回放日志",
            dual_recordings_or_capture_segments_differ: "双站录波或采集段不同",
            native_delivery_logs_missing_or_differ: "两端实测回放计时日志缺失或不同",
            no_common_qualified_epochs: "没有符合条件的共同历元",
          };
          const outcomes = {
            improvement_exceeds_reference_bounds: "确认改善",
            degradation_exceeds_reference_bounds: "确认退化",
            no_improvement: "无改善",
            inconclusive_within_reference_bounds: "参考界限内无法判定",
          };
          status.textContent += " · 候选有解 " + trial.admitted_fixes + "/" + trial.periods +
            " · 最长连续无解 " + trial.longest_run_without_admitted_fix_ms.toFixed(0) + " ms";
          if (paired.common_scored_epochs > 0) {
            status.textContent += " · 共同历元 " + paired.common_scored_epochs +
              " · 三维 P95 改善量 " + formatBand(paired.p95_gain_bands_m[2]) +
              " · " + outcomes[paired.p95_gain_outcome[2]];
          } else {
            status.textContent += " · " + (reasons[paired.reason] ?? "无法成对评分");
          }
        }
        url = URL.createObjectURL(new Blob([JSON.stringify(r, null, 2)], {type:"application/json"}));
        save.href = url;
        save.hidden = false;
        finish();
      }
    };
  };
}

function bindNativePaceLog(input, status, table) {
  const rows = table.tBodies[0];
  let revision = 0;
  input.onchange = async () => {
    const [file] = input.files;
    if (!file) return;
    input.value = "";
    const current = ++revision;
    table.hidden = true;
    rows.replaceChildren();
    status.textContent = "正在读取采集节拍日志…";
    try {
      const events = (await file.text()).trim().split(/\r?\n/).map(line => JSON.parse(line));
      if (current !== revision) return;
      const start = events[0];
      if (start.event !== "ku_observation_replay_start" || start.schema !== "leopnt-ku-paced-iq/v1") {
        throw Error("日志格式与原生采集节拍不符");
      }
      const periods = events.filter(event => event.event === "ku_observation_period");
      const terminal = events.at(-1);
      const report = terminal.event === "ku_observation_replay_end" ? terminal : null;
      const audit = start.audit_packets === true;
      if (audit && periods.some(period => !Array.isArray(period.other_on_time) ||
          period.selected.length + period.other_on_time.length !== period.verified_on_time_count)) {
        throw Error("逐帧日志与按时报文计数不一致");
      }
      const fragment = document.createDocumentFragment();
      for (const period of periods) {
        const row = document.createElement("tr");
        const label = period.tracking_complete_at_deadline === null ? "该窗无样点" :
          period.tracking_complete_at_deadline ? "按时处理完" : "截止时仍在解码";
        for (const value of [
          period.period + 1, (period.scheduled_capture_samples / 250_000).toFixed(1),
          label, period.verified_on_time_count, period.selected.length,
          audit ? period.other_on_time.length : "—",
          ((period.published_ns - period.deadline_ns) / 1e6).toFixed(1),
        ]) {
          const cell = document.createElement("td");
          cell.textContent = value;
          row.append(cell);
        }
        fragment.append(row);
      }
      rows.append(fragment);
      table.hidden = !periods.length;
      const ready = periods.reduce((n, event) => n + event.verified_on_time_count, 0);
      const late = events.filter(event => event.event === "late_ku_observation").length;
      status.textContent = (report ? "原生定速回放完成" : "日志缺少结束记录") +
        " · " + periods.length + " 窗 · 按时报文 " + ready + " · 迟到 " + late;
      if (audit) {
        const other = periods.reduce((n, event) => n + event.other_on_time.length, 0);
        status.textContent += " · 已保留其余按时报文 " + other;
      }
      if (start.skip_expired) {
        const discarded = events.filter(event => event.event === "expired_ku_samples");
        const samples = discarded.reduce((n, {range}) => n + range.end_sample_exclusive - range.start_sample, 0);
        const locks = discarded.reduce((n, {range}) => n + range.locks_reset, 0);
        status.textContent += " · 过期跳过 " + (samples / 250_000).toFixed(1) +
          " ms · 重置锁定 " + locks + " 次";
      }
      if (report?.pipeline) {
        const { source, preparation, decoder } = report.pipeline;
        const ms = ns => (ns / 1e6).toFixed(1) + " ms";
        status.textContent += " · 文件读取 " + ms(source.file_read_ns) +
          " · SHA-512 " + ms(source.sha512_ns);
        if (preparation) {
          status.textContent += " · 粗搜索 " + ms(preparation.coarse_search_ns) +
            " · 粗搜交付等待 " + ms(preparation.block_delivery_ns);
        }
        status.textContent += " · 解码处理 " + ms(decoder.processing_ns) +
          " · 供数队列满等待 " + ms(source.full_queue_wait_ns);
      }
    } catch (error) {
      if (current === revision) status.textContent = "无法读取采集节拍日志 · " + error.message;
    }
  };
}
