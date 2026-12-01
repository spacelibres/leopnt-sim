// A finite lab transmission, clocked before flight geometry is applied.
// The single antenna port sums incident voltages before its ADC. The named
// lanes are separate ideal-channelization diagnostics for the navigation case.
import { calculateSimulationCore } from "./navigation-core.mjs";
import { canonicalUtc } from "./ocm-clock.mjs";
import { dot } from "./flight-model.mjs";
import { flightHorizon } from "./geoid.mjs";
import { magnitudeIndex, matchDopplerWindow } from "./doppler-window.mjs";

const rate = 250000000,
  c = 299792458;
const signs = (i, q) => (i < 0 ? 2 : 0) | (q < 0 ? 1 : 0);
export function virtualDelayTicks(range, settings, name, utc, fractional = false) {
  const seedEpoch = canonicalUtc(utc, 6);
  if (!seedEpoch) throw Error("虚拟播发缺少有效 UTC 历元");
  return calculateSimulationCore("virtual_delay", {
    range, bias: settings.bias, sigma: settings.sigma,
    fractional,
    key: settings.seed + "|" + name + "|" + seedEpoch,
  });
}
export async function buildBroadcastReference(manifest, bytes) {
  const n = manifest?.sample_count,
    width = manifest?.receiver_samples;
  if (
    manifest?.schedule !== "ends_at_epoch_tick" ||
    manifest.datatype !== "ci16_le" ||
    manifest.sample_rate_hz !== rate ||
    !Number.isSafeInteger(n) ||
    !Number.isSafeInteger(width) ||
    width < 8 ||
    width > n ||
    !(bytes instanceof Uint8Array) ||
    bytes.length !== 4 * n ||
    !/^[a-f0-9]{128}$/.test(manifest.source_sha512) ||
    !manifest.source_spans?.length ||
    !manifest.source_spans.every(
      (s) =>
        Number.isSafeInteger(s.first_complex_sample) &&
        s.first_complex_sample >= 0 &&
        Number.isSafeInteger(s.sample_count) &&
        s.sample_count > 0,
    ) ||
    manifest.source_spans.reduce((sum, s) => sum + s.sample_count, 0) !== n
  )
    throw Error("独立播发参考的采样格式或原始区间无效");
  const sha = Array.from(
    new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
    (b) => b.toString(16).padStart(2, "0"),
  ).join("");
  if (sha !== manifest.sha256) throw Error("独立播发参考的 SHA-256 不匹配");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const words = new Int16Array(n * 2);
  const heads = new Int32Array(65536).fill(-1),
    next = new Int32Array(n - 7);
  let key = 0;
  for (let j = 0; j < n; j++) {
    const i = (words[2 * j] = view.getInt16(j * 4, true));
    const q = (words[2 * j + 1] = view.getInt16(j * 4 + 2, true));
    key = ((key << 2) | signs(i, q)) & 65535;
    if (j >= 7) {
      next[j - 7] = heads[key];
      heads[key] = j - 7;
    }
  }
  return {
    sha,
    donorSha512: manifest.source_sha512,
    n,
    width,
    words,
    heads,
    next,
    motionIndex: magnitudeIndex(words),
  };
}
export async function loadBroadcastReference(archive) {
  if (
    !archive.broadcast ||
    archive.broadcast.source_sha512 !== archive.pulse?.dataset_sha512
  )
    throw Error("缺少同源的独立播发参考");
  const response = await fetch(
    new URL("./broadcast-reference.ci16le", import.meta.url),
  );
  if (!response.ok) throw Error("无法读取独立播发参考 IQ");
  return buildBroadcastReference(
    archive.broadcast,
    new Uint8Array(await response.arrayBuffer()),
  );
}

export function sampleBroadcast(...args) {
  return prepareBroadcast(...args).frame;
}

// The virtual transmitter keeps the propagation parameters. The receiver
// receives only the quantized port samples and the declared capture timing.
export function prepareBroadcast(
  epoch,
  toENU,
  state,
  settings,
  ref,
  epochTick,
) {
  if (!ref || !Number.isSafeInteger(epochTick) || !canonicalUtc(epoch?.utc))
    throw Error("缺少已校验的虚拟播发时标或参考 IQ");
  if (
    !Number.isFinite(settings.bias) ||
    !Number.isFinite(settings.sigma) ||
    settings.sigma < 0 ||
    settings.seed == null
  )
    throw Error("缺少虚拟接收时钟或测距误差设置");
  const samples = ref.width,
    start = epochTick - Math.floor(samples / 2),
    txStart = epochTick - ref.n;
  const aperture = settings.aperture,
    origin = aperture ? aperture.position : state.position;
  const horizon = flightHorizon(toENU, origin);
  const unavailableLanes = [];
  const missingPortInputs = (settings.transmitters ?? []).filter(
    (name) =>
      !settings.disabled?.has(name) &&
      !Object.hasOwn(epoch.positions_ecef_m, name),
  );
  const entries = Object.entries(epoch.positions_ecef_m).filter(([name]) => {
    if (!horizon) {
      unavailableLanes.push({
        object: name,
        reason: "缺少接收点的 WGS84 当地地平面",
      });
      if (!settings.disabled?.has(name)) missingPortInputs.push(name);
      return false;
    }
    if (!aperture) return true;
    const link = aperture.links.get(name),
      frequency = link?.modelDopplerHz;
    if (Number.isFinite(frequency) && Math.abs(frequency) < rate / 4)
      return true;
    unavailableLanes.push({
      object: name,
      reason: Number.isFinite(frequency)
        ? "频移超出接收机采集带宽"
        : "缺少同刻卫星或天线相位中心速度",
    });
    if (
      !settings.disabled?.has(name) &&
      link?.aboveHorizon !== false &&
      link?.front !== false &&
      link?.amplitude !== 0
    )
      missingPortInputs.push(name);
    return false;
  });
  const paths = [];
  const bytes = new Uint8Array(samples * entries.length * 4),
    out = new DataView(bytes.buffer);
  const lanes = entries.map(([name, xyz], lane) => {
    const los = toENU(xyz).map((v, i) => v - origin[i]),
      range = Math.hypot(...los);
    const link = aperture?.links.get(name);
    if (
      !(range > 0) ||
      !Number.isFinite(range) ||
      (aperture && (!link || !Number.isFinite(link.amplitude)))
    )
      throw Error("缺少有效的传播距离或天线响应");
    const front = aperture ? link.front : dot(los, state.basis[2]) < 0;
    if (!settings.disabled?.has(name) && horizon.lookAt(xyz)?.elevation_rad > 0 && front) {
      const delay = virtualDelayTicks(range, settings, name, epoch.utc);
      const gain = aperture ? link.amplitude : 1;
      const phaseAtLatch = aperture
        ? -2 * Math.PI * ((range / (c / aperture.frequencyHz)) % 1)
        : 0;
      const phaseStep = aperture
        ? (2 * Math.PI * link.modelDopplerHz) / rate
        : 0;
      paths.push({ lane, delay, gain, phaseAtLatch, phaseStep });
    }
    return { name };
  });
  const shortPort = antennaWindow(
    ref,
    paths,
    start - epochTick,
    samples,
    out,
    lanes.length,
  );
  const portBytes = missingPortInputs.length ? null : shortPort;
  const frame = {
    diagnostic: true,
    utc: epoch.utc,
    clock_id: "virtual-receiver",
    latch_tick: epochTick,
    start_tick: start,
    samples,
    datatype: "ci16_le",
    sample_rate_hz: rate,
    lanes,
    bytes,
    antenna_port: {
      diagnostic: true,
      status: portBytes ? "available" : "unavailable",
      datatype: "ci16_le",
      sample_rate_hz: rate,
      start_tick: start,
      samples,
      bytes: portBytes,
      reference_sha256: ref.sha,
      donor_sha512: ref.donorSha512,
      reason: portBytes
        ? null
        : "同频合成缺少传播输入：" + missingPortInputs.join("、"),
    },
    broadcast: { start_tick: txStart, reference_sha256: ref.sha },
    sigma_m: Math.hypot(settings.sigma, c / rate / Math.sqrt(12)),
    ...(!aperture && unavailableLanes.length && { unavailable_lanes: unavailableLanes }),
    ...(aperture && {
      waveform_mode: "doppler_template",
      unavailable_lanes: unavailableLanes,
      relative_threshold_db: aperture.thresholdDb,
      diagnostic_frequency_hz: aperture.frequencyHz,
      carrier_source: "user_supplied",
      rf_carrier_hz: null,
    }),
  };
  async function samplePortHistory(signal) {
    if (!portBytes) throw Error(frame.antenna_port.reason);
    const count = start + samples - txStart;
    const history = new Uint8Array(4 * count);
    // Keep scratch memory bounded and let the browser paint during synthesis.
    const chunk = 32768;
    let lastYield = performance.now();
    for (let j = 0; j < count; j += chunk) {
      signal?.throwIfAborted();
      const length = Math.min(count - j, chunk);
      history.set(antennaWindow(ref, paths, j - ref.n, length), 4 * j);
      if (performance.now() - lastYield >= 12) {
        await new Promise((resume) => setTimeout(resume, 0));
        lastYield = performance.now();
      }
    }
    return history;
  }
  return { frame, samplePortHistory };
}

function antennaWindow(
  ref,
  paths,
  offset,
  samples,
  lanes = null,
  laneCount = 0,
) {
  const incident = new Float64Array(2 * samples);
  for (const { lane, delay, gain, phaseAtLatch, phaseStep } of paths) {
    const first = ref.n + offset - delay;
    for (
      let j = Math.max(0, -first);
      j < Math.min(samples, ref.n - first);
      j++
    ) {
      const at = 2 * (first + j);
      const phase = phaseAtLatch + phaseStep * (offset + j);
      const a = gain * Math.cos(phase),
        b = gain * Math.sin(phase);
      const i = a * ref.words[at] - b * ref.words[at + 1];
      const q = b * ref.words[at] + a * ref.words[at + 1];
      incident[2 * j] += i;
      incident[2 * j + 1] += q;
      if (lanes) {
        const dst = 4 * (j * laneCount + lane);
        lanes.setInt16(dst, adc(i), true);
        lanes.setInt16(dst + 2, adc(q), true);
      }
    }
  }
  const bytes = new Uint8Array(4 * samples),
    out = new DataView(bytes.buffer);
  for (let j = 0; j < incident.length; j++)
    out.setInt16(2 * j, adc(incident[j]), true);
  return bytes;
}

const adc = (value) => Math.max(-32768, Math.min(32767, Math.round(value)));

// Test one anonymous template directly against the port. A compatible window
// does not identify its emitter: multiple coherent copies may be identical.
export function inspectAntennaPort(port, ref) {
  const result = {
    source_identity: null,
    simultaneous_satellite_count: null,
    template_start_sample: null,
    reason: "共用参考波形未携带可区分各模拟发射机的身份",
  };
  if (
    !ref ||
    port?.diagnostic !== true ||
    port.status !== "available" ||
    port.reference_sha256 !== ref.sha ||
    port.datatype !== "ci16_le" ||
    port.sample_rate_hz !== rate ||
    port.samples !== ref.width ||
    !(port.bytes instanceof Uint8Array) ||
    port.bytes.length !== 4 * ref.width
  )
    return {
      ...result,
      status: "unavailable",
      reason: port?.reason || "缺少可检验的单天线 IQ 或对应的播发参考",
    };
  const data = new DataView(
    port.bytes.buffer,
    port.bytes.byteOffset,
    port.bytes.byteLength,
  );
  const iq = Int16Array.from({ length: 2 * ref.width }, (_, i) =>
    data.getInt16(2 * i, true),
  );
  const match = matchDopplerWindow(iq, ref, 0, rate);
  return {
    ...result,
    status: match ? "template_compatible" : "no_unique_match",
    template_start_sample: match?.start ?? null,
  };
}

// A run of 8 nonzero complex samples supplies 16 signs preserved by a positive
// gain and quantization. It only indexes candidates; all I/Q words must agree.
function matchReference(iq, ref, scaled, threshold) {
  let key = 0,
    run = 0,
    offset = -1;
  for (let j = 0; j < iq.length / 2; j++) {
    const i = iq[2 * j],
      q = iq[2 * j + 1];
    if (i === 32767 || q === 32767 || i === -32768 || q === -32768) return null;
    if (offset !== -1) continue;
    run = i && q ? run + 1 : 0;
    key = ((key << 2) | signs(i, q)) & 65535;
    if (run === 8) offset = j - 7;
  }
  if (offset < 0) return null;
  let found = null;
  for (let at = ref.heads[key]; at !== -1; at = ref.next[at]) {
    const start = at - offset;
    if (start < 0 || start + iq.length / 2 > ref.n) continue;
    let lo = 0,
      hi = Infinity,
      ok = true;
    for (let j = 0; j < iq.length; j++) {
      const x = ref.words[2 * start + j],
        y = iq[j];
      if (!scaled || x === 0) {
        if (x !== y) {
          ok = false;
          break;
        }
      } else {
        const a = (y - 0.5) / x,
          b = (y + 0.5) / x;
        lo = Math.max(lo, Math.min(a, b));
        hi = Math.min(hi, Math.max(a, b));
        if (lo > hi) {
          ok = false;
          break;
        }
      }
    }
    if (!ok) continue;
    if (
      scaled &&
      hi === lo &&
      !iq.every((y, j) => Math.round(lo * ref.words[2 * start + j]) === y)
    )
      continue;
    if (found) return null;
    found = { start, lo, hi };
  }
  return found && (!scaled || found.lo >= threshold) ? found : null;
}

export function receiveBroadcastFrame(frame, ref, epoch, toENU) {
  const tx = frame?.broadcast,
    lanes = frame?.lanes;
  if (
    !ref ||
    !tx ||
    !epoch?.utc ||
    !epoch.positions_ecef_m ||
    frame.utc !== epoch.utc ||
    frame.diagnostic !== true ||
    frame.clock_id !== "virtual-receiver" ||
    frame.datatype !== "ci16_le" ||
    frame.sample_rate_hz !== rate ||
    frame.samples !== ref.width ||
    !Number.isSafeInteger(frame.latch_tick) ||
    !Number.isSafeInteger(frame.start_tick) ||
    !(
      frame.start_tick <= frame.latch_tick &&
      frame.latch_tick < frame.start_tick + frame.samples
    ) ||
    !Number.isSafeInteger(tx.start_tick) ||
    tx.start_tick !== frame.latch_tick - ref.n ||
    tx.reference_sha256 !== ref.sha ||
    !Number.isFinite(frame.sigma_m) ||
    frame.sigma_m <= 0 ||
    !Array.isArray(lanes) ||
    lanes.some((l) => !l?.name || Object.hasOwn(l, "tx_tick")) ||
    new Set(lanes.map((l) => l.name)).size !== lanes.length ||
    !(frame.bytes instanceof Uint8Array) ||
    frame.bytes.length !== lanes.length * frame.samples * 4
  )
    return [];
  const motion = frame.waveform_mode === "doppler_template";
  const scaled = motion || frame.waveform_mode === "scaled_template";
  if (
    scaled
      ? frame.carrier_source !== "user_supplied" ||
        !Number.isFinite(frame.relative_threshold_db) ||
        !(
          frame.diagnostic_frequency_hz >= 10.7e9 &&
          frame.diagnostic_frequency_hz <= 12.7e9
        )
      : (frame.waveform_mode != null &&
          frame.waveform_mode !== "exact_template") ||
        (frame.carrier_source != null &&
          frame.carrier_source !== "unavailable") ||
        frame.relative_threshold_db != null ||
        frame.diagnostic_frequency_hz != null
  )
    return [];
  const view = new DataView(
    frame.bytes.buffer,
    frame.bytes.byteOffset,
    frame.bytes.byteLength,
  );
  const threshold = scaled ? 10 ** (frame.relative_threshold_db / 20) : 0;
  return lanes.flatMap(({ name }, lane) => {
    const xyz =
      Object.hasOwn(epoch.positions_ecef_m, name) &&
      epoch.positions_ecef_m[name];
    if (!Array.isArray(xyz) || xyz.length !== 3 || !xyz.every(Number.isFinite))
      return [];
    const iq = new Int16Array(frame.samples * 2);
    for (let j = 0; j < frame.samples; j++) {
      const at = (j * lanes.length + lane) * 4;
      iq[j * 2] = view.getInt16(at, true);
      iq[j * 2 + 1] = view.getInt16(at + 2, true);
    }
    const match = motion
      ? matchDopplerWindow(iq, ref, threshold, rate)
      : matchReference(iq, ref, scaled, threshold);
    if (!match) return [];
    const ticks = frame.start_tick - (tx.start_tick + match.start);
    if (!Number.isSafeInteger(ticks) || ticks <= 0) return [];
    return [
      {
        name,
        utc: frame.utc,
        latch_tick: frame.latch_tick,
        clock_id: frame.clock_id,
        reference_sample: match.start,
        satellite_enu_m: toENU(xyz),
        satellite_ecef_m: xyz.slice(),
        pseudorange_m: ticks * (c / rate),
        sigma_m: frame.sigma_m,
        ...(scaled && { fitted_template_scale_bounds: [match.lo, match.hi] }),
        ...(motion && { iq_frequency_shift_hz_bounds: match.frequencyBounds }),
      },
    ];
  });
}
