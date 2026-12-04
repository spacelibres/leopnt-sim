// The transmitter sees OCM, pose and model parameters. Only the capture
// clock, error model and quantized single-channel voltage enter the receiver.
import { mission, scenario } from "./flight-model.mjs";
import { sameUtc, taiNanoseconds, flightSeconds } from "./ocm-clock.mjs";
import {
  mountTrajectory,
  apertureAtEpoch,
  validArrivalHorizon,
  mountedModel,
  portHarmonics,
} from "./antenna-fem.mjs";
import {
  tangentFrame,
  solveEarthEpoch,
  compareNavigationEllipsoid,
} from "./navigation.mjs";
import {
  vacuumPath,
  rotatingEarth,
  movingPss,
  mountAtDelay,
} from "./light-time.mjs";
import { virtualDelayTicks } from "./broadcast.mjs";
import { phaseCentreDifference } from "./geoid.mjs";

const rate = 250000000,
  c = 299792458;
const downlinkHz = [10.7e9, 12.7e9];
export const code5CenterLimitsHz = Object.freeze([
  downlinkHz[0] + rate / 2,
  downlinkHz[1] - rate / 2,
]);

export function checkCode5Center(hz) {
  if (
    !Number.isFinite(hz) ||
    hz < code5CenterLimitsHz[0] ||
    hz > code5CenterLimitsHz[1]
  )
    throw RangeError(
      "250 MHz 复基带窗口须完整落在 10.7–12.7 GHz，诊断中心频率须在 10.825–12.575 GHz",
    );
}

export const code5PortSettings = Object.freeze({
  bias: 30,
  sigma: 1.5,
  seed: 17,
  txScaleCounts: 1200,
  antenna: Object.freeze({
    frequencyHz: (downlinkHz[0] + downlinkHz[1]) / 2,
    spanM: 0.18,
    rigidityNm2: 0.6,
    tipMassKg: 0.045,
    mountHeightM: 0.16,
    widthM: 0.02,
    heightM: 0.01,
    dampingRatio: 0.035,
    thresholdDb: -12,
    mountYawPitchRollDeg: [0, 0, 0],
  }),
});

async function modulator(module) {
  let api, event;
  const decoder = new TextDecoder();
  api = (
    await WebAssembly.instantiate(module, {
      receiver: {
        read_iq() {
          throw Error("播发端不能读取接收录波");
        },
        output_line(p, n) {
          event = JSON.parse(
            decoder.decode(new Uint8Array(api.memory.buffer, p, n)),
          );
        },
      },
    })
  ).exports;
  if (api.code5_harmonic_grid() || event?.event !== "code5_grid")
    throw Error("无法读取 Code 5 播发频格");
  const grid = event;
  function modulate(allocation, ocm, propagation) {
    const input = new TextEncoder().encode(
      JSON.stringify({
        diagnostic: true,
        h1_hex: allocation?.h1_hex,
        codewords_hex: allocation?.codewords_hex,
        ocm,
        propagation,
      }),
    );
    const p = api.reserve_request(input.length);
    new Uint8Array(api.memory.buffer, p, input.length).set(input);
    event = null;
    if (api.make_code5_burst() || event?.event !== "code5_source")
      throw Error(event?.reason || "发射机缺少通过校验的 Code 5 码字");
    return event;
  }
  function start(samples) {
    event = null;
    if (api.start_code5_port(samples))
      throw Error(event?.reason ?? "无法创建虚拟 ADC");
  }
  function mix(delay, rangeM, rangeRateMps, frequencyHz, gain, fraction = 0) {
    event = null;
    if (api.mix_code5_port(delay, rangeM, rangeRateMps, frequencyHz, gain, fraction) ||
        event?.event !== "port_runs")
      throw Error(event?.reason ?? "虚拟端口信号叠加失败");
    return event.runs;
  }
  function finish() {
    event = null;
    if (api.finish_code5_port() || event?.event !== "port_iq")
      throw Error(event?.reason ?? "虚拟 ADC 量化失败");
    return new Uint8Array(api.memory.buffer, event.ptr, event.length).slice();
  }
  return { grid, modulate, start, mix, finish };
}
const passiveModulators = new WeakMap();

const hex = (bytes) =>
  [...new Uint8Array(bytes)]
    .map((x) => x.toString(16).padStart(2, "0"))
    .join("");

// Only these fields are transmitter inputs. The source receiver's ranges,
// height constraint, RF measurements and lock timestamps stay outside the run.
export function code5TransmitterInput(log) {
  const snapshot = log?.snapshots?.[0];
  if (
    log?.diagnostic !== true ||
    log.schema !== "leopnt-receiver-locks/v1" ||
    log.snapshots?.length !== 1 ||
    typeof snapshot?.utc !== "string" ||
    !snapshot.utc ||
    !Array.isArray(snapshot.channels) ||
    !snapshot.channels.length
  )
    throw Error("需要单历元诊断播发输入");
  const names = new Set();
  const channels = snapshot.channels.map(({ channel_id, allocation }) => {
    if (
      typeof channel_id !== "string" ||
      !channel_id.trim() ||
      names.has(channel_id)
    )
      throw Error("重复或缺失的模拟发射机");
    names.add(channel_id);
    if (
      typeof allocation?.h1_hex !== "string" ||
      !Array.isArray(allocation.codewords_hex)
    )
      throw Error(channel_id + " 缺少诊断播发码字");
    return {
      channel_id,
      allocation: {
        h1_hex: allocation.h1_hex,
        codewords_hex: allocation.codewords_hex,
      },
    };
  });
  return {
    schema: log.schema,
    diagnostic: true,
    snapshots: [{ utc: snapshot.utc, channels }],
  };
}

// The bundled source log supplies only the transmitter allocation and object
// association. Its ranges, height envelope and receiver latch are never read.
export async function generateCode5Port(
  module,
  log,
  archive,
  settings = code5PortSettings,
  flight = null,
) {
  if (archive?.diagnostic !== true) throw Error("需要 OCM 诊断算例");
  const replay = log?.diagnostic === true && log.schema === "leopnt-iq-replay/v1";
  const snapshot = replay ? null : code5TransmitterInput(log).snapshots[0];
  let channels = replay ? log.channels : snapshot.channels;
  if (flight?.templateAssignments) {
    const assignments = flight.templateAssignments;
    if (replay || !Array.isArray(assignments) ||
        new Set(assignments.map(p => p.object)).size !== assignments.length ||
        new Set(assignments.map(p => p.template)).size !== assignments.length)
      throw Error("本窗诊断发射机和模板须一一对应");
    channels = assignments.map(({object, template, donorId = template, laboratorySlot}) => {
      const donor = snapshot.channels.find(c => c.channel_id === donorId);
      if (!donor || !archive.sources.some(s => s.object === object))
        throw Error("缺少本窗播发模板或 OCM 原文");
      return {channel_id: object, template: donorId, laboratorySlot, allocation: donor.allocation};
    });
  }
  if (replay && (!flight || !Array.isArray(channels) || !channels.length ||
      !/^[a-f0-9]{128}$/.test(log.dataset_sha512 ?? "") || !/^[a-f0-9]{64}$/.test(log.metadata_sha256 ?? "")))
    throw Error("缺少录波播发源或模拟飞行历元");
  if (replay && (new Set(channels.map(c => c.channel_id)).size !== channels.length ||
      new Set(channels.map(c => c.receipt?.fleet)).size !== channels.length ||
      channels.some(c => !c.origin || !c.receipt || c.channel_id !== c.origin.object ||
        c.channel_id !== c.receipt.object || !sameUtc(c.receipt.utc, c.origin.utc) ||
        !/^[a-f0-9]{64}$/.test(c.receipt.allocation_sha256) ||
        !/^[a-f0-9]{64}$/.test(c.origin.sha256) || c.origin.sha256 !== c.receipt.ocm_sha256 ||
        c.origin.message_id !== c.receipt.message_id || !c.origin.message_id?.startsWith(c.channel_id + "_"))))
    throw Error("录波播发源缺少唯一的报文与 OCM 配对依据");
  const template = archive.code5_template_epoch;
  const origin = !replay && (
    archive.epochs.find((e) => sameUtc(e.utc, snapshot.utc)) ??
    (sameUtc(template?.utc, snapshot.utc) ? template : null));
  const propagated = flight?.simulatedEmission;
  const useHfss = Boolean(propagated && flight.useHfss);
  const useHfssThrough = Boolean(propagated && flight.useHfssThrough);
  const anchored = propagated && archive.epochs.find(e => sameUtc(e.utc, propagated.anchor_utc));
  if (propagated && (!anchored || propagated.provenance !== "hpop_6x6_forward" ||
      !sameUtc(propagated.utc, flight.utc) ||
      taiNanoseconds(propagated.utc) < taiNanoseconds(anchored.utc) ||
      taiNanoseconds(propagated.utc) - taiNanoseconds(anchored.utc) > 60_000_000_000n))
    throw Error("短弧播发缺少经过验证的 OCM 起始历元");
  const epoch = propagated ?? archive.epochs.find((e) =>
    sameUtc(e.utc, flight ? flight.utc : snapshot.utc),
  );
  if ((!replay && !origin) || !epoch) throw Error("缺少与播发消息一致的 OCM 原文历元");
  const samples = propagated ? flight.adcSupportSamples : archive.broadcast.sample_count;
  if (
    !Number.isSafeInteger(samples) ||
    samples <= 0 ||
    archive.broadcast.sample_rate_hz !== rate ||
    !Number.isFinite(settings.bias) ||
    !Number.isFinite(settings.sigma) ||
    settings.sigma <= 0 ||
    settings.seed == null ||
    !Number.isFinite(settings.txScaleCounts) ||
    settings.txScaleCounts <= 0
  )
    throw Error("缺少有效的采样窗口、发射电平或时延误差模型");
  const t = flightSeconds(
    taiNanoseconds(epoch.utc) - taiNanoseconds(archive.epochs[0].utc),
  );
  const frame = tangentFrame(archive.anchor_ecef_m);
  let aperture = flight?.aperture;
  if (!flight) {
    const antenna = mountedModel(settings.antenna);
    const flightModel = mission(scenario);
    const trajectory = mountTrajectory(flightModel, antenna);
    aperture = apertureAtEpoch(
      epoch,
      frame,
      trajectory(t),
      antenna,
      mountAtDelay(trajectory, t, flightModel.duration),
    );
  }
  if (!aperture) throw Error("缺少当前机载天线模型");
  if (!sameUtc(aperture.pss_epoch_utc, epoch.utc))
    throw Error("缺少当前播发历元的运动天线光路");
  checkCode5Center(aperture.frequencyHz);
  if (!validVector(aperture.position))
    throw Error("缺少传播时延所需的模拟天线相位中心");
  const receiverECEF = frame.toECEF(aperture.position);
  if (propagated && !passiveModulators.has(module))
    passiveModulators.set(module, modulator(module));
  const { grid, modulate, start, mix, finish } = await (propagated ? passiveModulators.get(module) : modulator(module)),
    portResponses = new Map(),
    pssSchedule = new Map(),
    broadcastOrbits = [];
  start(samples);
  let snapshotTicksEquivalent = true;
  const supportRuns = new Map();
  const hfssLinks = [];
  const timingLinks = [];
  const transmittedFleets = new Set();
  for (const channel of channels) {
    const name = channel.channel_id;
    if (settings.disabled?.has(name)) continue;
    const xyz = epoch.positions_ecef_m[name],
      snapshotLink = aperture.links.get(name),
      link = snapshotLink?.pssReception;
    const path = snapshotLink?.pssPath;
    if (
      path?.status !== "available" ||
      !Number.isFinite(path.range_m) ||
      path.range_m <= 0
    )
      throw Error(
        name + " 的运动天线光路不可用 · " + (path?.reason ?? "缺少传播时延"),
      );
    if (
      !Array.isArray(xyz) ||
      xyz.length !== 3 ||
      !xyz.every(Number.isFinite) ||
      !validArrivalHorizon(link) ||
      typeof link.front !== "boolean" ||
      !Number.isFinite(link.amplitude) ||
      link.amplitude < 0
    )
      throw Error("缺少 " + name + " 的到达姿态、当地地平面或有效天线响应");
    if (!link.aboveHorizon || !link.front) continue;
    if (
      !Number.isFinite(link.rangeRateMps) ||
      Math.abs(link.rangeRateMps) >= c ||
      !Number.isFinite(link.rangeM) ||
      !(link.rangeM > 0)
    )
      throw Error("缺少 " + name + " 的传播距离或速度");
    const velocity = epoch.velocities_ecef_m_s?.[name];
    if (!validVector(velocity)) throw Error(name + " 缺少 OCM 原文速度");
    if (!Number.isFinite(link.boresightVoltage) || link.boresightVoltage < 0)
      throw Error(name + " 缺少有效的端口电压标度");
    const response = {
      ...portHarmonics(aperture, link, grid, useHfss),
      range_rate_m_s: link.rangeRateMps,
      boresight_enu: link.boresightENU,
      incidence_rad: Math.atan2(
        Math.hypot(...link.localDirection.slice(0, 2)),
        link.localDirection[2],
      ),
    };
    const continuous = propagated ? virtualDelayTicks(path.range_m, settings, name, epoch.utc, true) : null;
    const subSample = propagated && flight.fractionalPropagation;
    const delay = subSample ? Math.floor(continuous) : virtualDelayTicks(path.range_m, settings, name, epoch.utc);
    const arrivalFraction = subSample ? continuous - delay : 0;
    let stationaryDelay;
    if (!propagated) {
      const stationary = vacuumPath(xyz, () => receiverECEF);
      if (stationary.range_m === null)
        throw Error(name + " 的固定参考光路不可用");
      stationaryDelay = virtualDelayTicks(stationary.range_m, settings, name, epoch.utc);
      if (delay !== stationaryDelay && Math.min(delay, stationaryDelay) < samples)
        snapshotTicksEquivalent = false;
    }
    if (!Number.isSafeInteger(delay) || delay < 0)
      throw Error("虚拟传播时延超出采样范围");
    const tx = modulate(
      channel.allocation,
      !flight && !replay && epoch === origin
        ? undefined
        : {
            source_utc: replay ? channel.origin.utc : origin.utc,
            source_position_ecef_m: replay ? channel.origin.position : origin.positions_ecef_m[channel.template ?? name],
            source_velocity_ecef_m_s: replay ? channel.origin.velocity : origin.velocities_ecef_m_s?.[channel.template ?? name],
            ...(replay && {source_allocation_sha256: channel.receipt.allocation_sha256,
              source_fleet: channel.receipt.fleet}),
            laboratory_slot: channel.laboratorySlot,
            utc: epoch.utc,
            position_ecef_m: xyz,
            velocity_ecef_m_s: velocity,
          },
      {
        range_rate_m_s: link.rangeRateMps,
        available_samples: Math.max(0, samples - delay),
        port_voltage: response.relative_voltage,
        hfss_through_center_hz: useHfssThrough ? aperture.frequencyHz : undefined,
        adc_sample_fraction: arrivalFraction,
      },
    );
    if (
      !sameUtc(tx.message_utc, epoch.utc) ||
      !velocity.every(
        (v, i) => Math.fround(v) === Math.fround(tx.velocity_ecef_m_s[i]),
      ) ||
      !xyz.every(
        (v, i) =>
          channel.template ? Object.is(v, tx.position_ecef_m[i]) :
            Math.abs(v - tx.position_ecef_m[i]) <= Math.abs(v) * Number.EPSILON,
      )
    ) {
      const source = propagated ? "传播轨道状态" : "输入 OCM 状态";
      throw Error(name + " 的播发星位或消息历元与" + source + "不符");
    }
    if (propagated) {
      if ((channel.laboratorySlot != null && tx.fleet_number !== channel.laboratorySlot) ||
          transmittedFleets.has(tx.fleet_number))
        throw Error("本窗仿真发射编号重复或无法独立解码");
      transmittedFleets.add(tx.fleet_number);
      if (tx.sample_count >= samples - delay)
        throw Error("虚拟 ADC 计算区间未覆盖完整播发波形");
      mix(delay, path.range_m, link.rangeRateMps, aperture.frequencyHz,
        settings.txScaleCounts * link.boresightVoltage, arrivalFraction);
      if (useHfss) hfssLinks.push({
        object: name, arrival_direction_antenna: link.localDirection,
        center_rf_hz: response.center_rf_hz,
        relative_voltage_at_center: response.relative_voltage[-response.first_bin],
      });
      timingLinks.push({
        allocation_sha256: tx.allocation_sha256, continuous_arrival_ticks: continuous,
      });
      continue;
    }
    const sources = archive.sources?.filter((s) => s.object === name);
    const source =
      sources?.length === 1 &&
      /^[a-f0-9]{64}$/.test(sources[0].sha256) &&
      sources[0].message_id?.startsWith(name + "_")
        ? sources[0]
        : null;
    broadcastOrbits.push({
      object: name,
      ...(channel.template && {diagnostic_template: channel.template}),
      message_id: source?.message_id ?? null,
      ocm_sha256: source?.sha256 ?? null,
      ocm_position_ecef_m: source ? [...xyz] : null,
      allocation_sha256: tx.allocation_sha256,
      ...(replay && {source_recording: {...channel.receipt,
        dataset_sha512: log.dataset_sha512, metadata_sha256: log.metadata_sha256}}),
      reason: source ? null : "缺少该模拟播发源唯一的 OCM 消息 ID 和文件摘要",
    });
    portResponses.set(
      tx.allocation_sha256,
      portResponses.has(tx.allocation_sha256) ? null : response,
    );
    pssSchedule.set(
      tx.allocation_sha256,
      pssSchedule.has(tx.allocation_sha256)
        ? null
        : { arrival: delay, stationary: stationaryDelay },
    );
    supportRuns.set(name, mix(
      delay, path.range_m, link.rangeRateMps, aperture.frequencyHz,
      settings.txScaleCounts * link.boresightVoltage,
    ));
  }
  const bytes = finish();
  if (propagated) return { bytes, hfssLinks, timingLinks };
  const filename = flight
    ? "airborne-code5-port-" + epoch.utc.replace(/[:.]/g, "-")
    : "airborne-code5-port";
  const metadata = {
    global: {
      "core:version": "1.2.6",
      "core:datatype": "ci16_le",
      "core:sample_rate": rate,
      "core:num_channels": 1,
      "core:sha512": hex(await crypto.subtle.digest("SHA-512", bytes)),
      "core:extensions": [
        { name: "leopnt", version: "12.0.0", optional: false },
      ],
      "leopnt:code5_bursts": {
        diagnostic: true,
        model: movingPss,
        snapshot_ticks_equivalent: snapshotTicksEquivalent,
        propagation_model: rotatingEarth,
        envelope_model: "constant_receive_time_range_rate",
        rf_reference: "complex_baseband_center",
        port_model: "te10_at_pss_arrival",
        utc: epoch.utc,
        clock_id: "virtual-receiver",
        end_tick_exclusive: samples,
        delay_sigma_m:
          settings.reportDelaySigma === false ? null : settings.sigma,
        diagnostic_frequency_hz: aperture.frequencyHz,
        carrier_source: "user_supplied",
        rf_carrier_hz: null,
      },
    },
    captures: [{ "core:sample_start": 0 }],
    annotations: [],
  };
  const meta = new File([JSON.stringify(metadata)], filename + ".sigmf-meta");
  return {
    meta,
    iq: new File([bytes], filename + ".sigmf-data"),
    modelEmitters: channels.map((ch) => ch.channel_id),
    portResponses,
    // Only the scoring step receives this reference, after blind IQ decoding.
    reference: {
      utc: epoch.utc,
      dataset_sha512: metadata.global["core:sha512"],
      metadata_sha256: hex(
        await crypto.subtle.digest("SHA-256", await meta.arrayBuffer()),
      ),
      virtual_clock_bias_m: settings.bias,
      pss_schedule: pssSchedule,
      ocm_broadcasts: broadcastOrbits,
      port_overlap: portOverlap(samples, supportRuns),
      phase_center_ecef_m: validVector(aperture.position)
        ? frame.toECEF(aperture.position)
        : null,
    },
  };
}

const validVector = (v) =>
  Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);

// Each run is half-open and comes from a nonzero complex voltage actually
// added by this emitter, after the antenna response and before ADC quantization.
export function portOverlap(samples, runsBySource) {
  if (
    !Number.isSafeInteger(samples) ||
    samples <= 0 ||
    !(runsBySource instanceof Map)
  )
    throw RangeError("缺少完整的 ADC 窗口或逐路混合记录");
  const changes = new Map([
    [0, []],
    [samples, []],
  ]);
  for (const [name, runs] of runsBySource) {
    let previousEnd = -1;
    for (const [begin, end] of runs) {
      if (
        !Number.isSafeInteger(begin) ||
        !Number.isSafeInteger(end) ||
        begin < 0 ||
        begin <= previousEnd ||
        end <= begin ||
        end > samples
      )
        throw RangeError("非零复电压样点区间重叠、相邻或越过 ADC 窗口");
      previousEnd = end;
      for (const [tick, present] of [
        [begin, true],
        [end, false],
      ]) {
        if (!changes.has(tick)) changes.set(tick, []);
        changes.get(tick).push([name, present]);
      }
    }
  }
  const ticks = [...changes.keys()].sort((a, b) => a - b),
    active = new Set();
  let peak = 0,
    first = null,
    four = 0;
  for (let i = 0; i < ticks.length - 1; i++) {
    const tick = ticks[i],
      next = ticks[i + 1];
    for (const [name, present] of changes.get(tick)) {
      if (present) active.add(name);
      else active.delete(name);
    }
    if (active.size >= 4) four += next - tick;
    if (active.size > peak) {
      peak = active.size;
      first = {
        start_sample: tick,
        end_sample_exclusive: next,
        sources: [...active].sort(),
      };
    }
  }
  return {
    sample_count: samples,
    peak_sources: peak,
    samples_with_four_or_more: four,
    first_peak: first,
  };
}

function validPortOverlap(summary, samples) {
  if (
    !Number.isSafeInteger(samples) ||
    samples <= 0 ||
    summary?.sample_count !== samples
  )
    return false;
  const {
    peak_sources: peak,
    samples_with_four_or_more: four,
    first_peak: first,
  } = summary;
  if (
    !Number.isSafeInteger(peak) ||
    peak < 0 ||
    !Number.isSafeInteger(four) ||
    four < 0 ||
    four > samples ||
    peak >= 4 !== four > 0
  )
    return false;
  if (peak === 0) return first === null;
  return (
    Number.isSafeInteger(first?.start_sample) &&
    first.start_sample >= 0 &&
    Number.isSafeInteger(first.end_sample_exclusive) &&
    first.end_sample_exclusive <= samples &&
    first.end_sample_exclusive > first.start_sample &&
    (peak < 4 || first.end_sample_exclusive - first.start_sample <= four) &&
    Array.isArray(first.sources) &&
    first.sources.length === peak &&
    first.sources.every((s) => typeof s === "string" && s.trim().length > 0) &&
    new Set(first.sources).size === peak
  );
}

// Post-solve scoring for the bundled four-range receiver-format experiment.
// Its source used the prescribed flight and the declared port frequency.
export async function compareFourCode5Example(report, archiveBytes) {
  const missing = {
    diagnostic: true,
    status: "unavailable",
    provenance: "unavailable",
    h3_center_separation_m: null,
    h3_horizontal_m: null,
    h3_up_m: null,
    navigation_error_m: null,
    navigation_horizontal_m: null,
    navigation_up_m: null,
    navigation_ellipsoid: null,
    simulated_phase_centre_ecef_m: null,
    reason: "缺少与四星诊断实验匹配的日志、轨道算例或唯一定位解",
  };
  const log = report?.receiver_log,
    snap = log?.snapshots?.[0];
  const nav = snap?.localization;
  if (
    !log?.diagnostic ||
    log.snapshots.length !== 1 ||
    !archiveBytes ||
    !report.input_files?.some(
      (f) =>
        f.role === "receiver_locks" &&
        f.sha256 ===
          "a99f49bc86b01d6ab95c5c7427e496f2540e3e7fb041d0bd44474beb6573c293",
    ) ||
    !nav?.diagnostic ||
    nav.status !== "available" ||
    !validVector(nav.position_ecef_m) ||
    !validVector(nav.search_reference?.center_ecef_m) ||
    snap.ranging?.observations?.length !== 4 ||
    !snap.ranging.epoch_utc ||
    hex(await crypto.subtle.digest("SHA-256", archiveBytes)) !==
      "4125b0ff305cccb496ffd9a01f53973fe18a5c8faa083328263f98d894c60e62"
  )
    return missing;
  const archive = JSON.parse(new TextDecoder().decode(archiveBytes));
  const epoch = archive.epochs.find((e) =>
    sameUtc(e.utc, snap.ranging.epoch_utc),
  );
  const rf = snap.channels[0]?.rf_bounds_hz;
  if (!epoch || !rf || rf[0] !== rf[1]) return missing;
  const seconds = flightSeconds(
    taiNanoseconds(epoch.utc) - taiNanoseconds(archive.epochs[0].utc),
  );
  const model = mountedModel({
    ...code5PortSettings.antenna,
    frequencyHz: rf[0],
  });
  const pose = mountTrajectory(mission(scenario), model)(seconds);
  const reference = tangentFrame(archive.anchor_ecef_m).toECEF(pose.position);
  const difference = phaseCentreDifference(nav.position_ecef_m, reference);
  const h3 = phaseCentreDifference(
    nav.search_reference.center_ecef_m,
    reference,
  );
  if (!difference || !h3) return missing;
  return {
    diagnostic: true,
    status: "available",
    provenance: "derived",
    h3_center_separation_m: h3.separation_m,
    h3_horizontal_m: h3.horizontal_m,
    h3_up_m: h3.up_m,
    navigation_error_m: difference.separation_m,
    navigation_horizontal_m: difference.horizontal_m,
    navigation_up_m: difference.up_m,
    navigation_ellipsoid: compareNavigationEllipsoid(nav, reference),
    simulated_phase_centre_ecef_m: reference,
    reason: "与源算例同刻有限元天线相位中心的三维距离",
  };
}

// Compare anonymous rejected candidates to the diagnostic schedule only
// after decoding. Equal ticks can establish coincidence, never an identity.
function parityAtScheduledArrivals(dataset, reference) {
  const sources = reference.ocm_broadcasts;
  const schedule = reference.pss_schedule;
  if (
    dataset.end.channel_count !== 1 ||
    dataset.end.sample_rate_hz !== rate ||
    !(schedule instanceof Map) ||
    schedule.size !== sources.length ||
    !dataset.windows?.length ||
    dataset.end.window_count !== dataset.windows.length
  ) return null;

  const arrivals = new Map();
  for (const source of sources) {
    const tick = schedule.get(source?.allocation_sha256)?.arrival;
    if (!Number.isSafeInteger(tick) || tick < 0) return null;
    if (tick >= dataset.end.sample_count) continue;
    arrivals.set(tick, arrivals.has(tick) ? null : source);
  }

  const candidates = new Map();
  for (const window of dataset.windows) {
    if (
      window.diagnostic !== true ||
      !Number.isSafeInteger(window.sample_start) ||
      !Number.isSafeInteger(window.sample_count) ||
      !Array.isArray(window.h1_code5_parity_rejections) ||
      !Array.isArray(window.verified_code5_records)
    ) return null;
    for (const packet of window.verified_code5_records) {
      arrivals.delete(window.sample_start + Math.round(packet.pss_sample_offset));
    }
    for (const r of window.h1_code5_parity_rejections) {
      if (
        !Number.isFinite(r.pss_sample_offset) ||
        r.pss_sample_offset < 0 || r.pss_sample_offset >= window.sample_count ||
        !Number.isSafeInteger(r.words_checked) || !Number.isSafeInteger(r.words_failed) ||
        r.words_failed <= 0 || r.words_failed > r.words_checked
      ) return null;
      const tick = window.sample_start + Math.round(r.pss_sample_offset);
      candidates.set(tick, candidates.has(tick) ? null : r);
    }
  }

  const matches = [];
  for (const [tick, candidate] of candidates) {
    const source = arrivals.get(tick);
    if (
      !candidate || !source?.message_id?.startsWith(source.object + "_") ||
      !/^[a-f0-9]{64}$/.test(source.ocm_sha256) ||
      !/^[a-f0-9]{64}$/.test(source.allocation_sha256)
    ) continue;
    matches.push({
      tick, words_checked: candidate.words_checked, words_failed: candidate.words_failed,
      object: source.object, transmitter_allocation_sha256: source.allocation_sha256,
    });
  }
  return matches;
}

export function compareCode5Simulation(dataset, reference) {
  const bound =
    dataset.end.diagnostic === true &&
    dataset.end.reference_hash_status === "verified" &&
    /^[a-f0-9]{128}$/.test(reference?.dataset_sha512 ?? "") &&
    reference.dataset_sha512 === dataset.end.dataset_sha512 &&
    /^[a-f0-9]{64}$/.test(reference.metadata_sha256 ?? "") &&
    reference.metadata_sha256 === dataset.end.metadata_sha256 &&
    sameUtc(reference.utc, dataset.end.code5_bursts?.utc);
  const same = bound && validVector(reference.phase_center_ecef_m);
  const knownBroadcasts = bound && Array.isArray(reference.ocm_broadcasts);
  const rejectedTicks = knownBroadcasts ? parityAtScheduledArrivals(dataset, reference) : null;
  const overlap =
    bound && validPortOverlap(reference.port_overlap, dataset.end.sample_count)
      ? reference.port_overlap
      : null;
  const separation = (p) =>
    same && validVector(p)
      ? Math.hypot(...p.map((v, i) => v - reference.phase_center_ecef_m[i]))
      : null;
  const solution = dataset.navigation;
  const rows = dataset.end.ranging?.observations;
  // Scoring only. The virtual clock is never supplied to the IQ receiver.
  const clockBound = bound && Number.isFinite(reference.virtual_clock_bias_m);
  const pssRanges =
    clockBound && Array.isArray(rows)
      ? rows
          .filter(
            (o) =>
              sameUtc(o.utc, reference.utc) &&
              /^[a-f0-9]{64}$/.test(o.code5_allocation_sha256 ?? "") &&
              Number.isSafeInteger(o.pss_receive_tick) &&
              o.pss_receive_tick > 0 &&
              dataset.end.sample_rate_hz === rate &&
              o.pseudorange_m === o.pss_receive_tick * (c / rate),
          )
          .map((o) => {
            const schedule = reference.pss_schedule?.get(
              o.code5_allocation_sha256,
            );
            const matched =
              schedule?.arrival === o.pss_receive_tick &&
              Number.isSafeInteger(schedule?.stationary);
            return {
              allocation_sha256: o.code5_allocation_sha256,
              receive_tick: o.pss_receive_tick,
              clock_corrected_pss_m:
                o.pseudorange_m - reference.virtual_clock_bias_m,
              motion_tick_delta: matched
                ? schedule.arrival - schedule.stationary
                : null,
              schedule_reason: matched
                ? null
                : "缺少与实读同步峰一致的发射端排程对照",
            };
          })
      : [];
  let withoutRotation = null;
  if (
    same &&
    solution.status === "available" &&
    dataset.end.code5_bursts?.propagation_model === rotatingEarth &&
    rows?.length &&
    rows.every((o) => o.propagation_model === rotatingEarth)
  ) {
    const frozen = rows.map(
      ({ propagation_model, snapshot_ticks_equivalent, ...observation }) =>
        observation,
    );
    const check = solveEarthEpoch(reference.utc, frozen, null);
    if (check.status === "available")
      withoutRotation = separation(check.position_ecef_m);
  }
  return {
    diagnostic: true,
    provenance: same ? "derived" : "unavailable",
    // This transmitter-side receipt is published only after blind decoding.
    broadcast_orbits: {
      diagnostic: true,
      status: knownBroadcasts ? "available" : "unavailable",
      provenance: knownBroadcasts ? "derived" : "unavailable",
      epoch_utc: knownBroadcasts ? reference.utc : null,
      dataset_sha512: knownBroadcasts ? reference.dataset_sha512 : null,
      metadata_sha256: knownBroadcasts ? reference.metadata_sha256 : null,
      records: knownBroadcasts ? reference.ocm_broadcasts : null,
      parity_rejections_at_scheduled_ticks: rejectedTicks,
      parity_rejections_reason: rejectedTicks === null
        ? "缺少同窗连续单 ADC 校验记录或完整的逐源同步峰排程" : null,
      reason: knownBroadcasts
        ? null
        : "缺少与此录波摘要、元数据摘要及历元绑定的模拟播发记录",
    },
    phase_centre_reference: same
      ? {
          dataset_sha512: reference.dataset_sha512,
          metadata_sha256: reference.metadata_sha256,
          epoch_utc: reference.utc,
          ecef_m: reference.phase_center_ecef_m,
          provenance: "derived",
        }
      : null,
    port_overlap: {
      diagnostic: true,
      status: overlap ? "available" : "unavailable",
      provenance: overlap ? "derived" : "unavailable",
      epoch_utc: overlap ? reference.utc : null,
      dataset_sha512: overlap ? reference.dataset_sha512 : null,
      metadata_sha256: overlap ? reference.metadata_sha256 : null,
      peak_sources: overlap?.peak_sources ?? null,
      samples_with_four_or_more: overlap?.samples_with_four_or_more ?? null,
      first_peak: overlap?.first_peak ?? null,
      reason: overlap
        ? "各路非零模拟复电压在同一 ADC 样点的量化前重叠。"
        : "缺少与本录波、元数据摘要、窗口长度及历元匹配的逐路叠加记录。",
    },
    pss_timing_check: {
      status: pssRanges.length ? "available" : "unavailable",
      provenance: pssRanges.length ? "derived" : "unavailable",
      dataset_sha512: clockBound ? reference.dataset_sha512 : null,
      metadata_sha256: clockBound ? reference.metadata_sha256 : null,
      utc: clockBound ? reference.utc : null,
      observations: pssRanges,
      reason: pssRanges.length
        ? null
        : clockBound
          ? "缺少已校验的同步峰伪距"
          : "缺少与 IQ、元数据摘要及历元一致的虚拟时钟参考",
    },
    same_iq_without_rotation_error_m: withoutRotation,
    h3_center_separation_m: separation(
      solution.search_reference?.center_ecef_m,
    ),
    navigation_error_m: separation(
      solution.status === "available" ? solution.position_ecef_m : null,
    ),
    navigation_ellipsoid: compareNavigationEllipsoid(
      solution,
      same ? reference.phase_center_ecef_m : null,
    ),
    reason: same
      ? "同历元仿真天线相位中心，仅用于解算后的三维距离核验。缺少搜索中心或唯一导航解时，对应距离不可用。"
      : "缺少与本录波摘要、播发历元一致的仿真天线参考位置。",
  };
}
