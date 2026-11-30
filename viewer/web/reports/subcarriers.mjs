// File-relative synchronized complex symbols. The frequency reference is the
// receiver's corrected OFDM grid. No absolute RF, UTC or range is inferred.
const directory = new URL("./reference-symbols/", import.meta.url);
const hashPattern = /^[0-9a-f]{64}$/;
const firstBin = -512;
const width = 1024;
const emptyCentre = (k) => k >= -2 && k <= 1;
const pilot = (k) => (k >= -496 && k <= -489) || (k >= 488 && k <= 495);

export function verifySymbolIndex(meta, sourceHash) {
  if (meta?.schema !== "leopnt-subcarrier-symbols/v1")
    throw Error("无法识别子载波索引");
  if (meta.status !== "available")
    throw Error(meta.reason || "缺少校验通过的同步帧");
  if (
    !hashPattern.test(sourceHash) ||
    meta.source_sha256 !== sourceHash ||
    meta.source !== "Starlink_Downlink_IQ_250MSps.bin" ||
    meta.stage !== "synchronized_fft_divided_by_length_before_equalization" ||
    meta.unit !== "ADC_count" ||
    meta.grid_rate_hz !== 480000000 ||
    meta.fft_size !== 2048 ||
    meta.spacing_hz !== meta.grid_rate_hz / meta.fft_size
  )
    throw Error("子载波索引与录波或接收机处理参数不符");
  const { carriers, frames } = meta;
  if (
    !Array.isArray(carriers) ||
    carriers.length !== 1004 ||
    carriers.some(
      (k, i) =>
        !Number.isInteger(k) ||
        k < firstBin ||
        k >= firstBin + width ||
        emptyCentre(k) ||
        pilot(k) ||
        (i && k <= carriers[i - 1]),
    )
  )
    throw Error("非导频子载波映射不完整");
  if (
    !Array.isArray(frames) ||
    !frames.length ||
    frames.some(
      (f) =>
        !f ||
        !hashPattern.test(f.sha256) ||
        !Number.isInteger(f.counter) ||
        !Number.isInteger(f.fleet) ||
        f.first_slot !== 2 ||
        !Number.isInteger(f.last_slot) ||
        f.last_slot < f.first_slot ||
        f.last_slot > 301 ||
        f.complete !== (f.last_slot === 301) ||
        !Number.isFinite(f.pss_grid_sample),
    )
  )
    throw Error("同步帧索引不完整");
  return meta;
}
export async function readSymbols(frame, columns, bytes) {
  const rows = frame.last_slot - frame.first_slot + 1;
  if (bytes.byteLength !== rows * columns * 8)
    throw Error("帧内复数数据长度不符");
  if (!globalThis.crypto?.subtle) throw Error("浏览器无法校验子载波文件摘要");
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  if (
    Array.from(digest, (x) => x.toString(16).padStart(2, "0")).join("") !==
    frame.sha256
  )
    throw Error("帧内复数数据 SHA-256 不匹配");
  const v = new DataView(bytes),
    iq = new Float32Array(rows * columns * 2);
  let max = 0;
  for (let i = 0; i < iq.length; i += 2) {
    const a = v.getFloat32(i * 4, true),
      b = v.getFloat32(i * 4 + 4, true);
    if (!Number.isFinite(a) || !Number.isFinite(b))
      throw Error("帧中含有无效的复数符号");
    iq[i] = a;
    iq[i + 1] = b;
    max = Math.max(max, Math.hypot(a, b));
  }
  return { iq, max, rows };
}

function amplitudeMap(data, carriers, colors) {
  const surface = document.createElement("canvas");
  surface.width = width;
  surface.height = data.rows;
  const ctx = surface.getContext("2d");
  if (!ctx) throw Error("浏览器无法绘制子载波图");
  const image = ctx.createImageData(width, data.rows);
  for (let row = 0; row < data.rows; row++) {
    for (const [q, k] of carriers.entries()) {
      const index = 2 * (row * carriers.length + q);
      const level = data.max
        ? Math.hypot(data.iq[index], data.iq[index + 1]) / data.max
        : 0;
      const rgb = colors[Math.round(255 * level)];
      const pixel = 4 * (row * width + k - firstBin);
      image.data.set(rgb, pixel);
      image.data[pixel + 3] = 255;
    }
  }
  ctx.putImageData(image, 0, 0);
  return surface.toDataURL();
}

export function bindSubcarriers(sourceHash, colors) {
  const el = (id) => document.getElementById(id);
  const details = el("subcarriers"),
    status = el("sc-status"),
    figure = el("sc-figure"),
    controls = details.querySelector(".sc-controls"),
    frames = el("sc-frame"),
    slot = el("sc-slot"),
    carrier = el("sc-carrier"),
    image = el("sc-image"),
    marker = el("sc-marker"),
    series = el("sc-series");
  let index,
    current,
    samples,
    request,
    lastTrace = null;
  function display() {
    if (!samples) return;
    const k = carrier.valueAsNumber,
      s = slot.valueAsNumber;
    const q = index.carriers.indexOf(k);
    const valid =
      Number.isInteger(k) &&
      k >= firstBin &&
      k < firstBin + width &&
      Number.isInteger(s) &&
      s >= current.first_slot &&
      s <= current.last_slot;
    marker.hidden = !valid;
    if (valid) {
      marker.style.left = ((k - firstBin + 0.5) * 100) / width + "%";
      marker.style.top =
        ((s - current.first_slot + 0.5) * 100) / samples.rows + "%";
    }
    series.hidden = !valid || q < 0;
    if (series.hidden) {
      el("sc-cell").textContent = !valid
        ? "请输入帧内的整数时隙与子载波编号"
        : emptyCentre(k)
          ? "中心空载波 · 无非导频符号"
          : "边缘导频 · 无非导频符号";
      return;
    }
    const cols = index.carriers.length,
      row = s - current.first_slot;
    const n = 2 * (row * cols + q),
      a = samples.iq[n],
      b = samples.iq[n + 1];
    el("sc-cell").textContent =
      "时隙 " +
      s +
      " · k " +
      k +
      " · " +
      ((k * index.spacing_hz) / 1e6).toFixed(6) +
      " MHz（网格偏移） · I " +
      a.toFixed(3) +
      " · Q " +
      b.toFixed(3) +
      " · 幅度 " +
      Math.hypot(a, b).toFixed(3) +
      " 计数 · 相位 " +
      (a || b
        ? ((Math.atan2(b, a) * 180) / Math.PI).toFixed(2) + "°"
        : "不可用（零幅度）");
    const x = (r) =>
      samples.rows === 1 ? 450 : (r * 900) / (samples.rows - 1);
    if (lastTrace !== q) {
      let peak = 0;
      for (let r = 0; r < samples.rows; r++) {
        const n = 2 * (r * cols + q);
        peak = Math.max(
          peak,
          Math.abs(samples.iq[n]),
          Math.abs(samples.iq[n + 1]),
        );
      }
      for (const [lane, id] of ["sc-i", "sc-q"].entries()) {
        const path = Array.from({ length: samples.rows }, (_, r) => {
          const value = samples.iq[2 * (r * cols + q) + lane];
          return (
            (r ? "L" : "M") +
            x(r).toFixed(2) +
            " " +
            (48 - (peak ? (45 * value) / peak : 0)).toFixed(2)
          );
        });
        el(id).setAttribute("d", path.join(" "));
      }
      el("sc-series-title").textContent =
        "k " + k + " · 同步复基带序列 · 纵轴 ±" + peak.toFixed(2);
      lastTrace = q;
    }
    el("sc-cursor").setAttribute("d", "M" + x(row) + " 0v96");
  }
  async function load() {
    request?.abort();
    const controller = new AbortController();
    request = controller;
    figure.hidden = true;
    samples = null;
    lastTrace = null;
    carrier.disabled = slot.disabled = true;
    status.textContent = "正在读取同步复基带…";
    try {
      if (!index) {
        const res = await fetch(new URL("index.json", directory), {
          signal: controller.signal,
        });
        if (!res.ok) throw Error("缺少子载波索引");
        const meta = verifySymbolIndex(await res.json(), sourceHash);
        if (controller.signal.aborted) return;
        index = meta;
        frames.replaceChildren(
          ...index.frames.map(
            (f, i) =>
              new Option(
                f.counter +
                  " · " +
                  ((f.pss_grid_sample * 1000) / index.grid_rate_hz).toFixed(3) +
                  " ms" +
                  (f.complete ? "" : " · 截断"),
                String(i),
              ),
          ),
        );
        controls.hidden = false;
        carrier.value = index.carriers[0];
      }
      const frame = index.frames[frames.selectedIndex];
      const res = await fetch(new URL(frame.sha256 + ".cf32le", directory), {
        signal: controller.signal,
      });
      if (!res.ok) throw Error("缺少所选帧的复数样值");
      const decoded = await readSymbols(
        frame,
        index.carriers.length,
        await res.arrayBuffer(),
      );
      if (controller.signal.aborted) return;
      image.src = amplitudeMap(decoded, index.carriers, colors);
      await image.decode();
      if (controller.signal.aborted) return;
      current = frame;
      samples = decoded;
      slot.min = frame.first_slot;
      slot.max = frame.last_slot;
      if (
        !Number.isInteger(slot.valueAsNumber) ||
        slot.valueAsNumber < frame.first_slot ||
        slot.valueAsNumber > frame.last_slot
      )
        slot.value = frame.first_slot;
      el("sc-first").textContent = frame.first_slot;
      el("sc-last").textContent = frame.last_slot;
      el("sc-scale").textContent = "0–" + samples.max.toFixed(1) + " 计数";
      status.textContent =
        "fleet " +
        frame.fleet +
        " · 时隙 " +
        frame.first_slot +
        "–" +
        frame.last_slot +
        (frame.complete ? " · 完整帧" : " · 录波在帧内截断") +
        " · FFT 后、均衡前";
      carrier.disabled = slot.disabled = false;
      figure.hidden = false;
      display();
      if (details.open) details.scrollIntoView({ block: "nearest" });
    } catch (e) {
      if (!controller.signal.aborted)
        status.textContent = "子载波不可用 · " + e.message;
    }
  }
  frames.onchange = load;
  carrier.oninput = slot.oninput = display;
  image.onclick = (event) => {
    if (!samples) return;
    const r = image.getBoundingClientRect();
    carrier.value =
      firstBin +
      Math.max(
        0,
        Math.min(
          width - 1,
          Math.floor(((event.clientX - r.left) / r.width) * width),
        ),
      );
    slot.value =
      current.first_slot +
      Math.max(
        0,
        Math.min(
          samples.rows - 1,
          Math.floor(((event.clientY - r.top) / r.height) * samples.rows),
        ),
      );
    display();
  };
  image.onkeydown = (event) => {
    if (!samples) return;
    const step = {
      ArrowLeft: [-1, 0],
      ArrowRight: [1, 0],
      ArrowUp: [0, -1],
      ArrowDown: [0, 1],
    }[event.key];
    if (!step) return;
    event.preventDefault();
    carrier.value = Math.max(
      firstBin,
      Math.min(firstBin + width - 1, carrier.valueAsNumber + step[0]),
    );
    slot.value = Math.max(
      current.first_slot,
      Math.min(current.last_slot, slot.valueAsNumber + step[1]),
    );
    display();
  };
  details.hidden = false;
  details.ontoggle = () => {
    if (details.open) {
      if (!samples) load();
      details.scrollIntoView({ block: "start" });
    } else request?.abort();
  };
  if (location.hash === "#subcarriers") details.open = true;
}
