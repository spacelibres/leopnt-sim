import {
  vacuumPath,
  phaseCentreAt,
  mountAtDelay,
  commonPss,
  movingPss,
} from "./light-time.mjs";
import { fixedDwellSamples } from "./sequential-reception.mjs";
import {
  tangentFrame,
  solveEarthEpoch,
  compareNavigationEllipsoid,
} from "./navigation.mjs";
import {
  prepareBroadcast,
  receiveBroadcastFrame,
  inspectAntennaPort,
} from "./broadcast.mjs";
import { sample } from "./flight-model.mjs";
import { flightHorizon } from "./geoid.mjs";
import { mountTrajectory, apertureAtEpoch } from "./antenna-fem.mjs";
import {
  nominalReception,
  poseReception,
  arrivalPoseReception,
} from "./pose-reception.mjs";

import { iqH3Packets, h3GroundMarkers } from "./code5-h3.mjs";
import {
  canonicalUtc,
  sameUtc,
  taiNanoseconds,
  flightSeconds,
  sampleTick,
} from "./ocm-clock.mjs";
const isVector = (v) =>
  Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
const isFleetId = (id) => Number.isInteger(id) && id >= 0 && id <= 32767;

export function flightPacketId(record) {
  const sample =
    record.window_sample_start + Math.floor(record.pss_sample_offset);
  return record.allocation_sha256 + "@" + sample;
}

function firstPortPeak(capture, utc) {
  const overlap = capture?.simulationCheck?.port_overlap;
  if (
    overlap?.status !== "available" ||
    !sameUtc(overlap.epoch_utc, utc) ||
    !/^[a-f0-9]{128}$/.test(capture.dataset_sha512 ?? "") ||
    !/^[a-f0-9]{64}$/.test(capture.metadata_sha256 ?? "") ||
    overlap.dataset_sha512 !== capture.dataset_sha512 ||
    overlap.metadata_sha256 !== capture.metadata_sha256
  )
    return null;
  return overlap.first_peak ?? null;
}

// Post-decode association in a diagnostic flight. Orbit names and transmitter
// records are intentionally unavailable to the IQ receiver and the joint solve.
export function orbitPacketEvidence(satellite, epoch) {
  const missing = (reason) => ({ packets: [], reason });
  if (!epoch?.code5Mode || !sameUtc(satellite?.utc, epoch.utc))
    return missing("缺少该轨道快照的模拟单天线接收窗");
  if (epoch.modelEmitters && !epoch.modelEmitters.has(satellite.name))
    return missing("此星只有轨道，本算例未配置其播发报文");
  if (epoch.enabledEmitters && !epoch.enabledEmitters.has(satellite.name))
    return missing("本次飞行已关闭该模拟播发源");
  const capture = epoch.capture;
  if (capture?.pending) return missing("该窗 IQ 正在解码");
  const log = capture?.simulationCheck?.broadcast_orbits;
  if (
    log?.status !== "available" ||
    !sameUtc(capture?.epoch_utc, epoch.utc) ||
    !sameUtc(log.epoch_utc, epoch.utc) ||
    !/^[a-f0-9]{128}$/.test(capture.dataset_sha512 ?? "") ||
    !/^[a-f0-9]{64}$/.test(capture.metadata_sha256 ?? "") ||
    log.dataset_sha512 !== capture.dataset_sha512 ||
    log.metadata_sha256 !== capture.metadata_sha256 ||
    !Array.isArray(log.records) ||
    !Array.isArray(capture.decodedPackets)
  )
    return missing("缺少与该窗 IQ、元数据摘要及历元一致的模拟播发记录");
  const sources = log.records.filter(
    (s) =>
      s?.object === satellite.name &&
      s.message_id === satellite.source?.message_id &&
      s.message_id?.startsWith(satellite.name + "_") &&
      /^[a-f0-9]{64}$/.test(s.ocm_sha256) &&
      s.ocm_sha256 === satellite.source.sha256 &&
      isVector(s.ocm_position_ecef_m) &&
      isVector(satellite.position) &&
      s.ocm_position_ecef_m.every((x, i) => x === satellite.position[i]),
  );
  if (!sources.length) return missing("该 OCM 版本没有可配对的模拟播发记录");
  const packets = [];
  for (const p of capture.decodedPackets) {
    const digest = p.code5_allocation_sha256;
    if (
      !isFleetId(p.fleet_number) ||
      !Number.isSafeInteger(p.pss_receive_tick) ||
      p.pss_receive_tick < 0 ||
      !/^[a-f0-9]{64}$/.test(digest) ||
      !sources.some((s) => s.allocation_sha256 === digest) ||
      log.records.filter((s) => s?.allocation_sha256 === digest).length !== 1 ||
      !isVector(p.satellite_ecef_m) ||
      !satellite.position.every(
        (x, i) =>
          Math.abs(x - p.satellite_ecef_m[i]) <= Math.abs(x) * Number.EPSILON,
      )
    )
      continue;
    const matchesPeak = (o) =>
      o.fleet_number === p.fleet_number &&
      o.code5_allocation_sha256 === digest &&
      o.pss_receive_tick === p.pss_receive_tick &&
      sameUtc(o.utc, epoch.utc) &&
      isVector(o.satellite_ecef_m) &&
      o.satellite_ecef_m.every((x, i) => x === p.satellite_ecef_m[i]);
    const rows = (capture.observations ?? []).filter(
      (o) =>
        matchesPeak(o) &&
        Number.isFinite(o.pseudorange_m) &&
        o.pseudorange_m > 0 &&
        Number.isFinite(o.sigma_m) &&
        o.sigma_m > 0,
    );
    const range = rows.length === 1 ? rows[0] : null;
    const used =
      !!range &&
      epoch.solution?.status === "available" &&
      epoch.solution.rank === 4 &&
      epoch.solution.used?.includes(range.name) === true &&
      epoch.observations?.filter(
        (o) =>
          matchesPeak(o) &&
          o.name === range.name &&
          o.pseudorange_m === range.pseudorange_m &&
          o.sigma_m === range.sigma_m,
      ).length === 1;
    const receipt = sources.find(s => s.allocation_sha256 === digest)?.source_recording;
    packets.push({ packet: p, range, used, ...(receipt && {sourceRecording: receipt}) });
  }
  const peak = firstPortPeak(capture, epoch.utc);
  const rejected = log.parity_rejections_at_scheduled_ticks?.filter(r =>
    r.object === satellite.name && sources.some(s =>
      s.allocation_sha256 === r.transmitter_allocation_sha256)) ?? [];
  return {
    packets,
    parityRejection: !packets.length && rejected.length === 1 ? rejected[0] : null,
    firstPeak: peak?.sources.includes(satellite.name) ? peak : null,
    reason: packets.length
      ? null
      : "本窗没有与此 OCM 和唯一播发码字同时匹配的已解码报文",
  };
}

// A completed virtual ADC capture. Keep each range bound to the packet that
// provided the fleet and state. Transmitter tuning and trajectory are private.
export function code5FlightEvidence(
  capture,
  utc,
  fixedDwells = capture?.end?.receiver_policy === "fixed_single_adc_dwells",
) {
  if (
    !fixedDwells &&
    capture?.end?.receiver_policy === "fixed_single_adc_dwells"
  )
    throw Error("固定驻留采集不能用作整窗采集");
  if (
    fixedDwells &&
    capture?.end?.receiver_policy !== "fixed_single_adc_dwells"
  ) {
    const fixed = capture?.fixed_acquisition;
    if (
      !fixed ||
      fixed.end?.receiver_policy !== "fixed_single_adc_dwells" ||
      fixed.end.dataset_sha512 !== capture?.end?.dataset_sha512 ||
      fixed.end.metadata_sha256 !== capture?.end?.metadata_sha256
    )
      throw Error("缺少与本录波一致的独立固定驻留采集");
    capture = fixed;
  }
  const end = capture?.end;
  const epochKey = canonicalUtc(utc);
  if (
    !end?.diagnostic ||
    end.reference_hash_status !== "verified" ||
    !/^[a-f0-9]{128}$/.test(end.dataset_sha512 ?? "") ||
    !/^[a-f0-9]{64}$/.test(end.metadata_sha256 ?? "") ||
    end.channel_count !== 1 ||
    end.sample_rate_hz !== 250000000 ||
    !Number.isSafeInteger(end.sample_count) ||
    end.sample_count <= 0 ||
    end.code5_bursts?.end_tick_exclusive !== end.sample_count ||
    !commonPss(end.code5_bursts?.model) ||
    !epochKey ||
    canonicalUtc(end.code5_bursts.utc) !== epochKey ||
    canonicalUtc(end.ranging?.epoch_utc) !== epochKey ||
    !Array.isArray(end.ranging.observations)
  )
    throw Error("单天线 IQ 缺少本历元通过校验的录波和时标");
  if (fixedDwells) {
    if (
      end.dwell_samples !== fixedDwellSamples ||
      !Array.isArray(capture.windows) ||
      end.window_count !== capture.windows.length ||
      capture.windows.length !== Math.ceil(end.sample_count / fixedDwellSamples)
    )
      throw Error("固定驻留时间表与采样窗不符");
    for (const [i, w] of capture.windows.entries()) {
      const start = i * fixedDwellSamples,
        count = Math.min(fixedDwellSamples, end.sample_count - start);
      const packets = w.verified_code5_records;
      if (
        w.sample_start !== start ||
        w.sample_count !== count ||
        !/^[a-f0-9]{64}$/.test(w.window_sha256 ?? "") ||
        !Array.isArray(packets) ||
        packets.length > 1 ||
        !(packets.length
          ? w.dwell_status === "verified"
          : ["no_verified_packet", "tied_first_arrivals"].includes(
              w.dwell_status,
            ))
      )
        throw Error("固定驻留边界或校验状态与实读采样段不符");
      for (const r of packets) {
        if (
          r.window_sample_start !== start ||
          !Number.isFinite(r.pss_sample_offset) ||
          r.pss_sample_offset < 0 ||
          Math.round(r.pss_sample_offset) >= count ||
          r.pss_sample?.storage_index !==
            start + Math.floor(r.pss_sample_offset) ||
          !/^[a-f0-9]{64}$/.test(r.allocation_sha256 ?? "")
        )
          throw Error("固定驻留报文无法与实读采样段配对");
      }
    }
  }
  const eventIds = new Set();
  const records = capture.windows.flatMap((w) => {
    for (const r of w.verified_code5_records) {
      const sample = w.sample_start + Math.floor(r.pss_sample_offset);
      const id = flightPacketId(r);
      if (
        r.channel_index !== 0 ||
        r.window_sample_start !== w.sample_start ||
        !Number.isSafeInteger(sample) ||
        !Number.isFinite(r.pss_sample_offset) ||
        r.pss_sample_offset < 0 ||
        r.pss_sample_offset >= w.sample_count ||
        sample < 0 ||
        sample >= end.sample_count ||
        (r.pss_sample && r.pss_sample.storage_index !== sample) ||
        !/^[a-f0-9]{64}$/.test(r.allocation_sha256 ?? "") ||
        eventIds.has(id)
      )
        throw Error("单天线报文无法与唯一的录波样点配对");
      eventIds.add(id);
    }
    return w.verified_code5_records;
  });
  const fleets = [...new Set(records.map((r) => r.fleet_number))].sort(
    (a, b) => a - b,
  );
  if (
    !Array.isArray(end.decoded_fleet_numbers) ||
    end.decoded_fleet_numbers.length !== fleets.length ||
    fleets.some((f, i) => !isFleetId(f) || f !== end.decoded_fleet_numbers[i])
  )
    throw Error("解码星数与单天线已校验报文不一致");
  const delaySigma = end.code5_bursts.delay_sigma_m;
  const expectedSigma =
    Number.isFinite(delaySigma) && delaySigma > 0
      ? Math.hypot(delaySigma, 299792458 / end.sample_rate_hz / Math.sqrt(12))
      : null;
  const rangingFleets = new Set();
  for (const o of end.ranging.observations) {
    const packets = records.filter(
      (r) =>
        r.allocation_sha256 === o.code5_allocation_sha256 &&
        r.window_sample_start + Math.round(r.pss_sample_offset) ===
          o.pss_receive_tick,
    );
    const r = packets[0];
    if (
      packets.length !== 1 ||
      !/^[a-f0-9]{64}$/.test(o.code5_allocation_sha256 ?? "") ||
      rangingFleets.has(o.fleet_number) ||
      r.channel_index !== 0 ||
      canonicalUtc(o.utc) !== epochKey ||
      o.geometry_source !== "decoded_code5" ||
      (o.propagation_model ?? null) !==
        (end.code5_bursts.propagation_model ?? null) ||
      o.snapshot_ticks_equivalent !==
        end.code5_bursts.snapshot_ticks_equivalent ||
      (end.code5_bursts.model === movingPss &&
        typeof o.snapshot_ticks_equivalent !== "boolean") ||
      o.fleet_number !== r.fleet_number ||
      o.name !== "fleet " + r.fleet_number ||
      r.decoded_gps_ns == null ||
      o.state_gps_ns !== String(r.decoded_gps_ns) ||
      canonicalUtc(r.message_utc) !== epochKey ||
      o.clock_id !== end.code5_bursts.clock_id ||
      o.latch_tick !== end.code5_bursts.end_tick_exclusive - 1 ||
      !Number.isSafeInteger(o.pss_receive_tick) ||
      o.pss_receive_tick <= 0 ||
      o.pss_receive_tick >= end.sample_count ||
      o.pseudorange_m !==
        o.pss_receive_tick * (299792458 / end.sample_rate_hz) ||
      !isVector(r.satellite_position_ecef_m) ||
      !r.satellite_position_ecef_m.every(
        (v, i) => v === o.satellite_ecef_m?.[i],
      )
    )
      throw Error("伪距与同一 ADC 解出的 Code 5 报文或同步峰不一致");
    if (
      expectedSigma === null ||
      !Number.isFinite(o.sigma_m) ||
      Math.abs(o.sigma_m - expectedSigma) > 4 * Number.EPSILON * expectedSigma
    )
      throw Error("伪距不确定度与声明的时延及样点量化模型不符");
    rangingFleets.add(o.fleet_number);
    if (
      o.h3_search_center_ecef_m != null &&
      (r.h3_reference?.status !== "available" ||
        !isVector(o.h3_search_center_ecef_m) ||
        !isVector(r.ground_vector_ecef_m) ||
        !r.ground_vector_ecef_m.every(
          (v, i) => v === o.h3_search_center_ecef_m[i],
        ))
    )
      throw Error("H3 搜索起点与同一 Code 5 报文的地面向量不一致");
  }
  // Older exported reports did not include the span. The verified range rows
  // already carry every peak on the same virtual clock.
  const ticks = end.ranging.observations.map((o) => o.pss_receive_tick);
  const span =
    ticks.length >= 2 ? Math.max(...ticks) - Math.min(...ticks) : null;
  if (
    Object.hasOwn(end.ranging, "receive_span_ticks") &&
    end.ranging.receive_span_ticks !== span
  )
    throw Error("报文到达跨度与该接收方式实读的测距同步峰不一致");
  const decodedPackets = records.map((r) => ({
    traceId: flightPacketId(r),
    fleet_number: r.fleet_number,
    code5_allocation_sha256: r.allocation_sha256,
    ...(r.interference_cancellation && { interference_cancellation: r.interference_cancellation }),
    pss_receive_tick: r.window_sample_start + Math.round(r.pss_sample_offset),
    satellite_ecef_m:
      canonicalUtc(r.message_utc) === epochKey &&
      isVector(r.satellite_position_ecef_m)
        ? r.satellite_position_ecef_m
        : null,
  }));
  return {
    observations: end.ranging.observations,
    fleets,
    h3Packets: iqH3Packets(records, end.code5_bursts),
    reception_policy: fixedDwells ? "fixed_single_adc_dwells" : "whole_window",
    decodedPackets,
    decodedStates: decodedPackets
      .map((p) => p.satellite_ecef_m)
      .filter(isVector),
    missingDelaySigma: expectedSigma === null,
    dataset_sha512: end.dataset_sha512,
    metadata_sha256: end.metadata_sha256,
    epoch_utc: utc,
    acquisition_duration_s: end.sample_count / end.sample_rate_hz,
    receive_span_ms: span == null ? null : (1000 * span) / end.sample_rate_hz,
    epoch_model: end.code5_bursts.model,
    propagation_model: end.code5_bursts.propagation_model ?? null,
    snapshot_ticks_equivalent:
      end.code5_bursts.snapshot_ticks_equivalent ?? null,
    envelope_model: end.code5_bursts.envelope_model ?? null,
  };
}

// Trace the simulated flexible phase centre between measured ADC peaks.
// The virtual clock bias is used only to align the mechanical replay.
function arrivalDisplacements(capture, trajectory, frame, t, duration, biasM) {
  const result = new Map();
  const rows = capture?.observations;
  if (
    !commonPss(capture?.epoch_model) ||
    !capture.dataset_sha512 ||
    !rows?.length
  )
    return result;
  const first = Math.min(...rows.map((r) => r.pss_receive_tick));
  const positionAt = (elapsed) => {
    const time = t + elapsed;
    return trajectory && Number.isFinite(time) && time >= 0 && time <= duration
      ? trajectory(time).position
      : null;
  };
  const atTick = (tick) =>
    Number.isFinite(biasM)
      ? positionAt(tick / 250000000 - biasM / 299792458)
      : null;
  const antennaECEF = phaseCentreAt(trajectory, frame, t, duration);
  const start = atTick(first);
  const timing = capture.simulationCheck?.pss_timing_check;
  const sameClock =
    timing?.status === "available" &&
    Array.isArray(timing.observations) &&
    timing.dataset_sha512 === capture.dataset_sha512 &&
    /^[a-f0-9]{64}$/.test(capture.metadata_sha256 ?? "") &&
    timing.metadata_sha256 === capture.metadata_sha256 &&
    sameUtc(timing.utc, capture.epoch_utc);
  for (const r of rows) {
    const p = atTick(r.pss_receive_tick);
    // A second geometric model of this decoded emission. Its trajectory and
    // ranges stay downstream of the receiver and its navigation update.
    const path = vacuumPath(r.satellite_ecef_m, antennaECEF);
    const measured =
      sameClock &&
      timing.observations.find(
        (o) =>
          o.allocation_sha256 === r.code5_allocation_sha256 &&
          o.receive_tick === r.pss_receive_tick,
      );
    const corrected = Number.isFinite(measured?.clock_corrected_pss_m)
      ? measured.clock_corrected_pss_m
      : null;
    result.set(r.code5_allocation_sha256, {
      vacuum_path: path,
      clock_corrected_pss_m: corrected,
      motion_tick_delta: measured?.motion_tick_delta ?? null,
      pss_minus_moving_path_m:
        corrected !== null && path.range_m !== null
          ? corrected - path.range_m
          : null,
      timing_reason:
        corrected === null
          ? "缺少与当前录波及同步峰配对的虚拟时钟对照"
          : path.reason,
      elapsed_s: (r.pss_receive_tick - first) / 250000000,
      displacement_enu_m:
        isVector(start) && isVector(p) ? p.map((x, i) => x - start[i]) : null,
      missing_reason:
        isVector(start) && isVector(p)
          ? null
          : "缺少虚拟接收钟差或相应飞行时刻的机载天线状态",
    });
  }
  return result;
}

export function flightPoseEnvelope(epoch, frame, model, boundDeg, disabled) {
  return epoch.code5Mode
    ? arrivalPoseReception(
        epoch.receptionSources,
        epoch.aperture,
        frame,
        model,
        boundDeg,
        disabled,
      )
    : poseReception(
        epoch.receptionSources,
        epoch.truth,
        epoch.mount,
        model,
        boundDeg,
        disabled,
        false,
        frame,
      );
}

// Score only the already-solved epoch against the phase centre that generated
// these bytes. The OCM archive and the displayed aircraft alone are insufficient.
function flightReferenceDistances(capture, solution, receiverECEF, utc) {
  const reference = capture?.simulationCheck?.phase_centre_reference;
  const seed = solution.search_reference;
  if (
    !reference ||
    !sameUtc(reference.epoch_utc, utc) ||
    reference.dataset_sha512 !== capture.dataset_sha512 ||
    reference.metadata_sha256 !== capture.metadata_sha256 ||
    !/^[a-f0-9]{128}$/.test(reference.dataset_sha512 ?? "") ||
    !/^[a-f0-9]{64}$/.test(reference.metadata_sha256 ?? "") ||
    !isVector(reference.ecef_m) ||
    !isVector(receiverECEF) ||
    !reference.ecef_m.every((v, i) => v === receiverECEF[i])
  )
    return null;
  const distance = (p) =>
    Math.hypot(...p.map((v, i) => v - reference.ecef_m[i]));
  return {
    navigation_ellipsoid: compareNavigationEllipsoid(
      solution,
      reference.ecef_m,
    ),
    h3_m:
      seed?.source === "decoded_code5_h3_beam_center" &&
      isVector(seed.center_ecef_m)
        ? distance(seed.center_ecef_m)
        : null,
    navigation_m:
      solution.status === "available" &&
      solution.rank === 4 &&
      isVector(solution.position_ecef_m)
        ? distance(solution.position_ecef_m)
        : null,
  };
}

// Counts cover archived airborne reception windows through the playhead.
// Unobserved time between windows carries no weight in the RMS.
export function airborneReceptionSummary(epochs, throughTime) {
  if (!Number.isFinite(throughTime) || !Array.isArray(epochs)) return null;
  let verified = 0,
    decodedInventories = 0,
    decodedFour = 0,
    four = 0,
    fixes = 0,
    paired = 0,
    ellipsoidChecks = 0,
    insideEllipsoid = 0,
    unavailable = 0;
  let h3Norm = 0,
    fixNorm = 0;
  for (const e of epochs) {
    if (
      !e.code5Mode ||
      !(e.truth?.position?.[2] > 0) ||
      !Number.isFinite(e.availableAt) ||
      e.availableAt > throughTime ||
      e.capture?.pending
    )
      continue;
    const c = e.capture;
    if (
      !sameUtc(c?.epoch_utc, e.utc) ||
      !Array.isArray(c?.observations) ||
      !/^[a-f0-9]{128}$/.test(c.dataset_sha512 ?? "") ||
      !/^[a-f0-9]{64}$/.test(c.metadata_sha256 ?? "")
    ) {
      unavailable++;
      continue;
    }
    verified++;
    if (Array.isArray(c.fleets) && c.fleets.every(isFleetId)) {
      decodedInventories++;
      if (new Set(c.fleets).size >= 4) decodedFour++;
    }
    if (new Set(c.observations.map((o) => o.fleet_number)).size < 4) continue;
    four++;
    if (
      e.solution.status !== "available" ||
      e.solution.rank !== 4 ||
      !isVector(e.solution.position_ecef_m)
    )
      continue;
    fixes++;
    const check = e.referenceDistances?.navigation_ellipsoid;
    if (
      check?.status === "available" &&
      typeof check.inside_or_on === "boolean"
    ) {
      ellipsoidChecks++;
      if (check.inside_or_on) insideEllipsoid++;
    }
    if (
      e.referenceDistances?.h3_m == null ||
      e.referenceDistances.navigation_m == null
    )
      continue;
    paired++;
    h3Norm = Math.hypot(h3Norm, e.referenceDistances.h3_m);
    fixNorm = Math.hypot(fixNorm, e.referenceDistances.navigation_m);
  }
  return {
    diagnostic: true,
    provenance: "derived",
    verified_windows: verified,
    unavailable_windows: unavailable,
    four_or_more_decoded_windows:
      verified && decodedInventories === verified ? decodedFour : null,
    decoded_count_reason: !verified
      ? "尚无已校验的空中接收窗"
      : decodedInventories !== verified
        ? "部分已校验窗口缺少完整的 Code 5 身份清单"
        : null,
    four_or_more_range_windows: verified ? four : null,
    unique_fix_windows: verified ? fixes : null,
    paired_windows: paired,
    ellipsoid_checked_windows: ellipsoidChecks,
    reference_inside_ellipsoid_windows: ellipsoidChecks
      ? insideEllipsoid
      : null,
    ellipsoid_reason: ellipsoidChecks
      ? null
      : "尚无空中窗口同时具备唯一解、有效椭球和同刻天线参考",
    h3_rms_m: paired ? h3Norm / Math.sqrt(paired) : null,
    navigation_rms_m: paired ? fixNorm / Math.sqrt(paired) : null,
    reason: paired
      ? null
      : "没有同窗校验的空中 H3 起点、唯一联合解和模拟天线参考",
  };
}

// With a capture ledger, only its verified observations can reach the
// controller. An empty ledger is a valid inertial-only run.
export function runEarthFlight(
  dataset,
  nextMission,
  model,
  settings,
  captures = null,
  resume = null,
  measured = null,
  measuredAnchorEcef = null,
) {
  const toENU = tangentFrame(measuredAnchorEcef ?? dataset.anchor_ecef_m),
    origin = taiNanoseconds(dataset.epochs[0]?.utc);
  let previous = null;
  const steps = dataset.epochs
    .map((epoch) => {
      const elapsed = taiNanoseconds(epoch.utc) - origin;
      if (previous !== null && elapsed <= previous)
        throw Error("OCM 飞行历元必须按物理时刻严格递增");
      previous = elapsed;
      return { epoch, elapsed, t: flightSeconds(elapsed) };
    })
    .filter((s) => s.t <= nextMission.duration);
  // Measured mode (real GNSS position + attitude): the antenna mount and the
  // error reference follow the closed OCM epoch nearest in flight time instead
  // of the simulated mission.  A missing real fix leaves them null, never
  // substituted with simulated motion.
  // `measuredAt` keys fixes by epoch in UTC milliseconds, so map the requested
  // flight time to the nearest closed OCM epoch's UTC milliseconds before a
  // real-fix lookup.  OCM epochs carry up to nanosecond fractions; Date.parse
  // truncates them to milliseconds, matching the module's GGA epoch key.
  const utcAt = (t) => {
    let best = null;
    for (const step of steps)
      if (!best || Math.abs(step.t - t) < Math.abs(best.t - t)) best = step;
    return best ? Date.parse(best.epoch.utc) : null;
  };
  const trajectory = measured
    ? (t) => measured.mountAt?.(utcAt(t)) ?? null
    : resume?.trajectory ?? (model ? mountTrajectory(nextMission, model) : null);
  const transmitters = dataset.sources.map((s) => s.object);
  const orbitSources = new Map();
  for (const source of dataset.sources)
    orbitSources.set(
      source.object,
      orbitSources.has(source.object) ? null : source,
    );
  const adcRate = dataset.broadcast?.sample_rate_hz;
  const result = steps.map(({ epoch: raw, t, elapsed }, index) => {
    if (index < (resume?.prefix.length ?? 0)) return resume.prefix[index];
    const positions = Object.entries(raw.positions_ecef_m ?? {}).filter(
      ([, xyz]) =>
        Array.isArray(xyz) && xyz.length === 3 && xyz.every(Number.isFinite),
    );
    const epoch = { ...raw, positions_ecef_m: Object.fromEntries(positions) };
    const base = sample(nextMission, t);
    const measuredFix = measured
      ? measured.positionAt?.(Date.parse(epoch.utc)) ?? null
      : null;
    const truth = measuredFix
      ? { ...base, position: measuredFix.position, velocity: measuredFix.velocity,
          navPosition: null }
      : base;
    const mount = trajectory?.(t);
    const aperture = mount
      ? apertureAtEpoch(
          epoch,
          toENU,
          mount,
          model,
          captures && mountAtDelay(trajectory, t, nextMission.duration),
        )
      : null;
    const coded = captures?.get(epoch.utc);
    const modelEmitters = captures
      ? (dataset.code5Emitters ?? coded?.modelEmitters ?? null)
      : null;
    const tick =
      captures || adcRate !== 250_000_000 ? null : sampleTick(elapsed, adcRate);
    const { frame: iq = null, samplePortHistory } =
      captures || tick === null
        ? {}
        : prepareBroadcast(
            epoch,
            toENU,
            truth,
            { ...settings, aperture, transmitters },
            dataset.broadcastReference,
            tick,
          );
    const observations = captures
      ? (coded?.observations ?? []).map((o) => ({
          ...o,
          display_object: null,
          traceId: null,
          satellite_enu_m: toENU(o.satellite_ecef_m),
        }))
      : iq
        ? receiveBroadcastFrame(iq, dataset.broadcastReference, epoch, toENU)
        : [];
    const solution = solveEarthEpoch(
      epoch.utc,
      observations,
      toENU,
      true,
      null,
      coded?.h3Packets,
    );
    if (!iq && !coded?.observations) {
      solution.status = "unavailable";
      solution.rank = null;
      if (captures) {
        solution.reason =
          coded?.reason ?? "此 OCM 历元缺少独立播发的 Code 5 接收观测";
        solution.missing_inputs = coded?.missing_inputs ?? [
          "verified_epoch_code5_capture",
        ];
      } else if (adcRate !== 250_000_000) {
        solution.reason = "连续 ADC 缺少经核对的 250 MS/s 采样率";
        solution.missing_inputs = ["verified_250msps_sample_rate"];
      } else {
        solution.reason = "此 OCM 历元无法对应连续 ADC 时钟可精确表示的整样点";
        solution.missing_inputs = ["exact_continuous_adc_latch_tick"];
      }
    }
    if (coded?.observations) solution.epoch_model = coded.epoch_model;
    const arrivals = coded?.decodedPackets ?? [];
    // New diagnostic captures carry a transmitter-side receipt. Its absence
    // in the scoring result, or a mismatch, cannot supply an orbit identity.
    const associated = new Map();
    const navigationOrbits = new Map();
    const parityAtSourceTick = new Map();
    const records = coded?.simulationCheck?.broadcast_orbits?.records;
    for (const name of new Set(
      Array.isArray(records) ? records.map((r) => r?.object) : [],
    )) {
      const source = orbitSources.get(name);
      if (!source || settings.disabled?.has(name)) continue;
      const orbit = {
        name,
        source,
        utc: epoch.utc,
        position: epoch.positions_ecef_m[name],
      };
      const matches = orbitPacketEvidence(orbit, {
        code5Mode: true,
        utc: epoch.utc,
        capture: coded,
        modelEmitters,
        observations,
        solution,
      });
      if (matches.parityRejection) parityAtSourceTick.set(name, matches.parityRejection);
      for (const { packet, used } of matches.packets) {
        associated.set(packet.traceId, name);
        if (used) navigationOrbits.set(name, orbit);
      }
    }
    const objects = arrivals.map((p) => associated.get(p.traceId) ?? null);
    const decodedObjects = new Set(associated.values());
    const allDecodedObjectsMatched = Array.isArray(coded?.decodedPackets) && objects.every(Boolean);
    const firstPeak = firstPortPeak(coded, epoch.utc);
    // Count decoded sources at the model peak only if every decoded identity can
    // be joined. A missing association could belong to an otherwise unmatched source.
    const firstPeakDecodedSources =
      firstPeak && allDecodedObjectsMatched
        ? firstPeak.sources.filter((name) => decodedObjects.has(name))
        : null;
    const packets = arrivals.map((p, i) => {
      // The simulator supplies one arrival pose per emitter in this burst.
      const name = objects[i];
      const display_object =
        name && objects.indexOf(name) === objects.lastIndexOf(name)
          ? name
          : null;
      const hit = observations.find(
        (o) =>
          o.fleet_number === p.fleet_number &&
          o.code5_allocation_sha256 === p.code5_allocation_sha256 &&
          o.pss_receive_tick === p.pss_receive_tick,
      );
      if (hit) {
        hit.traceId = p.traceId;
        hit.display_object = display_object;
        if (p.interference_cancellation) hit.interference_cancellation = p.interference_cancellation;
        return hit;
      }
      return { ...p, display_object };
    });
    const receiverPosition = measuredFix
      ? measuredFix.position
      : aperture?.position ?? (captures ? null : truth.position);
    const horizon = flightHorizon(toENU, receiverPosition);
    const displayStates = dataset.dynamicSelection ? positions.filter(([name]) => modelEmitters?.has(name)) : positions;
    const satelliteStates = displayStates.map(([name, xyz]) => {
      const look = horizon?.lookAt(xyz);
      return { name, position: toENU(xyz), snapshotLook: look ?? null };
    });
    const stateByName = new Map(satelliteStates.map((s) => [s.name, s]));
    const names = captures ? modelEmitters : transmitters;
    const sourceStates =
      names &&
      Array.from(
        names,
        (name) => stateByName.get(name) ?? { name, position: null },
      );
    const airborne = truth.position[2] > 0;
    // Received ticks include the virtual receiver clock offset; transmit UTC
    // and the mechanical integrator use coordinate time.
    const timedCapture = commonPss(coded?.epoch_model) || coded?.pending;
    const delayToClose =
      timedCapture &&
      Number.isFinite(settings.bias) &&
      Number.isFinite(coded.acquisition_duration_s)
        ? coded.acquisition_duration_s - settings.bias / 299792458
        : null;
    const availableAt = timedCapture
      ? delayToClose !== null && delayToClose >= 0
        ? t + delayToClose
        : null
      : t;

    // Acquisition closes on the ADC clock. A busy browser can deliver a
    // verified fix after this time in the simulated flight.
    const deliveredAt =
      availableAt === null
        ? null
        : Math.max(availableAt, coded?.flownThrough ?? availableAt);
    let appliedAtReason = null;
    if (measured) appliedAtReason = "实测模式不启用飞控更新";
    else if (!nextMission.correct) appliedAtReason = "所选航线未启用飞控更新";
    else if (!airborne) appliedAtReason = "观测时机体尚未离地";
    else if (!solution.position_enu_m)
      appliedAtReason = solution.reason ?? "缺少唯一的机载定位解";
    else if (captures && !mount) appliedAtReason = "缺少天线至机体的参考点关系";
    else if (!Number.isFinite(deliveredAt))
      appliedAtReason = "接收窗没有对应的飞行时刻";
    else if (
      deliveredAt > nextMission.duration ||
      coded?.flownThrough >= nextMission.duration
    )
      appliedAtReason = "结果送达时航程已结束";
    const corrected = appliedAtReason === null;
    const appliedAt = corrected ? deliveredAt : null;
    let correctionDistanceM = null,
      guidanceUpdate = null;
    if (corrected) {
      const bodyFix = solution.position_enu_m.map(
        (v, i) => v - (mount ? mount.leverENU[i] : 0),
      );
      if (commonPss(coded?.epoch_model) && nextMission.correctReceiver) {
        guidanceUpdate = nextMission.correctReceiver(
          t,
          appliedAt,
          bodyFix,
          solution.uncertainty.covariance_enu_m2,
        );
        correctionDistanceM = guidanceUpdate.position_change_m;
      } else {
        const delta = bodyFix.map((v, i) => v - truth.navPosition[i]);
        const navAtClose =
          appliedAt === t
            ? truth.navPosition
            : sample(nextMission, appliedAt).navPosition;
        nextMission.correct(
          appliedAt,
          navAtClose.map((v, i) => v + delta[i]),
        );
        correctionDistanceM = Math.hypot(...delta);
      }
    }
    const receiverECEF = receiverPosition
      ? toENU.toECEF(receiverPosition)
      : null;
    const referenceDistances = flightReferenceDistances(
      coded,
      solution,
      receiverECEF,
      epoch.utc,
    );
    const flightEpoch = {
      ocm_elapsed_ns: elapsed.toString(),
      corrected,
      appliedAt,
      appliedAtReason,
      correctionDistanceM,
      guidanceUpdate,
      code5Mode: captures !== null,
      receptionSources: sourceStates,
      modelEmitters,
      enabledEmitters:
        modelEmitters &&
        new Set(
          [...modelEmitters].filter((name) => !settings.disabled?.has(name)),
        ),
      nominalReception: captures
        ? nominalReception(sourceStates, aperture, settings.disabled)
        : null,
      packets,
      navigationOrbits,
      parityAtSourceTick,
      decodedObjects,
      allDecodedObjectsMatched,
      firstPeak,
      firstPeakDecodedSources,
      capture: coded,
      arrivalMotion: arrivalDisplacements(
        coded,
        trajectory,
        toENU,
        t,
        nextMission.duration,
        settings.bias,
      ),
      iq,
      samplePortHistory,
      portReception:
        iq && inspectAntennaPort(iq.antenna_port, dataset.broadcastReference),
      t,
      availableAt,
      utc: epoch.utc,
      truth,
      receiverPosition,
      mount,
      measured_mode: measured !== null,
      measured_reference: measuredFix
        ? compareNavigationEllipsoid(solution, toENU.toECEF(measuredFix.position))
        : null,
      aperture,
      observations,
      satelliteStates,
      groundMarkers: h3GroundMarkers(
        coded?.h3Packets ??
          observations
            .filter(
              (o) =>
                o.geometry_source === "decoded_code5" &&
                isVector(o.h3_search_center_ecef_m),
            )
            .map((o) => ({ center_ecef_m: o.h3_search_center_ecef_m })),
        solution.search_reference,
        referenceDistances?.h3_m,
      ).map(({ ecef, ...marker }) => ({ ...marker, position: toENU(ecef) })),
      receiverECEF,
      referenceDistances,
      solution,
    };
    flightEpoch.poseReception = flightPoseEnvelope(
      flightEpoch,
      toENU,
      model,
      settings.attitudeBoundDeg,
      settings.disabled,
    );
    return flightEpoch;
  });
  return { result, trajectory };
}
