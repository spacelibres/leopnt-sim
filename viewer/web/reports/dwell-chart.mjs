// All fixed-dwell streams accepted by the receiver are 250 MS/s (4 ns/tick).
export function firstFourSummary(scan) {
  if (!scan) return "此录波缺少固定驻留统计";
  if (scan.status !== "available")
    return "固定驻留仅解出 " + scan.arrivals.length + " 个不同 fleet";
  const order = "fleet " + scan.arrivals.map((a) => a.fleet_number).join(" → ");
  if (scan.span_samples == null)
    return order + " · 跨段首末峰间隔未知，缺少可用的原流样点编号";
  const ns = BigInt(scan.span_samples) * 4n;
  const ms =
    String(ns / 1000000n) + "." + String(ns % 1000000n).padStart(6, "0");
  return (
    order +
    " · 标称峰间隔 " +
    ms +
    " ms" +
    (BigInt(scan.missing_samples) > 0n
      ? " · 其间缺 " + scan.missing_samples + " 个样点"
      : "")
  );
}

// Each horizontal segment is a disjoint slice of stored single-ADC samples.
export function drawDwells(svg, report, tick) {
  svg.replaceChildren();
  svg.hidden = !report?.fixed_schedule?.dwells.length;
  svg.toggleAttribute("hidden", svg.hidden);
  if (svg.hidden) return;
  const item = (tag, attrs, content) => {
    const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [key, value] of Object.entries(attrs))
      node.setAttribute(key, value);
    if (content !== undefined) node.textContent = content;
    svg.append(node);
  };
  const rows = report.dwells;
  const fixed = report.fixed_schedule;
  const lo = fixed.dwells[0].file_start_sample,
    hi = fixed.dwells.at(-1).file_stop_sample_exclusive;
  const x = (n) => 4 + ((n - lo) / Math.max(1, hi - lo)) * 252;
  const summary = rows
    ? "按峰划窗 · " +
      rows.filter((r) => r.verified).length +
      "/" +
      rows.length +
      " 包 · " +
      report.distinct_decoded_fleets.length +
      " 颗"
    : "独立驻留采集";
  const scan = fixed.first_four_fleet_scan;
  const four = scan?.status === "available";
  const footerY = rows ? 58 : 33;
  svg.setAttribute("viewBox", "0 0 260 " + (footerY + (four ? 24 : 4)));
  svg.setAttribute(
    "aria-label",
    "固定驻留 " +
      fixed.distinct_decoded_fleets.length +
      " 颗。" +
      summary +
      "。横轴为文件内样点，青色为成功解码，灰色为未取得有效报文。" +
      (four ? " 首批四星 " + firstFourSummary(scan) : ""),
  );
  item("title", {}, report.reason);
  item(
    "text",
    { x: 4, y: 9 },
    "固定驻留 · " + fixed.distinct_decoded_fleets.length + " 颗",
  );
  item(
    "text",
    { x: 256, y: 9, "text-anchor": "end" },
    (fixed.dwell_samples / 250000).toFixed(4) + " ms/段",
  );
  for (const d of fixed.dwells) {
    item("line", {
      x1: x(d.file_start_sample),
      x2: x(d.file_stop_sample_exclusive),
      y1: 17,
      y2: 17,
      stroke:
        d.fleet_number !== null && d.crosschecked !== false
          ? "#69d6c5"
          : d.fleet_number === null
            ? "#53616b"
            : "#efbd7c",
      "stroke-width": 3,
    });
    item("line", {
      x1: x(d.file_start_sample),
      x2: x(d.file_start_sample),
      y1: 14,
      y2: 20,
      stroke: "#1a2b32",
    });
    if (d.file_pss_sample !== null)
      item("line", {
        x1: x(d.file_pss_sample),
        x2: x(d.file_pss_sample),
        y1: 13,
        y2: 21,
        stroke: d.file_pss_sample === tick ? "#ffd584" : "#d8dedd",
      });
  }
  if (rows) {
    item("text", { x: 4, y: 33 }, summary);
    const span = report.verified_arrival_span_samples;
    const spanLabel = Number.isSafeInteger(span)
      ? "峰间 " + (span / 250000).toFixed(6) + " ms"
      : typeof span === "string"
        ? span + " 样点"
        : "峰间时长未知";
    item("text", { x: 256, y: 33, "text-anchor": "end" }, spanLabel);
    for (const r of rows) {
      item("line", {
        x1: x(r.file_start_sample),
        x2: x(r.file_stop_sample_exclusive),
        y1: 42,
        y2: 42,
        stroke: r.verified ? "#69d6c5" : "#697783",
        "stroke-width": 3,
      });
      item("line", {
        x1: x(r.file_pss_sample),
        x2: x(r.file_pss_sample),
        y1: 37,
        y2: 46,
        stroke: r.file_pss_sample === tick ? "#ffd584" : "#d8dedd",
        "stroke-width": 1,
      });
    }
  }
  if (four) {
    // Draw file addresses on this axis even when missing samples enlarge the
    // elapsed interval. Retain the original-stream duration in the caption.
    const peaks = scan.arrivals.map(
      (a) =>
        fixed.dwells.find(
          (d) =>
            d.fleet_number === a.fleet_number &&
            d.allocation_sha256 === a.allocation_sha256,
        )?.file_pss_sample,
    );
    if (peaks.every(Number.isSafeInteger)) {
      const y = footerY + 7;
      item("line", {
        x1: x(peaks[0]),
        x2: x(peaks[3]),
        y1: y,
        y2: y,
        stroke: "#ffd584",
      });
      for (const p of peaks)
        item("circle", { cx: x(p), cy: y, r: 2, fill: "#ffd584" });
      item(
        "text",
        { x: 4, y: y + 12 },
        "首批四星 · " + firstFourSummary(scan).split(" · ")[0],
      );
    }
  }
  item("text", { x: 4, y: footerY }, "样点 " + lo);
  item(
    "text",
    { x: 256, y: footerY, "text-anchor": "end" },
    String(hi) + "（不含）",
  );
}
