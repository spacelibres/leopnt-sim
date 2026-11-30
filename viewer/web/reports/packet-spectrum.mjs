// Same two-sided density estimator as the reference recording's waterfall.
// A physical recording without calibrated tuning keeps its baseband axis.
export function drawPacketSpectrum(svg, packet, end, port) {
  const density = packet?.density_count2_per_hz;
  const spec = end?.pss_spectrum_analysis;
  const rate = end?.sample_rate_hz;
  svg.replaceChildren();
  svg.setAttribute("viewBox", "0 0 260 56");
  svg.onpointermove =
    svg.onpointerdown =
    svg.onkeydown =
    svg.onblur =
    svg.onpointerleave =
      null;
  svg.removeAttribute("tabindex");
  svg.setAttribute("hidden", "");
  if (!packet) return;
  const node = (name, attrs, content) => {
    const el = document.createElementNS("http://www.w3.org/2000/svg", name);
    for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
    if (content != null) el.textContent = content;
    svg.append(el);
    return el;
  };
  svg.removeAttribute("hidden");
  if (
    !Array.isArray(density) ||
    spec?.window !== "periodic_hann" ||
    spec.frequency_order !== "ascending_from_negative_nyquist" ||
    density.length !== spec.fft_bins ||
    density.length < 2 ||
    !Number.isFinite(rate) ||
    rate <= 0 ||
    !density.every((v) => Number.isFinite(v) && v >= 0)
  ) {
    const reason =
      packet.missing_reason === "insufficient_contiguous_samples_after_pss"
        ? "功率谱不可用 · 同步峰后连续样点不足"
        : "功率谱不可用 · 缺少有效谱密度或分析参数";
    node("text", { x: 4, y: 24 }, reason);
    svg.setAttribute("aria-label", reason);
    return;
  }
  const bounds = end.diagnostic_rf_window_hz;
  const rf =
    end.diagnostic === true &&
    end.code5_bursts?.rf_reference === "complex_baseband_center" &&
    Array.isArray(bounds) &&
    bounds.length === 2 &&
    bounds.every(Number.isFinite) &&
    bounds[1] - bounds[0] === rate &&
    bounds[0] + rate / 2 === end.code5_bursts.diagnostic_frequency_hz;
  const lowHz = rf ? bounds[0] : -rate / 2;
  const title = rf ? "诊断射频" : "相对基带";
  const axis = (n) => (rf ? (n / 1e9).toFixed(3) : String(n / 1e6));
  svg.setAttribute(
    "aria-label",
    title + "功率谱密度，" + spec.window_samples + " 个同步峰起始样点",
  );
  const tooltip = node(
    "title",
    {},
    "周期 Hann 窗 · " +
      spec.window_samples +
      " 个连续 ADC 样点 · " +
      spec.fft_bins +
      " 点 FFT · dB 基准 1 计数²/Hz",
  );
  const x = (i) => 4 + (251 * i) / density.length;
  const levels = density.map((p) => (p > 0 ? 10 * Math.log10(p) : null));
  const finite = levels.filter((d) => d !== null);
  const top = finite.length ? Math.ceil(Math.max(...finite)) : null;
  const bottom = finite.length
    ? Math.min(Math.floor(Math.min(...finite)), top - 1)
    : null;
  const axisLabel = title + "功率谱 · " + (rf ? "GHz" : "MHz");
  const limitsLabel =
    top === null ? "全零 · 0 计数²/Hz" : bottom + " 至 " + top + " dB";
  const frequencyText = node("text", { x: 4, y: 9 }, axisLabel);
  const levelText = node(
    "text",
    { x: 256, y: 9, "text-anchor": "end" },
    limitsLabel,
  );
  const tracks = [
    {
      startHz: lowHz,
      stepHz: rate / density.length,
      count: density.length,
      firstIndex: null,
      top: 13,
      bottom: 42,
      heading: frequencyText,
      value: levelText,
      label: axisLabel,
      limits: limitsLabel,
      read: (i) => density[i].toPrecision(5) + " 计数²/Hz",
    },
  ];
  const pixel = (hz) => 4 + (251 * (hz - lowHz)) / rate;
  node("path", { class: "spectrum-grid", d: "M4 13V42H255 M129.5 13V42" });
  let path = "",
    connected = false;
  for (let i = 0; i < levels.length; i++) {
    if (levels[i] === null) {
      connected = false;
      continue;
    }
    const y = 42 - (28 * (levels[i] - bottom)) / (top - bottom);
    path += (connected ? "L" : "M") + x(i).toFixed(2) + " " + y.toFixed(2);
    connected = true;
  }
  if (path) node("path", { class: "spectrum-density", d: path });
  if (
    rf &&
    ["te10_at_pss_arrival", "te10_per_received_harmonic"].includes(
      end.code5_bursts.port_model,
    ) &&
    port?.diagnostic &&
    port.provenance === "derived" &&
    Array.isArray(port.relative_voltage) &&
    port.relative_voltage.length > 1 &&
    port.relative_voltage.every((v) => Number.isFinite(v) && v >= 0) &&
    port.lower_rf_hz >= lowHz &&
    port.upper_rf_hz <= lowHz + rate &&
    port.upper_rf_hz > port.lower_rf_hz
  ) {
    svg.setAttribute("viewBox", "0 0 260 91");
    const values = port.relative_voltage,
      min = Math.min(...values),
      max = Math.max(...values);
    const stepHz = (port.upper_rf_hz - port.lower_rf_hz) / (values.length - 1);
    const label = "有限元端口 · 相对正面电压";
    const limits =
      values[0].toFixed(5) + " → " + values.at(-1).toFixed(5) + " V/V";
    tracks.push({
      startHz: port.lower_rf_hz,
      stepHz,
      count: values.length,
      firstIndex: port.first_bin,
      top: 70,
      bottom: 89,
      heading: node("text", { x: 4, y: 66 }, label),
      value: node("text", { x: 256, y: 66, "text-anchor": "end" }, limits),
      label,
      limits,
      read: (i) => values[i].toPrecision(6) + " V/V",
    });
    const points = values.map((v, i) => {
      const frequency = port.lower_rf_hz + i * stepHz;
      const y = max === min ? 79 : 89 - (19 * (v - min)) / (max - min);
      return (i ? "L" : "M") + pixel(frequency).toFixed(2) + " " + y.toFixed(2);
    });
    const curve = node("path", { class: "spectrum-port", d: points.join("") });
    const hint = document.createElementNS(
      "http://www.w3.org/2000/svg",
      "title",
    );
    hint.textContent =
      "同一来向逐谐波的模型电压响应，低频端至高频端 " +
      (port.lower_rf_hz / 1e9).toFixed(6) +
      "–" +
      (port.upper_rf_hz / 1e9).toFixed(6) +
      " GHz。纵轴按本条响应范围绘制。";
    curve.append(hint);
  }
  for (const [fraction, anchor] of [
    [0, "start"],
    [0.5, "middle"],
    [1, "end"],
  ])
    node(
      "text",
      { x: 4 + 251 * fraction, y: 54, "text-anchor": anchor },
      axis(lowHz + rate * fraction),
    );
  const cursor = node("path", {
    class: "spectrum-cursor",
    visibility: "hidden",
  });
  const description = tooltip.textContent;
  let selected = null,
    active = tracks[0];
  function restoreLabels(track) {
    track.heading.textContent = track.label;
    track.value.textContent = track.limits;
  }
  function select(bin, track = active) {
    if (track !== active) restoreLabels(active);
    active = track;
    selected = Math.max(0, Math.min(track.count - 1, bin));
    const hz = track.startHz + selected * track.stepHz;
    const frequency = (hz / 1e6).toFixed(6) + " MHz";
    track.heading.textContent =
      track.firstIndex === null
        ? frequency
        : "k " + (track.firstIndex + selected) + " · " + frequency;
    track.value.textContent = track.read(selected);
    tooltip.textContent =
      track.label +
      " · " +
      track.heading.textContent +
      " · " +
      track.value.textContent;
    cursor.setAttribute(
      "d",
      "M" + pixel(hz) + " " + track.top + "V" + track.bottom,
    );
    cursor.setAttribute("visibility", "visible");
  }
  function reset() {
    restoreLabels(active);
    active = tracks[0];
    selected = null;
    tooltip.textContent = description;
    cursor.setAttribute("visibility", "hidden");
  }
  svg.setAttribute("tabindex", "0");
  svg.setAttribute(
    "aria-description",
    "点按曲线或用左右方向键逐格读取。" +
      (tracks.length > 1 ? "上下方向键切换实测频谱和模型谐波。" : ""),
  );
  svg.onblur = reset;
  svg.onpointerleave = () => {
    if (document.activeElement !== svg) reset();
  };
  svg.onkeydown = (e) => {
    if (tracks.length > 1 && ["ArrowDown", "ArrowUp"].includes(e.key)) {
      e.preventDefault();
      const next = tracks[e.key === "ArrowDown" ? 1 : 0];
      const hz =
        active.startHz + (selected ?? active.count / 2) * active.stepHz;
      select(Math.round((hz - next.startHz) / next.stepHz), next);
    } else if (["Home", "End", "ArrowLeft", "ArrowRight"].includes(e.key)) {
      e.preventDefault();
      select(
        e.key === "Home"
          ? 0
          : e.key === "End"
            ? active.count - 1
            : (selected ?? active.count / 2) +
              (e.key === "ArrowRight" ? 1 : -1),
      );
    }
  };
  svg.onpointermove = svg.onpointerdown = (e) => {
    const matrix = svg.getScreenCTM();
    if (!matrix) return;
    const pos = new DOMPoint(e.clientX, e.clientY).matrixTransform(
      matrix.inverse(),
    );
    const track = pos.y > 56 && tracks.length > 1 ? tracks[1] : tracks[0];
    const hz = lowHz + ((pos.x - 4) * rate) / 251;
    select(Math.round((hz - track.startHz) / track.stepHz), track);
  };
}
