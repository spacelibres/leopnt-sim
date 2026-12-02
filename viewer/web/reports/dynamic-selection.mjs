// The diagnostic scheduler sees published emission states and the simulated
// mount. The receiver subsequently sees the quantized single-port IQ.
import {apertureAtEpoch, validArrivalHorizon} from "./antenna-fem.mjs";
import {flightOrbitRows} from "./archived-replay.mjs";

function geometryVolume(rows) {
  // Weighted design rows [east, north, up, clock]. The determinant is a
  // scheduling criterion only. The receiver computes its own rank and sigma.
  if (rows.length < 4) return 0;
  const a = Array.from({length: 4}, () => new Float64Array(4));
  for (const {direction, power} of rows) {
    const h = [...direction, 1];
    for (let i = 0; i < 4; i++) for (let j = 0; j <= i; j++)
      a[i][j] += power * h[i] * h[j];
  }
  let volume = 1;
  for (let i = 0; i < 4; i++) for (let j = 0; j <= i; j++) {
    let v = a[i][j];
    for (let k = 0; k < j; k++) v -= a[i][k] * a[j][k];
    if (i === j) {
      if (!(v > 0)) return 0;
      a[i][j] = Math.sqrt(v);
      volume *= v;
    } else a[i][j] = v / a[j][j];
  }
  return volume;
}

export function selectTrackingChannels(candidates, capacity, span, tracked = new Set(), missed = new Set()) {
  if (!Number.isSafeInteger(capacity) || capacity < 0 || !Number.isSafeInteger(span) || span < 1)
    throw Error("缺少有效的通道容量或报文时长");
  // A previously unsuccessful trial can be reacquired. Give other eligible
  // objects a turn when they can fill the complete bank on this new sky.
  const alternatives = candidates.filter(r => !missed.has(r.source.object));
  const pool = alternatives.length >= capacity ? alternatives : candidates;
  const rows = [...pool].sort((a,b) => a.tick - b.tick || a.source.object.localeCompare(b.source.object));
  const count = Math.min(rows.length, capacity);
  if (!count) return [];
  if (count === 1)
    return [rows.reduce((best, row) => {
      const keep = Number(tracked.has(row.source.object)) - Number(tracked.has(best.source.object));
      return keep > 0 || (!keep && row.power > best.power) ? row : best;
    })];
  // Maximize the minimum predicted spacing up to one complete allocation.
  // If the sky cannot separate all peaks, actual overlapping voltages still
  // go through the ordinary blind receiver.
  let low = 0, high = span;
  function earliest(gap) {
    const selected = [];
    for (const r of rows) {
      if (!selected.length || r.tick - selected.at(-1).tick >= gap) selected.push(r);
      if (selected.length === count) break;
    }
    return selected;
  }
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (earliest(mid).length === count) low = mid;
    else high = mid - 1;
  }
  const selected = earliest(low);
  // A coordinate exchange improves rank and angular spread while retaining
  // the IQ spacing. If geometry is singular, power resolves the tie.
  for (let i = 0; i < count; i++) {
    const others = selected.filter((_, j) => i !== j);
    let best = selected[i], volume = geometryVolume(selected);
    for (const r of rows) {
      if (others.some(other => other === r || Math.abs(other.tick - r.tick) < low)) continue;
      const candidate = geometryVolume([...others, r]);
      const keep = Number(tracked.has(r.source.object)) - Number(tracked.has(best.source.object));
      if ((candidate > 0 && !volume) || ((candidate > 0) === (volume > 0) &&
          (keep > 0 || (keep === 0 && (candidate > volume || (candidate === volume && r.power > best.power)))))) {
        best = r;
        volume = candidate;
      }
    }
    selected[i] = best;
  }
  return selected;
}

export async function scheduleFlightEpoch({catalogue, base, raw, frame, mount, model, mountAt,
    templates, previous = [], previousDecoded, disabled, cancelled = () => false,
    yieldToPage = true, modeledRows = null}) {
  if (!model || !mount || !mountAt || !templates?.length) throw Error("缺少动态选星所需的姿态、端口或已验证模板");
  const rate = base.broadcast.sample_rate_hz, samples = base.broadcast.sample_count;
  const spans = base.broadcast.source_spans?.map(s => s.sample_count);
  if (rate !== 250000000 || !Number.isSafeInteger(samples) || !spans?.length ||
      !spans.every(n => Number.isSafeInteger(n) && n > 0)) throw Error("缺少完整播发样点区间");
  const span = Math.max(...spans);
  const pinned = new Map(base.sources.map(s => [s.object, s]));
  const rows = modeledRows ?? await flightOrbitRows(catalogue, raw.utc);
  const candidates = [];
  let assessed = 0, passes = 0;
  const selectedLinks = new Map();
  for (let start = 0; start < rows.length; start += 128) {
    if (cancelled()) throw Error("飞行已更换");
    const block = rows.slice(start, start + 128);
    const epoch = {utc: raw.utc, positions_ecef_m: {}, velocities_ecef_m_s: {}};
    for (const r of block) {
      const name = r.source.object;
      // These objects use the exact pinned revision drawn on this flight's globe.
      if (modeledRows === null && pinned.has(name)) {
        r.source = pinned.get(name);
        r.position = raw.positions_ecef_m[name];
        r.velocity = raw.velocities_ecef_m_s?.[name];
      }
      if (r.position?.length !== 3 || r.velocity?.length !== 3) continue;
      epoch.positions_ecef_m[name] = r.position;
      epoch.velocities_ecef_m_s[name] = r.velocity;
    }
    const aperture = apertureAtEpoch(epoch, frame, mount, model, mountAt);
    for (const r of block) {
      const name = r.source.object, link = aperture.links.get(name);
      const rx = link?.pssReception;
      if (!validArrivalHorizon(rx) || !Number.isFinite(rx.amplitude)) continue;
      assessed++;
      if (!rx.aboveHorizon || !rx.front || rx.amplitude < 10 ** (aperture.thresholdDb / 20)) continue;
      passes++;
      const tick = Math.round(link.pssPath.transit_s * rate);
      if (disabled?.has(name) || tick < 0 || tick + span > samples) continue;
      candidates.push({...r, tick, power: rx.amplitude ** 2, direction: rx.direction});
      selectedLinks.set(name, link);
    }
    if (yieldToPage && start + block.length < rows.length)
      await new Promise(resolve => setTimeout(resolve, 0));
  }
  if (!assessed) throw Error("当前 OCM 历元缺少可核对的抵达姿态或门限");
  const missed = new Set(previous.filter(p => previousDecoded && !previousDecoded.has(p.object)).map(p => p.object));
  const selected = selectTrackingChannels(candidates, templates.length, span, previousDecoded ?? new Set(), missed);
  const names = new Set(selected.map(s => s.source.object));
  const slots = new Map(previous.filter(p => names.has(p.object)).map(p => [p.object, p.template]));
  const retained = new Set(slots.values());
  const free = templates.map(c => c.channel_id).filter(id => !retained.has(id));
  const assignments = selected.map(r => ({object: r.source.object, template: slots.get(r.source.object) ?? free.shift()}));
  const previousNames = new Set(previous.map(p => p.object));
  return {selected, assignments, links: new Map(selected.map(r => [r.source.object, selectedLinks.get(r.source.object)])),
    report: {diagnostic: true, provenance: "derived", utc: raw.utc, examined: rows.length, assessed,
      passed: passes, candidates: candidates.length, assignments,
      acquired: assignments.filter(p => !previousNames.has(p.object)).map(p => p.object),
      released: previous.filter(p => !names.has(p.object)).map(p => p.object)}};
}
