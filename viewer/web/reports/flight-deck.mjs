const layoutKey = "leopnt.flight-window-layout";
const el = id => document.getElementById(id);

export function flightDeck(repaint) {
  const layer = el("deck-windows");
  const toolbar = el("deck-tools");
  const zoom = layer.parentElement.querySelector(".scene-zoom");
  const globe = el("toggle-flight-globe");
  const panels = new Map();
  const tools = new Map([...document.querySelectorAll("[data-deck-tool]")]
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

  function fit(panel) {
    const w = panelAreaWidth(), h = panelAreaHeight();
    if (panel.node.hidden || w <= 16 || h <= 16) return;
    const [requestedX, requestedY, requestedWidth, requestedHeight] = panel.preferred ?? [];
    const autoWidth = Math.max(panel.width, Math.min(panel.maxWidth, Math.round(w * 0.62)));
    const width = Math.min(w - 16, Math.max(245, panel.auto ? autoWidth : requestedWidth));
    const style = panel.node.style;
    if (style.width !== width + "px") style.width = width + "px";
    let desiredHeight = requestedHeight;
    if (panel.auto) {
      const padding = getComputedStyle(panel.content);
      desiredHeight = Math.ceil(panel.body.getBoundingClientRect().height + panel.header.getBoundingClientRect().height
        + parseFloat(padding.paddingTop) + parseFloat(padding.paddingBottom) + 2 * panel.node.clientTop);
    }
    const height = Math.min(h - 16, Math.max(150, desiredHeight));
    const x = Math.max(8, Math.min(w - width - 8, requestedX ?? (panel.left ? 18 : w - width - 12)));
    const y = Math.max(8, Math.min(h - height - 8, requestedY ?? (panel.bottom ? h - height - 12 : 18)));
    const rect = [x, y, width, height];
    if (panel.rect?.every((value, index) => value === rect[index])) return;
    panel.rect = rect;
    style.left = x + "px";
    style.top = y + "px";
    style.height = height + "px";
  }

  function remember(panel) {
    layout[panel.key] = { rect: panel.preferred, auto: panel.auto };
    save();
  }

  function create(key, title, nodes, { left = false, bottom = false, width = 370, maxWidth = width } = {}) {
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
    const content = document.createElement("div");
    content.className = "deck-window-content";
    const body = document.createElement("div");
    body.className = "deck-window-body";
    body.append(...nodes);
    content.append(body);
    const grip = document.createElement("div");
    grip.className = "deck-window-grip";
    grip.tabIndex = 0;
    grip.setAttribute("aria-label", "调整窗口大小");
    grip.title = "拖动或用方向键调整大小";
    const saved = layout[key];
    const rect = saved?.rect ?? saved;
    const preferred = Array.isArray(rect) && rect.length === 4 && rect.every(Number.isFinite) ? rect : null;
    const panel = { key, node, header, content, body, left, bottom, width, maxWidth, preferred,
      auto: !preferred || saved?.auto !== false };
    const adapt = document.createElement("button");
    adapt.type = "button";
    adapt.className = "deck-window-adapt";
    adapt.textContent = "适配";
    adapt.setAttribute("aria-label", "适配内容");
    adapt.title = "恢复按内容自动调整窗口大小";
    adapt.onclick = () => {
      panel.auto = true;
      fit(panel);
      remember(panel);
      repaint();
    };
    header.append(heading, adapt);
    for (const [label, symbol] of [["最小化", "−"], ["关闭", "×"]]) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = symbol;
      button.setAttribute("aria-label", label + title);
      button.title = label;
      button.onclick = () => close(key, true, label === "最小化");
      header.append(button);
    }
    node.append(header, content, grip);
    layer.append(node);
    panels.set(key, panel);
    observer.observe(body);
    tools.get(key)?.setAttribute("aria-controls", node.id);
    tools.get(key)?.setAttribute("aria-expanded", "false");
    node.onpointerdown = () => { node.style.zIndex = ++z; };
    for (const [handle, resize] of [[header, false], [grip, true]]) {
      const move = (base, dx, dy) => {
        const [x, y, width, height] = base;
        if (resize) {
          panel.auto = false;
          panel.preferred = [x, y, width + dx, height + dy];
        } else {
          panel.preferred = [x + dx, y + dy, panel.preferred?.[2] ?? width, panel.preferred?.[3] ?? height];
        }
        fit(panel);
        repaint();
      };
      let drag, moved;
      handle.onpointerdown = event => {
        if (event.button !== 0 || event.target.closest("button")) return;
        handle.setPointerCapture(event.pointerId);
        moved = false;
        drag = [event.clientX, event.clientY, panel.rect.slice()];
        event.preventDefault();
      };
      handle.onpointermove = event => {
        if (!drag) return;
        const dx = event.clientX - drag[0], dy = event.clientY - drag[1];
        if (!moved && dx === 0 && dy === 0) return;
        moved = true;
        move(drag[2], dx, dy);
      };
      handle.onlostpointercapture = () => {
        if (drag && moved) {
          if (!resize) {
            const [x, y, width, height] = panel.rect;
            const right = panelAreaWidth() - width - 8, bottom = panelAreaHeight() - height - 8;
            panel.preferred[0] = x < 20 ? 8 : right - x < 12 ? right : x;
            panel.preferred[1] = y < 20 ? 8 : bottom - y < 12 ? bottom : y;
            fit(panel);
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
    panel.node.hidden = false;
    fit(panel);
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

  let fitFrame = 0;
  const observer = new ResizeObserver(() => {
    if (fitFrame) return;
    fitFrame = requestAnimationFrame(() => {
      fitFrame = 0;
      for (const panel of panels.values()) fit(panel);
      repaint();
    });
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
      for (const panel of panels.values()) {
        panel.preferred = null;
        panel.auto = true;
        fit(panel);
      }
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
