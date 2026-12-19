import { inspectStationPair } from "./iq-receiver.mjs?v=0.9.7&station-evidence=7";

const reasons = {
  invalid_pair_margin: "额外关联容差须为非负数",
  invalid_closure_change_settings: "闭合变化最大比较间隔须大于零，告警门限须为非负数",
  comparison_interval_exceeds_limit: "间隔超出设定比较范围",
  nonincreasing_message_epoch: "两帧的解码报文时标未递增",
  receiver_calibration_changed: "两帧关联的接收链标定发生变化",
  closure_slope_unavailable: "当前区间的闭合变化率不可计算",
  invalid_reference_report: "参考站报告格式无效",
  invalid_second_station_report: "第二站报告格式无效",
  requires_current_fixed_station_report: "请重新导出含天线相位中心时标的测站报告",
  invalid_station_digest: "测站报告缺少有效录波摘要",
  station_report_digest_mismatch: "报告载明的录波与元数据摘要不一致",
  station_survey_unavailable: "测站坐标、测量来源或误差界限缺失",
  station_packets_unavailable: "测站报告缺少逐报文记录",
  same_recording_at_both_stations: "两份报告对应同一份 IQ，无法作为两站观测",
  no_unique_qualified_broadcast_pair: "没有满足时标和传播条件的唯一报文配对",
  common_emission_evidence_missing: "待核验同发证据",
  invalid_common_emission_evidence: "同发清单无效或录波摘要与两站报告不符",
  common_emission_artifact_digest_mismatch: "原始佐证文件的摘要与同发清单不符",
  common_emission_sample_binding_required: "实测核验需要逐帧绑定两站 IQ 样点的佐证",
  invalid_common_emission_sample_binding: "双站样点佐证格式无效或帧与清单不符",
  common_emission_sample_binding_capture_mismatch: "样点佐证的录波或元数据摘要与测站报告不符",
  common_emission_sample_address_mismatch: "佐证样点与报告中的采集段、通道或样点索引不符",
  no_corroborated_timing_pair: "同发清单没有覆盖合格的候选对",
  invalid_orbit_state_age_manifest: "独立轨道与发射时标清单格式无效",
  orbit_state_age_report_digest_mismatch: "轨道时标清单与两站报告摘要不符",
  invalid_orbit_state_age_broadcast: "轨道时标清单的报文标识无效",
  duplicate_orbit_state_age_broadcast: "轨道时标清单重复列出同一帧",
  no_corroborated_timing_pair_for_orbit_state_age: "没有带同发证据的候选对可核对轨道龄期",
  orbit_state_age_requires_verified_common_emission: "缺少本帧同发证据",
  no_independent_orbit_time_for_broadcast: "缺少本帧独立轨道和发射时标",
  independent_orbit_state_epoch_invalid: "轨道状态历元无效",
  independent_physical_emission_epoch_invalid: "射频发射历元无效",
  invalid_orbit_product_or_relative_epoch_bound: "轨道产品标识或相对时标界限无效",
  orbit_state_epoch_after_emission: "轨道状态历元晚于射频发射",
  orbit_state_and_emission_order_uncertain: "时标误差界限跨过发射与状态历元的先后边界",
  no_corroborated_pair_with_valid_orbit_state_age: "同发帧缺少有效的轨道龄期",
  some_corroborated_pairs_lack_valid_orbit_state_age: "部分同发帧缺少有效的轨道龄期",
  orbit_geometry_requires_verified_common_emission: "缺少本帧同发证据",
  invalid_independent_orbit_position_evidence: "独立轨道位置记录格式无效",
  independent_orbit_position_frame_mismatch: "独立轨道坐标系不匹配",
  orbit_positions_must_share_physical_emission_epoch: "广播和独立星位未与射频发射历元严格对齐",
  invalid_independent_orbit_position_or_bound: "独立星位、来源或位置界限无效",
  no_independent_orbit_position_for_broadcast: "缺少同帧独立星位",
  independent_orbit_geometry_outside_model_support: "独立轨道位置的几何传播计算不可用",
  emission_timing_requires_verified_common_emission: "缺少本帧同发证据",
  no_independent_emission_timing_for_broadcast: "缺少同帧的 PSS 发射时标标记",
  invalid_emission_timing_evidence: "独立发射时标证据的格式无效",
  emission_timing_marker_mismatch: "发射时标未对应录波中的 PSS 匹配标记",
  invalid_emission_timing_bound_or_source: "发射时标误差界限或来源无效",
  physical_emission_not_before_arrival: "在时标界限内，发射时刻未早于到达时刻",
  adjacent_emission_timing_missing: "相邻候选帧缺少独立发射时标",
  emission_continuity_not_declared: "未声明两帧属于连续的发射时序",
  emission_continuity_changed: "两帧的发射时序连续段不同",
  nonincreasing_emission_comparison_epochs: "报文时标、发射时标或到达时刻未递增",
  emission_comparison_interval_exceeds_limit: "发射时标比较间隔超出上限",
  emission_comparison_interval_order_or_limit_uncertain: "时标界限跨过发射顺序或间隔门限",
  emission_change_outside_numeric_support: "发射时标变化无法量化",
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
  const emission = get("ku-pair-emission"), artifact = get("ku-pair-emission-artifact");
  const orbitAgeInput = get("ku-pair-orbit-age"), orbitAgeSummary = get("ku-pair-orbit-age-summary");
  const orbitGeometrySummary = get("ku-pair-orbit-geometry-summary");
  const emissionTimingSummary = get("ku-pair-emission-timing-summary");
  const margin = get("ku-pair-margin"), run = get("ku-pair-run");
  const compareRate = get("ku-pair-rate");
  const changeInterval = get("ku-pair-change-interval"), changeAlert = get("ku-pair-change-alert");
  const status = get("ku-pair-status"), details = get("ku-pair-details");
  const timingCalibration = get("ku-pair-timing-calibration");
  const tracks = get("ku-pair-tracks"), trackRows = tracks.querySelector("tbody");
  const elevation = get("ku-pair-elevation"), elevationRows = elevation.querySelector("tbody");
  const elevationMissing = get("ku-pair-elevation-missing");
  const closureChanges = get("ku-pair-closure-changes"), changeRows = closureChanges.querySelector("tbody");
  const rows = get("ku-pair-rows"), save = get("ku-pair-export");
  let modulePromise, url;
  function clear() {
    if (url) URL.revokeObjectURL(url);
    url = null;
    details.hidden = tracks.hidden = save.hidden = timingCalibration.hidden = elevation.hidden = closureChanges.hidden = true;
    orbitAgeSummary.hidden = orbitGeometrySummary.hidden = emissionTimingSummary.hidden = true;
    orbitAgeSummary.textContent = "";
    orbitGeometrySummary.textContent = "";
    emissionTimingSummary.textContent = "";
    trackRows.replaceChildren();
    elevationRows.replaceChildren();
    changeRows.replaceChildren();
    status.textContent = "";
  }
  const controls = [first, second, emission, artifact, orbitAgeInput, margin, compareRate, changeInterval, changeAlert];
  for (const input of controls) input.onchange = clear;
  run.onclick = async () => {
    clear();
    const reference = first.files[0], other = second.files[0];
    if (!reference || !other) {
      status.textContent = "请选择两个固定测站的核对报告。";
      return;
    }
    const manifest = emission.files[0], supportingFile = artifact.files[0];
    const orbitFile = orbitAgeInput.files[0];
    if (Boolean(manifest) !== Boolean(supportingFile)) {
      status.textContent = "请选择逐帧同发清单和对应的原始佐证文件。";
      return;
    }
    if (!margin.reportValidity()) return;
    const limit = margin.valueAsNumber;
    if (!Number.isFinite(limit) || limit < 0) {
      status.textContent = reasons.invalid_pair_margin;
      return;
    }
    if (!changeInterval.reportValidity() || !changeAlert.reportValidity()) return;
    const hasInterval = changeInterval.value !== "", hasAlert = changeAlert.value !== "";
    if ((!hasInterval && hasAlert) || (hasInterval && !(changeInterval.valueAsNumber > 0))) {
      status.textContent = reasons.invalid_closure_change_settings;
      return;
    }
    const changeSettings = hasInterval ? {
      maximum_interval_s: changeInterval.valueAsNumber,
      alert_absolute_change_ns: hasAlert ? changeAlert.valueAsNumber : null,
    } : null;
    for (const input of [run, ...controls]) input.disabled = true;
    status.textContent = "正在核对两站的报文与时标…";
    try {
      modulePromise ??= fetch(new URL("./browser-receiver.wasm?v=0.9.7&station-evidence=7", import.meta.url))
        .then((response) => {
          if (!response.ok) throw Error("无法载入双站核对模块");
          return response.arrayBuffer();
        })
        .then((bytes) => WebAssembly.compile(bytes))
        .catch((error) => { modulePromise = null; throw error; });
      const [module, a, b, orbitEvidence, ...evidenceFiles] = await Promise.all([
        modulePromise, reference.arrayBuffer(), other.arrayBuffer(),
        orbitFile?.arrayBuffer() ?? null,
        ...[manifest, supportingFile].filter(Boolean).map(file => file.arrayBuffer()),
      ]);
      const report = await inspectStationPair(module, a, b, limit, compareRate.checked, evidenceFiles, changeSettings, orbitEvidence);
      const prefix = report.diagnostic ? "诊断 · " : "";
      const evidence = report.common_emission;
      const closure = evidence?.corroborated_closure;
      const orbitComparison = report.orbit_geometry?.paired_closure;
      const emissionTiming = report.emission_timing;
      const emissionChanges = report.emission_timing_changes?.summary;
      const append = (body, values) => {
        const row = body.insertRow();
        for (const value of values) row.insertCell().textContent = value;
      };
      const candidateCalibration = report.receiver_timing_calibration;
      const corroboratedCalibration = evidence?.receiver_timing_calibration;
      const coverage = record => record ? record.both_stations_pps_and_rf_count + " / " + record.pair_count : "—";
      if (candidateCalibration) {
        timingCalibration.textContent = "两站同时具备 PPS 和射频回环留出记录 · 候选 " + coverage(candidateCalibration)
          + (corroboratedCalibration ? " · 同发 " + coverage(corroboratedCalibration) : "");
        timingCalibration.hidden = false;
      }
      const evidenceStatus = closure
        ? "有同发证据 " + closure.count + " 对 · 闭合 RMS " + closure.rms_ns.toFixed(3) + " ns"
          + (evidence.artifact_scope === "sample_binding" ? " · 已核对双站样点"
            : evidence.artifact_scope === "diagnostic_identity_only" ? " · 诊断清单仅核对报文标识" : "")
        : reasons[evidence?.reason];
      if (orbitFile) {
        const audit = report.orbit_state_age;
        const stats = audit?.summary;
        const limits = stats?.age_limit_counts;
        orbitAgeSummary.textContent = stats
          ? "轨道龄期 " + stats.scored_pairs + " / " + stats.corroborated_pairs + " 对同发帧有值"
            + (stats.p95_age_s == null ? "" : " · P95 " + stats.p95_age_s.toFixed(3) + " s")
            + (limits ? " · 确定超限 " + limits.above_limit + " · 边界不确定 " + limits.indeterminate : "")
          : "轨道龄期不可用 · " + (reasons[audit?.reason] ?? audit?.reason ?? "缺少龄期报告");
        orbitAgeSummary.hidden = false;
        const geometry = report.orbit_geometry;
        if (orbitComparison) {
          const verdict = {
            reduced_within_declared_orbit_bound: "在星位界限内有改善",
            increased_within_declared_orbit_bound: "在星位界限内有退化",
            unresolved_within_declared_orbit_bound: "在星位界限内无法判定改善",
          }[orbitComparison.outcome];
          orbitGeometrySummary.textContent = "独立轨道 " + geometry.scored_pairs + " / " + geometry.corroborated_pairs
            + " 对同发帧可对照 · 同批闭合绝对值 P95 " + orbitComparison.broadcast_abs_p95_m.toFixed(3) + " → "
            + orbitComparison.independent_orbit_abs_p95_m.toFixed(3) + " m" + (verdict ? " · " + verdict : "");
          orbitGeometrySummary.hidden = false;
        }
        if (emissionTiming?.scored_pairs > 0 || emissionChanges) {
          const timing = emissionTiming?.scored_pairs > 0
            ? "独立 PSS 发射时标 " + emissionTiming.scored_pairs + " / "
              + emissionTiming.corroborated_pairs + " 对同发帧可对照 · 发射减报文时标绝对值 P95 "
              + emissionTiming.physical_minus_message_abs_p95_ns.toFixed(3) + " ns · "
              + emissionTiming.pairs_with_offset_interval + " 对有时标界限" : "无可评分的独立 PSS 发射时标";
          const alerts = emissionChanges?.alert_counts;
          emissionTimingSummary.textContent = timing + (emissionChanges
            ? " · 相邻变化 " + emissionChanges.reported_intervals + " / " + emissionChanges.candidate_intervals
              + " · 有界 " + emissionChanges.bounded_intervals
              + (alerts ? " · 确认超限 " + alerts.above_limit + " · 边界不确定 " + alerts.indeterminate : "") : "");
          emissionTimingSummary.hidden = false;
        }
      }
      status.textContent = prefix + (report.matched_count
        ? "基线 " + report.baseline_m.toFixed(2) + " m · " + report.matched_count +
          " 对候选 · 候选闭合 RMS " + report.closure_rms_ns.toFixed(3) + " ns · " +
          report.timing_tracks.length + " 组逐卫星通路 · " +
          report.pilot_difference_count + " 对可比基带导频频偏 · " +
          report.calibrated_rf_difference_count + " 对已校准 RF 频差" +
          (evidenceStatus ? " · " + evidenceStatus : "") +
          (compareRate.checked ? " · 同发假设测距率 " + report.conditional_rate_count + " 对" : "")
        : reasons[report.reason] ?? report.reason);
      for (const track of report.timing_tracks) {
        const path = ({capture_segment_start, channel_index}) => capture_segment_start + "／" + channel_index;
        append(trackRows, [
          track.fleet_number, (track.nominal_center_frequency_hz / 1e9).toFixed(5),
          path(track.reference), path(track.second), track.matched_count, track.adjacent_change_count,
          track.corroborated_adjacent_change_count == null ? "—" : (track.corroborated_closure?.count ?? 0),
          coverage(track.receiver_timing_calibration) + " ｜ " + coverage(track.corroborated_receiver_timing_calibration),
          track.closure_median_ns.toFixed(3), track.closure_mad_ns.toFixed(3),
          track.closure_abs_p95_equivalent_m.toFixed(3),
          track.corroborated_closure?.abs_p95_equivalent_m.toFixed(3) ?? "—",
        ]);
        if (track.closure_change_profile) {
          for (const [label, stats] of [["候选", track.closure_change_profile.candidates], ["同发", track.closure_change_profile.corroborated]]) {
            if (!stats) continue;
            append(changeRows, [track.fleet_number + "／" + (track.nominal_center_frequency_hz / 1e9).toFixed(5),
              path(track.reference) + "、" + path(track.second), label,
              stats.assessed_interval_count, stats.intervals_exceeding_limit,
              stats.median_interval_slope_ns_s?.toFixed(3) ?? "—", stats.alert_count ?? "—"]);
          }
        }
      }
      tracks.hidden = report.timing_tracks.length === 0;
      closureChanges.hidden = changeRows.rows.length === 0;
      if (report.elevation_profile) {
        const labels = { below_horizon: "地平线下", "0_to_15": "0–15°", "15_to_30": "15–30°", "30_to_90": "30–90°" };
        const format = stats => stats ? stats.signed_median_ns.toFixed(3) + " ／ " + stats.abs_p95_ns.toFixed(3) : "—";
        for (const band of report.elevation_profile.bands) {
          append(elevationRows, [labels[band.band], band.candidate_closure?.count ?? 0, format(band.candidate_closure),
            band.corroborated_closure?.count ?? (evidence?.artifact_verified ? 0 : "—"), format(band.corroborated_closure)]);
        }
        const missing = report.elevation_profile.candidate_count_without_geometry;
        elevationMissing.hidden = missing === 0;
        elevationMissing.textContent = "缺少两站有效仰角 " + missing + " 对候选";
        elevation.hidden = false;
      }
      rows.textContent = report.pairs.map((p) => {
        const label = "fleet " + p.fleet_number + " · 帧 " + p.frame_counter + " · ";
        if (p.closure_ns == null) return label + (reasons[p.reason] ?? p.reason);
        const pilot = p.pilot_carrier_difference;
        const age = p.orbit_state_age;
        const ageText = age?.age_interval_s
          ? " · 轨道龄期 " + age.age_s.toFixed(3) + " s"
          : age?.reason ? " · " + (reasons[age.reason] ?? age.reason) : "";
        const geometry = p.orbit_geometry?.comparison, geometryReason = p.orbit_geometry?.reason;
        const orbitText = geometry ? " · 广播减独立轨道几何差 "
          + geometry.broadcast_minus_independent_geometry_difference_m.toFixed(3) + " m"
          : orbitComparison && geometryReason && p.corroborated_by_supplied_evidence === true
            ? " · " + (reasons[geometryReason] ?? geometryReason) : "";
        const timing = p.emission_timing;
        const timingText = timing?.physical_minus_message_ns == null
          ? emissionTiming?.scored_pairs > 0 && timing?.reason && p.corroborated_by_supplied_evidence === true
            ? " · " + (reasons[timing.reason] ?? timing.reason) : ""
          : " · PSS 发射减报文时标 " + timing.physical_minus_message_ns.toFixed(3) + " ns";
        const emissionChange = p.emission_timing_change;
        const changeAssessment = emissionChange?.interval_assessment;
        const changeAlert = { above_limit: "变化超限", within_limit: "变化在门限内",
          indeterminate: "时标界限内超限无法判定", unavailable_without_bounds: "缺少时标变化界限" }[changeAssessment?.alert];
        const emissionChangeText = changeAssessment
          ? " · PSS 相邻偏移变化 " + changeAssessment.offset_change_ns.toFixed(3) + " ns · 平均变化率 "
            + changeAssessment.mean_offset_rate_ns_s.toFixed(3) + " ns/s" + (changeAlert ? " · " + changeAlert : "")
          : emissionChange?.reason ? " · " + (reasons[emissionChange.reason] ?? emissionChange.reason) : "";
        const frequency = pilot
          ? " · 基带频差 " + pilot.second_minus_reference_hz_nominal.toFixed(3) +
            " Hz · 形式 σ 之和 " + pilot.formal_sigma_sum_hz.toFixed(3) + " Hz"
          : " · " + reasons[p.pilot_carrier_difference_reason];
        const summary = label + "第二站减参考站 " + p.observed_difference_ns.toFixed(3) +
          " ns · 闭合 " + p.closure_ns.toFixed(3) + " ns" + frequency +
          (p.corroborated_by_supplied_evidence === true ? " · 有同发证据"
            : p.common_emission_reason ? " · " + reasons[p.common_emission_reason] : "")
          + ageText + orbitText + timingText
          + emissionChangeText;
        const calibration = p.receiver_timing_calibration;
        const holdout = audit => audit?.holdout.maximum_absolute_residual_ns.toFixed(3) ?? "—";
        const path = station => holdout(station.pps) + "／" + holdout(station.rf);
        const timingLine = calibration ? " · PPS／回环留出最大残差（ns） 参考站 " + path(calibration.reference)
          + "，第二站 " + path(calibration.second) : "";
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
        if (!change) return summary + timingLine + rfLine + rateLine + " · " + reasons[p.timing_change_reason];
        const assessment = change.interval_assessment;
        const assessmentLine = !assessment ? "" : assessment.reason ? " · " + reasons[assessment.reason]
          : " · 区间平均斜率 " + assessment.mean_slope_ns_s.toFixed(3) + " ns/s"
            + (assessment.alert_threshold_exceeded ? " · 变化超限" : "");
        return summary + timingLine + rfLine + rateLine + " · 相比帧 " + change.previous_frame_counter + " 的闭合变化 " +
          change.reference_closure_change_ns.toFixed(3) + "／" +
          change.second_closure_change_ns.toFixed(3) + " ns（参考站／第二站）" +
          " · 双站差变化 " + change.differential_closure_change_ns.toFixed(3) + " ns" + assessmentLine;
      }).join("\n");
      details.hidden = report.pairs.length === 0;
      url = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], {type: "application/json"}));
      save.href = url;
      save.hidden = false;
    } catch (error) {
      status.textContent = "核对失败 · " + error.message;
    } finally {
      for (const input of [run, ...controls]) input.disabled = false;
    }
  };
}
