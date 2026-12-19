import { broadcastFilesFor } from "./gnss-broadcast-view.mjs?atmosphere=1&weights=1&dual-code=7&rinex-validation=8&iq-atmosphere=1";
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

export function bindSatellitePositionReplay(panel) {
  const get = id => panel.querySelector("#satellite-replay-" + id);
  const input = get("manifest"), run = get("run"), status = get("status");
  const table = get("branches"), paired = get("paired"), save = get("export");
  const inertial = get("inertial"), inertialStatus = get("inertial-status");
  const inertialRows = get("inertial-rows"), inertialEvents = get("inertial-events");
  const labels = {gnss:"GNSS", ku:"Ku"};
  const outcomes = {
    improvement_exceeds_reference_bounds: "改善超出参考界限",
    degradation_exceeds_reference_bounds: "退化超出参考界限",
    no_improvement: "无改善",
    inconclusive_within_reference_bounds: "参考界限内无法判定",
  };
  const referenceReasons = {
    independent_reference_not_supplied: "缺少独立位置参考",
    independent_position_track_missing: "缺少独立轨迹记录",
    reference_independence_not_declared: "参考独立性未声明",
    reference_point_mismatch: "参考点不一致",
    inertial_reference_independence_not_declared: "参考对惯性初始化和标定的独立性未声明",
  };
  const formatBand = band => band ? band.map(value => value.toFixed(3)).join("–") + " m" : "—";
  const comparisonReasons = {
    inertial_replay_configuration_missing: "缺少惯性回放配置",
    position_aiding_configuration_missing: "缺少位置辅助配置",
    calibrated_inertial_error_state_missing: "缺少标定的惯性误差状态",
    synchronized_imu_measurements_missing: "缺少带时标的原始 IMU",
    both_satellite_tracks_required: "缺少 GNSS 或 Ku 轨迹",
    satellite_tracks_require_alignment_to_common_point: "卫星轨迹参考点未对齐",
    inertial_and_satellite_reference_points_differ: "惯性和卫星轨迹参考点未对齐",
    remove_duplicate_inertial_position_tracks: "请在卫星回放中统一提供 GNSS 与 Ku 轨迹",
    no_admissible_inertial_endpoint_in_planned_windows: "计划窗内缺少符合条件的惯性位置",
    no_supported_inertial_endpoint_by_deadline: "缺少在截止前可用的惯性位置",
    imu_axes_or_initial_reference_point_mismatch: "IMU 体轴或初始化参考点不匹配",
    initial_imu_epoch_missing: "初始化历元缺少匹配的 IMU 样本",
  };
  const clockReasons = {
    imu_clock_requires_hardware_common_edge_latches: "缺少硬件共同边沿",
    invalid_imu_clock_source_or_bounds: "缺少有效的时钟来源或误差界限",
    invalid_pps_edge: "PPS 边沿时标无效",
    requires_two_anchors_and_one_holdout: "需要两个端点和至少一个留出边沿",
    pps_edges_not_consecutive_and_monotonic: "PPS 边沿回退或不连续",
    pps_rate_outside_bound: "设备时钟速率超限",
    pps_holdout_failed: "PPS 留出误差超限",
    no_supported_pps_segment: "没有通过复核的连续 PPS 段",
  };

  function clear() {
    if (save.hasAttribute("href")) URL.revokeObjectURL(save.href);
    save.removeAttribute("href");
    save.hidden = table.hidden = paired.hidden = inertial.hidden = true;
    status.textContent = "";
  }

  function displayInertial(comparison, captureContinuity) {
    inertial.hidden = !comparison;
    if (!comparison) return;
    inertialStatus.textContent = comparisonReasons[comparison.reason] ??
      referenceReasons[comparison.reference_reason] ?? "";
    inertialStatus.hidden = !inertialStatus.textContent;
    const rows = [["全部", comparison.overview], ...comparison.segments.map(
      ({scenario, metrics}) => [scenario.label, metrics])];
    inertialRows.replaceChildren(...rows.map(([label, metrics]) => {
      const row = document.createElement("tr");
      const th = document.createElement("th");
      th.scope = "row";
      th.textContent = label;
      row.append(th);
      const verdict = outcomes[metrics.paired.p95_improvement_outcome?.[2]];
      const band = formatBand(metrics.paired.p95_improvement_bands_m?.[2]);
      for (const value of [
        metrics.satellite_joint.admitted_fixes + "／" + metrics.inertial_aided.admitted_fixes + "（共 " + metrics.planned_windows + "）",
        metrics.paired.common_scored_windows, verdict ? band + "（" + verdict + "）" : band,
      ]) row.insertCell().textContent = value;
      return row;
    }));
    const events = [];
    if (captureContinuity?.breaks?.length) {
      events.push(`IMU 录波分成 ${captureContinuity.segments} 段 · 连续性中断 ${captureContinuity.breaks.length} 处`);
    }
    const reinitializations = comparison.inertial_reinitializations?.length;
    const unusedReinitializations = comparison.unused_inertial_reinitializations?.length;
    if (reinitializations) events.push(`用独立初始状态恢复惯性回放 · ${reinitializations} 次`);
    if (unusedReinitializations) events.push(`初始状态之后缺少 IMU 样点 · ${unusedReinitializations} 次`);
    const delivery = comparison.delivery_trace;
    if (delivery) {
      const cadence = delivery.rolling_on_time_consumer_cadence;
      const rolling = cadence ? ` · 滚动收件覆盖下界 ${(100 * cadence.guaranteed_covered_fraction).toFixed(2)}%`
        : " · 连续收件日志不足一个完整窗";
      events.push(`融合收件日志核验 · 按时 ${delivery.on_time_periods}／${delivery.planned_windows} 窗${rolling}`);
      const binding = delivery.replay_input_binding;
      if (binding) {
        events.push(`载荷与回放输入摘要一致 · ${binding.matching_solver_and_consumer_payloads} 窗`);
        const mismatches = delivery.recorded_outcomes?.solver_payload_replay_input_digest_mismatch;
        const missing = delivery.recorded_outcomes?.solver_payload_replay_input_digest_missing;
        if (mismatches) events.push(`载荷的回放输入摘要不一致 · ${mismatches} 窗`);
        if (missing) events.push(`载荷缺少回放输入摘要 · ${missing} 窗`);
      }
      const hostBinding = delivery.host_receipt_binding;
      if (hostBinding) {
        events.push(`与主机原始时标及载荷摘要一致 · ${hostBinding.matching_solver_and_consumer_records} 窗`);
        if (hostBinding.recorded_host_periods_without_trace) {
          events.push(`主机有记录但导出缺行 · ${hostBinding.recorded_host_periods_without_trace} 窗`);
        }
      }
      const freshCadence = delivery.rolling_fresh_consumer_cadence;
      if (freshCadence) {
        events.push(`含迟到新解的滚动收件覆盖下界 ${(100 * freshCadence.guaranteed_covered_fraction).toFixed(2)}%`);
      }
      const latency = delivery.causal_latency;
      if (latency?.sample_count > 0) {
        const msBand = band => band.map(value => value.toFixed(2)).join("–") + " ms";
        events.push([
          "融合延迟 P95",
          `定位历元至收件 ${msBand(latency.p95_estimate_to_consumer_bounds_ms)}`,
          `输入到齐至解算完成 ${msBand(latency.p95_inputs_ready_to_completion_bounds_ms)}`,
          `解算完成至收件 ${msBand(delivery.p95_completion_to_consumer_bounds_ms)}`,
        ].join(" · "));
        const ages = latency.p95_latest_aiding_to_consumer_bounds_ms;
        if (ages?.gnss && ages?.ku) {
          events.push(`最近采用的卫星观测到收件 P95 · GNSS ${msBand(ages.gnss)} · Ku ${msBand(ages.ku)}`);
        }
      }
      const freshness = delivery.aiding_freshness?.on_time_periods_by_aiding_age;
      if (freshness) {
        events.push(`按时且两路卫星观测均在年龄门限内 · ${freshness.within_limit}／${delivery.planned_windows} 窗`
          + ` · 按时但超龄 ${freshness.exceeded} 窗 · 年龄不确定 ${freshness.uncertain} 窗`);
      }
      const stale = delivery.recorded_outcomes?.repeated_or_out_of_order_observation;
      const uncertain = delivery.recorded_outcomes?.consumer_receipt_order_uncertain;
      if (stale) events.push(`旧解在更新的解之后到达 · ${stale} 窗`);
      if (uncertain) events.push(`新旧解收件顺序不确定 · ${uncertain} 窗`);
      const boundary = delivery.recorded_outcomes?.consumer_event_observation_boundary_uncertain;
      if (boundary) events.push(`收件时标跨越连续观测区间边界 · ${boundary} 窗`);
      const observation = delivery.consumer_observation_segmentation;
      if (observation) {
        const toMs = ns => (ns / 1e6).toFixed(2);
        events.push(`收件日志有 ${observation.gaps_gps.length} 段观测空档 · `
          + `已观测 ${toMs(observation.observed_planned_duration_lower_bound_ns)}／${toMs(observation.planned_duration_ns)} ms`);
      }
    }
    const reuse = comparison.inertial_observation_reuse;
    if (reuse) {
      const overlap = Object.entries(labels).flatMap(([source, label]) => {
        const count = reuse[source].overlapping_fixes_rejected;
        return count ? [label + " " + count + " 次"] : [];
      });
      const untracked = Object.entries(labels).flatMap(([source, label]) => {
        const count = reuse[source].applied_without_ids;
        return count ? [label + " " + count + " 次"] : [];
      });
      if (overlap.length) events.push("重复使用原始观测，已跳过辅助更新 · " + overlap.join("／"));
      if (untracked.length) events.push("缺少原始观测标识的辅助更新 · " + untracked.join("／"));
    }
    const velocity = comparison.inertial_velocity_aiding;
    if (velocity) {
      const joint = velocity.branches.imu_gnss_ku;
      const counts = Object.entries(labels).filter(([source]) => velocity[source]).map(([source, label]) => {
        const {applied, rejections} = joint[source];
        const rejected = Object.values(rejections).reduce((total, count) => total + count, 0);
        return `${label} 采用 ${applied} 次，跳过 ${rejected} 次`;
      });
      events.push("联合惯性回放的瞬时速度辅助 · " + counts.join("／"));
    }
    for (const {scenario, metrics} of comparison.segments) {
      if (scenario.phase === "satellite_outage") {
        const age = metrics.inertial_continuity.longest_age_since_satellite_update_ms;
        if (Number.isFinite(age)) events.push(scenario.label + " · 距末次卫星更新最长 " + age.toFixed(1) + " ms");
      }
      if (metrics.recovery) {
        const delays = Object.entries(labels).map(([source, label]) => {
          const delay = metrics.recovery.first_inertial_position_with_new_aiding_by_source[source]?.position_epoch_from_segment_start_ms;
          return label + " " + (Number.isFinite(delay) ? delay.toFixed(1) + " ms" : "—");
        });
        events.push(scenario.label + " · 首个恢复辅助的位置历元 · " + delays.join("／"));
      }
    }
    inertialEvents.replaceChildren(...events.map(text => {
      const item = document.createElement("li");
      item.textContent = text;
      return item;
    }));
    inertialEvents.hidden = !events.length;
  }

  function display(report) {
    const count = report.schedule.period_count;
    for (const [index, name] of ["gnss", "ku", "gnss_ku"].entries()) {
      const branch = report.branches[name];
      const bands = branch.position_error_bands.p95_position_error_bands_m;
      const values = {
        admitted: branch.admitted_fixes + " / " + count, scored: branch.scored_fixes,
        horizontal: formatBand(bands?.[0]), vertical: formatBand(bands?.[1]), spatial: formatBand(bands?.[2]),
        outage: branch.longest_run_without_admitted_fix_ms.toFixed(0) + " ms",
      };
      for (const row of table.querySelectorAll("[data-satellite-metric]"))
        row.cells[index + 1].textContent = values[row.dataset.satelliteMetric];
    }
    const comparison = report.paired_comparison;
    const anyScored = Object.values(report.branches).some(branch => branch.scored_fixes > 0);
    const detail = referenceReasons[report.reference_reason] ??
      (anyScored ? "" : "没有匹配的独立参考历元");
    status.textContent = "离线回放 · " + count + " 个计划窗" + (detail ? " · " + detail : "");
    const clock = report.imu_clock_transfer;
    if (clock?.status === "available") {
      const label = clock.diagnostic ? "诊断 IMU 对时" : "IMU 对时";
      const bound = clock.effective_relative_clock_bound_ms;
      status.textContent += ` · ${label} · ${clock.mapped_acquisition_count} 个样本，时间误差上界约 ${bound.toPrecision(3)} ms`;
      if (clock.segments) {
        status.textContent += ` · PPS 对时通过 ${clock.supported_segments}／${clock.segments.length} 段`;
      }
    } else if (clock) {
      status.textContent += " · IMU 对时不可用 · " + (clockReasons[clock.reason] ?? "无法验证时钟关系");
    }
    const gains = Object.entries(labels).flatMap(([key, label]) => {
      const band = comparison["p95_gain_vs_" + key + "_bands_m"]?.[2];
      const verdict = comparison["p95_gain_vs_" + key + "_outcome"]?.[2];
      return band ? ["相对 " + label + " " + formatBand(band) + "（" + outcomes[verdict] + "）"] : [];
    });
    paired.textContent = "共同历元 " + comparison.common_same_epoch_scored_windows +
      (gains.length ? " · 三维 P95 改善量 · " + gains.join(" · ") : " · 无可比较的三维 P95");
    table.hidden = paired.hidden = false;
    displayInertial(report.inertial_comparison, report.imu_preparation?.capture_continuity);
    save.href = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], {type:"application/json"}));
    save.hidden = false;
  }

  input.onchange = clear;
  run.onclick = () => {
    clear();
    const [manifest] = input.files;
    if (!manifest) {
      status.textContent = "请选择回放清单。";
      return;
    }
    const worker = new Worker(new URL("./ku-paced-worker.mjs?timing=2&satellite-replay=3", import.meta.url), {type:"module"});
    function finish() {
      worker.terminate();
      input.disabled = run.disabled = false;
    }
    input.disabled = run.disabled = true;
    status.textContent = "正在核对三路回放及独立参考…";
    worker.onerror = event => {
      status.textContent = event.message || "卫星定位回放模块启动失败";
      finish();
    };
    worker.onmessage = ({ data }) => {
      if (data.kind === "ready") return worker.postMessage({satelliteReplay:manifest});
      try {
        if (data.kind === "error") throw Error(data.error);
        display(data.report);
      } catch (error) {
        status.textContent = error.message;
      } finally {
        finish();
      }
    };
  };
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
        status.textContent = "正在录制实测姿态 · " + seconds.toFixed(1) + " / " + duration + " 秒";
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
