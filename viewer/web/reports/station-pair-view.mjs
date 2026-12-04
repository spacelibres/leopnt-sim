import { inspectStationPair } from "./iq-receiver.mjs?v=0.9.1";

const reasons = {
  invalid_pair_margin: "额外关联容差须为非负数",
  invalid_reference_report: "参考站报告格式无效",
  invalid_second_station_report: "第二站报告格式无效",
  requires_current_fixed_station_report: "请重新导出含天线相位中心时标的测站报告",
  invalid_station_digest: "测站报告缺少有效录波摘要",
  station_report_digest_mismatch: "报告载明的录波与元数据摘要不一致",
  station_survey_unavailable: "测站坐标、测量来源或误差界限缺失",
  station_packets_unavailable: "测站报告缺少逐报文记录",
  same_recording_at_both_stations: "两份报告对应同一份 IQ，无法作为两站观测",
  no_unique_qualified_broadcast_pair: "没有满足时标和传播条件的唯一报文配对",
  ambiguous_broadcast_occurrence: "同一站的报文出现多次",
  broadcast_missing_at_reference: "参考站缺少对应报文",
  broadcast_missing_at_second_station: "第二站缺少对应报文",
  station_rf_centers_unmatched: "两站标称接收频点不一致",
  phase_centre_time_unavailable: "缺少天线相位中心到达时间",
  phase_centre_delay_bound_unavailable: "缺少天线路径延迟界限",
  arrivals_exceed_baseline_time_guard: "到达时差超出基线允许范围",
  shared_satellite_state_mismatch: "解码星位不一致",
  shared_satellite_state_missing: "缺少同一次播发的星位",
  capture_path_unavailable: "段号或通道缺失",
  timing_track_first_pair: "本通路首对报文",
  nonincreasing_pair_arrival_time: "相邻候选对的到达时刻未递增",
  reference_pilot_carrier_unavailable: "参考站缺少本帧导频频偏",
  second_pilot_carrier_unavailable: "第二站缺少本帧导频频偏",
  pilot_symbol_intervals_unmatched: "两站的导频符号区间不同",
  pilot_uncertainty_unavailable: "频差的形式不确定度不可用",
  shared_satellite_velocity_unavailable: "缺少同一报文的解码星速",
  shared_satellite_velocity_mismatch: "双站解码星速不一致",
  calibrated_rf_pair_unavailable: "缺少校准 RF 频率对",
  invalid_rate_geometry: "测距率几何不可用",
  rf_frequency_interval_invalid: "标定后的频率界限无效",
};

export function bindStationPair(panel) {
  const get = (id) => panel.querySelector("#" + id);
  const first = get("ku-pair-first"), second = get("ku-pair-second");
  const margin = get("ku-pair-margin"), run = get("ku-pair-run");
  const compareRate = get("ku-pair-rate");
  const status = get("ku-pair-status"), details = get("ku-pair-details");
  const tracks = get("ku-pair-tracks"), trackRows = tracks.querySelector("tbody");
  const rows = get("ku-pair-rows"), save = get("ku-pair-export");
  let modulePromise, url;
  function clear() {
    if (url) URL.revokeObjectURL(url);
    url = null;
    details.hidden = tracks.hidden = save.hidden = true;
    trackRows.replaceChildren();
    status.textContent = "";
  }
  first.onchange = second.onchange = margin.onchange = compareRate.onchange = clear;
  run.onclick = async () => {
    clear();
    const reference = first.files[0], other = second.files[0];
    if (!reference || !other) {
      status.textContent = "请选择两个固定测站的核对报告。";
      return;
    }
    if (!margin.reportValidity()) return;
    const limit = margin.valueAsNumber;
    if (!Number.isFinite(limit) || limit < 0) {
      status.textContent = reasons.invalid_pair_margin;
      return;
    }
    run.disabled = first.disabled = second.disabled = margin.disabled = compareRate.disabled = true;
    status.textContent = "正在核对两站的报文与时标…";
    try {
      modulePromise ??= fetch(new URL("./browser-receiver.wasm?v=0.9.1", import.meta.url))
        .then((response) => {
          if (!response.ok) throw Error("无法载入双站核对模块");
          return response.arrayBuffer();
        })
        .then((bytes) => WebAssembly.compile(bytes))
        .catch((error) => { modulePromise = null; throw error; });
      const [module, a, b] = await Promise.all([
        modulePromise, reference.arrayBuffer(), other.arrayBuffer(),
      ]);
      const report = await inspectStationPair(module, a, b, limit, compareRate.checked);
      const prefix = report.diagnostic ? "诊断 · " : "";
      status.textContent = prefix + (report.matched_count
        ? "基线 " + report.baseline_m.toFixed(2) + " m · " + report.matched_count +
          " 对候选 · 闭合 RMS " + report.closure_rms_ns.toFixed(3) + " ns · " +
          report.timing_tracks.length + " 组逐卫星通路 · " +
          report.pilot_difference_count + " 对可比基带导频频偏 · " +
          report.calibrated_rf_difference_count + " 对已校准 RF 频差" +
          (compareRate.checked ? " · 同发假设测距率 " + report.conditional_rate_count + " 对" : "")
        : reasons[report.reason] ?? report.reason);
      for (const track of report.timing_tracks) {
        const path = ({capture_segment_start, channel_index}) => capture_segment_start + "／" + channel_index;
        const row = trackRows.insertRow();
        for (const value of [
          track.fleet_number, (track.nominal_center_frequency_hz / 1e9).toFixed(5),
          path(track.reference), path(track.second), track.matched_count, track.adjacent_change_count,
          track.closure_median_ns.toFixed(3), track.closure_mad_ns.toFixed(3),
          track.closure_abs_p95_equivalent_m.toFixed(3),
        ]) row.insertCell().textContent = value;
      }
      tracks.hidden = report.timing_tracks.length === 0;
      rows.textContent = report.pairs.map((p) => {
        const label = "fleet " + p.fleet_number + " · 帧 " + p.frame_counter + " · ";
        if (p.closure_ns == null) return label + (reasons[p.reason] ?? p.reason);
        const pilot = p.pilot_carrier_difference;
        const frequency = pilot
          ? " · 基带频差 " + pilot.second_minus_reference_hz_nominal.toFixed(3) +
            " Hz · 形式 σ 之和 " + pilot.formal_sigma_sum_hz.toFixed(3) + " Hz"
          : " · " + reasons[p.pilot_carrier_difference_reason];
        const summary = label + "第二站减参考站 " + p.observed_difference_ns.toFixed(3) +
          " ns · 闭合 " + p.closure_ns.toFixed(3) + " ns" + frequency;
        const change = p.timing_change;
        const rf = p.calibrated_rf_difference;
        const rfLine = rf ? " · 校准 RF 频差 " + rf.second_minus_reference_hz.toFixed(3) +
          " Hz · 两站标定界限和 " + rf.declared_calibration_bound_sum_hz.toFixed(3) + " Hz" : "";
        const rate = p.conditional_range_rate;
        const rateLine = !compareRate.checked ? "" : rate
          ? " · 同发假设测距率差 " + rate.frequency_derived_second_minus_reference_m_s.toFixed(3) +
            " m/s · 几何 " + rate.geometry_second_minus_reference_m_s.toFixed(3) +
            " m/s · 残差 " + rate.frequency_minus_geometry_m_s.toFixed(3) + " m/s"
          : " · " + reasons[p.conditional_range_rate_reason];
        if (!change) return summary + rfLine + rateLine + " · " + reasons[p.timing_change_reason];
        return summary + rfLine + rateLine + " · 相比帧 " + change.previous_frame_counter + " 的闭合变化 " +
          change.reference_closure_change_ns.toFixed(3) + "／" +
          change.second_closure_change_ns.toFixed(3) + " ns（参考站／第二站）" +
          " · 双站差变化 " + change.differential_closure_change_ns.toFixed(3) + " ns";
      }).join("\n");
      details.hidden = report.pairs.length === 0;
      url = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], {type: "application/json"}));
      save.href = url;
      save.hidden = false;
    } catch (error) {
      status.textContent = "核对失败 · " + error.message;
    } finally {
      run.disabled = first.disabled = second.disabled = margin.disabled = compareRate.disabled = false;
    }
  };
}
