import {
  inspectAntennaPort,
  loadBroadcastReference,
  receiveBroadcastFrame,
} from "./broadcast.mjs";
import { receiveFrame } from "./receiver-frame.mjs";
import { solveEarthEpoch, tangentFrame } from "./navigation.mjs";
import { canonicalUtc, taiNanoseconds, sampleTick } from "./ocm-clock.mjs";
const extension = { name: "leopnt", version: "1.0.0", optional: false };
const broadcastExtension = { ...extension, version: "2.0.0" };
const dopplerExtension = { ...extension, version: "3.0.0" };
const encoder = new TextEncoder();
async function digest(algorithm, bytes) {
  return Array.from(
    new Uint8Array(await crypto.subtle.digest(algorithm, bytes)),
    (b) => b.toString(16).padStart(2, "0"),
  ).join("");
}
function stateDigest(xyz) {
  check(
    Array.isArray(xyz) && xyz.length === 3 && xyz.every(Number.isFinite),
    "缺少有限的地固坐标",
  );
  const state = new DataView(new ArrayBuffer(24));
  xyz.forEach((v, i) => state.setFloat64(8 * i, v, true));
  return digest("SHA-256", state.buffer);
}
function check(test, reason) {
  if (!test) throw Error(reason);
}
const scaledKeys = [
  "waveform_mode",
  "relative_threshold_db",
  "diagnostic_frequency_hz",
  "carrier_source",
];
function indexing(archive) {
  check(
    archive?.schema === "leopnt-navigation-case/v1" &&
      archive.diagnostic === true &&
      archive.frame === "ITRF2000" &&
      archive.time_system === "UTC",
    "虚拟测距缺少已声明坐标系的 OCM 算例",
  );
  return new Map(archive.sources.map((s) => [s.object, s.sha256]));
}
function orbitLatch(archive, utc, rate) {
  if (rate !== 250_000_000 || rate !== archive.broadcast?.sample_rate_hz)
    return null;
  return sampleTick(
    taiNanoseconds(utc) - taiNanoseconds(archive.epochs[0]?.utc),
    rate,
  );
}
function orbitEpoch(archive, utc) {
  const key = canonicalUtc(utc);
  return key && archive.epochs.find((e) => canonicalUtc(e.utc) === key);
}
export async function encodeGate(frame, archive) {
  const sources = indexing(archive);
  check(
    frame?.diagnostic === true && frame.lanes.length > 0,
    "此历元没有可播发的虚拟通道",
  );
  const epoch = orbitEpoch(archive, frame.utc);
  check(epoch, "此历元缺少 OCM 采样");
  if (frame.broadcast)
    check(
      frame.broadcast.reference_sha256 === archive.broadcast?.sha256 &&
        Number.isSafeInteger(frame.latch_tick) &&
        frame.latch_tick ===
          orbitLatch(archive, frame.utc, frame.sample_rate_hz) &&
        frame.lanes.every((l) => !Object.hasOwn(l, "tx_tick")),
      "独立播发的时标声明无效",
    );
  const lanes = await Promise.all(
    frame.lanes.map(async (l) => {
      const hash = sources.get(l.name);
      check(hash, "通道缺少 OCM 来源");
      return {
        object: l.name,
        ...(frame.broadcast ? {} : { tx_tick: l.tx_tick }),
        ocm_sha256: hash,
        state_sha256: await stateDigest(epoch.positions_ecef_m[l.name]),
      };
    }),
  );
  const gate = {
    diagnostic: true,
    utc: frame.utc,
    clock_id: frame.clock_id,
    latch_tick: frame.latch_tick,
    start_tick: frame.start_tick,
    samples: frame.samples,
    sigma_m: frame.sigma_m,
    lanes,
    ...(frame.broadcast
      ? { broadcast: frame.broadcast }
      : { template_sha256: archive.pulse.sha256 }),
    waveform_mode: frame.waveform_mode ?? "exact_template",
    rf_carrier_hz: null,
    carrier_source: frame.carrier_source ?? "unavailable",
  };
  const motion = frame.waveform_mode === "doppler_template";
  if (motion) gate.unavailable_lanes = frame.unavailable_lanes;
  if (motion || frame.waveform_mode === "scaled_template") {
    gate.relative_threshold_db = frame.relative_threshold_db;
    gate.diagnostic_frequency_hz = frame.diagnostic_frequency_hz;
  }
  const meta = {
    global: {
      "core:version": "1.2.6",
      "core:datatype": frame.datatype,
      "core:sample_rate": frame.sample_rate_hz,
      "core:num_channels": lanes.length,
      "core:extensions": [
        motion
          ? dopplerExtension
          : frame.broadcast
            ? broadcastExtension
            : extension,
      ],
      "core:sha512": await digest("SHA-512", frame.bytes),
      "leopnt:gate": gate,
    },
    captures: [{ "core:sample_start": 0 }],
    annotations: [],
  };
  return filePair("virtual-gate", frame.utc, meta, frame.bytes);
}

async function filePair(kind, utc, meta, bytes) {
  const json = JSON.stringify(meta, null, 2) + "\n";
  const stem =
    kind +
    "-" +
    utc.replace(/[:.]/g, "-") +
    "-" +
    (await digest("SHA-256", encoder.encode(json))).slice(0, 12);
  return {
    meta: new File([json], stem + ".sigmf-meta", { type: "application/json" }),
    iq: new File([bytes], stem + ".sigmf-data", {
      type: "application/octet-stream",
    }),
  };
}

export async function encodeAntennaPort(frame, samplePortHistory) {
  const port = frame.antenna_port;
  check(
    port?.status === "available" && port.bytes,
    port?.reason || "缺少单天线 IQ",
  );
  const history = !!samplePortHistory;
  const bytes = history ? await samplePortHistory() : port.bytes;
  const start = history ? frame.broadcast.start_tick : port.start_tick;
  if (history)
    check(
      bytes instanceof Uint8Array &&
        bytes.length === 4 * (frame.start_tick + frame.samples - start) &&
        port.bytes.every(
          (v, i) => bytes[bytes.length - port.bytes.length + i] === v,
        ),
      "连续端口录波与本历元采样门不一致",
    );
  const metadata = {
    global: {
      "core:version": "1.2.6",
      "core:datatype": port.datatype,
      "core:sample_rate": port.sample_rate_hz,
      "core:num_channels": 1,
      "core:extensions": [
        {
          name: "leopnt",
          version: history ? "5.0.0" : "4.0.0",
          optional: false,
        },
      ],
      "core:sha512": await digest("SHA-512", bytes),
      [history ? "leopnt:port_history" : "leopnt:antenna_port"]: {
        diagnostic: true,
        ...(history && {
          model: "shared_tape_frozen_epoch",
          donor_sha512: port.donor_sha512,
          end_tick_exclusive: frame.start_tick + frame.samples,
        }),
        utc: frame.utc,
        clock_id: frame.clock_id,
        start_tick: start,
        latch_tick: frame.latch_tick,
        reference_sha256: port.reference_sha256,
        carrier_source: frame.carrier_source ?? "unavailable",
        diagnostic_frequency_hz: frame.diagnostic_frequency_hz ?? null,
        rf_carrier_hz: null,
      },
    },
    captures: [{ "core:sample_start": 0 }],
    annotations: [],
  };
  return filePair(
    history ? "virtual-antenna-history" : "virtual-antenna",
    frame.utc,
    metadata,
    bytes,
  );
}

export async function replayAntennaPort(metadata, bytes, archive) {
  const g = metadata.global,
    port = g?.["leopnt:antenna_port"];
  const rate = g?.["core:sample_rate"],
    ext = g?.["core:extensions"];
  const samples = archive.broadcast?.receiver_samples;
  check(
    g?.["core:version"] === "1.2.6" &&
      g["core:datatype"] === "ci16_le" &&
      g["core:num_channels"] === 1 &&
      rate === 250000000 &&
      !g["core:metadata_only"] &&
      (g["core:offset"] ?? 0) === 0 &&
      (g["core:trailing_bytes"] ?? 0) === 0 &&
      !Object.hasOwn(g, "leopnt:gate") &&
      ext?.length === 1 &&
      ext[0].name === "leopnt" &&
      ext[0].version === "4.0.0" &&
      ext[0].optional === false &&
      metadata.captures?.length === 1 &&
      metadata.captures[0]["core:sample_start"] === 0 &&
      (metadata.captures[0]["core:header_bytes"] ?? 0) === 0 &&
      metadata.captures[0]["core:frequency"] == null &&
      Array.isArray(metadata.annotations) &&
      port?.diagnostic === true &&
      port.clock_id === "virtual-receiver" &&
      port.rf_carrier_hz === null &&
      (port.carrier_source === "unavailable"
        ? port.diagnostic_frequency_hz === null
        : port.carrier_source === "user_supplied" &&
          Number.isFinite(port.diagnostic_frequency_hz) &&
          port.diagnostic_frequency_hz >= 10.7e9 &&
          port.diagnostic_frequency_hz <= 12.7e9) &&
      !Object.hasOwn(port, "lanes") &&
      !Object.hasOwn(port, "observations"),
    "单天线试验的采样布局、试验载频或来源声明无效",
  );
  check(
    Number.isSafeInteger(samples) &&
      samples > 0 &&
      bytes instanceof Uint8Array &&
      bytes.length === samples * 4 &&
      archive.diagnostic === true &&
      orbitEpoch(archive, port.utc) &&
      Number.isSafeInteger(port.latch_tick) &&
      Number.isSafeInteger(port.start_tick) &&
      port.latch_tick === orbitLatch(archive, port.utc, rate) &&
      port.start_tick === port.latch_tick - Math.floor(samples / 2) &&
      archive.broadcast.sha256 === port.reference_sha256,
    "单天线试验的时标、参考摘要或样点数不一致",
  );
  check(
    (await digest("SHA-512", bytes)) === g["core:sha512"],
    "单天线 IQ 的 SHA-512 不匹配",
  );
  const ref =
    archive.broadcastReference ?? (await loadBroadcastReference(archive));
  check(ref.sha === port.reference_sha256, "独立参考字节摘要不匹配");
  const frame = {
    ...port,
    bytes,
    status: "available",
    samples,
    datatype: "ci16_le",
    sample_rate_hz: rate,
    lanes: [{ name: "ADC 1" }],
  };
  const portReception = inspectAntennaPort(frame, ref);
  const solution = solveEarthEpoch(
    port.utc,
    [],
    tangentFrame(archive.anchor_ecef_m),
  );
  solution.reason = portReception.reason;
  solution.missing_inputs = ["identified_synchronized_range_observations"];
  return {
    frame,
    portReception,
    solution,
    sha512: g["core:sha512"],
    observations: [],
    positions: [],
  };
}

export async function replayGate(metadata, bytes, archive, flight = null) {
  const global = metadata.global,
    g = global?.["leopnt:gate"],
    rate = global?.["core:sample_rate"],
    n = global?.["core:num_channels"];
  const ext = global?.["core:extensions"] ?? [];
  const v2 = !!g && Object.hasOwn(g, "broadcast");
  const motion = g?.waveform_mode === "doppler_template";
  const version = motion
    ? dopplerExtension.version
    : v2
      ? broadcastExtension.version
      : extension.version;
  check(
    g?.diagnostic === true &&
      (!motion ||
        (v2 &&
          Array.isArray(g.unavailable_lanes) &&
          Array.isArray(g.lanes) &&
          g.unavailable_lanes.every(
            (l) =>
              typeof l?.object === "string" &&
              typeof l.reason === "string" &&
              l.reason.length,
          ) &&
          new Set([...g.unavailable_lanes, ...g.lanes].map((l) => l.object))
            .size ===
            g.unavailable_lanes.length + g.lanes.length)) &&
      g.rf_carrier_hz === null &&
      g.clock_id === "virtual-receiver" &&
      ext.filter((e) => e.name === extension.name).length === 1 &&
      ext.some(
        (e) =>
          e.name === extension.name &&
          e.version === version &&
          e.optional === false,
      ) &&
      ext.every(
        (e) =>
          e.optional === true ||
          (e.name === extension.name && e.version === version),
      ),
    "缺少受支持的虚拟接收门声明",
  );
  check(
    global["core:version"] === "1.2.6" &&
      global["core:datatype"] === "ci16_le" &&
      rate === 250000000 &&
      (global["core:offset"] ?? 0) === 0 &&
      !global["core:metadata_only"] &&
      (global["core:trailing_bytes"] ?? 0) === 0 &&
      metadata.captures?.length === 1 &&
      metadata.captures[0]["core:sample_start"] === 0 &&
      (metadata.captures[0]["core:header_bytes"] ?? 0) === 0 &&
      Array.isArray(metadata.annotations),
    "虚拟接收门的采样格式或分段不匹配",
  );
  check(
    Number.isSafeInteger(n) &&
      n > 0 &&
      Array.isArray(g.lanes) &&
      n === g.lanes.length &&
      new Set(g.lanes.map((l) => l.object)).size === n &&
      Number.isSafeInteger(g.samples) &&
      g.samples > 0 &&
      bytes instanceof Uint8Array &&
      bytes.length === 4 * n * g.samples,
    "通道数量或 IQ 长度不匹配",
  );
  check(
    Number.isSafeInteger(g.start_tick) &&
      Number.isSafeInteger(g.latch_tick) &&
      Number.isSafeInteger(g.start_tick + g.samples) &&
      g.start_tick <= g.latch_tick &&
      g.latch_tick < g.start_tick + g.samples &&
      (v2
        ? Number.isSafeInteger(g.broadcast?.start_tick) &&
          orbitEpoch(archive, g.utc) &&
          g.latch_tick === orbitLatch(archive, g.utc, rate) &&
          g.broadcast.start_tick ===
            g.latch_tick - archive.broadcast?.sample_count &&
          g.samples === archive.broadcast?.receiver_samples &&
          g.lanes.every((l) => !Object.hasOwn(l, "tx_tick"))
        : g.lanes.every(
            (l) =>
              Number.isSafeInteger(l.tx_tick) &&
              l.tx_tick < g.start_tick + g.samples,
          )) &&
      Number.isFinite(g.sigma_m) &&
      g.sigma_m > 0,
    "时标或伪距不确定度无效",
  );
  check(
    g.waveform_mode === "exact_template"
      ? g.carrier_source === "unavailable" &&
          g.diagnostic_frequency_hz == null &&
          g.relative_threshold_db == null
      : (motion || g.waveform_mode === "scaled_template") &&
          g.carrier_source === "user_supplied" &&
          Number.isFinite(g.relative_threshold_db) &&
          g.diagnostic_frequency_hz >= 10.7e9 &&
          g.diagnostic_frequency_hz <= 12.7e9 &&
          Number.isFinite(g.diagnostic_frequency_hz),
    "虚拟接收门的模板、试验频率或门限无效",
  );
  check(
    (await digest("SHA-512", bytes)) === global["core:sha512"],
    "虚拟 IQ 的 SHA-512 与元数据不一致",
  );
  const hashes = indexing(archive);
  let exactSources = null,
    positions = orbitEpoch(archive, g.utc)?.positions_ecef_m;
  const rawOcm = flight?.input_files.filter((f) => f.role === "ocm") ?? [];
  if (rawOcm.length) {
    const time = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.(\d{1,9}))?Z$/.exec(
      g.utc,
    );
    const key = time && time[1] + "." + (time[2] ?? "").padEnd(9, "0") + "Z";
    positions = key && flight.printed_positions_ecef_m[key];
    exactSources = flight.gate_orbit_sources;
    check(
      key && exactSources?.utc === key,
      "所选 OCM 原文件缺少接收历元对应的星位来源",
    );
  }
  check(
    positions &&
      g.lanes.every(
        (l) =>
          typeof l.object === "string" &&
          Object.hasOwn(positions, l.object) &&
          typeof l.ocm_sha256 === "string" &&
          /^[a-f0-9]{64}$/.test(l.ocm_sha256) &&
          (exactSources
            ? exactSources.objects[l.object]?.includes(l.ocm_sha256)
            : hashes.get(l.object) === l.ocm_sha256),
      ),
    "此历元缺少匹配来源摘要的 OCM 原文星位",
  );
  for (const lane of g.lanes)
    check(
      (await stateDigest(positions[lane.object])) === lane.state_sha256,
      "OCM 地固坐标的摘要不匹配",
    );
  const pulse = archive.pulse;
  let reference;
  if (v2) {
    check(
      g.broadcast.reference_sha256 === archive.broadcast?.sha256,
      "独立播发参考摘要不匹配",
    );
    reference =
      archive.broadcastReference ?? (await loadBroadcastReference(archive));
    check(
      reference.sha === g.broadcast.reference_sha256,
      "独立参考字节摘要不匹配",
    );
  } else {
    check(
      pulse?.sample_rate_hz === rate &&
        pulse?.datatype === "ci16_le" &&
        pulse.iq?.length > 0 &&
        pulse.iq.length % 2 === 0 &&
        pulse.iq.every((v) => Number.isInteger(v) && v >= -32768 && v <= 32767),
      "虚拟接收模板格式无效",
    );
    const template = new DataView(new ArrayBuffer(pulse.iq.length * 2));
    pulse.iq.forEach((v, i) => template.setInt16(i * 2, v, true));
    check(
      g.template_sha256 === pulse.sha256 &&
        (await digest("SHA-256", template.buffer)) === g.template_sha256,
      "同步模板摘要不匹配",
    );
  }
  const frame = {
    utc: g.utc,
    diagnostic: true,
    clock_id: g.clock_id,
    start_tick: g.start_tick,
    latch_tick: g.latch_tick,
    samples: g.samples,
    sigma_m: g.sigma_m,
    datatype: "ci16_le",
    sample_rate_hz: rate,
    bytes,
    ...(v2 && { broadcast: g.broadcast }),
    ...(motion && { unavailable_lanes: g.unavailable_lanes }),
    lanes: g.lanes.map((l) =>
      v2 ? { name: l.object } : { name: l.object, tx_tick: l.tx_tick },
    ),
  };
  if (motion || g.waveform_mode === "scaled_template")
    for (const key of scaledKeys) frame[key] = g[key];
  const enu = tangentFrame(archive.anchor_ecef_m),
    epoch = { utc: g.utc, positions_ecef_m: positions },
    observations = v2
      ? receiveBroadcastFrame(frame, reference, epoch, enu)
      : receiveFrame(frame, pulse.iq, epoch, enu);
  return {
    frame,
    observations,
    solution: solveEarthEpoch(g.utc, observations, enu),
    sha512: global["core:sha512"],
    positions: g.lanes.map((l) => ({
      name: l.object,
      ecef: positions[l.object],
    })),
    orbitSource: rawOcm.length ? "所选 OCM 原文件" : "随附 OCM 历元",
  };
}
