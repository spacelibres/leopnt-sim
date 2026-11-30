if (document.documentElement.classList.contains("flight-scene")) start();
function start() {
  const el = (id) => document.getElementById(id),
    slider = el("epoch-slider"),
    files = el("scene-files"),
    query = new URLSearchParams(location.search);
  let state = {},
    previousStatus = "",
    previousLabels = "",
    play = null,
    generation = 0;
  const setEpoch = (i) => {
    window.leopntEpoch = String(i);
  };
  const stop = () => {
    clearInterval(play);
    play = null;
    el("epoch-play").textContent = "播放";
  };
  function setControls() {
    const n = state.epochs || 0;
    slider.disabled = n < 2;
    slider.max = Math.max(0, n - 1);
    slider.value = state.index || 0;
    el("epoch-prev").disabled = !n || state.index <= 0;
    el("epoch-next").disabled = !n || state.index >= n - 1;
    el("epoch-play").disabled = n < 2;
    el("earth-focus").disabled = !n;
    el("air-focus").disabled = !state.aircraft;
    el("air-focus").hidden = !!state.capture;
    el("record-focus").hidden = !state.capture;
    el("record-focus").disabled =
      !state.record?.satellite && !state.record?.ground;
    el("layer-flight").disabled = !state.has_orbits_or_poses;
    el("layer-capture").disabled = !state.has_capture;
    el("layer-flight").setAttribute("aria-pressed", String(!state.capture));
    el("layer-capture").setAttribute("aria-pressed", String(!!state.capture));
  }
  async function read(url) {
    const res = await fetch(url, { cache: "no-store" });
    if (!res.ok) throw Error("无法读取 " + url.pathname);
    return res;
  }
  async function digest(bytes) {
    return Array.from(
      new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
      (b) => b.toString(16).padStart(2, "0"),
    ).join("");
  }
  async function load(selection) {
    const ticket = ++generation;
    stop();
    state = {};
    setControls();
    window.leopntSceneInput = JSON.stringify({
      report: '{"schema":"leopnt-flight-report/v1","epochs":[]}',
      orbits: [],
    });
    window.leopntSceneStatus = undefined;
    previousStatus = "";
    previousLabels = "";
    el("world-labels").replaceChildren();
    el("scene-legend").replaceChildren();
    el("scene-count").textContent = "";
    el("scene-time").textContent = "等待历元";
    el("scene-info").textContent = "读取报告并核对轨道文件…";
    try {
      let raw,
        report,
        orbits = [],
        name;
      if (selection) {
        const json = selection.filter((f) =>
          f.name.toLowerCase().endsWith(".json"),
        );
        if (json.length !== 1)
          throw Error("请选择一份飞行报告 JSON，可同时选择配套 OCM 文件。");
        raw = await json[0].text();
        name = json[0].name;
        report = JSON.parse(raw);
        for (const f of selection.filter((f) => f !== json[0])) {
          const bytes = await f.arrayBuffer(),
            hash = await digest(bytes);
          if (
            !report.input_files?.some(
              (v) => v.role === "ocm" && v.sha256 === hash,
            )
          )
            throw Error("轨道摘要与报告不符：" + f.name);
          orbits.push(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
        }
      } else {
        const path = query.get("report") || "reports/reference-flight.json",
          url = new URL(path, location.href);
        if (url.origin !== location.origin)
          throw Error("请选择本地报告或同源报告地址。");
        raw = await (await read(url)).text();
        report = JSON.parse(raw);
        name = url.pathname.split("/").pop();
        if (!query.has("report")) {
          for (const source of (report.input_files || []).filter(
            (v) => v.role === "ocm",
          )) {
            const base = source.path.split("/").pop(),
              bytes = await (
                await read(
                  new URL(
                    "ephemerides/" + encodeURIComponent(base),
                    location.href,
                  ),
                )
              ).arrayBuffer();
            if ((await digest(bytes)) !== source.sha256)
              throw Error("OCM 文件摘要与报告不符：" + base);
            orbits.push(
              new TextDecoder("utf-8", { fatal: true }).decode(bytes),
            );
          }
        }
      }
      if (report.schema !== "leopnt-flight-report/v1")
        throw Error("三维场景需要 flight 入口生成的飞行报告。");
      if (ticket !== generation) return;
      window.leopntSceneInput = JSON.stringify({
        report: raw,
        orbits,
        capture: !selection && query.get("view") === "capture",
      });
      el("scene-info").textContent = name + " · 正在构建三维场景";
      el("results-link").onclick = () => {
        // Transfer this exact report to its optional detail view in this tab.
        try {
          sessionStorage.setItem("leopnt-current-report", raw);
          sessionStorage.setItem("leopnt-current-name", name);
          el("results-link").href = "reports/index.html?current=1";
        } catch {
          el("results-link").removeAttribute("href");
          el("scene-info").textContent =
            "报告过大，请在数据明细页直接选择文件。";
        }
      };
    } catch (e) {
      if (ticket === generation) el("scene-info").textContent = e.message;
    }
  }
  function sync() {
    if (
      window.leopntSceneStatus &&
      previousStatus !== window.leopntSceneStatus
    ) {
      previousStatus = window.leopntSceneStatus;
      state = JSON.parse(previousStatus);
      const n = state.epochs || 0;
      if (n || state.message) {
        el("scene-info").textContent =
          state.message ||
          (state.aircraft
            ? (state.pose_source === "structural_fem"
                ? "结构模型相位中心"
                : state.pose_source === "telemetry"
                  ? "遥测相位中心"
                  : "报告相位中心") +
              " · 彩色机体系 / 白色天线系" +
              (state.ellipsoid ? " · 粉色 1σ 位置误差" : "")
            : "此历元缺少无人机位置");
      }
      if (
        n === 0 &&
        !state.message &&
        el("scene-info").textContent.includes("正在构建")
      )
        el("scene-info").textContent =
          "报告缺少空间坐标，可同时载入匹配的 OCM。";
      el("scene-frame").textContent = state.capture
        ? "Code 5 地固坐标 · 报文 UTC"
        : "ITRF2000 · UTC";
      el("scene-help").textContent = state.capture
        ? "拖动旋转 · 滚轮缩放 · 黄线连接同一报文的两个坐标"
        : "拖动旋转 · 滚轮缩放 · 点为轨道样本，连线辅助读图";
      el("scene-time").textContent =
        state.utc || (state.capture ? "报文 UTC 未知" : "无空间历元");
      if (state.record) {
        const r = state.record;
        el("scene-info").textContent =
          "记录 " + (state.index + 1) + " / " + n + " · 计数器 " + r.counter;
        if (!r.satellite || !r.ground) {
          const missing = [
            !r.satellite && "卫星坐标",
            !r.ground && "地面向量",
          ].filter(Boolean);
          el("scene-info").textContent += " · 缺少" + missing.join("、");
        }
      }
      el("scene-count").textContent = n
        ? "带内同时收星：" +
          (state.in_band == null ? "未知" : state.in_band + " 颗")
        : "";
      el("scene-legend").replaceChildren(
        ...state.orbits.map((v) => {
          const b = document.createElement("button"),
            dot = document.createElement("i");
          dot.style.background = "rgb(" + v.color.join(",") + ")";
          b.append(
            dot,
            document.createTextNode(
              v.name + (v.at_epoch ? "" : " · 本历元缺失"),
            ),
          );
          b.disabled = !v.at_epoch;
          b.onclick = () => (window.leopntFocus = v.name);
          return b;
        }),
      );
      if (state.record) {
        const items = [
          [
            state.record.satellite,
            "卫星 · fleet " + state.record.fleet,
            "satellite",
          ],
          [state.record.ground, "Code 5 地面向量", "ground"],
        ];
        for (const [present, label, kind] of items) {
          if (!present) continue;
          const row = document.createElement("span"),
            dot = document.createElement("i");
          dot.className = kind;
          row.append(dot, label);
          el("scene-legend").append(row);
        }
      }
      setControls();
    }
    if (
      typeof window.leopntSceneLabels === "string" &&
      previousLabels !== window.leopntSceneLabels
    ) {
      previousLabels = window.leopntSceneLabels;
      const markers = JSON.parse(previousLabels);
      el("world-labels").replaceChildren(
        ...markers.map(([name, x, y]) => {
          const s = document.createElement("span");
          s.textContent = name;
          s.style.left = x + "px";
          s.style.top = y + "px";
          return s;
        }),
      );
    }
    requestAnimationFrame(sync);
  }
  el("scene-import").onclick = () => files.click();
  files.onchange = () => {
    if (files.files.length) load([...files.files]);
    files.value = "";
  };
  slider.oninput = () => {
    stop();
    setEpoch(+slider.value);
  };
  el("epoch-prev").onclick = () => {
    stop();
    setEpoch(state.index - 1);
  };
  el("epoch-next").onclick = () => {
    stop();
    setEpoch(state.index + 1);
  };
  el("epoch-play").onclick = () => {
    if (play) return stop();
    if (state.index >= state.epochs - 1) setEpoch(0);
    el("epoch-play").textContent = "暂停";
    play = setInterval(() => {
      if (state.index >= state.epochs - 1) stop();
      else setEpoch(state.index + 1);
    }, 400);
  };
  el("earth-focus").onclick = () => (window.leopntFocus = "all");
  el("air-focus").onclick = () => (window.leopntFocus = "aircraft");
  el("record-focus").onclick = () => (window.leopntFocus = "record");
  for (const [id, layer] of [
    ["layer-flight", "flight"],
    ["layer-capture", "capture"],
  ]) {
    el(id).onclick = () => {
      stop();
      delete window.leopntEpoch;
      window.leopntLayer = layer;
    };
  }
  load(null);
  sync();
}
