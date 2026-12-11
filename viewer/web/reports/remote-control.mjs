// Flight-page remote control panel for the XW Z1 aircraft.
//
// Commands are routed through one of the two local bridges, chosen by the
// page's `hardware` mode:
//   fly -> http://127.0.0.1:8773 (starlink-fly, aircraft WiFi Web RC; full control)
//   usb -> http://127.0.0.1:8774 (starlink-rc, USB serial console; discrete lines)
//
// The WiFi controls mirror `fly/web-control/static/index.html` exactly:
//
//   keyboard (takes over while any key is held):
//     Space            throttle: +5% per tap, decays to 10% idle after 2 s
//     ArrowUp/Down     forward / back      (pitch)
//     ArrowLeft/Right  strafe left / right (roll)
//     Digit1 / Digit3  turn left / right   (yaw)
//     Backquote        toggle the debug console
//   left stick         up = throttle, left/right = yaw
//   right stick        up/down = pitch, left/right = roll
//   send cadence       100 ms, forced every 1 s; Space also arms from idle
//
// The panel stops sending its heartbeat while hidden so the firmware's 10 s
// Web RC timeout disarms the aircraft.  When a bridge is offline every readout
// shows its `unavailable` reason instead of a fabricated zero.

export const BRIDGE = { fly: "http://127.0.0.1:8773", usb: "http://127.0.0.1:8774" };

/// Clamp a stick axis to the firmware's -100..100 integer range.
export function axis(value) {
  const number = Number(value);
  if (!Number.isFinite(number)) return 0;
  return Math.max(-100, Math.min(100, Math.round(number)));
}

export function routeFor(source) {
  return source === "fly" ? "fly" : "usb";
}

export function stickPayload(th, r, p, y) {
  return { th: axis(th), r: axis(r), p: axis(p), y: axis(y) };
}

export function buttonPayload(b, s = 1) {
  return { b, s: s ? 1 : 0 };
}

// Control feel constants, copied from fly's web-control page.
const KB_AXIS = 60;           // arrow-key pitch / roll magnitude (0..100)
const THROTTLE_STEP = 0.05;   // Space tap adds 5% throttle
const IDLE_THROTTLE = 0.10;   // armed idle throttle (10%)
const HOLD_TIME = 2000;       // ms after the last Space tap before dropping to idle
const CLIMB_RATE = 0.50;      // throttle rise rate (1/s)
const DESCEND_RATE = 0.12;    // throttle fall rate (1/s)
const SEND_INTERVAL = 100;    // minimum send interval (ms)
const FORCE_SEND = 1000;      // force a resend while idle (ms)

const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const element = (tag, className, text) => {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text != null) node.textContent = text;
  return node;
};
const format = (value, places, suffix = "") =>
  Number.isFinite(value) ? value.toFixed(places) + suffix : "—";

/// A spring-returning stick; `x`/`y` are normalised to -1..1 with y downward.
class Stick {
  constructor(surface) {
    this.surface = surface;
    this.knob = surface.querySelector(".rc-pad-dot");
    this.x = 0;
    this.y = 0;
    this.pointer = null;
    surface.onpointerdown = event => {
      this.pointer = event.pointerId;
      surface.setPointerCapture(event.pointerId);
      this.track(event);
    };
    surface.onpointermove = event => { if (event.pointerId === this.pointer) this.track(event); };
    const release = event => { if (event.pointerId === this.pointer) { this.pointer = null; this.reset(); } };
    surface.onpointerup = release;
    surface.onpointercancel = release;
  }

  track(event) {
    const box = this.surface.getBoundingClientRect();
    let dx = event.clientX - (box.left + box.width / 2);
    let dy = event.clientY - (box.top + box.height / 2);
    const limit = box.width / 2 - this.knob.offsetWidth / 2 - 4;
    const length = Math.hypot(dx, dy);
    if (length > limit) { dx = dx / length * limit; dy = dy / length * limit; }
    this.x = dx / limit;
    this.y = dy / limit; // down is positive
    this.knob.style.transform = `translate(${dx}px, ${dy}px)`;
  }

  reset() {
    this.x = 0;
    this.y = 0;
    this.knob.style.transform = "translate(0,0)";
  }
}

const isTyping = event => {
    const target = event.target;
    return !!target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA");
};

export function remoteControl(container, { source, isOpen, refresh }) {
  const link = routeFor(source);
  const base = BRIDGE[link];
  const fly = link === "fly";

  const kb = {
    fwd: false, back: false,
    turnLeft: false, turnRight: false,
    strafeLeft: false, strafeRight: false,
    target: 0, throttle: 0,
  };
  let lastStepTime = 0;
  let descending = false;
  let lastSend = 0;
  let lastForce = 0;
  let lastRc = { th: -100, r: 0, p: 0, y: 0 };
  let armPending = false;
  let consoleOpen = false;

  const state = {
    armed: null, mode: null, voltage: null, note: "",
    usbPorts: [], usbOpen: null, logSince: 0, started: false,
  };
  let session = new AbortController();
  const abort = () => { session.abort(); session = new AbortController(); };

  // ---- DOM -----------------------------------------------------------------
  const makeStick = (caption) => {
    const wrap = element("div", "rc-stick");
    const surface = element("div", "rc-pad");
    surface.tabIndex = 0;
    surface.setAttribute("aria-label", "拖动或方向键控制：" + caption);
    surface.append(element("span", "rc-pad-dot"));
    wrap.append(surface, element("span", "rc-stick-label", caption));
    return { wrap, surface };
  };

  const sticksRow = element("div", "rc-sticks-row");
  const left = makeStick("左摇杆 · 上=油门／左右=偏航");
  const right = makeStick("右摇杆 · 上下=俯仰／左右=横滚");
  sticksRow.append(left.wrap, right.wrap);
  const leftStick = new Stick(left.surface);
  const rightStick = new Stick(right.surface);

  const hint = element("p", "rc-note", "空格=油门(+5%/次，2 秒后回怠速)；↑↓=前进/后退；←→=左飞/右飞；1/3=左旋/右旋；`=控制台");

  const armButton = element("button", "rc-action", "解锁");
  const disarmButton = element("button", "rc-action", "上锁");
  const estopButton = element("button", "rc-action", "急停");
  armButton.type = disarmButton.type = estopButton.type = "button";
  const safetyRow = element("div", "rc-actions");
  safetyRow.append(armButton, disarmButton, estopButton);

  const modeRow = element("div", "rc-actions");
  const modes = fly
    ? [["6", "STAB"], ["7", "ACRO"], ["8", "ALTHOLD（回 STAB）"]]
    : [["raw", "RAW"], ["stab", "STAB"], ["acro", "ACRO"], ["auto", "AUTO"]];
  for (const [value, label] of modes) {
    const button = element("button", "rc-action", label);
    button.type = "button";
    button.onclick = () => changeMode(value);
    modeRow.append(button);
  }

  const consoleInput = element("input");
  Object.assign(consoleInput, { type: "text", placeholder: "控制台命令，如 ps / imu" });
  const consoleSend = element("button", "rc-action", "发送");
  consoleSend.type = "button";
  const consoleLog = element("pre", "rc-console");
  consoleLog.setAttribute("aria-label", "飞机控制台输出");
  consoleLog.textContent = "等待通道连接";
  const consoleRow = element("div", "rc-actions");
  consoleRow.append(consoleInput, consoleSend);

  const portSelect = element("select");
  portSelect.setAttribute("aria-label", "USB 串口");
  const openButton = element("button", "rc-action", "打开串口");
  openButton.type = "button";
  openButton.onclick = () => openPort(portSelect.value);
  const openRow = element("div", "rc-actions");
  openRow.append(portSelect, openButton);
  openRow.hidden = fly;

  const readout = element("p", "rc-readout", "油门 0%");
  const statusLine = element("p", "rc-status", "等待通道连接");
  statusLine.setAttribute("role", "status");
  const noteLine = element("p", "rc-note", "");

  const heading = text => element("h4", "rc-heading", text);
  const blocks = [element("section", "rc-block"), element("section", "rc-block"), element("section", "rc-block")];
  if (fly) {
    blocks[0].append(heading("摇杆与油门"), sticksRow, hint, readout);
  } else {
    blocks[0].append(heading("USB 串口"), openRow, element("p", "rc-note", "USB 仅离散指令：无摇杆／油门，只发上锁、模式与控制台命令"));
  }
  blocks[1].append(heading("解锁／上锁／急停"), safetyRow);
  blocks[2].append(heading("模式切换与控制台"), modeRow, consoleRow, consoleLog);
  const statusBlock = element("section", "rc-block");
  statusBlock.append(heading("心跳与状态"), statusLine, noteLine);
  container.replaceChildren(...blocks, statusBlock);

  if (!fly) consoleOpen = true;
  const applyConsole = () => { consoleLog.hidden = !consoleOpen; };

  // ---- control model (mirrors fly) ----------------------------------------
  const kbActive = () =>
    kb.fwd || kb.back || kb.turnLeft || kb.turnRight ||
    kb.strafeLeft || kb.strafeRight || kb.target > 0.001 || kb.throttle > 0.001;

  function currentRc() {
    // 未解锁时强制最低油门，确保解锁（arm）前油门为 0%：
    // 否则 kb.throttle 残留的 10% 待机油门会抬升油门，使飞机拒绝解锁。
    if (!state.armed) {
      return stickPayload(-100, 0, 0, 0);
    }
    if (kbActive()) {
      return stickPayload(
        kb.throttle * 200 - 100,
        (kb.strafeRight ? KB_AXIS : 0) - (kb.strafeLeft ? KB_AXIS : 0),
        (kb.fwd ? KB_AXIS : 0) - (kb.back ? KB_AXIS : 0),
        (kb.turnRight ? KB_AXIS : 0) - (kb.turnLeft ? KB_AXIS : 0),
      );
    }
    return stickPayload(
      -leftStick.y * 100,
      rightStick.x * 100,
      -rightStick.y * 100,
      leftStick.x * 100,
    );
  }

  /// Advance the throttle toward its target and return the next payload to send,
  /// or `null` when nothing changed and the forced-resend window has not elapsed.
  function stepControl() {
    const now = performance.now();
    const dt = lastSend ? (now - lastSend) / 1000 : SEND_INTERVAL / 1000;
    lastSend = now;
    readout.textContent = "油门 " + Math.round(kb.throttle * 100) + "%";

    if (!descending && now - lastStepTime >= HOLD_TIME) {
      descending = true;
      kb.target = IDLE_THROTTLE;
    }
    const rate = kb.target >= kb.throttle ? CLIMB_RATE : DESCEND_RATE;
    if (kb.throttle < kb.target - 0.001) kb.throttle = Math.min(kb.target, kb.throttle + rate * dt);
    else if (kb.throttle > kb.target + 0.001) kb.throttle = Math.max(kb.target, kb.throttle - rate * dt);
    else kb.throttle = kb.target;

    const rc = currentRc();
    const changed = Math.abs(rc.th - lastRc.th) > 2 || Math.abs(rc.r - lastRc.r) > 2 ||
      Math.abs(rc.p - lastRc.p) > 2 || Math.abs(rc.y - lastRc.y) > 2;
    if (changed || now - lastForce >= FORCE_SEND) {
      lastForce = now;
      lastRc = rc;
      return rc;
    }
    return null;
  }

  // ---- keyboard (fly mapping) ---------------------------------------------
  function onKeyDown(event) {
    if (isTyping(event)) return;
    if (event.repeat) { event.preventDefault(); return; }
    switch (event.code) {
      case "ArrowUp": kb.fwd = true; event.preventDefault(); break;
      case "ArrowDown": kb.back = true; event.preventDefault(); break;
      case "ArrowLeft": kb.strafeLeft = true; event.preventDefault(); break;
      case "ArrowRight": kb.strafeRight = true; event.preventDefault(); break;
      case "Digit1": kb.turnLeft = true; break;
      case "Digit3": kb.turnRight = true; break;
      case "Backquote":
        consoleOpen = !consoleOpen;
        applyConsole();
        event.preventDefault();
        break;
      case "Space":
        if (!state.armed) {
          armFromKeyboard();
        } else if (descending) {
          kb.target = Math.min(kb.throttle + THROTTLE_STEP, 1);
        } else {
          kb.target = Math.min(kb.target + THROTTLE_STEP, 1);
        }
        descending = false;
        lastStepTime = performance.now();
        event.preventDefault();
        break;
    }
  }

  function onKeyUp(event) {
    switch (event.code) {
      case "ArrowUp": kb.fwd = false; break;
      case "ArrowDown": kb.back = false; break;
      case "ArrowLeft": kb.strafeLeft = false; break;
      case "ArrowRight": kb.strafeRight = false; break;
      case "Digit1": kb.turnLeft = false; break;
      case "Digit3": kb.turnRight = false; break;
    }
  }

  // ---- commands ------------------------------------------------------------
  async function request(path, { method = "GET", body, type = "application/json" } = {}) {
    const response = await fetch(base + path, {
      method, cache: "no-store", headers: body != null ? { "Content-Type": type } : undefined, body,
      signal: AbortSignal.any([session.signal, AbortSignal.timeout(2500)]),
    });
    if (!response.ok) throw Error("服务返回 " + response.status);
    return response.json();
  }

  const note = text => { state.note = text; noteLine.textContent = text; };
  const showStatus = () => {
    statusLine.textContent = (fly ? "WiFi 8773" : "USB 8774") + " · " +
      (state.armed == null ? "解锁状态未知" : state.armed ? "已解锁" : "已上锁") +
      " · 模式 " + (state.mode == null ? "—" : state.mode) +
      " · 电压 " + format(state.voltage, 2, " V") +
      (fly ? "" : state.usbOpen ? " · 串口 " + state.usbOpen : "");
  };

  /// Press-and-release a Web RC button: the firmware arms on the rising edge.
  async function press(b) {
    await request("/fly/button", { method: "POST", body: JSON.stringify(buttonPayload(b, 1)) });
    await pause(100);
    await request("/fly/button", { method: "POST", body: JSON.stringify(buttonPayload(b, 0)) });
  }

  async function armFromKeyboard() {
    if (!fly || armPending) return;
    armPending = true;
    try {
      // The flight controller only arms at the lowest throttle.
      await request("/fly/rc", { method: "POST", body: JSON.stringify(stickPayload(-100, 0, 0, 0)) });
      await press(0);
    } catch (error) { armPending = false; note("解锁失败：" + error.message); }
  }

  async function line(text) {
    const response = await request("/rc/line", { method: "POST", body: text, type: "text/plain" });
    if (response.status !== "available") throw Error(response.reason || "串口不可用");
    consoleLog.append(text + "\n");
    consoleLog.scrollTop = consoleLog.scrollHeight;
  }

  async function command(action) {
    try {
      if (fly) await (action === "arm" ? armFromKeyboard() : press(action === "disarm" ? 1 : 2));
      else if (action === "disarm") await line("disarm");
      else note("USB 串口没有急停指令，请用上锁或断开动力");
      if (fly) note("");
    } catch (error) { note("指令失败：" + error.message); }
  }

  async function changeMode(value) {
    try {
      if (fly) await press(Number(value));
      else await line(value);
      note("");
    } catch (error) { note("模式切换失败：" + error.message); }
  }

  async function sendConsole() {
    const text = consoleInput.value.trim();
    if (!text) return;
    consoleInput.value = "";
    try {
      if (fly) await request("/fly/console", { method: "POST", body: text, type: "text/plain" });
      else await line(text);
      note("");
    } catch (error) { note("控制台命令失败：" + error.message); }
  }

  async function openPort(name) {
    if (!name) { note("没有可用的串口"); return; }
    try {
      const result = await request("/rc/open", { method: "POST", body: JSON.stringify({ port: name }) });
      if (result.status !== "available") throw Error(result.reason || "打开失败");
      state.usbOpen = result.port;
      state.logSince = 0;
      consoleLog.textContent = "";
      note("");
      showStatus();
    } catch (error) { note("打开串口失败：" + error.message); }
  }

  function appendLog(lines) {
    if (!lines?.length) return;
    const atEnd = consoleLog.scrollTop + consoleLog.clientHeight >= consoleLog.scrollHeight - 4;
    consoleLog.append(lines.join("\n") + "\n");
    while (consoleLog.childNodes.length > 400) consoleLog.firstChild.remove();
    if (atEnd) consoleLog.scrollTop = consoleLog.scrollHeight;
  }

  armButton.onclick = () => command("arm");
  disarmButton.onclick = () => command("disarm");
  estopButton.onclick = () => command("estop");
  consoleSend.onclick = () => sendConsole();
  consoleInput.onkeydown = event => { if (event.key === "Enter") sendConsole(); };
  applyConsole();

  // ---- polling loops (only while the panel is open) -----------------------
  async function sendLoop(signal) {
    if (signal.aborted) return;
    const rc = stepControl();
    if (rc) {
      try {
        await request("/fly/rc", { method: "POST", body: JSON.stringify(rc) });
        if (!signal.aborted) note("");
      } catch (error) { if (!signal.aborted) note(error.message); }
    }
    if (!signal.aborted) setTimeout(() => sendLoop(signal), SEND_INTERVAL);
  }

  async function heartbeatLoop(signal) {
    if (signal.aborted) return;
    try {
      const result = await request("/fly/heartbeat", { method: "POST", body: JSON.stringify({ t: 4 }) });
      if (signal.aborted) return;
      state.armed = result.armed;
      state.mode = result.mode;
      if (result.armed && armPending) {
        armPending = false;
        kb.target = IDLE_THROTTLE;
        kb.throttle = IDLE_THROTTLE;
      } else if (!result.armed) {
        // 未解锁时复位油门并放行后续解锁尝试，
        // 避免 armPending 卡死导致再点解锁无反应。
        armPending = false;
        kb.target = 0;
        kb.throttle = 0;
      }
      showStatus();
      note(result.warn ?? "");
    } catch (error) { if (!signal.aborted) { state.armed = null; note(error.message); showStatus(); } }
    finally { if (!signal.aborted) setTimeout(() => heartbeatLoop(signal), 1000); }
  }

  async function flyStatusLoop(signal) {
    if (signal.aborted) return;
    try {
      const result = await request("/fly/rc-status");
      if (signal.aborted) return;
      state.voltage = Number.isFinite(result.voltage) ? result.voltage : null;
      showStatus();
    } catch { if (!signal.aborted) { state.voltage = null; showStatus(); } }
    finally { if (!signal.aborted) setTimeout(() => flyStatusLoop(signal), 1000); }
  }

  async function consoleLoop(signal) {
    if (signal.aborted) return;
    try {
      const result = await request("/fly/console?since=" + state.logSince + "&limit=100");
      if (signal.aborted) return;
      if (result.status === "available") {
        if (state.logSince === 0) consoleLog.textContent = "";
        appendLog(result.lines);
        if (Number.isFinite(result.next)) state.logSince = result.next;
      }
    } catch { /* The heartbeat loop carries the connectivity note. */ }
    finally { if (!signal.aborted) setTimeout(() => consoleLoop(signal), 400); }
  }

  async function usbSetup(signal) {
    try {
      const result = await request("/rc/ports");
      if (signal.aborted) return;
      state.usbPorts = result.ports ?? [];
      portSelect.replaceChildren(...(state.usbPorts.length
        ? state.usbPorts.map(name => new Option(name, name))
        : [new Option("无可用串口", "")]));
      if (result.open) { state.usbOpen = result.open.port; showStatus(); }
      else if (state.usbPorts.length) await openPort(state.usbPorts[0]);
    } catch (error) { if (!signal.aborted) note(error.message); }
  }

  async function usbStatusLoop(signal) {
    if (signal.aborted) return;
    try {
      const result = await request("/rc/status");
      if (signal.aborted) return;
      state.usbOpen = result.open ? result.port : null;
      showStatus();
    } catch { if (!signal.aborted) { state.usbOpen = null; showStatus(); } }
    finally { if (!signal.aborted) setTimeout(() => usbStatusLoop(signal), 1000); }
  }

  async function usbLogLoop(signal) {
    if (signal.aborted) return;
    try {
      const result = await request("/rc/log?since=" + state.logSince + "&limit=100");
      if (signal.aborted) return;
      if (result.status === "available") {
        if (state.logSince === 0) consoleLog.textContent = "";
        appendLog(result.lines);
        if (Number.isFinite(result.next)) state.logSince = result.next;
      }
    } catch { /* The status loop carries the connectivity note. */ }
    finally { if (!signal.aborted) setTimeout(() => usbLogLoop(signal), 400); }
  }

  function start() {
    state.started = true;
    abort();
    const signal = session.signal;
    if (fly) {
      window.addEventListener("keydown", onKeyDown);
      window.addEventListener("keyup", onKeyUp);
      sendLoop(signal);
      heartbeatLoop(signal);
      flyStatusLoop(signal);
      consoleLoop(signal);
    } else {
      usbSetup(signal);
      usbStatusLoop(signal);
      usbLogLoop(signal);
    }
  }

  function stop() {
    state.started = false;
    window.removeEventListener("keydown", onKeyDown);
    window.removeEventListener("keyup", onKeyUp);
    kb.fwd = kb.back = kb.turnLeft = kb.turnRight = kb.strafeLeft = kb.strafeRight = false;
    kb.target = 0;
    abort();
    state.armed = null;
    state.mode = null;
    showStatus();
    note(fly ? "遥控面板已隐藏，心跳停止；固件 10 秒后自动上锁" : "USB 面板已隐藏");
  }

  // Watchdog: keep the keyboard binding and heartbeat alive only while the
  // panel is visible and the tab is foregrounded.
  setInterval(() => {
    const visible = isOpen() && !document.hidden;
    if (visible && !state.started) start();
    else if (!visible && state.started) stop();
  }, 120);

  refresh();
  return {
    state,
    get active() { return state.started; },
    sync: () => { if (isOpen() && !document.hidden) start(); },
  };
}
