// A completed local receiver run supplies the payload. OCM is read only after
// decoding. Replay uses the flight's diagnostic RF, clock and antenna model.
import { taiNanoseconds } from "./ocm-clock.mjs";

const vector = v => Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
const digest = s => typeof s === "string" && /^[a-f0-9]{64}$/.test(s);
const tick = utc => taiNanoseconds(utc).toString();
const storageIndex = n => (Number.isSafeInteger(n) && n >= 0) ||
  (typeof n === "string" && /^\d+$/.test(n));

// Finite binary64 values have distinct round-trip strings except signed zero.
// Round the OCM velocity to binary32 at the call site, never the received one.
export const orbitalStateKey = (position, velocity) =>
  [...position, ...velocity].map(v => Object.is(v, -0) ? "-0" : String(v)).join(",");

export async function readReplayOrbits(module, files, times) {
  if (!files.length) return [];
  const decoder = new TextDecoder();
  let api, event;
  api = (await WebAssembly.instantiate(module, { receiver: {
    read_iq() { throw Error("轨道解析器不读取机载 IQ"); },
    output_line(p, n) { event = JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer, p, n))); },
  } })).exports;
  const prefix = new TextEncoder().encode(JSON.stringify(times));
  const sources = [];
  for (const file of files) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const ptr = api.reserve_request(prefix.length + 1 + bytes.length);
    const input = new Uint8Array(api.memory.buffer, ptr, prefix.length + 1 + bytes.length);
    input.set(prefix);
    input[prefix.length] = 0;
    input.set(bytes, prefix.length + 1);
    event = null;
    if (api.replay_orbit() || event?.event !== "replay_orbit")
      throw Error(file.name + " · " + (event?.reason ?? "缺少可核对的 OCM 原文"));
    sources.push({...event.source, file: file.name});
  }
  return sources;
}

// Both the receiver view and the flight replay use the same packet-level check.
export function matchRecordingOrbits(dataset, extra, archive = null) {
  const end = dataset.end;
  const epochs = [...(archive?.epochs ?? [])];
  if (archive?.code5_template_epoch) epochs.push(archive.code5_template_epoch);
  const states = new Map();
  function index(source, utc, position, velocity) {
    if (!digest(source?.sha256) || !source.message_id?.startsWith(source.object + "_") ||
        !vector(position) || !vector(velocity)) return;
    const key = tick(utc) + "/" + orbitalStateKey(position, velocity.map(Math.fround));
    if (!states.has(key)) states.set(key, new Map());
    states.get(key).set(source.sha256, {object: source.object, message_id: source.message_id,
      sha256: source.sha256, location: source.file ?? source.url, utc, position, velocity});
  }
  const pinned = new Map((archive?.sources ?? []).map(s => [s.object, s]));
  for (const e of epochs)
    for (const [name, p] of Object.entries(e.positions_ecef_m))
      index(pinned.get(name), e.utc, p, e.velocities_ecef_m_s?.[name]);
  for (const s of extra)
    for (const [utc, [p, v]] of Object.entries(s.states)) index(s, utc, p, v);

  const matches = [];
  for (const w of dataset.windows) for (const r of w.verified_code5_records) {
    const occurrence = {allocation_sha256: r.allocation_sha256 ?? null, fleet: r.fleet_number ?? null,
      message_utc: r.message_utc ?? null, storage_index: r.pss_sample?.storage_index ?? null,
      channel_index: r.channel_index ?? null};
    if (!/^[a-f\d]{16}$/i.test(r.retained_allocation?.h1_hex ?? "") ||
        !Array.isArray(r.retained_allocation?.codewords_hex) || !r.retained_allocation.codewords_hex.length ||
        !r.retained_allocation.codewords_hex.every(w => /^[a-f\d]{512}$/i.test(w)) ||
        !digest(r.allocation_sha256) || !r.message_utc ||
        !vector(r.satellite_position_ecef_m) || !vector(r.satellite_velocity_ecef_m_s) ||
        !storageIndex(occurrence.storage_index) || !Number.isInteger(occurrence.fleet) ||
        occurrence.fleet < 0 || occurrence.fleet > 32767 ||
        !Number.isSafeInteger(occurrence.channel_index) || occurrence.channel_index < 0 ||
        occurrence.channel_index >= end.channel_count) {
      matches.push({record: r, occurrence, origin: null, reason: "缺少完整码字、消息历元、星位速度或原录波样点"});
      continue;
    }
    const key = tick(r.message_utc) + "/" + orbitalStateKey(r.satellite_position_ecef_m, r.satellite_velocity_ecef_m_s);
    const hits = states.get(key);
    if (hits?.size !== 1) {
      matches.push({record: r, occurrence, origin: null, reason: hits?.size ? "多个 OCM 对象或版本匹配" : "无同历元、同位置和速度的 OCM 原文"});
      continue;
    }
    const [origin] = hits.values();
    matches.push({record: r, occurrence, origin, reason: null});
  }
  return matches;
}

export function recordingSources(dataset, archive, extra = []) {
  const end = dataset?.end;
  if (!/^[a-f0-9]{128}$/.test(end?.dataset_sha512 ?? "") || !digest(end.metadata_sha256) ||
      end.sample_rate_hz !== 250000000 || !Array.isArray(dataset.windows))
    throw Error("缺少完成解码的 250 MS/s 录波及文件摘要");
  const report = {diagnostic: true, provenance: "derived", filename: dataset.filename,
    dataset_sha512: end.dataset_sha512, metadata_sha256: end.metadata_sha256,
    evidence: {decoded: ["fleet", "retained allocation H1 and codewords"],
      derived: ["Code 5 UTC from GPS and LSK", "OCM association", "digests",
        "storage_index in complex sample groups including SigMF offset", "channel_index (zero based)"],
      measured: ["PSS peak used to identify the sample group"], fitted_nuisance: [],
      unavailable: ["hardware reception and positioning evidence require the original receiver timing observations"]},
    excluded: [], selected: []};
  const pinned = new Map(archive.sources.map(s => [s.object, s]));
  const groups = new Map(), fleetObjects = new Map();
  for (const {record: r, occurrence, origin, reason} of matchRecordingOrbits(dataset, extra, archive)) {
    if (!origin) {
      report.excluded.push({...occurrence, reason});
      continue;
    }
    const name = origin.object;
    if (!fleetObjects.has(r.fleet_number)) fleetObjects.set(r.fleet_number, new Set());
    fleetObjects.get(r.fleet_number).add(name);
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name).push({occurrence, origin, allocation: r.retained_allocation});
  }

  const channels = [], additions = new Map();
  for (const [name, records] of groups) {
    records.sort((a,b) => {
      const x = BigInt(a.occurrence.storage_index), y = BigInt(b.occurrence.storage_index);
      return x < y ? -1 : x > y ? 1 : 0;
    });
    const first = records[0];
    const {fleet, storage_index, allocation_sha256} = first.occurrence;
    let reason = null;
    if (records.some(r => r.occurrence.fleet !== fleet) || fleetObjects.get(fleet).size !== 1)
      reason = "录波中的 fleet 与所载 OCM 对象无法一一对应";
    else if (records.some(r => BigInt(r.occurrence.storage_index) === BigInt(storage_index) &&
        r.occurrence.allocation_sha256 !== allocation_sha256))
      reason = "最早样点对应多个不同的完整报文";
    if (!reason && !pinned.has(name)) {
      const times = new Set(archive.epochs.map(e => tick(e.utc)));
      const options = new Map(extra.filter(s => s.object === name &&
        Object.keys(s.states).some(utc => times.has(tick(utc)))).map(s => [s.sha256,s]));
      if (options.size === 1) additions.set(name, [...options.values()][0]);
      else reason = options.size ? "本次飞行的 OCM 版本有歧义" : "缺少本次飞行历元的 OCM 原文";
    }
    if (!reason && pinned.has(name) && !archive.epochs.some(e =>
      vector(e.positions_ecef_m[name]) && vector(e.velocities_ecef_m_s?.[name])))
      reason = "缺少本次飞行历元的 OCM 原文";
    if (reason) {
      for (const r of records) report.excluded.push({...r.occurrence, object:name, reason});
      continue;
    }
    const receipt = {...first.occurrence, object:name, utc:first.origin.utc,
      message_id:first.origin.message_id, ocm_sha256:first.origin.sha256, ocm_input:first.origin.location};
    report.selected.push(receipt);
    for (const r of records.slice(1)) report.excluded.push({...r.occurrence, object:name, reason:"该对象已选最早的完整报文"});
    channels.push({channel_id:name, allocation:first.allocation, origin:first.origin, receipt});
  }
  report.status = channels.length ? "available" : "unavailable";
  report.reason = channels.length ? null : "当前录波没有可与本次飞行配对的完整 Code 5 报文";
  return {report, channels, additions: [...additions.values()]};
}

export function replayFlightArchive(base, additions) {
  if (!additions.length) return {...base};
  const epochs = base.epochs.map(e => ({...e,
    positions_ecef_m: {...e.positions_ecef_m}, velocities_ecef_m_s: {...e.velocities_ecef_m_s}}));
  const byTime = new Map(epochs.map(e => [tick(e.utc), e]));
  const sources = [...base.sources];
  for (const {object, message_id, sha256, states} of additions) {
    if (sources.some(s => s.object === object)) throw Error("重复的飞行轨道来源 " + object);
    sources.push({object, message_id, sha256});
    for (const [utc, [position,velocity]] of Object.entries(states)) {
      const e = byTime.get(tick(utc));
      if (e) {
        e.positions_ecef_m[object] = position;
        e.velocities_ecef_m_s[object] = velocity;
      }
    }
  }
  return {...base, sources, epochs};
}
