// Native and browser paths share metadata validation, resampling, codeword
// checks and hashes in Rust. JS only transports the selected input bytes.
import {
  solveEarthEpoch,
  solveLoggedEarthEpoch,
  heightAtLatch,
} from "./navigation.mjs";
import { iqH3Packets, latchH3Packets } from "./code5-h3.mjs";
import { loadGeoidGrid } from "./geoid.mjs";
import { movingPss, movingTimingDescription } from "./light-time.mjs";
import {
  fixedScheduleSummary,
  replaySequentialDwells,
} from "./sequential-reception.mjs";

const textDecoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
function eventFromJson(text) {
  return JSON.parse(text, (_key, v, context) => {
    if (
      typeof v === "number" &&
      Number.isInteger(v) &&
      !Number.isSafeInteger(v)
    ) {
      if (!context?.source) throw Error("浏览器无法无损读取接收机的 64 位计数");
      return /^-?\d+$/.test(context.source) ? context.source : v;
    }
    return v;
  });
}

async function nativeRecording({
  module,
  metadataFilename,
  metadataBytes,
  filename,
  size,
  read,
  onProgress,
  onTracking,
  fixedDwells = false,
  compareTracking = false,
}) {
  if (!Number.isSafeInteger(size) || size <= 0)
    throw Error("IQ 数据文件长度无效");
  let api,
    offset = 0,
    error,
    end,
    gatePackets,
    tracked;
  const windows = [];
  const imports = {
    receiver: {
      read_iq(ptr, capacity) {
        const count = Math.min(capacity, size - offset);
        if (!count) return 0;
        const bytes = read(offset, count);
        if (!(bytes instanceof Uint8Array) || bytes.byteLength !== count)
          return -1;
        new Uint8Array(api.memory.buffer, ptr, count).set(bytes);
        offset += count;
        return count;
      },
      output_line(ptr, count) {
        const event = eventFromJson(
          textDecoder.decode(new Uint8Array(api.memory.buffer, ptr, count)),
        );
        switch (event.event) {
          case "window":
            windows.push(event);
            onProgress?.(offset, size, windows.length);
            break;
          case "dataset_end":
            end = event;
            break;
          case "code5_gate":
            gatePackets = event.packets;
            break;
          case "code5_tracking":
            tracked = event;
            break;
          case "error":
            error = event.reason;
            break;
          default:
            throw Error("接收机返回未知的流事件");
        }
      },
    },
  };
  api = (await WebAssembly.instantiate(module, imports)).exports;
  const request = new TextEncoder().encode(
    JSON.stringify({
      metadata_filename: metadataFilename,
      dataset_filename: filename,
      size,
      metadata: textDecoder.decode(metadataBytes),
    }),
  );
  const ptr = api.reserve_request(request.length);
  new Uint8Array(api.memory.buffer, ptr, request.length).set(request);
  const blindStarted = compareTracking ? performance.now() : null;
  const status = fixedDwells ? api.receive_fixed_dwells() : api.receive_file();
  const blindMs = compareTracking ? performance.now() - blindStarted : null;
  if (
    status ||
    error ||
    end?.schema !== "leopnt-stream250/v1" ||
    (end.receiver_policy === "fixed_single_adc_dwells") !== fixedDwells ||
    offset !== size ||
    !Number.isSafeInteger(end.channel_count) ||
    end.channel_count <= 0 ||
    end.sample_count !== size / (end.channel_count * 4) ||
    end.window_count !== windows.length
  )
    throw Error(error || "IQ 数据流或最终校验不完整");
  const ranging = end.ranging;
  if (!ranging || !Array.isArray(ranging.observations))
    throw Error("缺少接收机的测距观测状态");
  const h3Packets =
    end.code5_bursts && end.reference_hash_status === "verified"
      ? iqH3Packets(
          windows.flatMap((w) => w.verified_code5_records),
          end.code5_bursts,
        )
      : [];
  const navigation = solveEarthEpoch(
    ranging.epoch_utc,
    ranging.observations,
    null,
    end.diagnostic === true,
    null,
    h3Packets,
  );
  if (end.simulation_port) {
    navigation.reason =
      "共享录波的报文身份无法对应模拟发射机，缺少逐星独立伪距";
  }
  if (end.code5_bursts) {
    navigation.epoch_model = end.code5_bursts.model;
    if (navigation.position_ecef_m)
      navigation.reason =
        end.code5_bursts.model === movingPss
          ? movingTimingDescription(
              end.code5_bursts.snapshot_ticks_equivalent,
            ) + " · 联合解算发射历元位置与接收机钟差"
          : end.code5_bursts.propagation_model === "wgs84_rotating_earth"
            ? "按各星几何光行时校正地球自转，联合解算窗内固定相位中心与接收机钟差"
            : "冻结本窗几何，按各星 PSS 到达时间联合解算三维位置与接收机钟差";
  }
  navigation.missing_inputs = [
    ...new Set([...navigation.missing_inputs, ...ranging.missing_inputs]),
  ];
  const result = {
    filename,
    end,
    windows,
    navigation,
    ...(end.code5_bursts && { h3_search_packets: h3Packets }),
  };
  if (compareTracking) {
    if (fixedDwells || end.channel_count !== 1 || end.diagnostic) {
      result.tracking_comparison = {status: "unavailable",
        reason: "帧跟踪对照需要连续扫描模式下的单通道实录"};
    } else {
      const runTracking = (mode, expectedMode) => {
        onTracking?.(mode);
        offset = 0;
        tracked = null;
        error = null;
        const start = performance.now();
        const trackStatus = api.track_code5_file(mode);
        const trackMs = performance.now() - start;
        if (trackStatus || !tracked || offset !== size ||
          tracked.schema !== "leopnt-ku-tracking/v1" ||
          tracked.pilot_mode !== expectedMode ||
          tracked.sample_count !== end.sample_count ||
          tracked.dataset_sha512 !== end.dataset_sha512 ||
          tracked.metadata_sha256 !== end.metadata_sha256) {
          return {status: "unavailable", reason: error || "帧跟踪处理结果与盲搜的输入摘要不一致"};
        }
        return compareTrackedPackets(result, tracked, blindMs, trackMs);
      };
      result.tracking_comparison = runTracking(0, "refit_each_frame");
      if (result.tracking_comparison.status === "available") {
        result.tracking_comparison.reuse = runTracking(1, "reuse_or_refit");
        result.tracking_comparison.independent = runTracking(2, "independent_fleet_locks");
      }
    }
  }
  if (end.code5_bursts && ranging.observations.length > 4) {
    // Reuse the same observations, weights, clock and H3 rule to show what
    // four satellites alone constrain. This check is downstream of the fix.
    const ordered = [...ranging.observations].sort(
      (a, b) => a.fleet_number - b.fleet_number,
    );
    const solveFour = (four) => ({
      ...solveEarthEpoch(ranging.epoch_utc, four, null, true),
      epoch_model: end.code5_bursts.model,
    });
    const check = solveFour(ordered.slice(0, 4));
    if (ordered.length === 5) {
      // The displayed group already omits the last fleet. Omitting each of
      // the others tests all remaining four-star geometries in this window.
      check.other_four_satellite_subsets = ordered
        .slice(0, 4)
        .map((omitted) => solveFour(ordered.filter((o) => o !== omitted)));
    }
    result.four_satellite_check = check;
  }
  const blindDecode = (bytes) => {
    gatePackets = null;
    const ptr = api.reserve_request(bytes.length);
    new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
    if (api.receive_code5_gate() || !Array.isArray(gatePackets))
      throw Error(error || "驻留区间重解失败");
    return gatePackets;
  };
  return { result, blindDecode };
}

function compareTrackedPackets(blind, tracked, blindMs, trackMs) {
  const key = (segment, fleet, counter, gps, allocation) =>
    [segment, fleet, counter, gps, allocation].join("|");
  const index = new Map();
  let blindCount = 0;
  for (const w of blind.windows) {
    const segment = w.capture_segment_sample_start ?? blind.windows[0].sample_start;
    for (const packet of w.verified_code5_records) {
      const id = key(segment, packet.fleet_number, packet.counter,
        packet.decoded_gps_ns, packet.allocation_sha256);
      const pss = Number(BigInt(w.sample_start) - BigInt(segment)) + packet.pss_sample_offset;
      index.set(id, index.has(id) ? null : pss);
      blindCount++;
    }
  }
  const candidates = new Map();
  let trackedCount = 0;
  for (const segment of tracked.segments) {
    for (const packet of segment.tracking.packets) {
      const id = key(segment.sample_start, packet.fleet_number, packet.counter,
        packet.gps_ns, packet.allocation_sha256);
      candidates.set(id, candidates.has(id) ? null : packet);
      trackedCount++;
    }
  }
  const pairs = [];
  const nsPerSample = 1e9 / tracked.sample_rate_hz;
  let maxAbsNs = null;
  for (const [id, candidate] of candidates) {
    const pss = index.get(id);
    if (candidate == null || pss == null) continue;
    const differenceNs = (candidate.pss_sample_offset - pss) * nsPerSample;
    maxAbsNs = Math.max(maxAbsNs ?? 0, Math.abs(differenceNs));
    pairs.push({id, blind_pss_sample_offset: pss, tracked_pss_sample_offset: candidate.pss_sample_offset,
      tracked_minus_blind_ns: differenceNs});
  }
  return {status: "available", blind_count: blindCount, tracked_count: trackedCount,
    unmatched_blind: blindCount - pairs.length, unmatched_tracked: trackedCount - pairs.length,
    max_abs_difference_ns: maxAbsNs, blind_decode_ms: blindMs, tracked_decode_ms: trackMs,
    timing_scope: "Worker wall time including file reads and decoding, excluding WASM compilation and dwell comparison.",
    pairs, tracked};
}

export async function decodeRecording(job) {
  const { result, blindDecode } = await nativeRecording(job);
  if (job.fixedDwells) {
    result.sequential_reception = {
      status: "available",
      diagnostic: true,
      provenance: "derived",
      model: "fixed_single_adc_dwells",
      dataset_sha512: result.end.dataset_sha512,
      dwells: null,
      distinct_decoded_fleets: null,
      localization: null,
      reason:
        "按预定驻留顺序读取单路 ADC。星位、H3 和到达样点均来自当前段内独立校验的报文。",
      fixed_schedule: fixedScheduleSummary(result),
    };
    return result;
  }
  // Live selection needs the current blind acquisition before scheduling the
  // next window. Importing the saved IQ still runs the dwell comparisons.
  if (job.compareDwells === false) return result;
  const replay = await replaySequentialDwells(
    result.windows,
    result.end,
    job.read,
    blindDecode,
  );
  result.sequential_reception = replay;
  if (replay.status === "available") {
    const { result: fixed } = await nativeRecording({
      ...job,
      fixedDwells: true,
      onProgress: undefined,
    });
    if (
      fixed.end.dataset_sha512 !== result.end.dataset_sha512 ||
      fixed.end.metadata_sha256 !== result.end.metadata_sha256
    )
      throw Error("固定驻留采样源与整窗摘要不一致");
    replay.fixed_schedule = fixedScheduleSummary(fixed, result.windows);
    if (result.end.code5_bursts) result.fixed_acquisition = fixed;
  }
  return result;
}

// Bind a simulated single-ADC packet across independent reads of the files.
// The containing ADC interval and the rounded ranging tick can differ by one.
export function burstPacketKey(end, record) {
  if (
    end?.diagnostic !== true ||
    !end.code5_bursts ||
    end.reference_hash_status !== "verified" ||
    end.channel_count !== 1 ||
    !/^[a-f0-9]{128}$/.test(end.dataset_sha512 ?? "") ||
    !/^[a-f0-9]{64}$/.test(end.metadata_sha256 ?? "") ||
    record?.channel_index !== 0 ||
    !Number.isInteger(record.fleet_number) ||
    record.fleet_number < 0 ||
    record.fleet_number > 32767 ||
    !/^[a-f0-9]{64}$/.test(record.allocation_sha256 ?? "") ||
    !Number.isSafeInteger(record.window_sample_start) ||
    record.window_sample_start < 0 ||
    !Number.isFinite(record.pss_sample_offset) ||
    record.pss_sample_offset < 0
  )
    return null;
  const sample =
    record.window_sample_start + Math.floor(record.pss_sample_offset);
  const nearest =
    record.window_sample_start + Math.round(record.pss_sample_offset);
  if (
    !Number.isSafeInteger(end.sample_count) ||
    sample >= end.sample_count ||
    record.pss_sample?.storage_index !== sample
  )
    return null;
  return JSON.stringify([
    end.dataset_sha512,
    end.metadata_sha256,
    end.receiver_policy ?? "whole_window",
    record.fleet_number,
    record.allocation_sha256,
    sample,
    nearest,
  ]);
}

export function uniqueBurstPacketIndex(records, key) {
  if (!key) return -1;
  const matches = (item) => item.packetKey === key;
  const i = records.findIndex(matches);
  return i === records.findLastIndex(matches) ? i : -1;
}

// Read only the selected part of the verified File. Absolute file sample
// indices may exceed JS's safe integer range even for a short recording.
export async function readRecordingExcerpt(file, dataset, window, record) {
  const local = Math.floor(record.pss_sample_offset);
  if (
    record.pss_sample &&
    BigInt(record.pss_sample.storage_index) !==
      BigInt(window.sample_start) + BigInt(local)
  )
    throw Error("同步峰所在文件样点与本窗口不一致");
  return readExcerpt(file, dataset, window, local, record.channel_index);
}
export function readPortTail(file, dataset) {
  if (!dataset.end.simulation_port) throw Error("缺少模拟端口时标");
  const window = dataset.windows.at(-1);
  return readExcerpt(
    file,
    dataset,
    window,
    Math.max(0, window.sample_count - 128),
    0,
  );
}
async function readExcerpt(file, dataset, window, local, lane) {
  const channels = dataset.end.channel_count,
    stride = 4 * channels;
  if (
    !Number.isSafeInteger(channels) ||
    channels <= 0 ||
    !Number.isSafeInteger(local) ||
    local < 0 ||
    local >= window.sample_count ||
    !Number.isSafeInteger(lane) ||
    lane < 0 ||
    lane >= channels
  )
    throw Error("原始波形缺少有效采样区间或通道序号");
  const samples = Math.min(128, window.sample_count - local);
  const sample = BigInt(window.sample_start) + BigInt(local);
  const relative = sample - BigInt(dataset.windows[0].sample_start);
  const start = Number(relative) * stride,
    end = start + samples * stride;
  if (
    !Number.isSafeInteger(start) ||
    start < 0 ||
    !Number.isSafeInteger(end) ||
    end > file.size
  )
    throw Error("原始波形超出录波边界");
  const bytes = new Uint8Array(await file.slice(start, end).arrayBuffer());
  if (bytes.length !== end - start) throw Error("原始波形读取不完整");
  const view = new DataView(bytes.buffer);
  const iq = Array.from({ length: 2 * samples }, (_, i) =>
    view.getInt16(Math.floor(i / 2) * stride + 4 * lane + (i % 2) * 2, true),
  );
  return {
    trace: { sample: sample.toString(), iq },
    frame:
      channels > 1
        ? {
            storage_sample_start: sample.toString(),
            samples,
            bytes,
            lanes: Array.from({ length: channels }, (_, i) => ({
              name: "ADC " + (i + 1),
            })),
          }
        : null,
  };
}

// The native matcher receives only independently decoded addresses and the
// evaluated receiver log. Large counters keep their exact decimal representation.
export async function checkRecordingClock(module, report, dataset) {
  const log = report?.receiver_log;
  if (
    !log ||
    (!log.adc_clock &&
      !log.snapshots.some((s) => s.channels.some((c) => c.pss_iq_address)))
  )
    return null;
  const request = {
    log_digest: report.input_files.find((f) => f.role === "receiver_locks")
      ?.sha256,
    log: {
      receiver_id: log.receiver_id,
      clock_id: log.clock_id,
      diagnostic: log.diagnostic,
      adc_clock: log.adc_clock,
      snapshots: log.snapshots.map((s) => ({
        tick: s.tick,
        utc: s.utc,
        ranging: s.ranging && { observations: s.ranging.observations },
        channels: s.channels
          .filter((c) => c.pss_iq_address)
          .map((c) => ({
            channel_id: c.channel_id,
            fleet_number: c.fleet_number,
            code5_state: {
              allocation_sha256: c.code5_state?.allocation_sha256,
              gps_ns: c.code5_state?.gps_ns,
            },
            pss_iq_address: c.pss_iq_address,
          })),
      })),
    },
    dataset: {
      diagnostic: dataset.end.diagnostic,
      dataset_sha512: dataset.end.dataset_sha512,
      metadata_sha256: dataset.end.metadata_sha256,
    },
    records: dataset.windows.flatMap((w) =>
      w.verified_code5_records.map(
        ({ channel_index, fleet_number, allocation_sha256, pss_sample }) => ({
          channel_index,
          fleet_number,
          allocation_sha256,
          pss_sample,
        }),
      ),
    ),
  };
  let api, check, error;
  api = (
    await WebAssembly.instantiate(module, {
      receiver: {
        read_iq() {
          throw Error("核对时钟仅使用已解码记录");
        },
        output_line(ptr, count) {
          const e = eventFromJson(
            textDecoder.decode(new Uint8Array(api.memory.buffer, ptr, count)),
          );
          if (e.event === "iq_clock_check") check = e.check;
          else error = e.reason || "接收机返回未知时钟核对事件";
        },
      },
    })
  ).exports;
  const raw = new TextEncoder().encode(JSON.stringify(request));
  const ptr = api.reserve_request(raw.length);
  new Uint8Array(api.memory.buffer, ptr, raw.length).set(raw);
  if (api.check_adc_clock() || error || !check)
    throw Error(error || "时钟核对结果缺失");
  return check;
}

// Keep the independent PPS log byte-exact for hashing and schema validation.
async function timingRequest(module, fields, payloads, operation, resultEvent, resultKey) {
  const request = new TextEncoder().encode(JSON.stringify(fields));
  let api, timing, error;
  api = (await WebAssembly.instantiate(module, {
    receiver: {
      read_iq() {
        throw Error("时标核对使用已经验证的报文记录");
      },
      output_line(ptr, count) {
        const event = eventFromJson(textDecoder.decode(
          new Uint8Array(api.memory.buffer, ptr, count),
        ));
        if (event.event === resultEvent) timing = event[resultKey];
        else error = event.reason || "接收机返回未知时标核对事件";
      },
    },
  })).exports;
  const size = payloads.reduce((n, bytes) => n + 1 + bytes.byteLength, request.length);
  const ptr = api.reserve_request(size);
  const input = new Uint8Array(api.memory.buffer, ptr, size);
  input.set(request);
  let offset = request.length;
  for (const bytes of payloads) {
    input[offset++] = 0;
    input.set(new Uint8Array(bytes), offset);
    offset += bytes.byteLength;
  }
  if (api[operation]() || error || !timing)
    throw Error(error || "录波时标核对结果缺失");
  return timing;
}

async function inspectTiming(module, dataset, payloads, operation, resultEvent, resultKey) {
  const end = dataset.end;
  const windows = dataset.windows.map((w) => ({
    capture_segment_sample_start: w.capture_segment_sample_start,
    metadata_at_segment_start_global_index: w.metadata_at_segment_start_global_index,
    metadata_center_frequency_hz: w.metadata_center_frequency_hz,
    sample_start: w.sample_start,
    sample_count: w.sample_count,
    verified_code5_records: w.verified_code5_records.map(({
      allocation_sha256, channel_index, pss_sample, pss_sample_offset,
      decoded_gps_ns, satellite_position_ecef_m, satellite_velocity_ecef_m_s, fleet_number, counter, pilot_carrier,
    }) => ({
      allocation_sha256, channel_index, pss_sample, pss_sample_offset,
      decoded_gps_ns, satellite_position_ecef_m, fleet_number, counter,
      pilot_carrier, satellite_velocity_ecef_m_s,
    })),
  }));
  return timingRequest(module, { end, windows, pps: dataset.adc_pps_timing }, payloads,
    operation, resultEvent, resultKey);
}

export function inspectStationPair(module, first, second, marginNs, compareRate,
  emissionFiles = [], closureChangeSettings = null, orbitAgeEvidence = null) {
  let orbitAgeText = null;
  if (orbitAgeEvidence) {
    try {
      orbitAgeText = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(orbitAgeEvidence);
    } catch {
      orbitAgeText = "";
    }
  }
  return timingRequest(module, { additional_margin_ns: marginNs, assume_common_emission_rate: compareRate,
    closure_change_settings: closureChangeSettings, orbit_state_age_manifest: orbitAgeText },
    [first, second, ...emissionFiles],
    "inspect_station_pair", "ku_station_pair", "report");
}

export function inspectAdcPps(module, dataset, logBytes) {
  return inspectTiming(module, dataset, [logBytes], "inspect_adc_pps", "adc_pps_timing", "timing");
}

export function inspectKuSite(module, dataset, siteBytes) {
  return inspectTiming(module, dataset, [siteBytes], "inspect_ku_site", "ku_fixed_site", "report");
}

export function inspectKuRover(module, dataset, referenceBytes, roverBytes, emissionArtifact) {
  const payloads = [referenceBytes, roverBytes];
  if (emissionArtifact != null) payloads.push(emissionArtifact);
  return inspectTiming(module, dataset, payloads, "inspect_ku_rover", "ku_rover", "report");
}

export async function assessFlightFiles(module, files, gateUtc = null) {
  let api, report, reason;
  const encoder = new TextEncoder();
  api = (
    await WebAssembly.instantiate(module, {
      receiver: {
        read_iq() {
          throw Error("飞行日志不应读取 IQ");
        },
        output_line(ptr, count) {
          const event = eventFromJson(
            textDecoder.decode(new Uint8Array(api.memory.buffer, ptr, count)),
          );
          if (event.event === "error") reason = event.reason;
          else if (event.event === "flight_evidence") report = event.report;
          else throw Error("飞行输入返回未知事件");
        },
      },
    })
  ).exports;
  for (const file of files) {
    const name = encoder.encode(file.name),
      bytes = new Uint8Array(await file.arrayBuffer());
    const len = name.length + 1 + bytes.length,
      ptr = api.reserve_request(len);
    const target = new Uint8Array(api.memory.buffer, ptr, len);
    target.set(name);
    target[name.length] = 0;
    target.set(bytes, name.length + 1);
    if (api.add_flight_file() || reason)
      throw Error(reason || "无法读取飞行输入");
  }
  const utc = encoder.encode(gateUtc ?? "");
  const utcPtr = api.reserve_request(utc.length);
  new Uint8Array(api.memory.buffer, utcPtr, utc.length).set(utc);
  if (
    api.finish_flight_files() ||
    reason ||
    report?.schema !== "leopnt-flight-report/v1"
  )
    throw Error(reason || "飞行证据不完整");
  const snapshots = report.receiver_log?.snapshots ?? [];
  let grid;
  const gridForHeight = () => (grid ??= loadGeoidGrid());
  for (const snapshot of snapshots) {
    snapshot.h3_search_packets = latchH3Packets(report.receiver_log, snapshot);
    const ranging = snapshot.ranging;
    if (!ranging) continue;
    const sol = await solveLoggedEarthEpoch(
      ranging.epoch_utc,
      ranging.observations,
      report.receiver_log.diagnostic,
      heightAtLatch(snapshot),
      gridForHeight,
      snapshot.h3_search_packets,
      snapshot.range_fit_limit,
    );
    sol.missing_inputs = [
      ...new Set([
        ...sol.missing_inputs,
        ...(!sol.position_ecef_m ? ranging.excluded.map((c) => c.reason) : []),
      ]),
    ];
    snapshot.localization = sol;
    ranging.code5_fix_inputs_at_latch = code5FixInputs(
      sol,
      ranging.observations,
    );
  }
  if (snapshots.some((s) => s.localization)) {
    report.field_provenance.hardware_range_navigation = {
      decoded: [
        "channels.fleet_number",
        "channels.code5_state.satellite_ecef_m",
        "channels.code5_state.ground_vector_ecef_m",
        "h3_search_packets[].fleet_number",
        "ranging.code5_fix_inputs_at_latch.ports[].fleet_numbers[]",
        "ranging.code5_fix_inputs_at_latch.unattributed_fleet_numbers[]",
        "h3_search_packets[].center_ecef_m",
      ],
      measured: [
        "hardware_tick",
        "documented_range_sigma_m",
        "calibrated_rf_bounds_hz",
      ],
      derived: [
        "position_ecef_m",
        "clock_bias_m",
        "rank",
        "condition_number",
        "observable_condition_number",
        "uncertainty.axes",
        "uncertainty.covariance_ecef_m2",
        "uncertainty.principal_directions_ecef",
        "uncertainty.local_projection.horizontal_semiaxes_m",
        "uncertainty.local_projection.ellipsoidal_height_sigma_m",
        "uncertainty.local_projection.basis_vectors_ecef_m",
        "uncertainty.local_projection.range_responses[].horizontal_m",
        "uncertainty.local_projection.range_responses[].ellipsoidal_height_m",
        "uncertainty.local_projection.range_responses[].displacement_ecef_m",
        "uncertainty.observable_modes_ecef",
        "fit.degrees_of_freedom",
        "fit.weighted_sum_squares",
        "fit.residuals[].residual_m",
        "four_range_branches.positive_distance_count",
        "four_range_branches.within_height_count",
        "h3_search_packets[].allocation_sha256",
        "h3_search_packets[].state_gps_ns",
        "search_reference.supplied_pseudorange",
        "phase_centre_comparison.h3_center_separation_m",
        "phase_centre_comparison.h3_horizontal_m",
        "phase_centre_comparison.h3_up_m",
      ],
      fitted_nuisance: [],
      unavailable: ["independently_verified_airborne_navigation_accuracy"],
    };
    report.localization =
      snapshots.length === 1
        ? snapshots[0].localization
        : {
            ...report.localization,
            rank: null,
            position_ecef_m: null,
            reason:
              "各硬件锁存时刻分别解算，参见 receiver_log.snapshots[].localization。",
            missing_inputs: ["select_a_single_hardware_latch"],
          };
  }
  return report;
}

// Attribute the ranges that actually entered this fix. Another channel may
// hold the same broadcast on a different port without supplying its range.
function code5FixInputs(solution, observations) {
  const used = new Set(solution.used);
  const ranges = observations.filter(
    (row) => row.geometry_source === "decoded_code5" && used.has(row.name),
  );
  if (solution.status !== "available" || !ranges.length)
    return {
      status: "unavailable",
      provenance: "unavailable",
      ports: null,
      unattributed_fleet_numbers: null,
      reason:
        solution.status !== "available"
          ? "no_unique_navigation_fix"
          : "no_decoded_code5_range_used",
    };
  const byPort = new Map(),
    unattributed = [];
  for (const row of ranges) {
    if (!row.antenna_port_id) {
      unattributed.push(row.fleet_number);
      continue;
    }
    if (!byPort.has(row.antenna_port_id)) byPort.set(row.antenna_port_id, []);
    byPort.get(row.antenna_port_id).push(row.fleet_number);
  }
  const sortFleets = (fleets) => fleets.sort((a, b) => a - b);
  return {
    status: byPort.size ? "available" : "unavailable",
    provenance: byPort.size ? "derived" : "unavailable",
    ports: byPort.size
      ? Array.from(byPort, ([port_id, fleets]) => ({
          port_id,
          fleet_numbers: sortFleets(fleets),
        }))
      : null,
    unattributed_fleet_numbers: sortFleets(unattributed),
    reason: unattributed.length
      ? "missing_range_channel_routing_at_latch"
      : null,
  };
}
