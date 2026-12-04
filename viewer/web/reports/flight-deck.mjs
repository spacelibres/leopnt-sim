const layoutKey = "leopnt.flight-window-layout";
const el = id => document.getElementById(id);

export function flightDeck(repaint) {
  const layer = el("deck-windows");
  const toolbar = el("deck-tools");
  const zoom = layer.parentElement.querySelector(".scene-zoom");
  const globe = el("toggle-flight-globe");
  const panels = new Map();
  const tools = new Map([...toolbar.querySelectorAll("[data-deck-tool]")]
    .map(button => [button.dataset.deckTool, button]));
  let layout = {};
  try { layout = JSON.parse(localStorage.getItem(layoutKey)) ?? {}; } catch { /* Optional layout storage. */ }
  let z = 0;

  function save() {
    try { localStorage.setItem(layoutKey, JSON.stringify(layout)); } catch { /* Private or restricted browser. */ }
  }

  // Keep the controls that live inside the scene outside the floating area.
  // All windows share that area and can overlap each other.
  const panelAreaWidth = () => Math.min(layer.clientWidth, toolbar.offsetLeft - layer.offsetLeft,
    globe.offsetWidth ? globe.offsetLeft - layer.offsetLeft : Infinity);
  const panelAreaHeight = () => Math.min(layer.clientHeight, zoom.offsetTop - layer.offsetTop);

  function fit(panel, rect) {
    const w = panelAreaWidth(), h = panelAreaHeight();
    const width = Math.min(w - 16, Math.max(Math.min(245, w - 16), rect[2]));
    const height = Math.min(h - 16, Math.max(Math.min(150, h - 16), rect[3]));
    if (width <= 0 || height <= 0) return;
    const x = Math.max(8, Math.min(w - width - 8, rect[0]));
    const y = Math.max(8, Math.min(h - height - 8, rect[1]));
    panel.rect = [x, y, width, height];
    [panel.node.style.left, panel.node.style.top, panel.node.style.width, panel.node.style.height] =
      panel.rect.map(value => value + "px");
  }

  function remember(panel) {
    layout[panel.key] = panel.rect;
    save();
  }

  function create(key, title, nodes, { left = false, bottom = false, width = 370, height = 420 } = {}) {
    const node = document.createElement("section");
    node.className = "deck-window";
    node.id = "deck-window-" + key;
    node.hidden = true;
    node.setAttribute("aria-label", title);
    const header = document.createElement("div");
    header.className = "deck-window-title";
    header.tabIndex = 0;
    header.title = "拖动窗口。聚焦后也可用方向键移动";
    const heading = document.createElement("strong");
    heading.textContent = title;
    const body = document.createElement("div");
    body.className = "deck-window-content";
    body.append(...nodes);
    const grip = document.createElement("div");
    grip.className = "deck-window-grip";
    grip.tabIndex = 0;
    grip.setAttribute("aria-label", "调整窗口大小");
    grip.title = "拖动或用方向键调整大小";
    const panel = { key, node, heading, defaults: () => [
      left ? 18 : panelAreaWidth() - width - 12,
      bottom ? panelAreaHeight() - height - 12 : 18,
      width, height,
    ] };
    for (const [label, symbol] of [["最小化", "−"], ["关闭", "×"]]) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = symbol;
      button.setAttribute("aria-label", label + title);
      button.title = label;
      button.onclick = () => close(key, true, label === "最小化");
      header.append(button);
    }
    header.prepend(heading);
    node.append(header, body, grip);
    layer.append(node);
    panels.set(key, panel);
    tools.get(key)?.setAttribute("aria-controls", node.id);
    tools.get(key)?.setAttribute("aria-expanded", "false");
    node.onpointerdown = () => { node.style.zIndex = ++z; };
    for (const [handle, resize] of [[header, false], [grip, true]]) {
      const move = (base, dx, dy) => {
        const next = base.slice();
        next[resize ? 2 : 0] += dx;
        next[resize ? 3 : 1] += dy;
        fit(panel, next);
        repaint();
      };
      let drag;
      handle.onpointerdown = event => {
        if (event.button !== 0 || event.target.closest("button")) return;
        handle.setPointerCapture(event.pointerId);
        drag = [event.clientX, event.clientY, panel.rect.slice()];
        event.preventDefault();
      };
      handle.onpointermove = event => {
        if (drag) move(drag[2], event.clientX - drag[0], event.clientY - drag[1]);
      };
      handle.onlostpointercapture = () => {
        if (drag) {
          if (!resize) {
            const [x, y, width, height] = panel.rect;
            const right = panelAreaWidth() - width - 8, bottom = panelAreaHeight() - height - 8;
            fit(panel, [x < 20 ? 8 : right - x < 12 ? right : x,
              y < 20 ? 8 : bottom - y < 12 ? bottom : y, width, height]);
          }
          remember(panel);
        }
        drag = null;
      };
      handle.onkeydown = event => {
        if (event.target !== handle) return;
        const shift = { ArrowLeft: [-16, 0], ArrowRight: [16, 0], ArrowUp: [0, -16], ArrowDown: [0, 16] }[event.key];
        if (!shift) return;
        event.preventDefault();
        move(panel.rect, ...shift);
        remember(panel);
      };
    }
    return body;
  }

  function open(key) {
    const panel = panels.get(key);
    if (!panel) return;
    const saved = layout[key];
    const rect = panel.rect ?? (Array.isArray(saved) && saved.length === 4 && saved.every(Number.isFinite) ? saved : panel.defaults());
    fit(panel, rect);
    panel.node.hidden = false;
    panel.node.style.zIndex = ++z;
    tools.get(key)?.setAttribute("aria-expanded", "true");
    tools.get(key)?.classList.remove("deck-minimized");
    repaint();
  }

  function close(key, focus = false, minimized = false) {
    const panel = panels.get(key);
    if (!panel || panel.node.hidden) return;
    panel.node.hidden = true;
    tools.get(key)?.setAttribute("aria-expanded", "false");
    tools.get(key)?.classList.toggle("deck-minimized", minimized);
    if (focus) tools.get(key)?.focus();
    panel.onclose?.();
    repaint();
  }

  const observer = new ResizeObserver(() => {
    for (const panel of panels.values()) if (!panel.node.hidden) fit(panel, panel.rect);
    repaint();
  });
  observer.observe(layer);
  observer.observe(toolbar);
  observer.observe(zoom);
  observer.observe(globe);
  for (const [key, button] of tools) {
    button.onclick = () => {
      if (panels.get(key)?.node.hidden === false) close(key, true);
      else open(key);
    };
  }
  layer.addEventListener("keydown", event => {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    const target = event.target.closest(".deck-window");
    if (!target || document.querySelector(":popover-open")) return;
    event.stopPropagation();
    close(target.id.slice("deck-window-".length), true);
  });
  return {
    create, open, close,
    atClose(key, callback) { panels.get(key).onclose = callback; },
    isOpen(key) { return panels.get(key)?.node.hidden === false; },
    get visible() { return [...panels.values()].map(p => p.node).filter(node => !node.hidden); },
    reset() {
      layout = {};
      for (const panel of panels.values()) fit(panel, panel.defaults());
      save();
      repaint();
    },
  };
}

export function flightRunHistory(container, resetLayout) {
  const controls = document.createElement("div");
  controls.className = "deck-log-controls";
  const runSelect = document.createElement("select");
  runSelect.setAttribute("aria-label", "运行记录");
  const filter = document.createElement("select");
  filter.setAttribute("aria-label", "筛选日志");
  for (const [key, label] of [["all", "全部"], ["fix", "出解"], ["missing", "缺测"], ["warning", "告警"]])
    filter.add(new Option(label, key));
  const download = document.createElement("button");
  download.textContent = "导出 JSONL";
  const reset = document.createElement("button");
  reset.textContent = "重置浮窗布局";
  reset.onclick = resetLayout;
  const hint = document.createElement("p");
  hint.role = "status";
  const body = document.createElement("div");
  body.className = "deck-log-rows";
  controls.append(runSelect, filter, download, reset);
  container.append(controls, hint, body);
  const runs = [];
  let mode = "sim";

  function current() {
    return runs.find(run => String(run.id) === runSelect.value);
  }

  function render() {
    const run = current();
    download.disabled = !run;
    const rows = run?.rows.filter(row => filter.value === "all" || row.kind === filter.value) ?? [];
    hint.textContent = run ? rows.length + " 条 · 显示最近 100 条" : "开始试验后记录各观测窗";
    body.replaceChildren(...rows.slice(-100).reverse().map(row => {
      const line = document.createElement(row.seek ? "button" : "div");
      line.className = "deck-log-entry";
      line.dataset.kind = row.kind;
      const label = document.createElement("span");
      label.textContent = Number.isFinite(row.epoch) ? row.epoch.toFixed(3) + " s" : "试验";
      const detail = document.createElement("span");
      detail.textContent = row.message;
      line.append(label, detail);
      if (row.seek) line.onclick = () => {
        if (run.finished && !run.canSeek?.() || !row.seek())
          hint.textContent = "该记录已归档。导出后可保留完整的观测历元和状态。";
      };
      return line;
    }));
  }

  function selectRuns(preferred = null) {
    const available = runs.filter(run => run.mode === mode).reverse();
    runSelect.replaceChildren(...(available.length ? available.map(run => new Option(run.title + " · " + run.label, run.id))
      : [new Option("当前无试验", "")]));
    if (preferred !== null && available.some(run => String(run.id) === String(preferred)))
      runSelect.value = preferred;
    render();
  }

  runSelect.onchange = filter.onchange = render;
  download.onclick = () => {
    const run = current();
    if (!run) return;
    const body = run.rows.map(({ seek, ...row }) => JSON.stringify({
      mode: run.mode, source: run.title, ...row,
    })).join("\n") + "\n";
    const url = URL.createObjectURL(new Blob([body], { type: "application/x-ndjson" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = "leopnt-" + run.mode + "-" + run.started.replace(/[:.]/g, "-") + ".jsonl";
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 500);
  };

  let scheduled;
  return {
    setMode(value) { mode = value; selectRuns(); },
    start(title, canSeek) {
      const started = new Date();
      const run = { id: runs.length, title, mode, started: started.toISOString(),
        label: started.toLocaleTimeString("zh-CN", { hour12: false }), rows: [], canSeek };
      runs.push(run);
      selectRuns(run.id);
      return {
        add(entry) {
          run.rows.push({ ...entry, recorded_at: new Date().toISOString() });
          if (current() === run && scheduled == null)
            scheduled = setTimeout(() => { scheduled = null; render(); }, 250);
        },
        end() { run.finished = true; },
      };
    },
  };
}
