// All displayed observations come from the loaded report. Keep UTC and counters exact.
const $ = (id) => document.getElementById(id);
const list = (v) => (Array.isArray(v) ? v : []);
const finite = (v) => typeof v === "number" && Number.isFinite(v);
const absent = "未提供";
const names = {
  available: "可用",
  unavailable: "不可用",
  underdetermined: "欠定",
  diagnostic: "诊断",
  verified: "摘要已验证",
  no_reference_digest: "无参考摘要",
  telemetry: "实测遥测",
  structural_fem: "结构有限元",
  electromagnetic_fem: "电磁有限元",
  calibration: "标定",
  no_receiver_timestamp: "缺少接收机时间戳",
  no_exact_flight_epoch: "无同刻飞行数据",
  no_flight_telemetry: "缺少飞行记录",
  declared_utc_match: "段首 UTC 匹配",
  receiver_observables: "接收机导航观测量",
  clock_state: "接收机时钟状态",
  measurement_covariance: "观测协方差",
  decoded: "解码",
  measured: "测量",
  derived: "推导",
  fitted_nuisance: "拟合干扰参数",
  "No aircraft telemetry or structural FEM pose file was supplied.":
    "缺少飞控遥测或结构有限元姿态文件。",
  "Synchronized receiver observations and channel associations are required.":
    "缺少同步锁定快照和通道身份关联。",
  "Input poses condition the geometry. No navigation observations were supplied.":
    "飞行姿态可用于几何计算。当前缺少导航观测量。",
};
function fmt(v) {
  if (v == null) return absent;
  if (typeof v === "boolean") return v ? "是" : "否";
  if (Array.isArray(v)) return v.length ? v.map(fmt).join(" · ") : "无条目";
  if (typeof v === "object") return JSON.stringify(v);
  return Object.hasOwn(names, v) ? names[v] : String(v);
}
function el(tag, value, cls) {
  const node = document.createElement(tag);
  if (value != null) node.textContent = value;
  if (cls) node.className = cls;
  return node;
}
function action(label, fn) {
  const b = el("button", label);
  b.type = "button";
  b.addEventListener("click", fn);
  return b;
}
function link(label, href) {
  const a = el("a", label);
  a.href = href;
  return a;
}
function lines(entries) {
  const dl = el("dl", null, "lines");
  for (const [label, value] of entries) {
    const row = el("div"),
      dd = el("dd");
    if (value instanceof Node) dd.append(value);
    else {
      dd.textContent = fmt(value);
      if (value == null) dd.className = "missing";
    }
    row.append(el("dt", label), dd);
    dl.append(row);
  }
  return dl;
}
function panel(title, ...children) {
  const p = el("section", null, "panel");
  p.append(el("h2", title), ...children);
  return p;
}
const note = (msg) => el("p", msg, "note");
const empty = (msg) => el("p", fmt(msg), "empty");
function metric(label, value, caption) {
  const box = el("article", null, "metric");
  box.append(
    el("h3", label),
    el(
      "strong",
      value == null ? "未知" : fmt(value),
      value == null ? "unknown" : "",
    ),
    el("small", caption),
  );
  return box;
}
function rawDetails(title, object) {
  const d = el("details");
  d.append(el("summary", title));
  d.addEventListener("toggle", () => {
    if (d.open && d.children.length === 1)
      d.append(el("pre", JSON.stringify(object, null, 2) ?? absent));
  });
  return d;
}
function pages(container, rows, pageSize, render, noun = "条") {
  if (!rows.length) {
    container.append(note("无记录"));
    return;
  }
  let page = 0;
  const body = el("div"),
    controls = el("div", null, "controls");
  const total = Math.ceil(rows.length / pageSize);
  const back = action("上一页", () => {
    page--;
    draw();
  });
  const next = action("下一页", () => {
    page++;
    draw();
  });
  const input = el("input");
  input.type = "number";
  input.min = 1;
  input.max = total;
  input.setAttribute("aria-label", "跳转页码");
  input.addEventListener("change", () => {
    if (
      input.valueAsNumber >= 1 &&
      input.valueAsNumber <= total &&
      Number.isInteger(input.valueAsNumber)
    )
      page = input.valueAsNumber - 1;
    draw();
  });
  const count = el("span");
  controls.append(back, input, el("span", "/ " + total + " 页"), next, count);
  container.append(body);
  if (total > 1) container.append(controls);
  function draw() {
    body.replaceChildren(
      render(
        rows.slice(page * pageSize, (page + 1) * pageSize),
        page * pageSize,
      ),
    );
    back.disabled = page === 0;
    next.disabled = page + 1 === total;
    input.value = page + 1;
    count.textContent = "共 " + rows.length + " " + noun;
  }
  draw();
}
function table(headers, rows) {
  const wrap = el("div", null, "scroll"),
    t = el("table"),
    h = t.createTHead().insertRow();
  for (const label of headers) {
    const th = el("th", label);
    th.scope = "col";
    h.append(th);
  }
  const body = t.createTBody();
  for (const row of rows) {
    const tr = body.insertRow();
    for (const v of row) tr.insertCell().textContent = fmt(v);
  }
  wrap.append(t);
  return wrap;
}
function parseReport(raw) {
  // Quote unsafe integer tokens outside JSON strings before the browser rounds them.
  const exact = raw.replace(
    /"(?:\\.|[^"\\])*"|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/g,
    (token) =>
      /^-?\d{16,}$/.test(token) && !Number.isSafeInteger(Number(token))
        ? '"' + token + '"'
        : token,
  );
  const r = JSON.parse(exact);
  if (
    r?.schema === "leopnt-flight-report/v1" &&
    Array.isArray(r.epochs) &&
    r.localization
  ) {
    const n = r.localization;
    if (
      n.position != null &&
      !(n.status === "available" && n.identifiable_2d === true && n.rank >= 2)
    )
      throw Error("定位结果与可观测秩或状态冲突。");
    return [r, "flight"];
  }
  if (
    r?.schema === "leopnt-receiver-lock-report/v1" &&
    Array.isArray(r.snapshots)
  )
    return [r, "locks"];
  if (
    r?.claim === "structural_signal_plan" ||
    r?.claim === "ocm_geometric_visibility"
  )
    return [r, "plan"];
  throw Error(
    "不支持的报告格式。请选择飞行、锁定、结构信号计划或 OCM 几何报告。",
  );
}
const titles = {
  overview: "结果总览",
  acquisition: "IQ 接收",
  flight: "飞行与天线",
  navigation: "定位",
  locks: "通道锁定",
  evidence: "全部字段与来源",
  plan: "仿真结果",
};
let report,
  kind,
  original,
  sourceLabel,
  sourceFile,
  active = "overview",
  acquisitionIndex = 0,
  segmentIndex = 0,
  request = 0;
let reference = false;
function acquisition() {
  return list(report.acquisitions)[acquisitionIndex];
}
function segment() {
  return list(acquisition()?.segments)[segmentIndex];
}
function pick(items, current, label, display, change) {
  const wrap = el("label", label + " "),
    select = el("select");
  items.forEach((v, i) => {
    const opt = el("option", display(v, i));
    opt.value = i;
    select.append(opt);
  });
  select.value = current;
  select.addEventListener("change", () => change(Number(select.value)));
  wrap.append(select);
  return wrap;
}
function scope() {
  const a = list(report.acquisitions),
    s = list(acquisition()?.segments),
    controls = el("div", null, "controls");
  if (a.length > 1)
    controls.append(
      pick(
        a,
        acquisitionIndex,
        "录波",
        (v, i) => i + 1 + " · " + (v.dataset?.metadata_path ?? "未具名"),
        (i) => {
          acquisitionIndex = i;
          segmentIndex = 0;
          render();
        },
      ),
    );
  if (s.length > 1)
    controls.append(
      pick(
        s,
        segmentIndex,
        "采集段",
        (v, i) => i + 1 + " · 起始样本 " + fmt(v.sample_start),
        (i) => {
          segmentIndex = i;
          render();
        },
      ),
    );
  return controls;
}
function msLabel(n) {
  return Number(n.toPrecision(9)).toString();
}
function trace() {
  const s = segment(),
    rate = acquisition()?.dataset?.sample_rate_hz;
  const box = panel("Code 5 接收时序");
  box.classList.add("primary-panel");
  if (!s || !Array.isArray(s.verified_code5_records)) {
    box.append(empty("报告未提供逐条解码记录。"));
    return box;
  }
  const records = s.verified_code5_records;
  if (!records.length) {
    box.append(note("本段没有通过校验的 Code 5 记录。"));
    return box;
  }
  const plot = el("div", null, "trace");
  plot.setAttribute("role", "img");
  plot.setAttribute("aria-label", "当前采集段内已验证记录的 PSS 起点");
  const offsets = records.map((r) => {
    if (
      r.window_sample_start == null ||
      s.sample_start == null ||
      !finite(r.pss_sample_offset)
    )
      return null;
    const base = BigInt(r.window_sample_start) - BigInt(s.sample_start);
    return base >= 0n && base <= BigInt(Number.MAX_SAFE_INTEGER)
      ? Number(base) + r.pss_sample_offset
      : null;
  });
  if (
    Number.isSafeInteger(s.sample_count) &&
    s.sample_count > 0 &&
    finite(rate) &&
    rate > 0 &&
    offsets.some((x) => x != null && x >= 0 && x < s.sample_count)
  ) {
    box.append(
      note("每条刻线对应一个通过校验的分配。横轴为距段首的标称采样时间。"),
    );
    for (const x of offsets)
      if (x != null && x >= 0 && x < s.sample_count) {
        const mark = el("b");
        mark.style.left = (100 * x) / s.sample_count + "%";
        plot.append(mark);
      }
    const axis = el("div", null, "axis");
    axis.append(
      el("span", "0 ms"),
      el("span", msLabel((1000 * s.sample_count) / rate) + " ms"),
    );
    box.append(plot, axis);
  }
  pages(box, records, 5, (slice, start) =>
    table(
      ["计数器", "fleet 编号", "段内起点 (ms)"],
      slice.map((r, j) => [
        r.counter,
        r.fleet_number,
        offsets[start + j] != null && finite(rate) && rate > 0
          ? msLabel((1000 * offsets[start + j]) / rate)
          : null,
      ]),
    ),
  );
  return box;
}
function orbits() {
  const c = report.orbit_coverage ?? {},
    p = panel("OCM 轨道覆盖");
  const names = list(c.object_names),
    tags = el("div", null, "tagrow");
  for (const name of names) {
    if (reference && typeof name === "string" && /^STARLINK-\d+$/.test(name)) {
      const a = link(
        name + " ↗",
        "../?ocm=ephemerides/" + encodeURIComponent(name) + ".txt",
      );
      a.className = "tag";
      a.target = "_blank";
      a.rel = "noopener";
      tags.append(a);
    } else tags.append(el("span", fmt(name), "tag"));
  }
  p.append(
    tags,
    lines([
      ["共同历元", c.common_epochs],
      ["任一卫星有状态的历元", c.any_object_epochs],
      ["首个共同 UTC", c.first_common_utc],
      ["末个共同 UTC", c.last_common_utc],
    ]),
  );
  p.append(note("覆盖统计限于本报告加载的轨道。"));
  return p;
}
function overview() {
  const dataset = acquisition()?.dataset,
    s = segment(),
    loc = report.localization,
    band = report.configured_downlink_band_hz;
  const bandLabel =
    Array.isArray(band) && band.length === 2 && band.every(finite)
      ? band.map((v) => v / 1e9).join("–") + " GHz 配置频段"
      : "见接收机锁定记录";
  const k = el("div", null, "metrics");
  k.append(
    metric(
      "经校验的 Code 5 记录",
      Array.isArray(s?.verified_code5_records)
        ? s.verified_code5_records.length
        : null,
      finite(dataset?.sample_rate_hz)
        ? "当前采集段 · " + dataset.sample_rate_hz / 1e6 + " MS/s"
        : "当前采集段 · 条",
    ),
    metric(
      "已解码的不同 fleet 数",
      dataset?.distinct_decoded_fleet_count,
      "当前录波 · 去重",
    ),
    metric(
      "带内同时收星数",
      report.actual_in_band_simultaneously_received_count,
      bandLabel,
    ),
    metric("定位观测秩", loc?.rank, "二维定位所需秩为 2"),
  );
  const g = el("div", null, "grid");
  const status = panel(
    "接收与定位依据",
    lines([
      ["同时接收", report.reception_reason],
      ["飞行几何", report.geometry_reason],
      ["定位结果", loc?.reason],
      ["缺少的导航输入", loc?.missing_inputs],
    ]),
  );
  const side = el("div");
  side.append(orbits(), status);
  g.append(trace(), side);
  return [scope(), k, g];
}
function iq() {
  const a = acquisition(),
    d = a?.dataset,
    s = segment();
  if (!a) return [panel("IQ 采集", empty("本报告未附 IQ 采集记录。"))];
  const p = panel(
    "采集段",
    lines([
      ["数据集", d?.metadata_path],
      ["摘要校验", d?.reference_hash_status],
      ["标称采样率 (Hz)", d?.sample_rate_hz],
      ["段内复样本", s?.sample_count],
      ["文件起始样本", s?.sample_start],
      ["原流样本序号", s?.metadata_at_segment_start_global_index],
      ["段前缺样数", s?.missing_samples_before_segment],
      ["声明的中心频率 (Hz)", s?.metadata_center_frequency_hz],
      ["实测射频载频 (Hz)", s?.rf_carrier_hz],
      ["段首接收 UTC", s?.metadata_at_segment_start_utc],
      ["时刻配对", s?.time_join_status],
      ["解出的 fleet 编号", s?.decoded_fleet_numbers],
    ]),
  );
  const g = el("div", null, "grid");
  g.append(trace(), p);
  return [
    scope(),
    g,
    panel(
      "采集证据",
      lines([
        ["IQ SHA-512", d?.dataset_sha512],
        ["元数据 SHA-256", d?.metadata_sha256],
        ["姿态时标来源", a.pose_time_source],
      ]),
      rawDetails("原流缺样区间", d?.sample_index_intervals),
      rawDetails("当前段完整解码记录", s?.verified_code5_records),
    ),
  ];
}
function flight() {
  const p = panel(
    "机体姿态与装机天线",
    lines([
      ["姿态来源", report.flight_source],
      ["姿态数据类型", report.pose_source_kind],
      ["天线来源", report.antenna_source],
      ["天线数据类型", report.antenna_source_kind],
      ["机体坐标系", report.body_frame_id],
      ["天线坐标系", report.antenna_frame_id],
      ["相位中心", report.antenna_phase_centre_id],
      ["坐标与协方差来源", report.field_provenance?.pose_and_covariance],
    ]),
  );
  const epochs = list(report.epochs);
  if (!epochs.length)
    p.append(empty(report.geometry_reason ?? "没有飞行历元。"));
  else
    pages(
      p,
      epochs,
      1,
      ([e]) => {
        const div = el("div", null, "sub");
        div.append(
          el("h3", fmt(e.utc)),
          lines([
            ["接收机计数", e.receiver_tick],
            ["相位中心 ECEF (m)", e.antenna_position_ecef_m],
            ["相位中心速度 (m/s)", e.antenna_velocity_ecef_m_s],
            ["地固系 → 机体系 (w,x,y,z)", e.body_from_ecef_wxyz],
            ["机体系 → 天线系 (w,x,y,z)", e.antenna_from_body_wxyz],
            ["几何可见数（已载入）", e.geometrically_visible_loaded_count],
            ["名义链路通过数（已载入）", e.nominal_link_eligible_loaded_count],
            ["同时收星数", e.actual_simultaneously_received_count],
            ["其中带内", e.actual_in_band_simultaneously_received_count],
            ["计数依据", e.reception_reason],
            ["缺少输入", e.missing_inputs],
          ]),
        );
        div.append(el("h3", "逐星链路"));
        pages(div, list(e.satellites), 12, (rows) =>
          table(
            [
              "卫星",
              "仰角 (°)",
              "距离 (m)",
              "距离变化率 (m/s)",
              "功率界 (dBm)",
              "链路通过",
            ],
            rows.map((s) => [
              s.object_name,
              s.elevation_deg,
              s.range_m,
              s.range_rate_m_s,
              s.received_power_bounds_dbm,
              s.passes_nominal_link_model,
            ]),
          ),
        );
        div.append(rawDetails("本历元协方差与完整逐星结果", e));
        return div;
      },
      "个历元",
    );
  const c = report.pose_comparison,
    comparison = panel("有限元与遥测对照");
  if (!c) comparison.append(empty("本报告未附模型与遥测的逐时刻对照。"));
  else {
    comparison.append(
      lines([
        ["状态", c.status],
        ["模型", c.model_source],
        ["实测参考", c.reference_source],
        ["产生残差的历元", c.epochs_with_residuals],
        ["说明", c.reason],
      ]),
    );
    pages(comparison, list(c.epochs), 8, (rows) =>
      table(
        [
          "模型 UTC",
          "配对",
          "相位中心距离 (m)",
          "机体转角差 (rad)",
          "天线转角差 (rad)",
        ],
        rows.map((e) => [
          e.model_utc,
          e.time_join_status,
          e.phase_centre_separation_m,
          e.body_rotation_difference_rad,
          e.antenna_rotation_difference_rad,
        ]),
      ),
    );
    comparison.append(rawDetails("完整残差与不确定度", c));
  }
  const cases = panel("结构与电磁求解记录");
  if (!report.fem_cases)
    cases.append(empty("本报告未附结构或电磁求解器运行记录。"));
  else
    for (const [stage, name] of [
      ["structural", "机体结构动力学"],
      ["electromagnetic", "装机天线电磁"],
    ]) {
      const run = report.fem_cases[stage];
      cases.append(
        el("h3", name),
        run
          ? lines([
              ["算例", run.case],
              ["物理问题", run.problem],
              ["求解步骤", run.resolution],
              ["结果 SHA-256", run.output_sha256],
            ])
          : empty("缺少此阶段的运行记录。"),
      );
    }
  return [p, comparison, cases];
}
function navigation() {
  const n = report.localization;
  return [
    panel(
      "导航解算",
      lines([
        ["可用性", n.status],
        ["观测秩", n.rank],
        ["二维可辨识", n.identifiable_2d],
        ["条件数", n.condition_number],
        ["位置", n.position],
        ["1σ 不确定度主轴", n.uncertainty?.axes],
        ["结果来源", n.provenance],
        ["缺少输入", n.missing_inputs],
      ]),
      note(fmt(n.reason)),
      rawDetails("定位完整结果", n),
    ),
  ];
}
function locks() {
  const log = kind === "locks" ? report : report.receiver_log;
  const p = panel("接收机通道锁定");
  if (!log) {
    p.append(empty(report.reception_reason ?? "本报告未附接收机锁定日志。"));
    return [p];
  }
  p.append(
    lines([
      ["状态", log.status],
      ["设备", log.receiver_id],
      ["时钟会话", log.clock_id],
      ["锁存方式", log.snapshot_mode],
      ["通道清单完整", log.channel_inventory_complete],
      ["来源", log.source],
    ]),
  );
  pages(
    p,
    list(log.snapshots),
    1,
    ([row]) => {
      const div = el("div", null, "sub");
      div.append(
        lines([
          ["硬件计数", row.tick],
          ["UTC", row.utc],
          ["同时收星数", row.actual_simultaneously_received_count],
          ["带内同时收星数", row.actual_in_band_simultaneously_received_count],
          ["缺少输入", row.missing_inputs],
          ["频段依据", row.in_band_reason],
        ]),
      );
      pages(div, list(row.channels), 15, (items) =>
        table(
          ["通道", "锁定", "fleet 编号", "RF 界限 (Hz)", "频段内"],
          items.map((c) => [
            c.channel_id,
            c.tracking,
            c.fleet_number,
            c.rf_bounds_hz,
            c.in_configured_band,
          ]),
        ),
      );
      return div;
    },
    "个快照",
  );
  return [p];
}
function plan() {
  if (report.claim === "structural_signal_plan") {
    const c = report.capture_structure,
      s = report.satellite,
      rx = report.receiver_feasibility;
    const p = panel(
      "下行信号结构计划",
      lines([
        ["卫星", s?.object_name],
        ["锚点 UTC", s?.anchor_epoch],
        ["标称采样率 (Hz)", c?.sample_rate_hz],
        ["复样本数", c?.complex_samples],
        ["时长 (s)", c?.duration_s],
        ["载频 (Hz)", report.carrier_hz],
        ["载频来源", report.carrier_source],
        ["诊断模式", report.diagnostic],
        ["接收可行性", rx?.status],
        ["缺少输入", rx?.missing_inputs],
      ]),
    );
    const frames = panel("逐帧信号计划");
    pages(frames, list(report.frames), 15, (rows) =>
      table(
        [
          "帧",
          "偏移 (s)",
          "距离 (m)",
          "距离变化率 (m/s)",
          "几何延迟 (s)",
          "多普勒 (Hz)",
        ],
        rows.map((f) => [
          f.frame_index,
          f.time_offset_s,
          f.range_m,
          f.range_rate_m_s,
          f.geometric_delay_s,
          f.doppler_hz,
        ]),
      ),
    );
    return [p, frames, orbits()];
  }
  const t = report.theoretical,
    n = report.centimeter_localization;
  return [
    panel(
      "OCM 几何仿真",
      lines([
        ["可用性", report.status],
        ["最高同时几何可见数（已载入）", t?.max_visible_loaded_set],
        ["对应 UTC", t?.max_visible_epoch],
        ["最佳几何设计秩", t?.best_design_rank],
        ["导航解状态", n?.status],
        ["定位观测秩", n?.rank],
        ["缺少输入", report.missing_inputs],
        ["依据", n?.reason ?? report.reason],
      ]),
    ),
    orbits(),
  ];
}
function evidence() {
  const p = panel("输入与来源");
  for (const f of list(report.input_files))
    p.append(
      lines([
        ["输入角色", f.role],
        ["路径", f.path],
        ["SHA-256", f.sha256],
      ]),
    );
  for (const a of list(report.acquisitions))
    p.append(
      lines([
        ["IQ 元数据", a.dataset?.metadata_path],
        ["摘要状态", a.dataset?.reference_hash_status],
        ["数据 SHA-512", a.dataset?.dataset_sha512],
      ]),
    );
  if (!list(report.input_files).length && !list(report.acquisitions).length)
    p.append(note("详见报告中的来源字段。"));
  const all = panel(
    "全部报告字段",
    note("可展开每个字段核对原值。下载保留原文件的数值精度与格式。"),
  );
  all.append(
    action("下载原始 JSON", () => {
      const url = URL.createObjectURL(
        new Blob([original], { type: "application/json" }),
      );
      const a = link("下载", url);
      a.download = sourceLabel.split("/").pop() || "flight-report.json";
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    }),
  );
  for (const [key, v] of Object.entries(report)) {
    if (v !== null && typeof v === "object") all.append(rawDetails(key, v));
    else all.append(lines([[key, v]]));
  }
  return [p, all];
}
const views = {
  overview,
  acquisition: iq,
  flight,
  navigation,
  locks,
  evidence,
  plan,
};
function render() {
  const allowed =
    kind === "flight"
      ? ["overview", "acquisition", "flight", "navigation", "locks", "evidence"]
      : [kind, "evidence"];
  if (!allowed.includes(active)) active = allowed[0];
  const nav = $("sections");
  if (nav.dataset.kind !== kind) {
    nav.dataset.kind = kind;
    nav.replaceChildren(
      ...allowed.map((k) => {
        const b = action(titles[k], () => {
          active = k;
          render();
        });
        b.dataset.name = k;
        return b;
      }),
    );
  }
  for (const b of nav.children) {
    if (b.dataset.name === active) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  }
  $("content").replaceChildren(...views[active]());
  $("content").setAttribute("aria-busy", "false");
}
const params = new URLSearchParams(location.search);
async function load(file) {
  const id = ++request;
  $("content").setAttribute("aria-busy", "true");
  $("source").textContent = "正在读取报告…";
  $("error").hidden = true;
  $("content").replaceChildren();
  $("sections").replaceChildren();
  delete $("sections").dataset.kind;
  const queryPath = params.get("report");
  try {
    let raw, label;
    if (file) {
      raw = await file.text();
      label = file.name;
    } else if (params.has("current")) {
      raw = sessionStorage.getItem("leopnt-current-report");
      label = sessionStorage.getItem("leopnt-current-name");
      if (!raw) throw Error("此标签页没有三维场景报告，请重新打开报告。");
    } else {
      // Query paths are relative to the viewer root, including when opened via its redirect.
      const url = queryPath
        ? new URL(queryPath, new URL("../", location.href))
        : new URL("reference-flight.json", location.href);
      if (
        url.origin !== location.origin ||
        !["http:", "https:"].includes(url.protocol)
      )
        throw Error("远程报告需与查看器同源，或使用“打开报告”选择本地文件。");
      const res = await fetch(url, { cache: "no-store" });
      if (!res.ok) throw Error("读取报告失败（HTTP " + res.status + "）");
      raw = await res.text();
      label = decodeURIComponent(url.pathname.split("/").pop());
    }
    if (id !== request) return;
    [report, kind] = parseReport(raw);
    original = raw;
    sourceLabel = label;
    reference = !file && !queryPath && !params.has("current");
    active = kind === "flight" ? "overview" : kind;
    acquisitionIndex = 0;
    segmentIndex = 0;
    $("back-reference").hidden = reference;
    render();
    $("source").textContent =
      (reference ? "参考录波报告" : "当前报告") + " · " + label;
  } catch (err) {
    if (id !== request) return;
    report = null;
    kind = null;
    reference = false;
    original = null;
    $("back-reference").hidden = false;
    $("content").replaceChildren();
    $("content").setAttribute("aria-busy", "false");
    $("sections").replaceChildren();
    delete $("sections").dataset.kind;
    $("source").textContent = "报告未加载";
    $("error").textContent =
      err instanceof SyntaxError ? "文件不是有效的 JSON 报告。" : err.message;
    $("error").hidden = false;
  }
}
$("open").addEventListener("click", () => $("file").click());
$("file").addEventListener("change", (e) => {
  const f = e.target.files[0];
  if (f) {
    sourceFile = f;
    load(f);
  }
  e.target.value = "";
});
$("reload").addEventListener("click", () => load(sourceFile));
load();
