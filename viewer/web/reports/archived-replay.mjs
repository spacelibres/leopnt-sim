import { taiNanoseconds } from "./ocm-clock.mjs";
import { matchRecordingOrbits, orbitalStateKey, readReplayOrbits } from "./recording-sources.mjs";

const sha256 = /^[a-f0-9]{64}$/;
const tick = utc => taiNanoseconds(utc).toString();
const vector = v => Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
const rowBytes = 52;

async function readFile(path) {
  const res = await fetch(new URL(path, import.meta.url));
  if (res.status === 404 && path === "./replay-orbits/manifest.json") return res;
  if (!res.ok) throw Error("无法读取全星座轨道配对文件 " + path);
  return res;
}

async function verifiedFile(read, hash, suffix) {
  const buffer = await (await read("./replay-orbits/" + hash + suffix)).arrayBuffer();
  const actual = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", buffer)),
    x => x.toString(16).padStart(2, "0")).join("");
  if (actual !== hash) throw Error("全星座配对索引或历元样本 SHA-256 不符");
  return buffer;
}

export async function loadOrbitIndex(read = readFile) {
  const manifestFile = await read("./replay-orbits/manifest.json");
  // A static SPA host can serve its HTML entry point for a missing asset.
  const htmlFallback = manifestFile.headers?.get("content-type")?.includes("text/html") &&
    /^\s*<!doctype html\b/i.test(await manifestFile.clone().text());
  if (manifestFile.status === 404 || htmlFallback)
    return null;
  const [manifest, receipt] = await Promise.all([manifestFile.json(),
    read("./ocm-verification.json").then(response => response.json())]);
  if (!sha256.test(manifest.index_sha256) || !sha256.test(manifest.inventory_sha256) ||
      manifest.inventory_sha256 !== receipt?.downloaded_file_inventory?.sha256)
    throw Error("轨道配对索引与下载批次不符");
  const index = JSON.parse(new TextDecoder("utf-8", {fatal: true}).decode(
    await verifiedFile(read, manifest.index_sha256, ".json")));
  if (index?.schema !== "leopnt-replay-orbits/v1" || index.frame !== "ITRF2000" ||
      index.time_system !== "UTC" || index.ccsds_ocm_version !== "3.0" ||
      index.row_format !== "little-endian u32 source index, 3 f64 position (m), 3 f64 velocity (m/s)" ||
      !sha256.test(index.inventory_sha256) || index.inventory_sha256 !== receipt?.downloaded_file_inventory?.sha256 ||
      !Array.isArray(index.sources) || !index.sources.length || index.sources.length !== receipt.downloaded_objects)
    throw Error("轨道索引与下载批次、单位或坐标系不符");
  const names = new Set();
  const coverage = index.sources.map(s => {
    if (!/^STARLINK-[0-9]+$/.test(s.object) || names.has(s.object) ||
        !s.message_id?.startsWith(s.object + "_") || !sha256.test(s.sha256))
      throw Error("全星座配对索引缺少唯一轨道来源");
    names.add(s.object);
    const start = taiNanoseconds(s.start_utc), stop = taiNanoseconds(s.stop_utc);
    if (start > stop) throw Error("轨道覆盖区间无效");
    return {start, stop};
  });
  const epochs = new Map();
  for (const [utc, descriptor] of Object.entries(index.epochs)) {
    const time = tick(utc);
    if (epochs.has(time) || !sha256.test(descriptor.sha256) ||
        !Number.isSafeInteger(descriptor.rows) || descriptor.rows < 0 || descriptor.rows > names.size)
      throw Error("全星座配对历元重复或无效");
    epochs.set(time, {utc, ...descriptor});
  }
  const blocks = new Map();
  async function readEpoch(time) {
    if (blocks.has(time)) return blocks.get(time);
    const {sha256: digest, rows} = epochs.get(time);
    const buffer = await verifiedFile(read, digest, ".bin");
    if (buffer.byteLength !== rows * rowBytes) throw Error("全星座历元轨道样本长度不符");
    const view = new DataView(buffer), instant = BigInt(time);
    let previous = -1;
    for (let o = 0; o < view.byteLength; o += rowBytes) {
      const i = view.getUint32(o, true);
      if (i <= previous || i >= coverage.length || instant < coverage[i].start || instant > coverage[i].stop)
        throw Error("轨道样本缺少唯一对象或超出消息覆盖");
      for (let j = 0; j < 6; j++)
        if (!Number.isFinite(view.getFloat64(o + 4 + 8*j, true))) throw Error("轨道样本缺少有效位置或速度");
      previous = i;
    }
    blocks.set(time, view);
    return view;
  }
  function state(view, offset) {
    const six = Array.from({length: 6}, (_, j) => view.getFloat64(offset + 4 + 8*j, true));
    return [six.slice(0, 3), six.slice(3)];
  }
  return {index, manifest, names, epochs, readEpoch, state};
}

// Return only rows with an exact UTC and a validated source revision.
export async function flightOrbitRows(catalogue, utc) {
  const time = tick(utc);
  if (!catalogue?.epochs.has(time)) throw Error("缺少该飞行历元的已核验 OCM 状态");
  const view = await catalogue.readEpoch(time);
  const rows = [];
  for (let offset = 0; offset < view.byteLength; offset += rowBytes) {
    const source = catalogue.index.sources[view.getUint32(offset, true)];
    const [position, velocity] = catalogue.state(view, offset);
    rows.push({source, position, velocity});
  }
  return rows;
}

// Build a separate display input from the same verified archive blocks.
// A bracket is usable for an object only when both states share its source ID.
export async function displayOrbitAnchors(catalogue, firstUtc, lastUtc) {
  const first = tick(firstUtc), last = lastUtc && tick(lastUtc);
  if (!catalogue?.epochs.has(first) || (last && !catalogue.epochs.has(last))) return null;
  const [left, right] = await Promise.all([
    catalogue.readEpoch(first),
    last ? catalogue.readEpoch(last) : null,
  ]);
  const width = right ? 12 : 6;
  const states = new Float64Array((left.byteLength / rowBytes) * width);
  const names = [];
  let j = 0;
  for (let i = 0; i < left.byteLength; i += rowBytes) {
    const id = left.getUint32(i, true);
    if (right) {
      while (j < right.byteLength && right.getUint32(j, true) < id) j += rowBytes;
      if (j >= right.byteLength || right.getUint32(j, true) !== id) continue;
    }
    const offset = names.length * width;
    for (let k = 0; k < 6; k++) {
      states[offset + k] = left.getFloat64(i + 4 + 8 * k, true);
      if (right) states[offset + 6 + k] = right.getFloat64(j + 4 + 8 * k, true);
    }
    names.push(catalogue.index.sources[id].object);
  }
  return names.length ? { states: states.subarray(0, names.length * width), names } : null;
}

export async function archivedReplayOrbits(dataset, flight, supplied, read = readFile) {
  const catalogue = await loadOrbitIndex(read);
  if (!catalogue)
    return {orbits: [], audit: {status: "unavailable", provenance: "unavailable", inventory_sha256: null,
      index_sha256: null, archived_objects: null, searched_packet_epochs: null, searched_states: null,
      packet_epochs_outside_index: null, reason: flight ? "未安装全星座配对索引，配对范围仅含本架次和所选 OCM" :
        "未安装全星座配对索引，配对范围仅含所选 OCM"}};
  const {index, manifest, names, epochs, readEpoch, state} = catalogue;
  const windows = new Map();
  for (const w of dataset.windows) for (const r of w.verified_code5_records) {
    if (!r.message_utc || !vector(r.satellite_position_ecef_m) || !vector(r.satellite_velocity_ecef_m_s)) continue;
    const time = tick(r.message_utc);
    if (!windows.has(time)) windows.set(time, new Set());
    windows.get(time).add(orbitalStateKey(r.satellite_position_ecef_m, r.satellite_velocity_ecef_m_s));
  }
  // A supplied OCM may identify a recording outside the indexed flight times.
  // In that case look for its object's independently published flight states.
  const wanted = new Set();
  for (const s of supplied) for (const [utc, [p, v]] of Object.entries(s.states)) {
    if (vector(p) && vector(v) && windows.get(tick(utc))?.has(orbitalStateKey(p, v.map(Math.fround))))
      wanted.add(s.object);
  }
  const orbits = new Map();
  function retain(i, time, pv) {
    const s = index.sources[i];
    if (!orbits.has(i)) orbits.set(i, {...s, file: "归档 OCM · " + s.object + ".txt", states: {}});
    orbits.get(i).states[epochs.get(time).utc] = pv;
  }
  let searched = 0, searchedStates = 0;
  for (const [time, keys] of windows) {
    if (!epochs.has(time)) continue;
    const view = await readEpoch(time);
    searched++;
    searchedStates += view.byteLength / rowBytes;
    for (let o = 0; o < view.byteLength; o += rowBytes) {
      const [p, v] = state(view, o);
      if (!keys.has(orbitalStateKey(p, v.map(Math.fround)))) continue;
      const i = view.getUint32(o, true);
      wanted.add(index.sources[i].object);
      retain(i, time, [p, v]);
    }
  }
  const pinned = new Set(flight?.sources.map(s => s.object));
  const targets = new Set([...wanted].filter(name => !pinned.has(name) && names.has(name)));
  if (targets.size && flight) for (const e of flight.epochs) {
    const time = tick(e.utc);
    if (!epochs.has(time)) continue;
    const view = await readEpoch(time);
    for (let o = 0; o < view.byteLength; o += rowBytes) {
      const i = view.getUint32(o, true);
      if (targets.has(index.sources[i].object)) retain(i, time, state(view, o));
    }
  }
  return {orbits: [...orbits.values()], audit: {provenance: "derived", inventory_sha256: index.inventory_sha256,
    index_sha256: manifest.index_sha256, archived_objects: names.size,
    searched_packet_epochs: searched, searched_states: searchedStates, packet_epochs_outside_index: windows.size - searched,
    status: searchedStates ? "available" : "unavailable", reason: searchedStates ? null :
      windows.size ? "归档索引缺少报文同刻的轨道原文样本" : "缺少同时提供 UTC、位置和速度的完整报文"}};
}

// Attach orbit evidence to individual blind-decoded packets. A state match
// supplies no receiver clock, pseudorange, simultaneous lock, or aircraft pose.
export async function checkRecordingOrbits(module, dataset, ocmFiles, read = readFile) {
  const records = dataset.windows.flatMap(w => w.verified_code5_records);
  if (!records.length) return;
  const times = [...new Set(records.map(r => r.message_utc).filter(Boolean))];
  try {
    const supplied = await readReplayOrbits(module, ocmFiles, times);
    const {orbits, audit} = await archivedReplayOrbits(dataset, null, supplied, read);
    dataset.orbit_search = {...audit, supplied_ocms: supplied.map(s => ({
      file: s.file, object: s.object, message_id: s.message_id, sha256: s.sha256,
    }))};
    for (const {record, origin, reason} of matchRecordingOrbits(dataset, [...orbits, ...supplied])) {
      record.ocm_match = origin ? {
        status: "available", provenance: "derived", object: origin.object,
        message_id: origin.message_id, sha256: origin.sha256, source: origin.location,
        state_utc: origin.utc, reason: null,
      } : {status: "unavailable", provenance: "unavailable", object: null, reason};
    }
  } catch (e) {
    const reason = "轨道核对未完成 · " + e.message;
    dataset.orbit_search = {status: "unavailable", provenance: "unavailable", reason,
      inventory_sha256: null, index_sha256: null, archived_objects: null, searched_packet_epochs: null,
      searched_states: null, packet_epochs_outside_index: null};
    for (const r of records)
      r.ocm_match = {status: "unavailable", provenance: "unavailable", object: null, reason};
  }
}
