const colors = { GPS: "#59ceff", BDS: "#ffb36b", QZSS: "#c6a6ff", STARLINK: "#75edcf" };
const names = { GPS: "GPS", BDS: "北斗", QZSS: "QZSS", STARLINK: "Starlink" };
const value = (v, suffix) => Number.isFinite(v) ? v.toFixed(1) + suffix : "—";
const label = row => (names[row.system] ?? row.system) + " " + row.id;

export function skyplot(canvas, table, selection) {
  const ctx = canvas.getContext("2d");
  const size = canvas.width, centre = size / 2, radius = centre - 29;
  let points = [], selected, previousFilter, data = [];
  const key = row => row.system + ":" + row.id;
  const detail = (row, filter) => [
    label(row), "方位 " + value(row.azimuth_deg, "°"), "仰角 " + value(row.elevation_deg, "°"),
    row.system === "STARLINK" ? "HPOP／OCM 几何" : row.position_ecef_m
      ? "GNSS 广播星历几何" : "C/N₀ " + value(row.cn0_db_hz, " dB·Hz"),
    row.used ? (filter === "HYBRID" ? "参与当窗 IQ 定位" : "模块 GSA 标记参与定位") : null,
  ].filter(Boolean).join(" · ");
  function draw(rows, filter) {
    if (filter !== previousFilter) selected = null;
    previousFilter = filter;
    data = rows;
    points = [];
    ctx.clearRect(0, 0, size, size);
    ctx.fillStyle = "#10222a";
    ctx.fillRect(0, 0, size, size);
    ctx.strokeStyle = "#39545e";
    ctx.fillStyle = "#b2c9d0";
    ctx.font = "11px sans-serif";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    for (const elevation of [0, 30, 60]) {
      const r = radius * (90 - elevation) / 90;
      ctx.beginPath();
      ctx.arc(centre, centre, r, 0, 2 * Math.PI);
      ctx.stroke();
      ctx.fillText(elevation + "°", centre + 14, centre - r + 7);
    }
    ctx.beginPath();
    ctx.moveTo(centre - radius, centre);
    ctx.lineTo(centre + radius, centre);
    ctx.moveTo(centre, centre - radius);
    ctx.lineTo(centre, centre + radius);
    ctx.stroke();
    for (const [text, x, y] of [["北", centre, 13], ["东", size - 12, centre], ["南", centre, size - 12], ["西", 12, centre]]) {
      ctx.fillText(text, x, y);
    }
    for (const row of rows) {
      if (!Number.isFinite(row.elevation_deg) || row.elevation_deg < 0 || row.elevation_deg > 90
          || !Number.isFinite(row.azimuth_deg) && row.elevation_deg !== 90) continue;
      const az = (row.azimuth_deg ?? 0) * Math.PI / 180;
      const r = radius * (90 - row.elevation_deg) / 90;
      const x = centre + r * Math.sin(az), y = centre - r * Math.cos(az);
      const highlight = key(row) === selected;
      points.push({ x, y, row });
      ctx.fillStyle = ctx.strokeStyle = colors[row.system] ?? "#c5d7e0";
      ctx.beginPath();
      ctx.arc(x, y, highlight ? 6 : filter === "STARLINK" ? 2.6 : 3.8, 0, 2 * Math.PI);
      if (row.used || filter === "STARLINK") ctx.fill();
      else ctx.stroke();
      if (highlight || (filter !== "STARLINK" && rows.length <= 40)) {
        ctx.font = highlight ? "bold 12px sans-serif" : "10px sans-serif";
        ctx.fillText(String(row.id).replace(/^STARLINK-/, ""), x, y - 10);
      }
    }
    const active = rows.find(row => key(row) === selected);
    selection.textContent = active ? detail(active, filter) : "点选卫星查看方位、仰角及接收状态";
    if (table.closest("details").open) {
      table.replaceChildren(...rows.map(row => {
        const tr = document.createElement("tr");
        for (const text of [label(row), value(row.azimuth_deg, "°"), value(row.elevation_deg, "°"),
          value(row.cn0_db_hz, ""), row.used ? "参与" : ["HYBRID", "STARLINK"].includes(filter) ? "模型" : "—"]) {
          const cell = document.createElement("td");
          cell.textContent = text;
          tr.append(cell);
        }
        return tr;
      }));
    }
    return points.length;
  }
  canvas.onclick = event => {
    const rect = canvas.getBoundingClientRect();
    const x = (event.clientX - rect.left) * size / rect.width;
    const y = (event.clientY - rect.top) * size / rect.height;
    let best, distance = 14;
    for (const point of points) {
      const d = Math.hypot(x - point.x, y - point.y);
      if (d < distance) {
        best = point;
        distance = d;
      }
    }
    selected = best && key(best.row);
    draw(data, previousFilter);
  };
  table.closest("details").addEventListener("toggle", () => draw(data, previousFilter));
  return { draw };
}
