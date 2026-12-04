const modes = [
  "single_with_transmit_error", "single_without_transmit_error",
  "differential_constant_velocity", "differential_constant_acceleration",
  "differential_velocity_with_clock", "differential_acceleration_with_clock",
];

export function bindDifferentialFlight(panel) {
  const get = (id) => panel.querySelector("#" + id);
  const orbit = get("ku-diff-case"), start = get("ku-diff-run");
  const status = get("ku-diff-status"), results = get("ku-diff-results");
  const rows = get("ku-diff-rows"), save = get("ku-diff-export");
  let url;
  function clear() {
    if (url) URL.revokeObjectURL(url);
    url = null;
    results.hidden = save.hidden = true;
    status.textContent = "";
  }
  orbit.onchange = clear;
  start.onclick = () => {
    clear();
    start.disabled = orbit.disabled = true;
    status.textContent = "正在重放模拟到达时刻并求解各个窗口…";
    const worker = new Worker(new URL("./ku-differential-worker.mjs?v=0.9.5", import.meta.url), {
      type: "module",
    });
    const timeout = setTimeout(() => {
      finish();
      status.textContent = "差分仿真模块响应超时";
    }, 30000);
    function finish() {
      clearTimeout(timeout);
      worker.terminate();
      start.disabled = orbit.disabled = false;
    }
    worker.onerror = () => {
      finish();
      status.textContent = "无法载入差分仿真模块";
    };
    worker.onmessage = ({ data }) => {
      if (data.ready) {
        worker.postMessage({ caseName: orbit.value });
        return;
      }
      finish();
      if (data.error) {
        status.textContent = data.error;
        return;
      }
      const report = data.result;
      const groups = new Map();
      for (const row of report.results) {
        const key = row.satellites + "/" + row.window_seconds;
        if (!groups.has(key)) groups.set(key, []);
        groups.get(key).push(row);
      }
      rows.replaceChildren(...Array.from(groups.values(), (entries) => {
        const tr = document.createElement("tr");
        const first = entries[0];
        const cells = [first.satellites, first.window_seconds + " s", ...modes.map((mode) => {
          const row = entries.find((r) => r.mode === mode);
          if (!row) return "—";
          return (row.position_rmse_m == null ? "—" : row.position_rmse_m.toFixed(2)) +
            " · " + row.fixes + "/" + row.attempts;
        })];
        for (const text of cells) {
          const td = document.createElement("td");
          td.textContent = text;
          tr.append(td);
        }
        return tr;
      }));
      results.hidden = false;
      status.textContent = "诊断 · " + report.arc_count + " 段轨道 · 每秒 " +
        report.sample_hz + " 个模拟接收周期";
      const output = { viewer_version: "0.9.5", case_name: data.caseName,
        simulation_wall_time_ms: data.durationMs, result: report };
      url = URL.createObjectURL(new Blob([JSON.stringify(output, null, 2)], { type: "application/json" }));
      save.href = url;
      save.hidden = false;
    };
  };
}
