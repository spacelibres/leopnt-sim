const profiles = {
  steady: { rover_delay_ms:25, reference_delay_ms:35, wait_ms:60,
    reference_burst_delay_ms:0, burst_every_periods:0 },
  burst: { rover_delay_ms:25, reference_delay_ms:35, wait_ms:60,
    reference_burst_delay_ms:450, burst_every_periods:5 },
};
const statusNames = {
  fit: "有解", no_current_observation: "本周期缺少配对观测",
  current_pairs_late: "本周期参考或移动端交付迟到",
  no_observations: "观测跨度不足", geometry_unresolved: "几何不足",
  weak_position_axis: "位置不确定度超限", inconsistent_observations: "量测残差超限",
};

export function bindPacedView(panel, caseName) {
  const get = (id) => panel.querySelector("#" + id);
  const source = get("ku-paced-source"), track = get("ku-paced-track");
  const sats = get("ku-paced-sats"), profile = get("ku-paced-delivery");
  const start = get("ku-paced-start"), stop = get("ku-paced-stop"), wait = get("ku-paced-wait");
  const status = get("ku-paced-status"), latest = get("ku-paced-latest"), save = get("ku-paced-export");
  let worker, plan, url;
  const controls = [source, track, sats, profile, wait, start];
  function selections() {
    get("ku-paced-track-label").hidden = source.value !== "recording";
    get("ku-paced-sats-label").hidden = source.value !== "simulation";
  }
  function close() {
    worker?.terminate();
    worker = null;
    for (const input of controls) input.disabled = false;
    stop.hidden = true;
  }
  function setRecording(value) {
    if (source.value === "recording" && worker) {
      close();
      status.textContent = "录波已切换";
    }
    plan = value;
    track.replaceChildren();
    const list = plan?.tracks ?? [];
    for (const [index, segment] of list.entries()) {
      const title = "参考 " + segment.segments[0] + " / 移动端 " + segment.segments[1];
      track.add(new Option(title + " · " + segment.samples.length + " 条候选", index));
    }
    source.options[1].disabled = !list.length;
    if (source.options[1].disabled && source.value === "recording") source.value = "simulation";
    selections();
  }
  source.onchange = selections;
  stop.onclick = () => {
    close();
    status.textContent = "已停止回放";
  };
  start.onclick = () => {
    if (worker || !wait.reportValidity()) return;
    const waitMs = wait.valueAsNumber;
    if (!Number.isFinite(waitMs) || waitMs < 0) {
      status.textContent = "请输入非负的关窗等待时间";
      return;
    }
    if (url) URL.revokeObjectURL(url);
    url = null;
    stop.hidden = false;
    save.hidden = true;
    for (const input of controls) input.disabled = true;
    status.textContent = "正在准备观测及交付节拍…";
    latest.textContent = "";
    const job = { plan: source.value === "recording" ? plan : null, caseName: caseName(),
      satellites: Number(sats.value), track: source.value === "recording" ? Number(track.value) : 0,
      delivery: { ...profiles[profile.value], wait_ms: waitMs }, maxAgeMs: 280 };
    worker = new Worker(new URL("./ku-paced-worker.mjs?v=0.5.0", import.meta.url), { type:"module" });
    let total = 0, published = 0;
    worker.onerror = (event) => {
      close();
      status.textContent = event.message || "差分回放模块启动失败";
    };
    worker.onmessage = ({ data }) => {
      if (data.kind === "ready") worker.postMessage(job);
      if (data.kind === "prepared") {
        total = data.periodCount;
        status.textContent = "模拟交付 · " + total + " 个接收周期";
      }
      if (data.kind === "period") {
        const r = data.record;
        if (r.publication === "published") {
          published++;
          latest.textContent = "最近发布解 · 观测距回放起点 " + r.observation_ms.toFixed(1) +
            " ms · 发布时年龄 " + r.publish_age_ms.toFixed(1) + " ms";
        }
        status.textContent = "模拟交付 · 周期 " + (r.period + 1) + "/" + total +
          " · " + (r.publication === "expired" ? "解已超龄" : statusNames[r.status] ?? r.status) +
          " · 本窗迟到 " + r.late_current_candidates + " · 已发布 " + published;
      }
      if (data.kind === "error") {
        close();
        status.textContent = data.error;
      }
      if (data.kind === "complete") {
        close();
        const r = data.report;
        const age = r.p95_publish_age_ms;
        status.textContent = "回放完成 · 发布 " + r.published + "/" + r.periods +
          " · 跳过 " + r.scheduler_skipped + " · 超龄 " + r.dropped_late_fits +
          " · 发布年龄 P95 " + (age == null ? "—" : age.toFixed(1) + " ms");
        url = URL.createObjectURL(new Blob([JSON.stringify(r,null,2)], {type:"application/json"}));
        save.href = url;
        save.hidden = false;
      }
    };
  };
  setRecording(null);
  return { setRecording };
}
