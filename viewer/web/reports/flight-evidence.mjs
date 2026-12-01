import {
  solveEarthEpoch,
  compareNavigationEllipsoid,
  heightAtLatch,
} from "./navigation.mjs";
import { h3SeedSource } from "./code5-h3.mjs";
import { phaseCentreDifference } from "./geoid.mjs";

// All joins to the aircraft are made by the Rust evaluator. A label or UTC
// match alone cannot attach a hardware count to an aircraft position.
const known = (v) => (v == null ? "不可用" : String(v));
export function portOverlapDetail(overlap) {
  if (overlap?.status !== "available")
    return overlap?.reason ?? "缺少逐路混合记录";
  const first = overlap.first_peak;
  return (
    "同一 ADC 样点最多 " +
    overlap.peak_sources +
    " 路 · 四路及以上共 " +
    overlap.samples_with_four_or_more +
    " 个样点" +
    (first
      ? " · 首段 [" +
        first.start_sample +
        ", " +
        first.end_sample_exclusive +
        ") · " +
        first.sources.join("、")
      : "")
  );
}
export function rangeFitSummary(fit) {
  const verdict =
    {
      not_supplied: "未提供验收限",
      not_testable: "无冗余伪距可供检验",
      passed: "通过验收限",
      exceeded: "超过验收限",
      invalid: "验收限无效",
    }[fit.limit_status] ??
    (fit.degrees_of_freedom === 0 ? "无冗余伪距可供检验" : "未记录验收状态");
  const limit = fit.range_fit_limit;
  return (
    fit.weighted_sum_squares.toFixed(3) +
    " / " +
    fit.degrees_of_freedom +
    " · " +
    verdict +
    (Number.isFinite(limit?.max_weighted_sum_squares)
      ? "（上限 " + limit.max_weighted_sum_squares + "）"
      : "")
  );
}

export function branchSummary(branches) {
  if (branches.positive_distance_count === null) return branches.reason;
  return (
    "正传播距离分支 " +
    branches.positive_distance_count +
    " 个 · " +
    (branches.within_height_count === null
      ? branches.reason
      : "独立高度界内 " + branches.within_height_count + " 个")
  );
}
const numberOf = (v) => (v == null ? "不可用" : v + " 颗");
export function loggedRangeSummary(row) {
  return (
    row.pseudorange_m.toFixed(3) + " m · 1σ " + row.sigma_m.toFixed(3) + " m"
  );
}
function lockCount(exact, bounds) {
  if (exact != null) return numberOf(exact);
  const lo = bounds?.minimum_count,
    hi = bounds?.maximum_count;
  if (lo != null && hi != null)
    return lo === hi ? numberOf(lo) : lo + "–" + hi + " 颗";
  if (lo != null) return "至少 " + numberOf(lo);
  if (hi != null) return "至多 " + numberOf(hi);
  return "不可用";
}
const metres = (v) =>
  v ? v.map((n) => n.toFixed(2)).join(" / ") + " m" : "不可用";
const horizontalUp = (horizontal, up) =>
  "水平 " + horizontal.toFixed(2) + " m · 向上 " + up.toFixed(2) + " m";

export function ellipsoidSummary(check) {
  if (check?.status !== "available")
    return "不可用 · " + (check?.reason ?? "缺少同刻天线参考位置");
  return (
    (check.inside_or_on ? "椭球内或边界" : "椭球外") +
    " · 归一化距离 " +
    check.normalized_distance.toFixed(3) +
    (check.radial_boundary_m == null
      ? " · " + check.reason
      : " · 沿参考方向的 1σ 半径 " + check.radial_boundary_m.toFixed(3) + " m")
  );
}

export function projectionSummary(projection, showColors = false) {
  if (!projection) return "不可用";
  return (
    (showColors ? "水平青环 " : "水平 ") +
    projection.horizontal_semiaxes_m.map((s) => s.toFixed(2)).join(" × ") +
    (showColors ? " m · 椭球高金线 ±" : " m · 椭球高 ±") +
    projection.ellipsoidal_height_sigma_m.toFixed(2) +
    " m"
  );
}

export function rangeResponseSummary(response) {
  if (!response) return "不可用";
  const h = response.ellipsoidal_height_m;
  return (
    "水平 " +
    response.horizontal_m.toFixed(2) +
    " m · 椭球高 " +
    (h > 0 ? "+" : "") +
    h.toFixed(2) +
    " m"
  );
}

function comparePhaseCentres(nav, pose, report) {
  const log = report.receiver_log;
  const result = {
    status: "unavailable",
    provenance: "unavailable",
    diagnostic:
      log?.diagnostic === true || report.pose_source_kind === "structural_fem",
    pose_source: report.flight_source ?? null,
    frame_source: null,
    delta_ecef_m: null,
    horizontal_m: null,
    up_m: null,
    separation_m: null,
    navigation_ellipsoid: null,
    h3_center_separation_m: null,
    h3_horizontal_m: null,
    h3_up_m: null,
    h3_comparison_reason: "需要可配对的导航解与飞行相位中心",
    missing_inputs: [],
  };
  const missing = (input, reason) => {
    result.missing_inputs.push(input);
    return { ...result, reason };
  };
  if (pose?.receiver_clock_join_status !== "matched")
    return missing(
      "matched_receiver_clock_tick_and_epoch",
      "缺少同一接收机、时钟及锁存时刻配对的相位中心记录",
    );
  if (nav?.status !== "available" || nav.rank !== 4 || !nav.position_ecef_m)
    return missing("unique_full_rank_fix", "本次锁存没有唯一的三维导航解");
  if (
    !log.antenna_phase_centre_id ||
    log.antenna_phase_centre_id !== report.antenna_phase_centre_id
  )
    return missing(
      "matching_antenna_phase_centre_id",
      "锁存日志与飞行记录缺少一致的天线相位中心标识",
    );
  if (!pose.antenna_position_ecef_m)
    return missing("antenna_position_ecef_m", "该飞行记录缺少天线相位中心位置");
  result.frame_source =
    nav.frame === "ITRF2000"
      ? "OCM EARTH/ITRF2000"
      : (log?.code5_itrf2000_source ?? null);
  if (!result.frame_source)
    return missing(
      "code5_itrf2000_source",
      "缺少 Code 5 星位与飞行记录同属 ITRF2000 的依据",
    );
  const difference = phaseCentreDifference(
    nav.position_ecef_m,
    pose.antenna_position_ecef_m,
  );
  if (!difference)
    return missing(
      "finite_phase_centre_positions",
      "相位中心坐标无法转换为当地地平坐标",
    );
  const seed = nav.search_reference;
  const h3 =
    seed?.source === "decoded_code5_h3_beam_center" &&
    seed.role === "numerical_initialization_only"
      ? phaseCentreDifference(seed.center_ecef_m, pose.antenna_position_ecef_m)
      : null;
  return {
    ...result,
    status: "available",
    provenance: "derived",
    ...difference,
    navigation_ellipsoid: compareNavigationEllipsoid(
      nav,
      pose.antenna_position_ecef_m,
    ),
    h3_center_separation_m: h3?.separation_m ?? null,
    h3_horizontal_m: h3?.horizontal_m ?? null,
    h3_up_m: h3?.up_m ?? null,
    h3_comparison_reason: h3 ? null : "本次解没有可核验的 H3 搜索起点",
    reason:
      "导航解减去同刻飞行记录的相位中心，水平与向上分量以记录位置的 WGS84 椭球法线为准。",
  };
}

function decodedBeamCenters(snapshot) {
  const centers = new Map();
  for (const channel of snapshot?.channels ?? []) {
    const state = channel.code5_state;
    if (state?.h3_reference?.status !== "available") continue;
    const ecef = state.ground_vector_ecef_m;
    const key = ecef.join(",");
    if (!centers.has(key)) centers.set(key, { ecef, fleets: new Set() });
    centers.get(key).fleets.add(channel.fleet_number);
  }
  const seed = snapshot?.localization?.search_reference?.center_ecef_m;
  return [...centers.values()].map(({ ecef, fleets }) => ({
    ecef,
    fleets: [...fleets],
    label:
      "H3 波束中心" +
      (centers.size > 1 ? " · fleet " + [...fleets].join("、") : "") +
      (seed && ecef.every((x, i) => x === seed[i]) ? " · 搜索起点" : ""),
  }));
}

// Only complete decodes of the two selected files reach this lookup. A
// content match can find bytes to inspect but cannot supply a receive tick.
const clockReasons = {
  diagnostic_iq_has_no_hardware_clock: "诊断 IQ 没有实机计数器",
  verified_lock_and_clock_session: "缺少同一接收机会话内的有效锁定",
  missing_adc_clock: "缺少 ADC 与硬件时钟的对应记录",
  documented_one_to_one_sample_clock: "缺少逐复样点一计数的时钟依据",
  missing_counter_bounds: "缺少硬件计数范围",
  missing_stream_bounds: "缺少原始流样点范围",
  inconsistent_counter_and_sample_bounds: "计数范围和样点范围不一致",
  missing_recorded_pss_tick: "缺少同步峰的硬件计数",
  missing_adc_channel_index: "缺少 ADC 通道",
  pss_outside_clock_interval_or_current_lock:
    "同步峰超出时钟标定或当前锁定范围",
  recording_or_metadata_digest_mismatch: "录波或元数据摘要不匹配",
  missing_iq_original_stream_index: "同通道报文缺少可核对的原始流样点号",
  no_matching_iq_event: "该 ADC 通道、原始流样点和报文没有同时匹配",
  ambiguous_iq_event: "同一地址找到多条匹配记录",
};
export function pssPoseReason(reason) {
  return (
    {
      unverified_pss_counter_address: "同步峰缺少有效硬件样点地址",
      no_corroborated_adc_event: "同步峰未与 IQ 样点配对",
      missing_flight_telemetry: "缺少飞行遥测",
      different_telemetry_receiver_or_clock:
        "飞行遥测与同步峰的接收机或时钟不一致",
      missing_telemetry_file_digest: "缺少飞行遥测文件摘要",
      missing_matching_pss_antenna_phase_centre_and_source:
        "缺少此同步峰所用天线相位中心的匹配标识或接线依据",
      no_telemetry_at_pss_tick: "该同步峰的硬件 tick 没有遥测样本",
      ambiguous_telemetry_at_pss_tick: "同一硬件 tick 对应多个遥测样本",
      invalid_telemetry_utc: "遥测 UTC 无效",
      invalid_telemetry_position_covariance: "该遥测的位置协方差无效",
      pss_utc_disagrees_with_telemetry: "同步峰 UTC 与飞行遥测不一致",
      pss_telemetry_conflicts_with_latch_time:
        "遥测与锁存的 UTC 顺序和计数不一致",
      missing_pss_antenna_position: "该同步峰的遥测缺少天线位置",
      missing_matching_latch_phase_centre: "锁存日志与飞行遥测缺少一致的相位中心标识",
      missing_latch_tick: "缺少锁存硬件 tick",
      no_telemetry_at_latch_tick: "锁存 tick 没有遥测样本",
      ambiguous_telemetry_at_latch_tick: "锁存 tick 对应多个遥测样本",
      latch_utc_disagrees_with_telemetry: "锁存 UTC 与该 tick 的遥测无法核对",
      missing_latch_antenna_position: "锁存时刻的遥测缺少天线位置",
      nonfinite_antenna_displacement: "两端位置差超出可表示范围",
      conflicting_pss_telemetry_bindings: "同一 IQ 样点的遥测关联不一致",
    }[reason] ?? reason
  );
}

export function latchDisplacementSummary(pose) {
  const d = pose.latch_displacement;
  return d
    ? d.distance_m.toFixed(3) + " m · 间隔 " + d.elapsed_ticks + " tick"
    : "不可用 · " + pssPoseReason(pose.latch_displacement_reason);
}

function recordingLookup(dataset) {
  if (!dataset) return null;
  if (dataset.end.diagnostic)
    return () => ({
      status: "diagnostic_recording",
      reason: dataset.end.code5_bursts
        ? "本窗来自模拟天线的独立 Code 5 播发；核对硬件采集需要实机录波。"
        : "模拟端口复用参考录波，无法用于核对硬件采集。",
      allocations: [],
    });
  const index = new Map();
  let recordIndex = 0;
  for (const w of dataset.windows) {
    for (const r of w.verified_code5_records) {
      if (r.allocation_sha256) {
        const key = r.allocation_sha256;
        if (!index.has(key)) index.set(key, []);
        index.get(key).push({
          record_index: recordIndex,
          channel_index: r.channel_index,
          pss_original_stream_sample:
            r.pss_sample?.original_stream_index == null
              ? null
              : String(r.pss_sample.original_stream_index),
          pss_storage_sample: String(
            BigInt(w.sample_start) + BigInt(Math.floor(r.pss_sample_offset)),
          ),
        });
      }
      recordIndex++;
    }
  }
  return (channels) => {
    const allocations = [];
    for (const c of channels) {
      const digest = c.code5_state?.allocation_sha256;
      if (!digest) continue;
      let row = allocations.find((a) => a.allocation_sha256 === digest);
      if (!row) {
        row = {
          allocation_sha256: digest,
          channel_ids: [],
          occurrences: index.get(digest) ?? [],
        };
        allocations.push(row);
      }
      row.channel_ids.push(c.channel_id);
    }
    return {
      status: "content_check",
      dataset_sha512: dataset.end.dataset_sha512,
      metadata_sha256: dataset.end.metadata_sha256,
      reason: "仅核对报文字节。录波采样与日志锁存的时钟关系未知。",
      allocations,
    };
  };
}

export function flightTimeline(report, dataset = null) {
  const lookup = recordingLookup(dataset);
  const empty = solveEarthEpoch(
    null,
    [],
    null,
    report.receiver_log?.diagnostic === true,
  );
  empty.missing_inputs.push("synchronized_corrected_pseudoranges");
  const epochs = report.epochs,
    locks = report.receiver_log?.snapshots ?? [];
  const orbits = report.printed_positions_ecef_m;
  const times = Object.keys(orbits);
  const byTick = new Map(
    locks.filter((s) => s.tick != null).map((s) => [String(s.tick), s]),
  );
  const paired = new Map(
    epochs
      .filter((e) => e.receiver_clock_join_status === "matched")
      .map((e) => [String(e.receiver_tick), e]),
  );
  const comparison = new Map(
    (report.pose_comparison?.epochs ?? []).map((e) => [e.model_utc, e]),
  );
  const groups = [
    [
      "pose",
      report.pose_source_kind === "structural_fem"
        ? "结构有限元历元"
        : "飞行遥测历元",
      epochs.length,
    ],
    [
      "lock",
      report.receiver_log?.diagnostic ? "诊断锁存快照" : "硬件锁存快照",
      locks.length,
    ],
    ["orbit", "OCM 原文历元", times.length],
  ].filter(([, , n]) => n);
  if (!groups.length) groups.push(["summary", "输入概况", 1]);
  function select(kind, index) {
    let pose = null,
      snapshot = null;
    if (kind === "pose") {
      pose = epochs[index];
      if (pose.receiver_clock_join_status === "matched")
        snapshot = byTick.get(String(pose.receiver_tick));
    } else if (kind === "lock") {
      snapshot = locks[index];
      if (snapshot.tick != null)
        pose = paired.get(String(snapshot.tick)) ?? null;
    }
    const utc =
      kind === "orbit"
        ? times[index]
        : (pose?.ocm_epoch_utc ?? snapshot?.utc ?? pose?.utc ?? null);
    const state = orbits[utc] ?? {},
      geometry = new Map(
        (pose?.satellites ?? []).map((s) => [s.object_name, s]),
      );
    const nav = snapshot?.localization;
    const overlap = snapshot?.lock_evidence?.four_fleet_overlap;
    const commonLocks = new Set(overlap?.fleet_numbers ?? []);
    const routing = snapshot?.lock_evidence?.antenna_ports_at_latch;
    const ports = Object.entries(routing?.ports ?? {});
    const check = dataset?.iq_clock_check;
    const clock =
      snapshot?.tick != null &&
      check &&
      check.receiver_log_sha256 &&
      check.receiver_log_sha256 ===
        report.input_files?.find((f) => f.role === "receiver_locks")?.sha256 &&
      check.dataset_sha512 === dataset.end.dataset_sha512 &&
      check.metadata_sha256 === dataset.end.metadata_sha256
        ? check.snapshots.find((s) => String(s.tick) === String(snapshot.tick))
        : null;
    const arrivals =
      clock?.channels.filter((c) => c.status === "available") ?? [];
    const telemetryDigests = new Set(
      report.input_files
        ?.filter(
          (f) =>
            ["telemetry", "flight", "reference_telemetry"].includes(f.role) &&
            f.sha256,
        )
        .map((f) => f.sha256),
    );
    const arrivalMarkers = new Map();
    for (const arrival of arrivals) {
      const poseAtPss = arrival.pss_telemetry;
      if (
        poseAtPss?.status !== "available" ||
        !telemetryDigests.has(poseAtPss.telemetry_sha256)
      )
        continue;
      const key = String(arrival.receiver_tick);
      let marker = arrivalMarkers.get(key);
      if (!marker) {
        marker = {
          tick: key,
          position: poseAtPss.sample.antenna_position_ecef_m,
          fleets: new Set(),
        };
        arrivalMarkers.set(key, marker);
      }
      marker.fleets.add(arrival.fleet_number);
    }
    const separation =
      (snapshot || pose) && report.pose_source_kind && report.receiver_log
        ? comparePhaseCentres(nav, pose, report)
        : null;
    const comparisonScore = snapshot && report.four_code5_comparison;
    const scored = comparisonScore?.status === "available";
    const beamCenters = decodedBeamCenters(snapshot);
    const rangeNames = new Set(nav?.used);
    const observations = snapshot?.ranging?.observations ?? [];
    const ocmRanges = new Set(
      observations
        .filter(
          (o) =>
            o.geometry_source !== "decoded_code5" && rangeNames.has(o.name),
        )
        .map((o) => o.name),
    );
    const positions = Object.entries(state).map(([name, ecef]) => ({
      name,
      ecef,
      geometry: geometry.get(name),
      residual_m:
        nav?.fit?.degrees_of_freedom > 0 && ocmRanges.has(name)
          ? nav.fit?.residuals.find((r) => r.name === name)?.residual_m
          : undefined,
      ...(nav && { used: ocmRanges.has(name) }),
    }));
    const code5Rows = observations.filter(
      (o) => o.geometry_source === "decoded_code5",
    );
    const usedStates = new Set(
      code5Rows
        .filter((o) => rangeNames.has(o.name))
        .map((o) => o.code5_allocation_sha256),
    );
    const channelsByPacket = new Map(),
      decodedFleets = new Set();
    for (const c of snapshot?.channels ?? []) {
      const hash = c.code5_state?.allocation_sha256;
      if (!hash || !c.code5_state.satellite_ecef_m) continue;
      if (!channelsByPacket.has(hash)) channelsByPacket.set(hash, []);
      channelsByPacket.get(hash).push(c);
    }
    for (const [hash, channels] of channelsByPacket) {
      const c = channels[0],
        state = c.code5_state;
      decodedFleets.add(c.fleet_number);
      const range = code5Rows.find((o) => o.code5_allocation_sha256 === hash);
      const rangeChannel =
        range &&
        channels.find((source) => source.channel_id === range.channel_id);
      const rangeEvent =
        range &&
        arrivals.find(
          (a) =>
            a.channel_id === range.channel_id &&
            a.allocation_sha256 === state.allocation_sha256 &&
            a.corrected_range_at_latch,
        );
      const offset =
        rangeEvent?.corrected_range_at_latch
          ?.offset_from_first_ranged_peak_ticks;
      const span = clock?.ranged_receive_span_ticks;
      let peakLabel = null;
      if (offset != null && span != null) {
        if (String(span) === "0") peakLabel = "测距同刻峰";
        else if (String(offset) === "0") peakLabel = "测距首峰";
        else if (String(offset) === String(span)) peakLabel = "测距末峰";
      }
      positions.push({
        name: "Code 5 · fleet " + c.fleet_number,
        ecef: state.satellite_ecef_m,
        broadcastState: true,
        commonLock: commonLocks.has(c.fleet_number),
        rangeEvidence: range && {
          observation: range,
          peakLabel,
          antennaRoutingSource: rangeChannel?.antenna_input?.source ?? null,
          response: nav?.uncertainty?.local_projection?.range_responses.find(
            (r) => r.name === range.name,
          ),
          event: rangeEvent ?? null,
          diagnostic:
            report.receiver_log.diagnostic || check?.diagnostic === true,
        },
        antennaPorts: ports
          .filter(
            ([port, bounds]) =>
              bounds.verified_fleet_numbers?.includes(c.fleet_number) &&
              channels.some(
                (source) =>
                  source.in_configured_band === true &&
                  source.antenna_input?.port_id === port,
              ),
          )
          .map(([port]) => port),
        pssTicks: [
          ...new Set(
            arrivals
              .filter((a) => a.allocation_sha256 === state.allocation_sha256)
              .map((a) => String(a.receiver_tick)),
          ),
        ],
        ...(nav?.search_reference?.allocation_sha256 ===
          state.allocation_sha256 && { searchSource: true }),
        used: usedStates.has(state.allocation_sha256),
        residual_m:
          range && nav?.fit?.degrees_of_freedom > 0
            ? nav.fit.residuals.find((r) => r.channel_id === range.channel_id)
                ?.residual_m
            : undefined,
      });
    }
    const content = snapshot && lookup ? lookup(snapshot.channels) : null;
    const modeled = report.pose_source_kind === "structural_fem",
      actor = pose?.antenna_position_ecef_m ?? null;
    const meta = report.receiver_log,
      cmp = pose ? comparison.get(pose.utc) : null;
    const info = [];
    if (snapshot) {
      const four = routing?.at_least_four_on_one_port;
      info.push([
        meta.diagnostic ? "诊断单端口带内四星" : "单端口带内四星",
        four === true ? "已证实" : four === false ? "未达到" : "证据不足",
      ]);
    }
    if (ports.length) {
      for (const [port, bounds] of ports) {
        info.push([
          (meta.diagnostic ? "诊断天线端口 " : "天线端口 ") +
            port +
            " · 带内同锁",
          lockCount(null, bounds) +
            (bounds.verified_fleet_numbers?.length
              ? " · fleet " + bounds.verified_fleet_numbers.join("、")
              : bounds.provenance === "unavailable"
                ? " · 缺少带内身份或完整通道清单"
                : ""),
        ]);
      }
    } else if (snapshot) {
      info.push([
        "各天线端口带内同锁",
        routing?.reason === "requires_consistent_documented_hardware_latch"
          ? "不可用 · 缺少可核对的共钟锁存记录"
          : "不可用 · 缺少锁存时各跟踪通道的天线接线记录",
      ]);
    }
    const fixInputs = snapshot?.ranging?.code5_fix_inputs_at_latch;
    if (fixInputs?.unattributed_fleet_numbers != null) {
      const sources = (fixInputs.ports ?? []).map(
        ({ port_id, fleet_numbers }) =>
          port_id +
          " " +
          numberOf(fleet_numbers.length) +
          "（fleet " +
          fleet_numbers.join("、") +
          "）",
      );
      if (fixInputs.unattributed_fleet_numbers.length)
        sources.push(
          "端口未核实（fleet " +
            fixInputs.unattributed_fleet_numbers.join("、") +
            "）",
        );
      info.push(["联合解采用的 Code 5 伪距 · 锁存端口", sources.join(" · ")]);
    }
    const unreferenced = snapshot?.ranging?.excluded?.filter((r) =>
      [
        "common_corrected_range_phase_centre_required",
        "corrected_range_phase_centre_must_match_receiver_reference",
      ].includes(r.reason),
    );
    if (unreferenced?.length) {
      info.push([
        "伪距参考点缺项",
        "以下通道缺少归算到同一相位中心的记录：" +
          unreferenced.map((r) => r.channel_id).join("、"),
      ]);
    }
    if (overlap) {
      info.push([
        meta?.diagnostic ? "诊断四星共同锁定" : "四星共同锁定",
        overlap.status === "available"
          ? "至少 " +
            overlap.elapsed_ticks +
            " tick · [" +
            overlap.start_tick +
            ", " +
            overlap.end_tick +
            "] · 青环 fleet " +
            overlap.fleet_numbers.join("、")
          : overlap.reason === "requires_four_distinct_verified_current_locks"
            ? "缺少四个不同卫星身份的连续锁定记录"
            : "缺少同一硬件时钟的有效锁存记录",
      ]);
    }
    if (clock) {
      info.push([
        "与 IQ 样点配对的 fleet",
        clock.matched_fleets.length
          ? clock.matched_fleets.join("、")
          : "无已核对的到达",
      ]);
      if (clock.receive_span_ticks != null)
        info.push([
          "首末到达间隔",
          clock.receive_span_ticks + " 个接收机 tick",
        ]);
      if (
        clock.matched_range_fleets?.length &&
        Object.hasOwn(clock, "ranged_receive_span_ticks")
      )
        info.push([
          "已配对伪距首末峰间隔",
          clock.ranged_receive_span_ticks == null
            ? "不可用 · 需要两颗不同卫星的伪距与原始样点配对"
            : clock.ranged_receive_span_ticks + " 个接收机 tick",
        ]);
      if (clock.matched_range_fleets)
        info.push([
          "日志伪距与原始 IQ 已配对",
          clock.matched_range_fleets.length
            ? "fleet " + clock.matched_range_fleets.join("、")
            : "本次输入无已配对伪距",
        ]);
      for (const c of clock.channels) {
        info.push([
          "通道 " + c.channel_id + " 同步峰",
          c.status === "available"
            ? "接收 tick " +
              c.receiver_tick +
              " · ADC " +
              (c.adc_channel_index + 1) +
              " · 原始流 " +
              c.original_stream_index
            : "未配对 · " + (clockReasons[c.reason] ?? c.reason),
        ]);
        if (c.pss_telemetry)
          info.push([
            "通道 " + c.channel_id + " 到达时遥测",
            c.pss_telemetry.status === "available"
              ? c.pss_telemetry.phase_centre_id +
                " · " +
                c.pss_telemetry.sample.utc
              : "不可用 · " + pssPoseReason(c.pss_telemetry.reason),
          ]);
        if (
          c.pss_telemetry?.status === "available" &&
          "latch_displacement" in c.pss_telemetry
        )
          info.push([
            "通道 " + c.channel_id + " 峰至锁存位移",
            latchDisplacementSummary(c.pss_telemetry),
          ]);
      }
      if (!clock.channels.length)
        info.push(["同步峰配对", "此锁存记录缺少逐包硬件计数"]);
    }
    if (separation) {
      if (separation.status === "available") {
        info.push(
          [
            "导航解减飞行相位中心",
            "三维 " +
              separation.separation_m.toFixed(2) +
              " m · " +
              horizontalUp(separation.horizontal_m, separation.up_m),
          ],
          ["坐标系依据", separation.frame_source],
        );
        if (nav?.search_reference)
          info.push([
            "H3 起点距同刻飞行相位中心",
            separation.h3_center_separation_m == null
              ? separation.h3_comparison_reason
              : separation.h3_center_separation_m.toFixed(2) +
                " m · " +
                horizontalUp(separation.h3_horizontal_m, separation.h3_up_m),
          ]);
      } else info.push(["同刻相位中心差", separation.reason]);
    }
    if (comparisonScore) {
      if (scored)
        info.push(
          [
            "H3 起点距模拟天线",
            comparisonScore.h3_center_separation_m.toFixed(2) + " m",
          ],
          [
            "四星定位三维误差",
            comparisonScore.navigation_error_m.toFixed(2) + " m",
          ],
          [
            "H3 起点减模拟天线",
            horizontalUp(
              comparisonScore.h3_horizontal_m,
              comparisonScore.h3_up_m,
            ),
          ],
          [
            "四星解减模拟天线",
            horizontalUp(
              comparisonScore.navigation_horizontal_m,
              comparisonScore.navigation_up_m,
            ),
          ],
        );
      else info.push(["模拟位置误差", comparisonScore.reason]);
    }
    const ellipsoidCheck =
      separation?.navigation_ellipsoid ?? comparisonScore?.navigation_ellipsoid;
    if (ellipsoidCheck)
      info.push(["参考天线相对导航 1σ 椭球", ellipsoidSummary(ellipsoidCheck)]);
    if (pose)
      info.push(
        ["轨迹来源", report.flight_source],
        ["天线相位中心 ECEF", metres(actor)],
        [
          "几何可见（已载入轨道）",
          numberOf(pose.geometrically_visible_loaded_count),
        ],
        [
          "天线与链路门限通过",
          numberOf(pose.nominal_link_eligible_loaded_count),
        ],
      );
    for (const [name, sat] of geometry) {
      if (!Number.isFinite(sat.elevation_deg)) continue;
      const az = Number.isFinite(sat.azimuth_deg)
        ? sat.azimuth_deg.toFixed(3) + "°"
        : (sat.azimuth_reason ?? "缺少当地真北方位");
      info.push([
        name + " · 同刻轨道几何",
        "当地仰角 " + sat.elevation_deg.toFixed(3) + "° · 真北方位 " + az,
      ]);
    }
    if (snapshot || pose) {
      const diagnostic = snapshot && meta.diagnostic;
      const count = diagnostic
        ? snapshot.diagnostic_lock_count
        : (snapshot?.actual_simultaneously_received_count ??
          pose?.actual_simultaneously_received_count);
      const band = diagnostic
        ? snapshot.diagnostic_in_band_count
        : (snapshot?.actual_in_band_simultaneously_received_count ??
          pose?.actual_in_band_simultaneously_received_count);
      info.push(
        [
          diagnostic ? "诊断同刻锁定" : "同刻锁定",
          lockCount(count, snapshot?.lock_evidence?.all),
        ],
        [
          diagnostic ? "诊断带内锁定" : "10.7–12.7 GHz 内锁定",
          lockCount(band, snapshot?.lock_evidence?.in_band),
        ],
      );
      if (snapshot?.lock_evidence) {
        const four = snapshot.lock_evidence.in_band.at_least_four;
        info.push([
          "整机带内四星接收条件",
          four === true ? "已证实" : four === false ? "未达到" : "证据不足",
        ]);
      }
      if (snapshot)
        info.push(
          ["锁定日志来源", meta.source],
          [
            "接收机 / 时钟",
            known(meta.receiver_id) + " / " + known(meta.clock_id),
          ],
          ["硬件 tick", known(snapshot.tick)],
        );
      if (snapshot?.rejected_utc != null)
        info.push([
          "锁存 UTC 未采用",
          (snapshot.utc_unavailable_reason ===
          "utc_reverses_hardware_tick_order"
            ? "UTC 与同一接收机计数的先后顺序矛盾"
            : "无效的 UTC 日期或秒标签") +
            " · 日志原文 " +
            snapshot.rejected_utc,
        ]);
      if (pose && !snapshot) info.push(["硬件配对", pose.reception_reason]);
      if (snapshot?.missing_inputs?.length)
        info.push(["锁定证据缺项", snapshot.missing_inputs.join(" · ")]);
      if (snapshot && band == null)
        info.push(["带内计数依据", snapshot.in_band_reason]);
    }
    for (const center of beamCenters)
      info.push([
        center.label,
        "fleet " + center.fleets.join("、") + " · " + metres(center.ecef),
      ]);
    if (decodedFleets.size)
      info.push(
        ["已解出 Code 5 星位", numberOf(decodedFleets.size)],
        ["Code 5 星位参与测距", numberOf(usedStates.size)],
      );
    if (nav) {
      if (nav.search_reference)
        info.push(["H3 起点来源", h3SeedSource(nav.search_reference)]);
      if (!decodedFleets.size || ocmRanges.size)
        info.push(["参与测距", numberOf(nav.used.length)]);
      if (nav.four_range_branches)
        info.push(["四星分支", branchSummary(nav.four_range_branches)]);
      const bound = heightAtLatch(snapshot);
      if (bound) {
        const datum =
          bound.datum === "EGM2008_orthometric"
            ? "EGM2008 正高"
            : bound.datum === "WGS84_ellipsoid"
              ? "椭球高"
              : "高度（基准未识别）";
        if (bound.relative_height) {
          const ref = snapshot.height_reference_check?.reference;
          const interval = (v) =>
            v?.length === 2 ? v.join(" 至 ") + " m" : "不可用";
          info.push(
            ["高度参考点", known(bound.relative_height.reference_id)],
            ["参考点高程", interval(ref?.bounds_m)],
            ["参考高程来源", known(ref?.source)],
            [
              "天线相对参考点的高度差",
              interval(bound.relative_height.bounds_m),
            ],
          );
          if (bound.reason) info.push(["高度归算不可用", bound.reason]);
        }
        info.push(
          [
            (nav.diagnostic ? "诊断" : "独立") + datum + "约束",
            bound.bounds_m ? bound.bounds_m.join(" 至 ") + " m" : "缺少高度界",
          ],
          ["高度界来源", known(bound.source)],
        );
      }
      info.push(
        ["导航相位中心 ECEF", metres(nav.position_ecef_m)],
        [
          "接收机钟差（距离）",
          nav.clock_bias_m == null
            ? "不可用"
            : nav.clock_bias_m.toFixed(3) + " m",
        ],
        [
          "导航位置 1σ 主半轴",
          nav.uncertainty.axes.length ? metres(nav.uncertainty.axes) : "不可用",
        ],
        [
          "定位点处伪距 1σ 投影",
          projectionSummary(nav.uncertainty.local_projection),
        ],
      );
    }
    if (nav?.fit) {
      info.push(["加权残差平方和 / 自由度", rangeFitSummary(nav.fit)]);
      if (nav.fit.range_fit_limit)
        info.push(["验收限来源", known(nav.fit.range_fit_limit.source)]);
      for (const row of nav.fit.residuals)
        info.push([
          (row.name ?? row.channel_id) + " 伪距拟合残差",
          row.residual_m.toFixed(3) + " m",
        ]);
    }
    if (kind === "orbit" || kind === "summary")
      info.push(
        ["轨道对象", report.loaded_objects.join(", ") || "未提供"],
        ["共同原文历元数", known(report.orbit_coverage.common_epochs)],
      );
    if (cmp)
      info.push([
        "有限元与遥测相位中心距离",
        cmp.phase_centre_separation_m == null
          ? "不可用"
          : cmp.phase_centre_separation_m.toFixed(3) + " m",
      ]);
    const linked = pose?.receiver_clock_join_status === "matched" && snapshot;
    const poseLabel = (modeled ? "结构有限元" : "飞控遥测") + " · 天线相位中心";
    const navLabel =
      (nav?.diagnostic ? "诊断伪距" : "共钟伪距") +
      " · 机载天线导航解" +
      (scored
        ? " · 误差 " + comparisonScore.navigation_error_m.toFixed(2) + " m"
        : "");
    const showPose = kind === "pose" && actor;
    const title =
      kind === "orbit"
        ? "OCM 原文星位"
        : kind === "summary"
          ? "输入概况"
          : kind === "lock"
            ? meta?.diagnostic
              ? "诊断接收机锁存快照"
              : "接收机锁存快照"
            : modeled
              ? "结构有限元姿态"
              : "飞控遥测姿态";
    const bandBounds = snapshot?.lock_evidence?.in_band;
    const lockHeadline =
      bandBounds?.provenance === "derived"
        ? title +
          " · " +
          (meta.diagnostic && kind !== "lock" ? "诊断" : "") +
          "带内锁定 " +
          lockCount(null, bandBounds)
        : title;
    const headline =
      snapshot?.rejected_utc != null
        ? lockHeadline + " · 锁存 UTC 不可用"
        : lockHeadline;
    return {
      info,
      utc,
      headline,
      reason:
        (linked ? "接收机、时钟与硬件 tick 配对。" : "") +
        (nav
          ? "导航伪距观测秩 " +
            (nav.rank ?? "—") +
            "/4 · " +
            nav.reason +
            (nav.fit
              ? " · 加权残差平方和 / 自由度 " + rangeFitSummary(nav.fit)
              : "")
          : "导航伪距观测秩 0/4，当前记录没有同刻校正伪距。"),
      details: {
        pose,
        hardware_snapshot: snapshot,
        ...(separation && { phase_centre_comparison: separation }),
        ...(comparisonScore && { four_code5_comparison: comparisonScore }),
        ...(content && {
          iq_content_check: arrivals.length
            ? {
                ...content,
                reason:
                  "标有接收 tick 的报文已与指定 ADC 通道和原始流样点配对。其余匹配仅核对报文字节。",
              }
            : content,
        }),
        ...(clock && {
          iq_clock_check: {
            ...clock,
            diagnostic: check.diagnostic,
            source: report.receiver_log?.adc_clock?.source,
            dataset_sha512: check.dataset_sha512,
            metadata_sha256: check.metadata_sha256,
            field_provenance: check.field_provenance,
          },
        }),
        comparison: cmp,
        ...(kind === "orbit" && { printed_positions_ecef_m: state }),
        ...(kind === "summary" && {
          coverage: report.orbit_coverage,
          geometry_reason: report.geometry_reason,
        }),
        localization: nav ?? empty,
        field_provenance: report.field_provenance,
        lock_provenance: meta?.field_provenance,
      },
      scene: {
        ellipsoidCheck,
        arrivalMarkers: [...arrivalMarkers.values()].map(
          ({ tick, position, fleets }) => ({
            ecef: position,
            label:
              (check.diagnostic ? "诊断遥测天线" : "遥测天线") +
              " · tick " +
              tick +
              " · fleet " +
              [...fleets].join("、"),
          }),
        ),
        ...(channelsByPacket.size && {
          code5Geometry: true,
          hasOcm: Object.keys(state).length > 0,
        }),
        beamCenters,
        headline,
        pose,
        actor,
        positions,
        actorLabel: poseLabel,
        hardwareRanging: !!nav,
        ...(nav?.position_ecef_m &&
          !showPose && {
            solution: nav,
            heightConstraint: heightAtLatch(snapshot),
            actor: nav.position_ecef_m,
            actorLabel: navLabel,
          }),
        ...(separation?.status === "available" && {
          referenceActor: showPose ? nav.position_ecef_m : actor,
          referenceLabel: showPose ? navLabel : poseLabel,
          referenceSolution: showPose ? nav : null,
          referencePose: showPose ? null : pose,
          separationMetres: separation.separation_m,
          ...(separation.h3_center_separation_m != null && {
            searchCenter: nav.search_reference.center_ecef_m,
            searchSeparationMetres: separation.h3_center_separation_m,
          }),
        }),
        ...(scored &&
          separation?.status !== "available" &&
          !showPose && {
            referenceActor: comparisonScore.simulated_phase_centre_ecef_m,
            referenceLabel: "模拟天线相位中心",
            referenceShortLabel: "模拟天线",
            searchCenter: nav.search_reference.center_ecef_m,
            searchSeparationMetres: comparisonScore.h3_center_separation_m,
            separationMetres: comparisonScore.navigation_error_m,
          }),
      },
    };
  }
  return { groups, select };
}

// Columns of the inverse of the declared passive unit-quaternion rotation.
// Body and antenna axes can have arbitrary documented physical conventions.
export function poseAxes(q) {
  if (!q) return null;
  const [w, x, y, z] = q;
  const n = w * w + x * x + y * y + z * z,
    k = 2 / n;
  return [
    [1 - k * (y * y + z * z), k * (x * y - w * z), k * (x * z + w * y)],
    [k * (x * y + w * z), 1 - k * (x * x + z * z), k * (y * z - w * x)],
    [k * (x * z - w * y), k * (y * z + w * x), 1 - k * (x * x + y * y)],
  ];
}
export function scenePose(record, frame) {
  if (!record.actor) return null;
  const poseBasis = (record.solution ? record.referencePose : record.pose)
    ?.position_ellipsoid_basis_ecef_m;
  function positionAxes(poseBasis) {
    return poseBasis?.length === 3 &&
      poseBasis.every((row) => row?.length === 3 && row.every(Number.isFinite))
      ? [0, 1, 2].map((i) => frame.vectorToENU(poseBasis.map((row) => row[i])))
      : null;
  }
  const poseCovariance = positionAxes(poseBasis);
  function navigationCovariance(solution) {
    const u = solution?.uncertainty;
    if (u?.axes?.length !== 3 || u.principal_directions_ecef?.length !== 3)
      return null;
    return u.principal_directions_ecef.map((v, i) =>
      frame.vectorToENU(v.map((n) => n * u.axes[i])),
    );
  }
  const reference = record.referenceActor
    ? {
        reference: frame(record.referenceActor),
        referenceLabel: record.referenceLabel,
        referenceOffset: frame.vectorToENU(
          record.referenceActor.map((x, i) => x - record.actor[i]),
        ),
        separationMetres: record.separationMetres,
        referenceShortLabel: record.referenceShortLabel ?? "飞行记录",
        searchSeparationMetres: record.searchSeparationMetres,
        searchOffset:
          record.searchCenter &&
          frame.vectorToENU(
            record.searchCenter.map((x, i) => x - record.actor[i]),
          ),
        referenceCovariance: record.solution
          ? poseCovariance
          : navigationCovariance(record.referenceSolution),
        referenceProjection:
          record.referenceSolution?.uncertainty?.local_projection,
        ellipsoidCheck: record.ellipsoidCheck,
      }
    : {};
  if (record.solution) {
    return {
      position: frame(record.actor),
      name: record.actorLabel,
      ...reference,
      primaryNavigation: true,
      navigationProjection: record.solution.uncertainty.local_projection,
      covariance: navigationCovariance(record.solution),
    };
  }
  const pose = record.pose,
    body = poseAxes(pose.body_from_ecef_wxyz),
    mount = poseAxes(pose.antenna_from_body_wxyz);
  const antenna =
    body &&
    mount?.map((row) =>
      [0, 1, 2].map((i) => row.reduce((sum, v, j) => sum + v * body[j][i], 0)),
    );
  return {
    position: frame(record.actor),
    name: record.actorLabel,
    ...reference,
    body: body?.map(frame.vectorToENU),
    antenna: antenna?.map(frame.vectorToENU),
    latchOffsets: record.latchDisplacements?.map((d) => ({
      offset: frame.vectorToENU(d.delta_ecef_m),
      tick: d.latch_tick,
      covariance: positionAxes(d.latch_position_ellipsoid_basis_ecef_m),
    })),
    covariance: poseCovariance,
  };
}
