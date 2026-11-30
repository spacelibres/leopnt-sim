import { bindSubcarriers } from "./subcarriers.mjs";
import { waterfallWindows } from "./capture-waterfall.mjs";
import { sameUtc } from "./ocm-clock.mjs";

// The build hook computes this raster from the named, digest-verified recording.
// No orbit, receiver solution or simulation clock is involved.
export function readWaterfall(buffer) {
  const bytes = new Uint8Array(buffer);
  const end = bytes.subarray(0, 4096).indexOf(10);
  if (end < 1) throw Error("缺少瀑布图文件头");
  const meta = JSON.parse(new TextDecoder().decode(bytes.subarray(0, end)));
  if (meta.schema !== "leopnt-reference-waterfall/v1")
    throw Error("瀑布图格式无法识别");
  if (meta.status !== "available") throw Error(meta.reason || "录波数据不可用");
  const {
    sample_count,
    row_samples,
    fft_bins,
    sample_rate_hz,
    window_samples,
    hop_samples,
  } = meta;
  const rows = sample_count / row_samples;
  if (
    meta.source !== "Starlink_Downlink_IQ_250MSps.bin" ||
    !/^[a-f0-9]{64}$/.test(meta.source_sha256) ||
    meta.density_unit !== "ADC_count^2/Hz" ||
    meta.time_origin !== "first_file_sample" ||
    ![
      sample_count,
      row_samples,
      fft_bins,
      sample_rate_hz,
      window_samples,
      hop_samples,
      rows,
    ].every((v) => Number.isSafeInteger(v) && v > 0) ||
    window_samples > fft_bins ||
    row_samples < window_samples ||
    (row_samples - window_samples) % hop_samples ||
    bytes.length - end - 1 !== rows * fft_bins * 4
  )
    throw Error("录波来源、采样参数或频谱长度不完整");
  const view = new DataView(buffer, end + 1);
  const power = new Float32Array(rows * fft_bins);
  let min = Infinity,
    max = 0;
  for (let i = 0; i < power.length; i++) {
    const value = view.getFloat32(4 * i, true);
    if (!Number.isFinite(value) || value < 0) throw Error("谱密度数据无效");
    power[i] = value;
    if (value > 0) min = Math.min(min, value);
    max = Math.max(max, value);
  }
  return {
    meta,
    rows,
    power,
    minDb: max ? 10 * Math.log10(min) : null,
    maxDb: max ? 10 * Math.log10(max) : null,
  };
}

// Map measured power to colour only. Cell values and readouts retain the
// original linear PSD, including a genuine zero.
const stops = [
  [16, 19, 53],
  [44, 54, 115],
  [25, 108, 144],
  [25, 165, 159],
  [132, 215, 141],
  [255, 232, 121],
];
function palette() {
  return Array.from({ length: 256 }, (_, i) => {
    const p = (i * (stops.length - 1)) / 255;
    const lo = Math.min(stops.length - 2, Math.floor(p));
    return stops[lo].map((v, c) =>
      Math.round(v + (stops[lo + 1][c] - v) * (p - lo)),
    );
  });
}
function ticks(container, start, end, divisions, side) {
  const labels = Array.from({ length: divisions + 1 }, (_, i) => {
    const span = document.createElement("span");
    span.textContent = String(start + ((end - start) * i) / divisions).replace(
      "-",
      "−",
    );
    span.style[side] = (i * 100) / divisions + "%";
    return span;
  });
  container.replaceChildren(...labels);
}
// The source receipt locates a time interval in the mixture. The pixels remain
// the measured PSD of its quantized ADC samples, including the shortened last row.
function markPortPeak(dialog, data, source) {
  const mark = dialog.querySelector(".wf-peak-track i"),
    caption = dialog.querySelector("#waterfall-peak");
  const { meta, rows } = data,
    end = source?.dataset?.end;
  const summary =
    source?.overlap ?? source?.dataset?.simulation_check?.port_overlap;
  const peak = summary?.first_peak;
  mark.hidden = caption.hidden = true;
  caption.textContent = "";
  if (
    end?.diagnostic !== true ||
    end.channel_count !== 1 ||
    meta.adc_channel_index !== 0 ||
    summary?.status !== "available" ||
    summary.diagnostic !== true ||
    !peak ||
    !/^[a-f0-9]{128}$/.test(end.dataset_sha512 ?? "") ||
    end.dataset_sha512 !== summary.dataset_sha512 ||
    !/^[a-f0-9]{64}$/.test(end.metadata_sha256 ?? "") ||
    end.metadata_sha256 !== summary.metadata_sha256 ||
    !sameUtc(end.code5_bursts?.utc, summary.epoch_utc) ||
    !(peak.sources?.length >= 4)
  )
    return;
  const first = BigInt(meta.storage_sample_start);
  const top = Math.max(0, Number(BigInt(peak.start_sample) - first));
  const bottom = Math.min(
    meta.covered_samples,
    Number(BigInt(peak.end_sample_exclusive) - first),
  );
  if (!(top < bottom)) return;
  const lastStart = (rows - 1) * meta.row_samples;
  const percent = (s) =>
    (100 / rows) *
    (s < lastStart
      ? s / meta.row_samples
      : rows - 1 + (s - lastStart) / (meta.covered_samples - lastStart));
  mark.style.top = percent(top) + "%";
  mark.style.height = percent(bottom) - percent(top) + "%";
  caption.textContent =
    "粉色括线 · 量化前 " +
    peak.sources.length +
    " 路首个重叠峰 · 文件样点 [" +
    peak.start_sample +
    ", " +
    peak.end_sample_exclusive +
    ") · " +
    peak.sources.join("、");
  mark.hidden = caption.hidden = false;
}
function draw(data, dialog, plot, source) {
  const { meta, rows, power, minDb, maxDb } = data;
  const local = meta.storage_sample_start != null;
  const {
    fft_bins: cols,
    sample_rate_hz: rate,
    row_samples: rowSamples,
  } = meta;
  plot.width = cols;
  plot.height = rows;
  const ctx = plot.getContext("2d");
  if (!ctx) throw Error("浏览器无法绘制二维频谱");
  const image = ctx.createImageData(cols, rows);
  const lut = palette();
  for (let i = 0; i < power.length; i++) {
    const fraction =
      maxDb === minDb
        ? 0.5
        : (10 * Math.log10(power[i]) - minDb) / (maxDb - minDb);
    const rgb =
      power[i] === 0
        ? [0, 0, 0]
        : lut[Math.max(0, Math.min(255, Math.round(fraction * 255)))];
    const p = 4 * i;
    image.data[p] = rgb[0];
    image.data[p + 1] = rgb[1];
    image.data[p + 2] = rgb[2];
    image.data[p + 3] = 255;
  }
  ctx.putImageData(image, 0, 0);
  markPortPeak(dialog, data, source);
  const durationMs = (meta.sample_count * 1000) / rate;
  ticks(
    dialog.querySelector(".wf-x-ticks"),
    -rate / 2e6,
    rate / 2e6,
    4,
    "left",
  );
  const yTicks = dialog.querySelector(".wf-y-ticks");
  const ms = (sample) => Number(((sample * 1000) / rate).toFixed(6));
  const rowEnd = (r) =>
    local && r === rows - 1 ? meta.covered_samples : (r + 1) * rowSamples;
  if (local) {
    const edges = new Set(
      Array.from({ length: 6 }, (_, i) => Math.round((i * rows) / 5)),
    );
    yTicks.replaceChildren(
      ...Array.from(edges, (r) => {
        const label = document.createElement("span");
        label.textContent = ms(r ? rowEnd(r - 1) : 0);
        label.style.top = (100 * r) / rows + "%";
        return label;
      }),
    );
  } else ticks(yTicks, 0, durationMs, 5, "top");
  dialog.querySelector(".wf-y-title").textContent = local
    ? "距本窗首样点（ms）"
    : "录波时间（ms）";
  dialog.querySelector(".wf-scale i").style.background =
    maxDb === null
      ? "#000"
      : "linear-gradient(to right," +
        stops.map((c) => "rgb(" + c.join(",") + ")").join(",") +
        ")";
  const limits = dialog.querySelector("#waterfall-limits");
  dialog.querySelector("#waterfall-zero").hidden =
    maxDb === null || !power.includes(0);
  limits.replaceChildren(
    ...(maxDb === null ? ["零功率"] : [minDb.toFixed(1), maxDb.toFixed(1)]).map(
      (txt) => {
        const span = document.createElement("span");
        span.textContent = txt;
        return span;
      },
    ),
  );
  dialog.querySelector("#waterfall-status").textContent =
    rate / 1e6 +
    " MS/s · " +
    meta.sample_count.toLocaleString("en-US") +
    (local ? " 个复样点 · 本窗 " : " 个复样点 · 全长 ") +
    durationMs +
    " ms";
  const method = dialog.querySelector("#waterfall-method");
  method.textContent =
    (local ? "常规谱行 " : "每行 ") +
    (rowSamples * 1000) / rate +
    " ms · Hann 窗 " +
    meta.window_samples +
    " 点 · 重叠 " +
    100 * (1 - meta.hop_samples / meta.window_samples) +
    "% · FFT " +
    cols +
    (local
      ? " 点。末行按实际完整 Hann 窗计算。频率相对复基带零频。"
      : " 点。时间从文件首样点起算。缺少接收 UTC 和绝对射频标定。");
  if (local && meta.covered_samples < meta.sample_count)
    method.textContent +=
      " 窗尾 " +
      (meta.sample_count - meta.covered_samples) +
      " 个样点不足下一完整分析窗。";
  method.title = local
    ? "交错采样窗 SHA-256 " + meta.window_sha256
    : "原始文件 SHA-256 " + meta.source_sha256;
  let col = Math.floor(cols / 2),
    row = 0;
  function inspect() {
    const value = power[row * cols + col];
    const rowMs = (rowSamples * 1000) / rate;
    dialog.querySelector("#waterfall-cell").textContent =
      (local ? ms(row * rowSamples) : (row * rowMs).toFixed(1)) +
      "–" +
      (local ? ms(rowEnd(row)) : ((row + 1) * rowMs).toFixed(1)) +
      " ms · " +
      (((col - cols / 2) * rate) / cols / 1e6).toFixed(3) +
      " MHz · " +
      (value ? (10 * Math.log10(value)).toFixed(2) + " dB" : "0 计数²/Hz") +
      (local
        ? " · 文件样点 [" +
          (BigInt(meta.storage_sample_start) + BigInt(row * rowSamples)) +
          ", " +
          (BigInt(meta.storage_sample_start) + BigInt(rowEnd(row))) +
          ")"
        : "");
  }
  plot.onpointermove = plot.onpointerdown = (event) => {
    const r = plot.getBoundingClientRect();
    col = Math.min(
      cols - 1,
      Math.max(0, Math.floor(((event.clientX - r.left) / r.width) * cols)),
    );
    row = Math.min(
      rows - 1,
      Math.max(0, Math.floor(((event.clientY - r.top) / r.height) * rows)),
    );
    inspect();
  };
  plot.onkeydown = (event) => {
    const step = {
      ArrowLeft: [-1, 0],
      ArrowRight: [1, 0],
      ArrowUp: [0, -1],
      ArrowDown: [0, 1],
    }[event.key];
    if (!step) return;
    event.preventDefault();
    col = Math.min(cols - 1, Math.max(0, col + step[0]));
    row = Math.min(rows - 1, Math.max(0, row + step[1]));
    inspect();
  };
  if (local) inspect();
}
export function bindWaterfall(getSource) {
  const dialog = document.getElementById("waterfall");
  const button = document.getElementById("open-waterfall");
  const figure = document.getElementById("waterfall-figure");
  const status = document.getElementById("waterfall-status");
  const slot = figure.querySelector("template");
  const plot = slot.content.firstElementChild;
  const windows = dialog.querySelector("#waterfall-window");
  const channels = dialog.querySelector("#waterfall-channel");
  const symbols = dialog.querySelector("#subcarriers");
  let source,
    reference,
    worker,
    generation = 0,
    boundSymbols = false;
  function reset() {
    generation++;
    worker?.terminate();
    worker = null;
    figure.hidden = true;
    dialog.querySelector(".wf-peak-track i").hidden = true;
    dialog.querySelector("#waterfall-peak").hidden = true;
    dialog.querySelector("#waterfall-peak").textContent = "";
    dialog.querySelector("#waterfall-method").textContent = "";
    dialog.querySelector("#waterfall-method").removeAttribute("title");
    dialog.querySelector("#waterfall-cell").textContent =
      "指向图中位置或使用方向键读取数值";
    symbols.open = false;
    symbols.hidden = true;
  }
  function display(data) {
    draw(data, dialog, plot, source);
    figure.hidden = false;
  }
  function analyze() {
    reset();
    const index = windows.selectedIndex,
      lane = channels.selectedIndex;
    const w = source.groups[index],
      end = source.dataset.end;
    const segment = w.capture_segment_sample_start;
    dialog.querySelector(".wf-source").textContent =
      (end.diagnostic ? "诊断录波 · " : "") +
      source.file.name +
      " · ADC " +
      (lane + 1) +
      " · 窗口首样点 " +
      w.sample_start +
      (segment == null ? "" : " · 采集段首样点 " + segment) +
      (w.metadata_at_segment_start_utc == null
        ? " · 段起点 UTC 未提供"
        : " · 段起点 UTC " + w.metadata_at_segment_start_utc) +
      (w.missing_samples_before_segment == null
        ? ""
        : " · 段前缺失 " + w.missing_samples_before_segment + " 个样点") +
      (w.metadata_center_frequency_hz == null
        ? ""
        : " · 声明中心频率 " + w.metadata_center_frequency_hz + " Hz");
    if (end.diagnostic && end.code5_bursts?.utc)
      dialog.querySelector(".wf-source").textContent +=
        " · 模拟发射 UTC " + end.code5_bursts.utc;
    status.textContent = "正在从当前 IQ 计算频谱并核对采样窗摘要…";
    const version = generation;
    try {
      worker = new Worker(new URL("./capture-waterfall.mjs", import.meta.url), {
        type: "module",
      });
      const fail = (reason) => {
        if (version !== generation) return;
        reset();
        status.textContent = "瀑布图不可用 · " + reason;
      };
      worker.onerror = (e) => fail(e.message);
      worker.onmessage = ({ data }) => {
        if (version !== generation) return;
        if (data.reason) return fail(data.reason);
        worker.terminate();
        worker = null;
        try {
          display(data.result);
        } catch (e) {
          fail(e.message);
        }
      };
      worker.postMessage({
        file: source.file,
        firstSample: source.dataset.windows[0].sample_start,
        window: w,
        channels: end.channel_count,
        lane,
        spec: end.pss_spectrum_analysis,
        rate: end.sample_rate_hz,
      });
    } catch (e) {
      reset();
      status.textContent = "瀑布图不可用 · " + e.message;
    }
  }
  windows.onchange = channels.onchange = analyze;
  async function open() {
    reset();
    if (!plot.isConnected) slot.after(plot);
    if (!dialog.open) dialog.showModal();
    source = getSource();
    const dataset = source?.dataset;
    if (dataset) source.groups = waterfallWindows(dataset);
    windows.parentElement.hidden = !(source?.groups?.length > 1);
    channels.parentElement.hidden = !(dataset?.end.channel_count > 1);
    if (source) {
      if (!source.file || !dataset?.windows.length) {
        dialog.querySelector(".wf-source").textContent = "当前接收机采集";
        status.textContent =
          "瀑布图不可用 · " +
          (source.reason ?? "当前没有已完成校验的 SigMF 采样窗");
        return;
      }
      windows.replaceChildren(
        ...source.groups.map(
          (w, i) =>
            new Option(i + 1 + " · 首样点 " + w.sample_start, String(i)),
        ),
      );
      channels.replaceChildren(
        ...Array.from(
          { length: dataset.end.channel_count },
          (_, i) => new Option("ADC " + (i + 1), String(i)),
        ),
      );
      windows.selectedIndex = source.groups.findIndex(
        (g) =>
          g.firstIndex <= source.windowIndex &&
          source.windowIndex < g.firstIndex + g.parts.length,
      );
      channels.selectedIndex = source.lane;
      analyze();
      return;
    }
    const version = generation;
    dialog.querySelector(".wf-source").textContent =
      "Starlink_Downlink_IQ_250MSps.bin";
    status.textContent = "正在读取录波频谱…";
    try {
      if (!reference) {
        const response = await fetch(
          new URL("./reference-waterfall.bin", import.meta.url),
        );
        if (!response.ok) throw Error("构建目录中缺少这份录波的频谱");
        const loaded = readWaterfall(await response.arrayBuffer());
        if (version !== generation) return;
        reference = loaded;
      }
      display(reference);
      if (!boundSymbols) {
        bindSubcarriers(reference.meta.source_sha256, palette());
        boundSymbols = true;
      }
      symbols.hidden = false;
      if (location.hash === "#subcarriers") symbols.open = true;
    } catch (e) {
      if (version === generation)
        status.textContent = "瀑布图不可用 · " + e.message;
    }
  }
  button.onclick = open;
  button.disabled = false;
  dialog.addEventListener("close", () => {
    if (dialog.open) return;
    reset();
    source = null;
    plot.remove();
    if (["#waterfall", "#subcarriers"].includes(location.hash))
      history.replaceState(
        history.state,
        "",
        location.pathname + location.search,
      );
    button.focus();
  });
  const route = () => {
    if (["#waterfall", "#subcarriers"].includes(location.hash)) open();
  };
  window.addEventListener("hashchange", route);
  route();
  return (waitingOnly = false) => {
    if (dialog.open && (!waitingOnly || (source && !source.file))) open();
  };
}
