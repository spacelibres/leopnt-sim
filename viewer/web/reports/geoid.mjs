// EGM2008 vertical datum for the joint Earth state. The small globe mesh is
// display-only; height queries always read original 2.5' NGA Float32 nodes.
const A = 6378137,
  F = 1 / 298.257223563,
  E2 = F * (2 - F);
// Minimum meridional radius of curvature of the WGS84 ellipsoid (metres).
export const minimumCurvatureRadiusM = A * (1 - E2);
const ROWS = 4321,
  COLS = 8640,
  TILE = 256,
  ACROSS = Math.ceil(COLS / TILE);
const SOURCE_HASH =
  "4191d471eefebf24091b56dbc604353cb3b8cf8cc70e448bb9ae56a272bef17a";
// The index binds tile ranges and per-tile digests to the verified source.
const INDEX_HASH =
  "544c2b151ff1966b554782efe52c19e39730ed874034b49c2517925371188f14";
const MODEL_PATH = new URL("./egm2008/", import.meta.url);

export function geodetic(ecef) {
  if (!Array.isArray(ecef) || ecef.length !== 3 || !ecef.every(Number.isFinite))
    return null;
  const [x, y, z] = ecef,
    p = Math.hypot(x, y);
  if (p === 0 && z === 0) return null;
  let latitude = Math.atan2(z, p * (1 - E2));
  for (let i = 0; i < 16; i++) {
    const s = Math.sin(latitude),
      n = A / Math.sqrt(1 - E2 * s * s);
    const next = Math.atan2(z + E2 * n * s, p);
    if (Math.abs(next - latitude) < 1e-15) {
      latitude = next;
      break;
    }
    latitude = next;
  }
  const s = Math.sin(latitude),
    c = Math.cos(latitude);
  return {
    lat: (latitude * 180) / Math.PI,
    lon: (Math.atan2(y, x) * 180) / Math.PI,
    h: p * c + z * s - A * Math.sqrt(1 - E2 * s * s),
  };
}

function stencil(lat, lon) {
  if (!Number.isFinite(lat) || Math.abs(lat) > 90 || !Number.isFinite(lon))
    return null;
  const x = ((((lon + 180) % 360) + 360) % 360) * 24,
    y = (90 - lat) * 24;
  const ix = Math.floor(x) % COLS,
    iy = Math.floor(y),
    dx = x - Math.floor(x),
    dy = y - iy;
  const nodes = [];
  for (const [row, wy] of [
    [iy, 1 - dy],
    [Math.min(iy + 1, ROWS - 1), dy],
  ])
    for (const [col, wx] of [
      [ix, 1 - dx],
      [(ix + 1) % COLS, dx],
    ]) {
      if (wx * wy === 0) continue;
      nodes.push({
        tile: Math.floor(row / TILE) * ACROSS + Math.floor(col / TILE),
        index: (row % TILE) * TILE + (col % TILE),
        weight: wx * wy,
      });
    }
  return nodes;
}

async function verify(bytes, hash) {
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  if (
    Array.from(digest, (v) => v.toString(16).padStart(2, "0")).join("") !== hash
  )
    throw Error("EGM2008 数据摘要不符");
}

// TIFF floating-point predictor 3 for the single 32-bit band. Each row
// contains four byte planes, most significant first, with horizontal deltas.
export async function decodeTile(packed, hash) {
  await verify(packed, hash);
  const stream = new Blob([packed])
    .stream()
    .pipeThrough(new DecompressionStream("deflate"));
  const bytes = new Uint8Array(await new Response(stream).arrayBuffer());
  if (bytes.length !== TILE * TILE * 4) throw Error("EGM2008 格网块不完整");
  const result = new Float32Array(TILE * TILE),
    bits = new Uint32Array(result.buffer);
  for (let y = 0; y < TILE; y++) {
    const row = y * TILE * 4;
    for (let i = 1; i < TILE * 4; i++) bytes[row + i] += bytes[row + i - 1];
    for (let x = 0; x < TILE; x++) {
      const i = row + x;
      bits[y * TILE + x] =
        (bytes[i] << 24) |
        (bytes[i + TILE] << 16) |
        (bytes[i + 2 * TILE] << 8) |
        bytes[i + 3 * TILE];
    }
  }
  return result;
}

export function geoidGrid(manifest, readRange, onChange = () => {}) {
  if (
    manifest?.sha256 !== SOURCE_HASH ||
    manifest.tiles?.length !== 578 ||
    manifest.size !== 80585622
  )
    throw Error("EGM2008 模型索引无效");
  const tiles = new Map(),
    inflight = new Map(),
    failed = new Map();
  function load(id) {
    if (tiles.has(id)) return Promise.resolve(true);
    if (failed.has(id)) return Promise.resolve(false);
    if (!inflight.has(id)) {
      const [start, count, hash] = manifest.tiles[id];
      const task = Promise.resolve()
        .then(() => readRange(start, count))
        .then((bytes) => decodeTile(bytes, hash))
        .then((data) => {
          tiles.set(id, data);
          return true;
        })
        .catch((e) => {
          failed.set(id, e.message);
          return false;
        })
        .finally(() => {
          inflight.delete(id);
          onChange();
        });
      inflight.set(id, task);
    }
    return inflight.get(id);
  }
  return {
    async prefetch(lat, lon) {
      const nodes = stencil(lat, lon);
      return (
        !!nodes &&
        (
          await Promise.all([...new Set(nodes.map((n) => n.tile))].map(load))
        ).every(Boolean)
      );
    },
    query(lat, lon) {
      const nodes = stencil(lat, lon);
      if (!nodes) return { value: null, reason: "大地经纬度无效" };
      let value = 0;
      for (const n of nodes) {
        if (failed.has(n.tile))
          return { value: null, reason: failed.get(n.tile) };
        if (!tiles.has(n.tile)) {
          load(n.tile);
          return { value: null, reason: "正在读取 EGM2008 原始格网" };
        }
        const v = tiles.get(n.tile)[n.index];
        if (!Number.isFinite(v))
          return { value: null, reason: "EGM2008 格网节点缺失" };
        value += n.weight * v;
      }
      return { value, reason: null };
    },
  };
}

export function verticalHeight(ecef, grid, missing = "缺少同刻三维位置") {
  const p = geodetic(ecef);
  const result = {
    model: "EGM2008",
    vertical_crs: "EPSG:3855",
    ellipsoid_height_m: p?.h ?? null,
    geoid_undulation_m: null,
    orthometric_height_m: null,
    field_provenance: {
      ellipsoid_height_m: p ? "derived" : "unavailable",
      geoid_undulation_m: "unavailable",
      orthometric_height_m: "unavailable",
      model_uncertainty_m: "unavailable",
    },
    model_uncertainty_m: null,
    model_uncertainty_reason: "未提供该点的模型不确定度",
    status: "unavailable",
    provenance: "unavailable",
    reason: missing,
  };
  if (!p) return result;
  const n = grid?.query(p.lat, p.lon);
  if (n?.value == null)
    return { ...result, reason: n?.reason ?? "缺少已验证的 EGM2008 格网" };
  return {
    ...result,
    status: "available",
    provenance: "derived",
    field_provenance: {
      ...result.field_provenance,
      geoid_undulation_m: "derived",
      orthometric_height_m: "derived",
    },
    geoid_undulation_m: n.value,
    orthometric_height_m: p.h - n.value,
    reason: "WGS84 椭球高减去 EGM2008 大地水准面起伏",
  };
}

async function openGeoid(onChange) {
  const res = await fetch(new URL("index.json", MODEL_PATH));
  if (!res.ok) throw Error("缺少 EGM2008 索引");
  const indexBytes = await res.arrayBuffer();
  await verify(indexBytes, INDEX_HASH);
  const manifest = JSON.parse(new TextDecoder().decode(indexBytes));
  let complete = null;
  const grid = geoidGrid(
    manifest,
    async (start, count) => {
      if (complete) return complete.slice(start, start + count);
      const response = await fetch(new URL("us_nga_egm08_25.tif", MODEL_PATH), {
        headers: { Range: "bytes=" + start + "-" + (start + count - 1) },
      });
      if (!response.ok) throw Error("EGM2008 模型文件不可用");
      const data = await response.arrayBuffer();
      if (response.status === 206 && data.byteLength === count) return data;
      if (response.status === 200 && data.byteLength === manifest.size) {
        await verify(data, manifest.sha256);
        complete = data;
        return data.slice(start, start + count);
      }
      throw Error("EGM2008 模型字节范围不匹配");
    },
    onChange,
  );
  return { grid, manifest };
}

export async function loadGeoidGrid() {
  return (await openGeoid()).grid;
}

export async function loadGeoid(onChange) {
  const { grid, manifest } = await openGeoid(onChange);
  try {
    const surface = await fetch(new URL("surface.f32le", MODEL_PATH));
    if (!surface.ok) throw Error("缺少全球大地水准面网格");
    const bytes = await surface.arrayBuffer();
    await verify(bytes, manifest.surface.sha256);
    if (bytes.byteLength !== 180 * 91 * 4) throw Error("全球面网格尺寸不符");
    const view = new DataView(bytes);
    return {
      grid,
      nodes: Float32Array.from({ length: 180 * 91 }, (_, i) =>
        view.getFloat32(i * 4, true),
      ),
    };
  } catch (error) {
    // The decimated render mesh is optional. Exact-height queries use only
    // the pinned tile index and independently verified source blocks.
    return { grid, nodes: null, surfaceError: error.message };
  }
}

function ellipsoidNormal(point) {
  if (Math.abs(point.lat) === 90) return [0, 0, Math.sign(point.lat)];
  const lat = (point.lat * Math.PI) / 180,
    lon = (point.lon * Math.PI) / 180;
  return [
    Math.cos(lat) * Math.cos(lon),
    Math.cos(lat) * Math.sin(lon),
    Math.sin(lat),
  ];
}

export function localHorizon(ecef) {
  const point = geodetic(ecef);
  if (!point) return null;
  const p = Math.hypot(ecef[0], ecef[1]);
  const up = ellipsoidNormal(point);
  // At a pole the drawing frame uses the Greenwich meridian. A physical
  // azimuth from geographic north is undefined there.
  const east = p ? [-ecef[1] / p, ecef[0] / p, 0] : [0, 1, 0];
  const north = [
    -up[2] * east[1],
    up[2] * east[0],
    up[0] * east[1] - up[1] * east[0],
  ];
  const axes = [east, north, up];
  return {
    axes,
    heightM: point.h,
    atPole: p === 0,
    lookAt(target) {
      if (
        !Array.isArray(target) ||
        target.length !== 3 ||
        !target.every(Number.isFinite)
      )
        return null;
      const ray = target.map((v, i) => v - ecef[i]);
      const range = Math.hypot(...ray);
      if (!(range > 0) || !Number.isFinite(range)) return null;
      const [e, n, u] = axes.map((axis) =>
        axis.reduce((sum, v, i) => sum + v * ray[i], 0),
      );
      const horizontal = Math.hypot(e, n);
      const reason =
        p === 0
          ? "地理极点没有唯一的正北方向"
          : horizontal <= 8 * Number.EPSILON * range
            ? "垂直来向没有可分辨的水平投影"
            : null;
      return {
        range_m: range,
        elevation_rad: Math.atan2(u, horizontal),
        azimuth_rad: reason
          ? null
          : (Math.atan2(e, n) + 2 * Math.PI) % (2 * Math.PI),
        azimuth_reason: reason,
      };
    },
  };
}

export function flightHorizon(frame, position) {
  return Array.isArray(position) &&
    position.length === 3 &&
    position.every(Number.isFinite)
    ? localHorizon(frame?.toECEF?.(position))
    : null;
}

// Signed fix minus reference, decomposed about the reference ellipsoid normal.
export function phaseCentreDifference(fix, reference) {
  const origin = geodetic(reference);
  if (
    !origin ||
    !Array.isArray(fix) ||
    fix.length !== 3 ||
    !fix.every(Number.isFinite)
  )
    return null;
  const delta = fix.map((x, i) => x - reference[i]);
  const normal = ellipsoidNormal(origin);
  const up = delta.reduce((sum, value, i) => sum + value * normal[i], 0);
  return {
    delta_ecef_m: delta,
    horizontal_m: Math.hypot(...delta.map((x, i) => x - up * normal[i])),
    up_m: up,
    separation_m: Math.hypot(...delta),
  };
}

// Intersections of the receiver's ellipsoidal normal with the two vertical
// reference surfaces. These are metric points for drawing the existing fix.
export function heightColumn(ecef, vertical, frame, constraint, projection) {
  const p = geodetic(ecef);
  if (!p || !Number.isFinite(vertical?.ellipsoid_height_m)) return null;
  // Without a scene transform the inset uses ENU at the selected point.
  // Its ellipsoidal normal is +Z, even at the poles or far from the launch site.
  const normal = frame ? frame.vectorToENU(ellipsoidNormal(p)) : [0, 0, 1];
  const fix = frame ? frame(ecef) : [0, 0, 0];
  const below = (distance) => fix.map((v, i) => v - distance * normal[i]);
  const column = {
    fix,
    ellipsoid: below(vertical.ellipsoid_height_m),
    geoid: Number.isFinite(vertical.orthometric_height_m)
      ? below(vertical.orthometric_height_m)
      : null,
  };
  const sigma = projection?.ellipsoidal_height_sigma_m;
  if (Number.isFinite(sigma) && sigma > 0) {
    column.heightSigmaBounds = [below(sigma), below(-sigma)];
    column.heightSigmaLabel = "伪距解椭球高 1σ · ±" + sigma.toFixed(2) + " m";
  }
  if (constraint) {
    const orthometric = constraint.datum === "EGM2008_orthometric";
    const h = orthometric
      ? vertical.orthometric_height_m
      : vertical.ellipsoid_height_m;
    if (
      Number.isFinite(h) &&
      (orthometric || constraint.datum === "WGS84_ellipsoid") &&
      Array.isArray(constraint.bounds_m) &&
      constraint.bounds_m.length === 2 &&
      constraint.bounds_m.every(Number.isFinite) &&
      constraint.bounds_m[0] <= constraint.bounds_m[1]
    ) {
      column.heightBounds = constraint.bounds_m.map((bound) =>
        below(h - bound),
      );
      column.heightLabel =
        (orthometric ? "独立正高范围" : "独立椭球高范围") +
        " · " +
        constraint.bounds_m.join(" 至 ") +
        " m";
      const ref = constraint.reference_bounds_m;
      if (
        Array.isArray(ref) &&
        ref.length === 2 &&
        ref.every(Number.isFinite) &&
        ref[0] <= ref[1]
      ) {
        column.referenceHeightBounds = ref.map((bound) => below(h - bound));
        column.referenceHeightLabel =
          "参考高程 · 本地尺投影 · " + ref.join(" 至 ") + " m";
      }
    }
  }
  return column;
}
