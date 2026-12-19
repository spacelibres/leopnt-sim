import { bindPacedView } from "./ku-paced-view.mjs?v=0.9.7&ku-reference=1";
import { bindDifferentialFlight } from "./ku-differential-view.mjs?v=0.9.7";
import { bindStationPair } from "./station-pair-view.mjs?v=0.9.7&station-evidence=7";
import { h3GroundMarkers, h3SeedSource } from "./code5-h3.mjs";
import {
  burstPacketKey,
  uniqueBurstPacketIndex,
  readRecordingExcerpt,
  readPortTail,
} from "./iq-receiver.mjs";
import { movingPss, movingTimingDescription } from "./light-time.mjs";
import {
  branchSummary,
  rangeFitSummary,
  loggedRangeSummary,
  flightTimeline,
  ellipsoidSummary,
  projectionSummary,
  rangeResponseSummary,
  portOverlapDetail,
  pssPoseReason,
  latchDisplacementSummary,
} from "./flight-evidence.mjs";
const el = (id) => document.getElementById(id);
const vector = (v) => v?.length === 3 && v.every(Number.isFinite);
const meters = (v) =>
  vector(v) ? v.map((n) => n.toFixed(2)).join(" / ") + " m" : "不可用";
const distance = (v) => (Number.isFinite(v) ? v.toFixed(2) + " m" : "不可用");

import { drawPacketSpectrum } from "./packet-spectrum.mjs";
import { drawDwells, firstFourSummary } from "./dwell-chart.mjs";
import { firstFourOrder } from "./sequential-reception.mjs";

export function fourSatelliteSummary(check) {
  const detail =
    "秩 " +
    (check.rank ?? "—") +
    "/4 · " +
    check.reason +
    (check.four_range_branches
      ? " · " + branchSummary(check.four_range_branches)
      : "");
  if (!check.other_four_satellite_subsets) return detail;
  const subsets = [check, ...check.other_four_satellite_subsets];
  const unique = subsets.filter((s) => s.status === "available").length;
  return (
    detail + " · 五选四，" + unique + "/" + subsets.length + " 组有唯一位置"
  );
}

function adcTimingReason(code) {
  return ({
    requires_nondiagnostic_recording: "需要实机录波",
    invalid_pps_schema: "PPS 日志字段或数值无效",
    pps_recording_digest_mismatch: "PPS 日志与这份录波或元数据不匹配",
    missing_nominal_sample_rate: "录波缺少有效的标称采样率",
    invalid_segment_start: "PPS 日志的采集段起点无效",
    duplicate_pps_segment: "同一采集段有重复的 PPS 时标",
    invalid_pps_edge: "PPS 硬件计数或 GPS 整秒无效",
    requires_two_anchors_and_one_holdout: "至少需要连续三次硬件锁存的 PPS",
    pps_edges_not_consecutive_and_monotonic: "PPS 整秒有间断或硬件计数未递增",
    pps_rate_outside_bound: "估计采样率超出允许偏差",
    pps_holdout_failed: "留出的 PPS 校验超限",
    missing_iq_global_index: "录波缺少采集段的硬件样点计数",
    pps_segment_not_provided: "该采集段缺少 PPS",
    iq_segment_absent: "PPS 日志关联的采集段缺失",
    pss_counter_mismatch: "同步峰与录波的硬件计数不一致",
    pss_outside_pps_bracket: "同步峰位于 PPS 标定区间之外",
    rf_path_missing: "当前采集段或通道缺少硬件回环时延记录",
    invalid_rf_path_configuration: "RF 校准频点、参考面或时延证据无效",
    requires_two_rf_fit_and_two_holdout_pulses: "RF 校准需要至少两个拟合脉冲和两个留出脉冲",
    invalid_rf_pulse: "RF 校准脉冲的时间或样点无效",
    rf_pulse_outside_pps_bracket: "RF 校准脉冲位于 PPS 标定区间之外",
    rf_pulses_not_strictly_ordered: "RF 校准脉冲时间或计数未递增",
    negative_rf_delay_after_fixture_correction: "扣除夹具时延后得到负链路时延",
    rf_holdout_failed: "RF 回环留出偏差超限",
    rf_training_delay_inconsistent: "RF 回环拟合脉冲的时延不一致",
    rf_center_frequency_mismatch: "录波的频点与 RF 回环标定不一致",
    pss_outside_rf_calibration_bracket: "同步峰位于回环标定时间段之外",
    missing_consistent_pss_fraction: "同步峰的亚样点位置与文件地址不一致",
    duplicate_rf_path: "同一采集段和 ADC 通道有重复的 RF 标定",
    invalid_pps_span_bounds: "PPS 标定段端点无效",
    overlapping_or_reversed_pps_spans: "同一采集段的 PPS 标定段重叠或回退",
    no_verified_pss_with_calibrated_adc_time: "暂无同步峰可换算为 GPS 时间",
  })[code] ?? code;
}

function adcTimingRows(dataset, window, record) {
  const timing = dataset.adc_pps_timing;
  if (!timing) return dataset.end.diagnostic ? [] : [
    ["ADC 绝对时间", "不可用 · 缺少绑定本录波的硬件 PPS 日志"],
  ];
  const packet = record && timing.packets.find((p) =>
    p.storage_index === String(record.pss_sample?.storage_index) &&
    p.channel_index === record.channel_index &&
    p.allocation_sha256 === record.allocation_sha256);
  const span = timing.spans.find((s) =>
    s.segment_start === String(window?.capture_segment_sample_start) &&
    (s.pps_span_start_tick ?? null) === (packet?.pps_span_start_tick ?? null));
  const path = timing.rf_paths?.find((entry) =>
    entry.segment_start === packet?.segment_start && entry.channel_index === packet?.channel_index &&
    (entry.pps_span_start_tick ?? null) === (packet?.pps_span_start_tick ?? null));
  const fit = path?.fit;
  const arrival = packet?.rf_reference_arrival;
  const rfRows = !packet?.adc_gps_ns ? [] : [[
    "RF 参考面到达时间", arrival
      ? arrival.gps_ns + " ns + " + arrival.fraction_ns.toFixed(3) + " ns（GPST）"
      : "不可用 · " + adcTimingReason(packet.rf_reason ?? "rf_path_missing"),
  ]];
  if (fit) {
    rfRows.push(
      ["RF 参考面", fit.reference_plane + " · " + fit.source],
      ["回环留出检验", fit.holdout_count + " 个 · 最大偏差 " +
        fit.max_holdout_residual_ns.toFixed(2) + " ns · 门限 " + fit.holdout_limit_ns + " ns"],
    );
  }
  if (path?.rf_delay_ns != null) rfRows.push(["接收链路时延", path.rf_delay_ns.toFixed(3) + " ns"]);

  return [
    ["ADC 绝对时间", packet?.adc_gps_ns
      ? packet.adc_gps_ns + " ns（GPST） · 同步峰整数样点"
      : "不可用 · " + adcTimingReason(packet?.reason ?? span?.reason ?? timing.reason ?? "pss_record_not_found")],
    ...(span?.holdout_count == null ? [] : [[
      "PPS 留出检验",
      span.holdout_count + " 个 · 最大偏差 " +
      span.max_holdout_residual_ns.toFixed(2) + " ns · 门限 " + timing.holdout_limit_ns + " ns",
    ]]),
    ...(timing.pps_source ? [["时标来源", timing.pps_source + (timing.diagnostic ? " · 诊断" : "")]] : []),
    ...rfRows,
  ];
}

function fixedSiteRows(dataset, record) {
  const site = dataset.ku_fixed_site;
  if (!site) return [];
  const packet = record && site.packets.find((p) =>
    p.storage_index === String(record.pss_sample?.storage_index) &&
    p.channel_index === record.channel_index &&
    p.allocation_sha256 === record.allocation_sha256);
  const reason = (code) => ({
    invalid_fixed_site_schema: "固定测站字段或坐标无效",
    fixed_site_recording_digest_mismatch: "测站文件与当前录波或元数据不匹配",
    requires_nondiagnostic_recording: "需要实机录波",
    invalid_fixed_site_sample_interval: "固定测站有效样点区间无效",
    outside_fixed_site_sample_interval: "本报文在测站有效样点区间之外",
    fixed_site_phase_centre_path_missing: "缺少天线相位中心到 RF 参考面的时延",
    fixed_site_rf_reference_plane_mismatch: "天线时延的参考面与射频回环不一致",
    fixed_site_rf_path_missing: "缺少绑定本报文的有效 RF 回环标定",
    fixed_site_rf_timestamp_missing: "缺少绑定本报文的 RF 到达时标",
    invalid_fixed_site_antenna_path: "天线路径标定重复或字段无效",
    fixed_site_relative_reference: "当前报文是本组相对时间基准",
    no_fixed_site_timing_comparisons: "暂无可对照报文",
  })[code] ?? adcTimingReason(code ?? "no_fixed_site_timing_comparisons");
  const rows = [];
  if (site.survey_source) rows.push(["测站来源", site.survey_source + (site.diagnostic ? " · 诊断" : "")]);
  if (Number.isFinite(packet?.vacuum_range_m))
    rows.push(["真空几何距离", packet.vacuum_range_m.toFixed(3) + " m · 仰角 " + packet.elevation_deg.toFixed(1) + "°"]);
  if (packet?.calibrated_rf_carrier) {
    const rf = packet.calibrated_rf_carrier;
    rows.push(["已校准接收频率", rf.received_rf_hz.toFixed(3) + " Hz · 标定界限 " +
      rf.declared_calibration_bound_hz.toFixed(3) + " Hz · 形式 σ " +
      rf.formal_sigma_hz.toFixed(3) + " Hz · " + rf.reference_plane]);
  } else if (site.rf_frequency_paths?.length || site.rf_frequency_paths_reason) {
    rows.push(["接收频率标定", ({
      rf_frequency_holdout_failed: "保留校验音超出标定界限",
      rf_frequency_calibration_center_mismatch: "录波标称频点与标定不一致",
      rf_frequency_calibration_plane_mismatch: "频率与定时标定的参考面不同",
      rf_frequency_outside_sample_interval: "导频样本超出标定有效期",
      rf_frequency_outside_calibration_tones: "导频频偏超出标定音范围",
      rf_frequency_adc_basis_unavailable: "缺少本帧在 ADC 时基下的完整导频拟合",
      rf_frequency_calibration_missing: "本采集段或通道缺少频率标定",
      rf_frequency_path_ambiguous: "同段同通道有多份频率标定",
    })[packet?.calibrated_rf_carrier_reason] ?? "不可用 · 详见测站核对日志"]);
  }
  rows.push(
    ["相对定时闭合差", packet?.relative
      ? packet.relative.residual_ns.toFixed(3) + " ns · " +
        (packet.relative.clock_model === "pps_rate" ? "PPS 校准采样率" : "标称采样率")
      : "不可用 · " + reason(packet?.relative_reason ?? packet?.reason ?? site.reason)],
    ["绝对定时闭合差", packet?.absolute
      ? packet.absolute.closure_ns.toFixed(3) + " ns · 距离等效 " + packet.absolute.closure_equivalent_m.toFixed(2) + " m"
      : "不可用 · " + reason(packet?.absolute_reason ?? packet?.reason ?? site.reason)],
  );
  return rows;
}

function roverTimingRows(dataset) {
  const report = dataset.ku_rover;
  if (!report) return [];
  const labels = {
    no_qualified_broadcast_pairs: "缺少通过配对与校准检查的同播发观测",
    no_qualified_endpoint: "当前观测几何或残差未通过定位条件",
    rover_pps_recording_unavailable: "缺少同一录波的 PPS 与接收链路校准记录",
    rover_recording_digest_mismatch: "移动端配置与录波摘要不一致",
    same_recording_at_both_stations: "两站报告指向同一份 IQ",
    invalid_rover_settings: "移动端配置字段或数值无效",
    invalid_rover_antenna_paths: "移动端天线路径延迟配置无效",
    invalid_common_emission_evidence: "同次播发清单与录波不匹配或字段无效",
    no_observations: "观测时间跨度不足",
    geometry_unresolved: "几何秩或条件数不足",
    weak_position_axis: "位置不确定度超限",
    inconsistent_observations: "拟合残差超限",
    outside_coarse_region: "结果超出声明的活动范围",
    no_redundancy: "缺少冗余观测",
  };
  const last = report.solutions.at(-1);
  const prefix = report.diagnostic ? "诊断 · " : "";
  const point = last?.estimated_wgs84;
  const rows = [["移动端差分", prefix + report.matched + " 对通过配对 · " + report.fits + " 个有效解"]];
  const emission = report.common_emission;
  if (emission?.artifact_digest_verified != null &&
      (emission.evidence_sha256 || !emission.diagnostic_assumption_allowed)) {
    const reasons = {
      common_emission_manifest_unavailable: "缺少逐帧同发清单",
      common_emission_artifact_unavailable: "缺少原始同发佐证",
      common_emission_artifact_digest_mismatch: "原始同发佐证的摘要不一致",
      common_emission_sample_binding_required: "实测配对需要逐帧绑定两站 IQ 样点的佐证",
      invalid_common_emission_sample_binding: "双站样点佐证格式无效或帧与清单不符",
      common_emission_sample_binding_capture_mismatch: "样点佐证与录波或元数据摘要不符",
      common_emission_sample_address_mismatch: "佐证样点与接收记录的地址不符",
      no_corroborated_timing_pair: "同发清单没有覆盖合格的候选对",
    };
    const scope = emission.artifact_scope === "sample_binding" ? " · 已核对双站样点"
      : emission.artifact_scope === "diagnostic_identity_only" ? " · 诊断清单仅核对报文标识" : "";
    const mismatch = emission.sample_address_mismatch_pairs > 0
      ? " · " + emission.sample_address_mismatch_pairs + " 对样点地址不符" : "";
    rows.push(["移动端同次播发证据", emission.reason
      ? reasons[emission.reason] ?? "同发佐证无法核验"
      : emission.corroborated_pairs + "/" + emission.candidate_pairs + " 对有佐证" + scope + mismatch]);
  }
  const budget = report.ionosphere_budget?.matched;
  if (budget) {
    const bound = budget.max_absolute_differential_group_delay_m;
    rows.push(["Ku 电离层差分伪距预算", budget.bounded_pairs + "/" + budget.qualified_pairs + " 对有界"
      + (bound == null ? " · 总体上界未确定" : " · 最大绝对上界 " + bound.toPrecision(3) + " m")]);
  }
  if (report.conditional_range_rate) {
    rows.push(["录波导频测距率（同次发射假设）",
      report.conditional_range_rate.qualified_pairs + " 对通过检查 · " +
      (report.matched - report.conditional_range_rate.qualified_pairs) + " 对仅有伪距"]);
    const neutral = report.conditional_range_rate.neutral_delay_rate;
    if (neutral) {
      const reasons = {
        differential_neutral_delay_rate_unavailable: "缺少独立双站路径变化率",
        neutral_delay_rate_recording_binding_mismatch: "变化率证据与录波摘要不一致",
        no_pilot_pair_with_supported_neutral_delay_rates: "无配对通过变化率证据检查",
      };
      rows.push(["双站对流层测距率改正", neutral.status === "available"
        ? neutral.corrected_pairs + "/" + report.matched + " 对获得改正"
        : reasons[neutral.reason] ?? "变化率证据无效"]);
    }
  }
  if (!last) {
    rows.push(["移动端末端解", labels[report.reason] ?? report.reason]);
    return rows;
  }
  rows.push(["定位历元", last.endpoint.gps_ns + " ns（GPST） · 状态秩 " +
    last.state_rank + "/" + last.state_dimension]);
  if (point) {
    rows.push(["末端经度、纬度、椭球高",
      point.longitude_deg.toFixed(7) + "° / " + point.latitude_deg.toFixed(7) +
      "° / " + point.ellipsoid_height_m.toFixed(2) + " m"]);
    rows.push(["位置不确定度最弱轴", last.longest_position_axis_m.toFixed(2) + " m"]);
  } else {
    rows.push(["移动端末端解", labels[last.status] ?? last.status]);
  }
  return rows;
}

export function receiverView({ changeMode, changeRecord, changeWave }) {
  bindStationPair(el("ku-station-pair"));
  bindDifferentialFlight(el("ku-differential-flight"));
  const pacedView = bindPacedView(el("ku-paced"), () => el("ku-diff-case").value);
  const requestedFixedDwells =
    new URLSearchParams(location.search).get("reception") === "fixed";
  let fixedNavigation = false;
  let readyStatus = "";
  let active = false,
    worker,
    generation = 0,
    dataset,
    portResponses,
    iqFile,
    records = [],
    current = null,
    timeline = null,
    gate = null,
    exportUrls = [];
  const select = el("iq-record"),
    kind = el("evidence-kind"),
    seek = el("evidence-index");
  function chooseGroup(reset = false) {
    if (readyStatus) el("iq-status").textContent = readyStatus;
    const name = kind.value,
      raw = name === "iq";
    el("iq-record-label").hidden = !raw || !records.length;
    el("evidence-index-label").hidden =
      raw || name === "gate" || name === "summary";
    el("flight-evidence-details").hidden = raw && !dataset?.end.diagnostic && !dataset?.orbit_search;
    el("evidence-heights").hidden = true;
    if (raw) {
      showRecord();
      return;
    }
    if (name === "gate") {
      const sol = gate.solution,
        frame = gate.frame,
        obs = gate.observations;
      const used = new Map(obs.map((o) => [o.name, o]));
      const port = gate.portReception;
      const headline = port
        ? "单天线同频 IQ · 收星数未知"
        : "虚拟 IQ 重算 · 接收 " + obs.length + " 星";
      el("iq-count").textContent = headline;
      el("iq-utc").textContent = frame.utc;
      el("iq-fix").textContent =
        "秩 " +
        (sol.rank ?? "—") +
        "/4 · " +
        (sol.position_ecef_m
          ? "三维导航解 · 钟差 " + sol.clock_bias_m.toFixed(3) + " m"
          : sol.reason);
      el("flight-evidence-details").querySelector("pre").textContent =
        JSON.stringify(
          {
            observations: obs,
            ...(port && { antenna_port_reception: port }),
            ...(frame.unavailable_lanes && {
              unavailable_lanes: frame.unavailable_lanes,
            }),
            localization: sol,
          },
          null,
          2,
        );
      evidence([
        ["输入", gate.filename],
        ["来源", port ? "模拟单天线端口" : "虚拟通道化 IQ（身份由算例指定）"],
        ...(frame.broadcast
          ? [["发射时标", "按共同时标播发，按 IQ 匹配发射样本"]]
          : []),
        ...(!port ? [["轨道", gate.orbitSource]] : []),
        ["采样率", "250 MS/s · ci16_le"],
        port
          ? [
              "参考模板",
              port.template_start_sample === null
                ? "无唯一匹配"
                : "相容 · 参考样点 " + port.template_start_sample,
            ]
          : ["同刻匹配", obs.length + " / " + frame.lanes.length + " 通道"],
        ...(frame.unavailable_lanes?.length
          ? [
              [
                "未建模",
                frame.unavailable_lanes
                  .map((l) => l.object + " · " + l.reason)
                  .join("；"),
              ],
            ]
          : []),
        ["共钟锁存 tick", frame.latch_tick],
        ...(sol.fit
          ? [["加权残差平方和 / 自由度", rangeFitSummary(sol.fit)]]
          : []),
        ["实际 RF 载波", "不可用"],
        [
          "1σ 主半轴",
          sol.uncertainty.axes.length
            ? sol.uncertainty.axes.map((n) => n.toFixed(3)).join(" / ") + " m"
            : "不可用",
        ],
      ]);
      drawTrace(null);
      current = {
        headline,
        iq: frame,
        solution: sol,
        actor: sol.position_ecef_m,
        actorLabel: "虚拟 IQ · 联合导航解",
        positions: gate.positions.map((p) => ({
          ...p,
          used: used.has(p.name),
          residual_m: sol.fit?.residuals.find((r) => r.name === p.name)
            ?.residual_m,
          iq_frequency_shift_hz_bounds: used.get(p.name)
            ?.iq_frequency_shift_hz_bounds,
        })),
      };
      changeRecord(current);
      return;
    }
    const group = timeline.groups.find((g) => g[0] === name);
    seek.max = group[2] - 1;
    if (reset) seek.value = 0;
    const index = Number(seek.value);
    const row = timeline.select(name, index);
    el("evidence-sequence").textContent = index + 1 + " / " + group[2];
    el("iq-count").textContent = row.headline;
    el("iq-utc").textContent = row.utc ?? "UTC 未提供";
    el("iq-fix").textContent = row.reason;
    el("flight-evidence-details").querySelector("pre").textContent =
      JSON.stringify(row.details, null, 2);
    evidence(row.info);
    const check = row.details.iq_content_check;
    if (check) {
      for (const a of check.allocations) {
        const value = document.createElement("dd");
        for (const hit of a.occurrences) {
          const button = document.createElement("button");
          button.type = "button";
          button.textContent =
            "ADC " +
            (hit.channel_index + 1) +
            " · 样点 " +
            hit.pss_storage_sample +
            (hit.pss_original_stream_sample == null
              ? ""
              : " · 原始流 " + hit.pss_original_stream_sample);
          const matched = row.details.iq_clock_check?.channels.filter(
            (c) =>
              c.status === "available" && c.record_index === hit.record_index,
          );
          if (matched?.length)
            button.textContent +=
              " · 接收 tick " +
              [...new Set(matched.map((c) => c.receiver_tick))].join("、");
          button.title = matched?.length
            ? "查看硬件计数与原始样点均匹配的 IQ"
            : "查看同内容报文处的原始 IQ";
          button.onclick = () => showRaw(hit.record_index);
          value.append(button);
        }
        if (!a.occurrences.length) value.textContent = "所选 IQ 未解出相同报文";
        const label = document.createElement("dt");
        label.textContent = "报文核对 · " + a.channel_ids.join("、");
        el("iq-evidence").append(label, value);
      }
      if (check.allocations.length || check.status === "diagnostic_recording") {
        const label = document.createElement("dt"),
          value = document.createElement("dd");
        label.textContent = "核对范围";
        value.textContent = check.reason;
        el("iq-evidence").append(label, value);
      }
    }
    drawTrace(null);
    current = row.scene;
    changeRecord(current);
  }
  kind.onchange = () => chooseGroup(true);
  function showRaw(index, expectedGeneration = generation) {
    if (expectedGeneration !== generation || !records[index]) return;
    kind.value = "iq";
    select.selectedIndex = index;
    chooseGroup();
    select.focus();
  }
  seek.oninput = () => chooseGroup();
  function evidence(entries) {
    el("iq-evidence").replaceChildren(
      ...entries.flatMap(([label, value]) => {
        const dt = document.createElement("dt"),
          dd = document.createElement("dd");
        dt.textContent = label;
        dd.textContent = value;
        return [dt, dd];
      }),
    );
  }
  function drawTrace(trace, title = "同步峰所在采样起的原始 IQ") {
    drawDwells(
      el("iq-wave").querySelector(".dwell-chart"),
      trace && dataset?.sequential_reception,
      trace?.fileTick,
    );
    drawPacketSpectrum(
      el("iq-wave").querySelector(".packet-spectrum"),
      trace?.spectrum,
      dataset?.end,
      trace?.portResponse,
    );
    el("iq-wave").hidden = !trace;
    if (!trace) return;
    el("iq-wave").querySelector("figcaption").textContent = title;
    const values = trace.iq,
      peak = Math.max(...values.map(Math.abs));
    for (const [channel, id] of ["iq-i", "iq-q"].entries()) {
      const count = values.length / 2;
      const path = Array.from({ length: count }, (_, i) => {
        const y = peak ? 33 - (31 * values[i * 2 + channel]) / peak : 33;
        return (
          (i ? "L" : "M") +
          ((i * 259) / Math.max(1, count - 1)).toFixed(2) +
          " " +
          y.toFixed(2)
        );
      });
      el(id).setAttribute("d", path.join(" "));
    }
    el("iq-wave").querySelector("small").textContent =
      "I 青 · Q 黄 · " +
      values.length / 2 +
      " 样点 · 纵轴 ±" +
      peak +
      " 计数 · 起点 " +
      trace.sample;
  }
  async function showRecord() {
    const item = records[select.selectedIndex],
      w = item?.window,
      r = item?.record;
    const h3 = r?.h3_reference;
    const match = r?.ocm_match;
    const orbitLabel = s => s.ocm_match?.object
      ? s.ocm_match.object + " · fleet " + s.fleet_number
      : "Code 5 · fleet " + s.fleet_number;
    // Plot only verified states with the selected broadcast epoch. Repeated
    // packets still have their own ADC, storage and original-stream addresses.
    const paired = new Map();
    if (match && r.message_utc && !fixedNavigation) {
      for (const [index, {record: s}] of records.entries()) {
        if (s.message_utc !== r.message_utc || !s.ocm_match?.object) continue;
        const key = s.ocm_match.sha256, previous = paired.get(key);
        if (!previous || s === r)
          paired.set(key, {record: s, index, repeated: !!previous});
        else previous.repeated = true;
      }
    }
    const epochPositions = [...paired.values()].map(({record: s, index, repeated}) => ({
      name: orbitLabel(s) + (repeated && s !== r ? " · 本组首条报文" : ""),
      ecef: s.satellite_position_ecef_m, broadcastState: true,
      rawPacket: {recordIndex: index, generation, fleet: s.fleet_number, selected: s === r},
    }));
    if (paired.size && !match.object && vector(r.satellite_position_ecef_m))
      epochPositions.push({name: orbitLabel(r) + " · 当前报文", ecef: r.satellite_position_ecef_m,
        broadcastState: true});
    const checkedArrivals =
      (r &&
        dataset.iq_clock_check?.snapshots.flatMap((s) =>
          s.channels
            .filter(
              (c) =>
                c.status === "available" &&
                c.record_index === select.selectedIndex &&
                c.adc_channel_index === r.channel_index &&
                c.allocation_sha256 === r.allocation_sha256,
            )
            .map((c) => ({ channel: c, latch: s.tick })),
        )) ||
      [];
    const recordedPose = checkedArrivals[0]?.channel.pss_telemetry;
    const pssTelemetry =
      recordedPose?.status === "available" &&
      checkedArrivals.every(
        ({ channel }) =>
          channel.pss_telemetry?.status === "available" &&
          channel.pss_telemetry.telemetry_sha256 ===
            recordedPose.telemetry_sha256 &&
          channel.pss_telemetry.phase_centre_id ===
            recordedPose.phase_centre_id &&
          String(channel.receiver_tick) ===
            String(recordedPose.sample.receiver_tick),
      )
        ? recordedPose
        : null;
    const latchDisplacements = new Map();
    if (pssTelemetry) {
      for (const { channel, latch } of checkedArrivals) {
        const d = channel.pss_telemetry.latch_displacement;
        if (d && String(d.latch_tick) === String(latch))
          latchDisplacements.set(String(latch), d);
      }
    }
    const meta = dataset.end,
      port = meta.simulation_port;
    const burst = meta.code5_bursts,
      sol = dataset.navigation;
    const rangeForPacket = (packet) =>
      burst &&
      packet &&
      meta.ranging.observations.find(
        (o) =>
          o.code5_allocation_sha256 === packet.allocation_sha256 &&
          o.fleet_number === packet.fleet_number &&
          o.pss_receive_tick ===
            packet.window_sample_start + Math.round(packet.pss_sample_offset),
      );
    const arrival = rangeForPacket(r);
    const residual =
      arrival && sol.fit?.residuals.find((row) => row.name === arrival.name);
    const rangeResponse =
      arrival &&
      sol.uncertainty.local_projection?.range_responses.find(
        (row) => row.name === arrival.name,
      );
    const timing =
      arrival &&
      dataset.simulation_check?.pss_timing_check?.observations.find(
        (row) =>
          row.allocation_sha256 === arrival.code5_allocation_sha256 &&
          row.receive_tick === arrival.pss_receive_tick,
      );
    if (port || burst)
      el("flight-evidence-details").querySelector("pre").textContent =
        JSON.stringify(
          {
            diagnostic: true,
            ...(port && { simulation_port: port }),
            ...(burst && {
              code5_bursts: burst,
              h3_search_packets: dataset.h3_search_packets,
              simulation_check: dataset.simulation_check,
              four_satellite_check: dataset.four_satellite_check,
            }),
            sequential_reception: dataset.sequential_reception,
            record: r ?? null,
            actual_simultaneously_received_count:
              meta.actual_simultaneously_received_count,
            localization: sol,
            reception_policy: fixedNavigation
              ? "fixed_single_adc_dwells"
              : "whole_window",
            ranging: meta.ranging,
            reason: meta.reason,
            provenance: meta.provenance,
          },
          null,
          2,
        );
    else if (dataset.orbit_search)
      el("flight-evidence-details").querySelector("pre").textContent = JSON.stringify({
        dataset_sha512: meta.dataset_sha512, metadata_sha256: meta.metadata_sha256,
        archive_search: dataset.orbit_search, allocation_sha256: r?.allocation_sha256,
        fleet_number: r?.fleet_number, message_utc: r?.message_utc, channel_index: r?.channel_index,
        pss_sample: r?.pss_sample, ocm_match: match, localization: sol,
        capture_provenance: meta.provenance,
      }, null, 2);
    const used = new Set(sol.used);
    const comparison = dataset.simulation_check;
    const scan =
      fixedNavigation &&
      dataset.sequential_reception?.fixed_schedule?.first_four_fleet_scan;
    const orderOf = (s) =>
      firstFourOrder(
        scan,
        s.fleet_number,
        s.allocation_sha256,
        BigInt(s.window_sample_start) + BigInt(Math.round(s.pss_sample_offset)),
      );
    const burstScene = burst && {
      headline: "单天线 Code 5 · 诊断导航",
      selectedRangeResponse: rangeResponse,
      code5Geometry: true,
      hardwareRanging: true,
      positions: records
        .filter(({ record }) => vector(record.satellite_position_ecef_m))
        .map(({ record: s, packetKey }) => {
          const row = rangeForPacket(s);
          return {
            name: "Code 5 · fleet " + s.fleet_number,
            ...(packetKey && {
              rawPacket: {
                replayKey: packetKey,
                fleet: s.fleet_number,
                selected: s === r,
              },
            }),
            dwellOrder: orderOf(s),
            ecef: s.satellite_position_ecef_m,
            broadcastState: true,
            ...(sol.search_reference?.allocation_sha256 ===
              s.allocation_sha256 &&
              s.allocation_sha256 && { searchSource: true }),
            used: !!row && used.has(row.name),
            residual_m:
              row &&
              sol.fit?.residuals.find((r) => r.name === row.name)?.residual_m,
          };
        }),
      beamCenters: h3GroundMarkers(
        dataset.h3_search_packets ?? [],
        sol.search_reference,
      ),
      solution: sol,
      actor: sol.position_ecef_m,
      ...(sol.position_ecef_m &&
        comparison?.phase_centre_reference &&
        Number.isFinite(comparison.navigation_error_m) && {
          referenceActor: comparison.phase_centre_reference.ecef_m,
          referenceLabel: "模拟天线相位中心",
          referenceShortLabel: "模拟天线",
          separationMetres: comparison.navigation_error_m,
          searchCenter: sol.search_reference?.center_ecef_m,
          searchSeparationMetres: comparison.h3_center_separation_m,
          ellipsoidCheck: comparison.navigation_ellipsoid,
        }),
      actorLabel: fixedNavigation
        ? "固定驻留 IQ · 机载天线导航解"
        : "单端口 IQ · 机载天线导航解",
    };
    const selected = (current =
      burstScene ||
      (r
        ? {
            ...r,
            ...(paired.size && {code5Geometry: true,
              headline: "Code 5 广播星位 · 同一消息历元",
              positions: epochPositions,
            }),
            ...(pssTelemetry && {
              pssTelemetry,
              latchDisplacements: [...latchDisplacements.values()],
              pose: pssTelemetry.sample,
              actor: pssTelemetry.sample.antenna_position_ecef_m,
              actorLabel:
                (dataset.iq_clock_check.diagnostic
                  ? "诊断遥测天线"
                  : "遥测天线") +
                " · 同步峰 tick " +
                pssTelemetry.sample.receiver_tick,
            }),
            ...(scan?.status === "available" &&
              !port && {
                code5Geometry: true,
                headline: "固定驻留 · 各报文历元的广播星位",
                positions: records.flatMap(({ record: s }) => {
                  const order = orderOf(s);
                  return vector(s.satellite_position_ecef_m) &&
                    (order !== null || s === r)
                    ? [
                        {
                          name:
                            orbitLabel(s) +
                            (s === r ? " · 当前报文" : ""),
                          ecef: s.satellite_position_ecef_m,
                          broadcastState: true,
                          dwellOrder: order,
                        },
                      ]
                    : [];
                }),
              }),
            ...(port && {
              headline: "模拟端口 · 参考录波报文",
              donorState: true,
            }),
            groundLabel:
              h3?.status === "available"
                ? "Code 5 地面向量 · H3 波束中心"
                : null,
          }
        : port
          ? { headline: "模拟端口 · 本窗未检出有效 Code 5" }
          : null));
    el("iq-count").textContent = records.length + " 条校验通过的 Code 5 记录";
    if (paired.size) el("iq-count").textContent += " · 同一报文历元核对 " + paired.size + " 个 OCM 版本";
    evidence([
      ["数据文件", dataset.filename],
      ...adcTimingRows(dataset, w, r),
      ...fixedSiteRows(dataset, r),
      ...roverTimingRows(dataset),
      ...(match ? [
        ["当前报文的 OCM 对象", match.object ?? "不可用 · " + match.reason],
        ...(match.object ? [["轨道消息版本", match.message_id]] : []),
        ["归档核对范围", dataset.orbit_search.reason ??
          (dataset.orbit_search.searched_packet_epochs + " 个报文历元 · " +
          dataset.orbit_search.searched_states.toLocaleString() + " 条原文状态")],
      ] : []),
      ...(dataset.sequential_reception
        ? [
            ...(dataset.sequential_reception.model !== "fixed_single_adc_dwells"
              ? [
                  [
                    "按同步峰划窗重解",
                    dataset.sequential_reception.distinct_decoded_fleets
                      ? dataset.sequential_reception.distinct_decoded_fleets
                          .length +
                        " 颗 · " +
                        (dataset.sequential_reception.localization?.reason ??
                          "缺少逐星收发时标，定位不可用")
                      : dataset.sequential_reception.reason,
                  ],
                ]
              : []),
            ...(dataset.sequential_reception.fixed_schedule
              ? [
                  [
                    "固定驻留解码",
                    dataset.sequential_reception.fixed_schedule
                      .distinct_decoded_fleets.length +
                      " 颗 · " +
                      (dataset.sequential_reception.fixed_schedule.localization
                        ?.reason ?? "缺少逐星收发时标，定位不可用"),
                  ],
                  [
                    "首批四星",
                    firstFourSummary(
                      dataset.sequential_reception.fixed_schedule
                        .first_four_fleet_scan,
                    ),
                  ],
                ]
              : []),
          ]
        : []),
      ...(burst
        ? [
            ["采样来源", "单天线 · 独立 Code 5 同频电压叠加"],
            [
              "播发模板",
              "实验 fleet、波束中心及计数器沿用模板，位置、速度和时间对应本次 OCM 历元",
            ],
            ["共同发射 UTC", burst.utc],
            [
              "量化前逐样点叠加",
              portOverlapDetail(dataset.simulation_check?.port_overlap),
            ],
            ["试验频率", burst.diagnostic_frequency_hz / 1e9 + " GHz"],
            [
              "端口响应",
              burst.port_model === "te10_at_pss_arrival"
                ? portResponses
                  ? "TE₁₀ 有限元 · 逐星取同步峰到达时的天线姿态与速度"
                  : "录波声明采用到达时姿态，文件未附逐星端口响应"
                : burst.port_model === "te10_per_received_harmonic"
                  ? portResponses
                    ? "TE₁₀ 有限元 · 按接收谐波加权"
                    : "录波声明逐谐波 TE₁₀ 模型，文件未附逐星方向响应"
                  : "早期录波未声明逐谐波端口响应",
            ],
            [
              "诊断复基带对应射频范围",
              dataset.end.diagnostic_rf_window_hz
                ? dataset.end.diagnostic_rf_window_hz
                    .map((v) => (v / 1e9).toFixed(3))
                    .join("–") + " GHz（上边界不含）"
                : "不可用 · 早期录波未声明中心频率约定",
            ],
            [
              "传播时延",
              burst.model === movingPss
                ? movingTimingDescription(burst.snapshot_ticks_equivalent)
                : burst.propagation_model === "wgs84_rotating_earth"
                  ? "地球自转已校正 · 窗内相位中心固定"
                  : "原始冻结几何",
            ],
            ["参与测距", meta.ranging.observations.length + " 颗"],
            [
              "测距首末峰间隔",
              Number.isSafeInteger(meta.ranging.receive_span_ticks)
                ? (
                    (1000 * meta.ranging.receive_span_ticks) /
                    meta.sample_rate_hz
                  ).toFixed(6) + " ms"
                : "不可用 · 缺少两颗不同星的测距同步峰或已核对的跨度",
            ],
            ...(sol.fit
              ? [["加权残差平方和 / 自由度", rangeFitSummary(sol.fit)]]
              : []),
            ...(sol.four_range_branches
              ? [["四星分支", branchSummary(sol.four_range_branches)]]
              : []),
            ...(sol.search_reference
              ? [["H3 起点来源", h3SeedSource(sol.search_reference)]]
              : []),
            ...(dataset.four_satellite_check
              ? [
                  [
                    "仅用四星",
                    fourSatelliteSummary(dataset.four_satellite_check),
                  ],
                ]
              : []),
            [
              "距仿真天线 · H3 中心",
              distance(dataset.simulation_check?.h3_center_separation_m),
            ],
            [
              "距仿真天线 · 导航解",
              distance(dataset.simulation_check?.navigation_error_m),
            ],
            ...(burst.propagation_model === "wgs84_rotating_earth"
              ? [
                  [
                    "同一 IQ 忽略自转时的误差",
                    distance(
                      dataset.simulation_check
                        ?.same_iq_without_rotation_error_m,
                    ),
                  ],
                ]
              : []),
            ["导航相位中心 ECEF", meters(sol.position_ecef_m)],
            [
              "模拟天线相对导航 1σ 椭球",
              ellipsoidSummary(dataset.simulation_check?.navigation_ellipsoid),
            ],
            ["模型位置 1σ 主半轴", meters(sol.uncertainty.axes)],
            [
              "定位点处伪距 1σ 投影",
              projectionSummary(sol.uncertainty.local_projection),
            ],
            [
              "接收机钟差",
              sol.clock_bias_m == null
                ? "不可用"
                : sol.clock_bias_m.toFixed(2) + " m",
            ],
          ]
        : []),
      ...(port
        ? [
            ["采样来源", "模拟单天线 · 同频复电压叠加"],
            ["飞行锁存 UTC", port.utc],
            [
              "虚拟接收 tick 区间",
              "[" + port.start_tick + ", " + port.end_tick_exclusive + ")",
            ],
            ["传播模型", "本历元固定传播时延、幅度和多普勒频移"],
            [
              "试验频率",
              port.diagnostic_frequency_hz == null
                ? "未设定"
                : port.diagnostic_frequency_hz / 1e9 + " GHz",
            ],
          ]
        : []),
      ["采样率", meta.sample_rate_hz / 1e6 + " MS/s · ci16_le"],
      ["每路复数样点", meta.sample_count.toLocaleString()],
      [
        "采集通道",
        r
          ? "ADC " + (r.channel_index + 1) + " / " + meta.channel_count
          : meta.channel_count + " 路",
      ],
      [
        port ? "参考录波 fleet 编号" : "不同 fleet 编号",
        meta.distinct_decoded_fleet_count +
          (meta.decoded_fleet_numbers.length
            ? " · " + meta.decoded_fleet_numbers.join(", ")
            : ""),
      ],
      [
        "同刻锁定星数",
        burst
          ? "不可用 · 此窗记录各星到达时刻"
          : port
            ? "不可用 · 各模拟发射机播发相同录波"
            : timeline
              ? checkedArrivals?.length
                ? "同步峰已核对 · 同时锁星数见独立锁存快照"
                : "不可用 · 此报文缺少与硬件锁存点的配对"
              : "不可用 · 缺同刻硬件锁定记录",
      ],
      ...(!burst && !port && !timeline
        ? [
            [
              "各天线端口带内同锁",
              "不可用 · IQ 文件缺少跟踪通道的天线接线和共钟锁存记录",
            ],
          ]
        : []),
      ...(r
        ? [
            ...checkedArrivals.flatMap(({ channel: c, latch }) => {
              const entries = [
                [
                  "已核对同步峰 · 通道 " + c.channel_id,
                  "接收 tick " + c.receiver_tick + " · 锁存 tick " + latch,
                ],
              ];
              const range = c.corrected_range_at_latch;
              if (
                c.pss_telemetry?.status === "available" &&
                "latch_displacement" in c.pss_telemetry
              )
                entries.push([
                  "峰至锁存位移 · tick " + latch,
                  latchDisplacementSummary(c.pss_telemetry),
                ]);
              if (range)
                entries.push(
                  [
                    dataset.iq_clock_check.diagnostic
                      ? "诊断日志校正伪距"
                      : "日志校正伪距",
                    loggedRangeSummary(range),
                  ],
                  ...(range.offset_from_first_ranged_peak_ticks != null
                    ? [
                        [
                          "距首个已配对测距峰",
                          range.offset_from_first_ranged_peak_ticks +
                            " 个接收机 tick",
                        ],
                      ]
                    : []),
                  ["发射时标依据", range.timing_reference_source],
                  ["伪距校正依据", range.correction_source],
                  ["1σ 依据", range.uncertainty_source],
                );
              return entries;
            }),
            ...(pssTelemetry
              ? [
                  [
                    "同步峰处天线遥测",
                    pssTelemetry.phase_centre_id +
                      " · " +
                      pssTelemetry.sample.utc,
                  ],
                  [
                    "遥测与接线依据",
                    pssTelemetry.source +
                      " · " +
                      pssTelemetry.phase_centre_source,
                  ],
                ]
              : checkedArrivals.some(({ channel }) => channel.pss_telemetry)
                ? [
                    [
                      "同步峰处天线遥测",
                      "不可用 · " +
                        pssPoseReason(
                          checkedArrivals.find(
                            ({ channel }) => channel.pss_telemetry?.reason,
                          )?.channel.pss_telemetry.reason ??
                            "conflicting_pss_telemetry_bindings",
                        ),
                    ],
                  ]
                : []),
            ["段起点接收 UTC", w.metadata_at_segment_start_utc ?? "未提供"],
            ["同步峰所在文件样点", r.pss_sample?.storage_index ?? "不可用"],
            ...(r.interference_cancellation ? [
              ["干扰抵消后校验通过", "首次校验失败 " + r.interference_cancellation.initial_failed_words +
                "/" + r.interference_cancellation.checked_words + " 个码字"],
              ["用于抵消的已校验报文 SHA-256", r.interference_cancellation.source_allocation_sha256.join(" / ")],
            ] : []),
            [
              "IQ 导频拟合的符号周期偏差",
              Number.isFinite(r.pilot_symbol_interval?.offset_ppm)
                ? r.pilot_symbol_interval.offset_ppm.toFixed(2) +
                  " ppm（拟合参数）"
                : "不可用 · 缺少有效的导频跟踪结果",
            ],
            [
              "基带导频频偏（标称采样时基）",
              r.pilot_carrier
                ? r.pilot_carrier.baseband_offset_hz_nominal.toFixed(3) +
                  " Hz · 形式 σ " + r.pilot_carrier.formal_sigma_hz.toFixed(3) +
                  " Hz · 符号 " + r.pilot_carrier.first_slot + "–" + r.pilot_carrier.last_slot
                : "不可用 · 本帧无有效导频相位拟合",
            ],
            [
              "同步峰所在原始流样点",
              r.pss_sample?.original_stream_index ??
                (r.pss_sample?.missing_reason ===
                "sample_outside_representable_segment_index"
                  ? "不可用 · 超出计数范围"
                  : "不可用 · 本段缺少原始流编号"),
            ],
            ...(arrival
              ? [
                  ["本星虚拟接收 tick", arrival.pss_receive_tick],
                  ...(residual
                    ? [
                        [
                          "本星伪距拟合残差",
                          residual.residual_m.toFixed(3) + " m",
                        ],
                      ]
                    : []),
                  ...(burst?.model === movingPss
                    ? [
                        [
                          "运动与固定天线的同步峰排程差",
                          timing?.motion_tick_delta == null
                            ? "不可用 · 缺少匹配的发射端排程对照"
                            : timing.motion_tick_delta + " 样点",
                        ],
                      ]
                    : []),
                  [
                    "本星伪距与 1σ",
                    distance(arrival.pseudorange_m) +
                      " / " +
                      distance(arrival.sigma_m),
                  ],
                  ...(rangeResponse
                    ? [
                        [
                          "本星伪距增大 1σ 的线性化位置变化",
                          rangeResponseSummary(rangeResponse),
                        ],
                      ]
                    : []),
                ]
              : []),
            [
              "段中心频率",
              w.metadata_center_frequency_hz == null
                ? "未提供"
                : w.metadata_center_frequency_hz + " Hz（元数据）",
            ],
            [
              port ? "录波报文星位 ECEF" : "卫星 ECEF",
              meters(r.satellite_position_ecef_m),
            ],
            ["地面向量 ECEF", meters(r.ground_vector_ecef_m)],
            [
              "H3 搜索参考",
              h3?.status === "available"
                ? "波束中心 · 匹配分辨率 " +
                  h3.matching_cells.map((c) => c.resolution).join("、") +
                  " · 接收机覆盖范围未知"
                : "当前报文缺少匹配的 H3 中心",
            ],
            [
              "同步峰",
              r.pss_sample_offset.toFixed(3) +
                " 样点（相对窗口起点 " +
                w.sample_start +
                "）",
            ],
          ]
        : []),
    ]);
    drawTrace(null);
    changeWave(null);
    el("iq-utc").textContent = r
      ? (pssTelemetry
          ? "接收遥测 UTC " + pssTelemetry.sample.utc + " · "
          : "") +
        (port ? "参考录波消息 UTC " : "消息 UTC ") +
        (r.message_utc ?? "不可用")
      : port
        ? "飞行锁存 UTC " + port.utc
        : "";
    el("iq-fix").textContent = burst
      ? (fixedNavigation ? "固定驻留伪距观测秩 " : "单端口伪距观测秩 ") +
        (sol.rank ?? "—") +
        "/4 · " +
        sol.reason
      : (checkedArrivals.some(({ channel }) => channel.corrected_range_at_latch)
          ? "单独使用原始 IQ"
          : pssTelemetry
            ? "本报文无伪距导航解"
            : "接收机位置不可解") +
        " · 伪距观测秩 " +
        (dataset.navigation.rank ?? "—") +
        (port
          ? "/4 · " + dataset.navigation.reason
          : "/4 · 缺少共钟的独立伪距与不确定度，导航解正高不可用。");
    changeRecord(current);
    if (!r && !port) return;
    try {
      const excerpt = r
        ? await readRecordingExcerpt(iqFile, dataset, w, r)
        : await readPortTail(iqFile, dataset);
      if (current !== selected) return;
      drawTrace(
        {
          ...excerpt.trace,
          spectrum: r?.pss_spectrum,
          fileTick: r
            ? Number(
                BigInt(w.sample_start) -
                  BigInt(dataset.windows[0].sample_start),
              ) + Math.round(r.pss_sample_offset)
            : null,
          portResponse: portResponses?.get(r?.allocation_sha256),
        },
        port
          ? r
            ? "单天线 ADC 1 · 同步峰处 IQ"
            : "单天线 ADC 1 · 录波末尾 IQ"
          : burst && r
            ? "单天线 ADC 1 · fleet " + r.fleet_number + " · 同步峰处 IQ"
            : undefined,
      );
      changeWave(excerpt.frame);
    } catch (e) {
      if (current === selected)
        el("iq-status").textContent = "波形不可用 · " + e.message;
    }
  }
  function clear() {
    readyStatus = "";
    fixedNavigation = false;
    for (const url of exportUrls) URL.revokeObjectURL(url);
    exportUrls = [];
    el("iq-export").hidden = true;
    el("iq-export").replaceChildren();
    generation++;
    worker?.terminate();
    worker = null;
    dataset = null;
    pacedView.setRecording(null);
    portResponses = null;
    iqFile = null;
    current = null;
    records = [];
    timeline = null;
    gate = null;
    kind.replaceChildren();
    for (const id of [
      "evidence-kind-label",
      "evidence-index-label",
      "flight-evidence-details",
      "evidence-heights",
    ])
      el(id).hidden = true;
    el("flight-evidence-details").querySelector("pre").textContent = "";
    select.replaceChildren();
    evidence([]);
    drawTrace(null);
    el("iq-digests").hidden =
      el("iq-record-label").hidden =
      el("iq-progress").hidden =
        true;
    el("iq-digests").querySelector("code").textContent = "";
    el("iq-count").textContent = "等待录波";
    el("iq-fix").textContent =
      el("iq-status").textContent =
      el("iq-utc").textContent =
        "";
    el("iq-track-result").hidden = true;
    el("iq-track-result").textContent = "";
    changeRecord(null);
  }
  function start(job, onPortDecoded, useFixed = requestedFixedDwells, replayKey) {
    clear();
    const version = generation;
    el("iq-status").textContent = "正在读取元数据与原始 IQ…";
    el("iq-progress").hidden = false;
    el("iq-progress").removeAttribute("value");
    function failure(reason) {
      if (version !== generation) return;
      clear();
      el("iq-status").textContent = "接收失败 · " + reason;
    }
    try {
      worker = new Worker(new URL("./iq-worker.mjs?v=0.9.7", import.meta.url), {
        type: "module",
      });
      worker.onerror = (e) => failure(e.message);
      worker.onmessage = ({ data }) => {
        if (version !== generation) return;
        if (data.kind === "error") {
          failure(data.reason);
          return;
        }
        if (data.kind === "modulating") {
          el("iq-status").textContent =
            "正在调制逐星 Code 5 并合成机载天线 IQ…";
          return;
        }
        if (data.kind === "reading_flight") {
          el("iq-status").textContent = "正在核对原始日志、时钟与轨道文件…";
          return;
        }
        if (data.kind === "matching_orbits") {
          el("iq-status").textContent = "已完成 IQ 解码，正在按报文历元核对 OCM…";
          return;
        }
        if (data.kind === "tracking") {
          el("iq-status").textContent = [
            "正在对照单星预测窗和实测同步峰…",
            "正在核验复用导频估计的短窗解码…",
            "正在从同一路 IQ 独立跟踪各卫星…",
          ][data.mode];
          return;
        }
        if (data.kind === "progress") {
          el("iq-progress").max = data.total;
          el("iq-progress").value = data.bytes;
          el("iq-status").textContent =
            "正在校验数据流 · 已处理 " + data.windows + " 个窗口";
          return;
        }
        if (data.kind !== "complete") return;
        worker.terminate();
        worker = null;
        dataset = data.result;
        pacedView.setRecording(dataset?.ku_rover?.paced_replay);
        if (
          useFixed &&
          dataset &&
          dataset.end?.receiver_policy !== "fixed_single_adc_dwells"
        )
          return failure("缺少与导航策略一致的固定驻留采集");
        fixedNavigation =
          dataset?.end?.receiver_policy === "fixed_single_adc_dwells";
        portResponses = data.portResponses;
        iqFile = data.iqFile;
        gate = data.gate;
        timeline = data.flight ? flightTimeline(data.flight, dataset) : null;
        records =
          dataset?.windows.flatMap((window) =>
            window.verified_code5_records.map((record) => ({
              record,
              window,
              packetKey: burstPacketKey(dataset.end, record),
            })),
          ) ?? [];
        let replayIndex = -1;
        if (replayKey !== undefined) {
          replayIndex = uniqueBurstPacketIndex(records, replayKey);
          if (replayIndex < 0)
            return failure("重新解码后无法唯一核对飞行时选中的报文与同步峰");
        }
        el("iq-progress").hidden = true;
        if (dataset?.end.simulation_port)
          onPortDecoded?.(records.length, dataset.end.decoded_fleet_numbers);
        const exports = [];
        const comparison = dataset?.tracking_comparison;
        if (comparison) {
          const output = el("iq-track-result");
          if (comparison.status === "available") {
            const arrival = comparison.max_abs_difference_ns == null ? "—" :
              comparison.max_abs_difference_ns.toFixed(3) + " ns";
            output.textContent = "盲搜 " + comparison.blind_count + " 条 · 跟踪 " +
              comparison.tracked_count + " 条 · 匹配 " + comparison.pairs.length +
              " 条 · 同步峰最大差 " + arrival + " · " +
              (comparison.blind_decode_ms / 1000).toFixed(2) + " s → " +
              (comparison.tracked_decode_ms / 1000).toFixed(2) + " s";
            const pilotCounts = segments => segments.reduce((total, {tracking}) => ({
              reused: total.reused + tracking.reused_pilot_packets,
              retries: total.retries + tracking.full_pilot_retries,
            }), {reused: 0, retries: 0});
            const reuse = comparison.reuse;
            if (reuse?.status === "available") {
              const counts = pilotCounts(reuse.tracked.segments);
              const maxDelta = reuse.max_abs_difference_ns?.toFixed(3);
              output.textContent += " · 复用模式 " + (reuse.tracked_decode_ms / 1000).toFixed(2) +
                " s，匹配 " + reuse.pairs.length + "/" + reuse.blind_count + " 条，复用 " +
                counts.reused + " 条，回退重估 " + counts.retries + " 次" +
                (maxDelta == null ? "" : "，同步峰最大差 " + maxDelta + " ns");
            } else if (reuse) {
              output.textContent += " · 复用模式 " + reuse.reason;
            }
            const independent = comparison.independent;
            if (independent?.status === "available") {
              const segments = independent.tracked.segments;
              const counts = pilotCounts(segments);
              const fleets = new Set(segments.flatMap(s =>
                s.tracking.packets.map(p => p.fleet_number)));
              output.textContent += " · 多星模式解出 " + fleets.size +
                " 个编号、" + independent.tracked_count + " 条报文，匹配 " +
                independent.pairs.length + "/" + independent.blind_count + " 条，" +
                (independent.tracked_decode_ms / 1000).toFixed(2) + " s，复用 " +
                counts.reused + " 条，回退重估 " + counts.retries + " 次";
            } else if (independent) {
              output.textContent += " · 多星模式 " + independent.reason;
            }
            exports.push([new File([JSON.stringify(comparison, null, 2)], "ku-frame-tracking.json",
              {type: "application/json"}), "保存帧跟踪对照"]);
          } else {
            output.textContent = comparison.reason;
          }
          output.hidden = false;
        }
        if (dataset?.end.code5_bursts && data.metaFile)
          exports.push([data.metaFile, "保存元数据"], [iqFile, "保存单端口 IQ"]);
        for (const [key, name, label] of [
          ["ku_rover", "ku-rover-replay-report.json", "保存移动端差分报告"],
          ["adc_pps_timing", "ku-adc-pps-report.json", "保存 PPS 核对日志"],
          ["ku_fixed_site", "ku-site-" + (dataset?.end.dataset_sha512 ?? "").slice(0, 12) + ".ku-site-report.json", "保存测站核对日志"],
        ]) {
          if (!dataset?.[key]) continue;
          const report = {
            viewer_version: "0.9.7",
            dataset_sha512: dataset.end.dataset_sha512,
            metadata_sha256: dataset.end.metadata_sha256,
            [key]: dataset[key],
          };
          exports.push([new File([JSON.stringify(report, null, 2)], name, {
            type: "application/json",
          }), label]);
        }
        for (const [file, label] of exports) {
          const link = document.createElement("a");
          link.href = URL.createObjectURL(file);
          exportUrls.push(link.href);
          link.download = file.name;
          link.textContent = label;
          el("iq-export").append(link);
        }
        el("iq-export").hidden = exports.length === 0;
        readyStatus = dataset?.end.code5_bursts
          ? "已从单端口 IQ 校验逐星 Code 5 并测量到达时间"
          : dataset?.end.simulation_port
            ? "单天线 IQ 完整 · 已由 250 MS/s 接收机检查 Code 5"
            : gate?.portReception
              ? "单天线 IQ 完整 · 已校验文件并检验同频叠加波形"
              : gate
                ? "虚拟接收门完整 · 已校验文件并重新匹配 IQ"
                : dataset
                  ? dataset.end.reference_hash_status === "verified"
                    ? "数据完整 · SHA-512 与元数据一致"
                    : "已读完整文件 · 元数据未提供参考摘要"
                  : "已读取原始文件 · 已检查时钟与数据格式";
        el("iq-digests").hidden = false;
        const hashes = (data.flight?.input_files ?? []).map(
          (f) => f.path + " · SHA-256 " + f.sha256,
        );
        if (gate) hashes.push(gate.filename + " · SHA-512 " + gate.sha512);
        if (dataset)
          hashes.push(
            dataset.filename + " · SHA-512 " + dataset.end.dataset_sha512,
            "SigMF 元数据 · SHA-256 " + dataset.end.metadata_sha256,
          );
        el("iq-digests").querySelector("code").textContent = hashes.join("\n");
        select.replaceChildren(
          ...records.map(
            ({ record }, i) =>
              new Option(
                i +
                  1 +
                  " · fleet " +
                  record.fleet_number +
                  (record.ocm_match?.object ? " · " + record.ocm_match.object : "") +
                  (dataset.end.channel_count > 1
                    ? " · ADC " + (record.channel_index + 1)
                    : "") +
                  " · 计数 " +
                  record.counter,
                String(i),
              ),
          ),
        );
        const choices = [
          ...(gate ? [["gate", "虚拟 IQ 重算", 1]] : []),
          ...(timeline?.groups ?? []),
          ...(dataset ? [["iq", "原始 IQ 记录", records.length]] : []),
        ];
        kind.replaceChildren(
          ...choices.map(([key, label]) => new Option(label, key)),
        );
        el("evidence-kind-label").hidden = choices.length < 2;
        if (replayIndex >= 0) {
          kind.value = "iq";
          select.selectedIndex = replayIndex;
        }
        chooseGroup(true);
      };
      worker.postMessage({ ...job, fixedDwells: useFixed });
    } catch (e) {
      failure(e.message);
    }
  }
  function open() {
    if (active) return;
    active = true;
    document.body.classList.add("iq-open");
    el("iq-panel").hidden = el("iq-transport").hidden = false;
    el("open-iq").hidden = true;
    el("close-iq").hidden = false;
    changeMode(true);
    el("iq-files").focus();
  }
  function close() {
    clear();
    active = false;
    document.body.classList.remove("iq-open");
    el("iq-panel").hidden = el("iq-transport").hidden = true;
    el("open-iq").hidden = false;
    el("close-iq").hidden = true;
    changeMode(false);
    el("open-iq").focus();
  }
  el("open-iq").onclick = open;
  el("close-iq").onclick = close;
  select.onchange = () => chooseGroup();
  el("iq-reference").onclick = () => start({reference: true,
    compareTracking: el("iq-track-compare").checked});
  el("iq-files").onchange = (e) => {
    const files = Array.from(e.target.files);
    e.target.value = "";
    if (files.length) start({files, compareTracking: el("iq-track-compare").checked});
  };
  return {
    open,
    showRaw,
    showPacket: (key) => showRaw(uniqueBurstPacketIndex(records, key)),
    reference: () => start({ reference: true }),
    code5Example: () => start({ code5Example: true }),
    codedPort(epoch, settings, transmission, orbits) {
      open();
      start({ codedPort: true, epoch, settings, transmission, orbits });
    },
    load(files, onPortDecoded, useFixed = requestedFixedDwells, replayKey) {
      open();
      start({ files }, onPortDecoded, useFixed, replayKey);
    },
    get active() {
      return active;
    },
    get waterfallSource() {
      if (!active) return null;
      const item = kind.value === "iq" ? records[select.selectedIndex] : null;
      return { file: iqFile, dataset, windowIndex: item ? dataset.windows.indexOf(item.window) : 0,
        lane: item?.record.channel_index ?? 0 };
    },
    get record() {
      return current;
    },
  };
}
