import { calculateSimulationCore } from "./navigation-core.mjs";
import { levelNorth, usbPose } from "./usb-attitude.mjs";
import { skyplot } from "./skyplot.mjs?v=0.9.7";
import { attitudeHistory } from "./attitude-history.mjs";
import { localTimeFields } from "./ocm-clock.mjs?v=0.9.7";

// Attitude sources.  All three carry the same body-quaternion ABI, so the pose
// pipeline is source-agnostic and only the link differs:
//   `usb`  — 8772 bridge, the attitude module on its own serial port;
//   `usb2` — 8775 bridge, the aircraft's own serial link (a second instance of
//            the serial bridge, since one process reads one COM port);
//   `fly`  — 8773 bridge, the aircraft's WiFi telemetry (no serial link).
// GNSS still comes from the module on the 8772 bridge's `--gnss` port, so ＧＰＳ
// ／北斗 is independent of the selected attitude source.
// `capture` replays a recorded body-attitude window for the flight recorder.
const sources = {
  usb: {
    base: "http://127.0.0.1:8772", attitude: "/attitude", capture: "/capture",
    gnss: "http://127.0.0.1:8772", label: "姿态模块（串口 · 8772）",
  },
  usb2: {
    base: "http://127.0.0.1:8775", attitude: "/attitude", capture: "/capture",
    gnss: "http://127.0.0.1:8772", label: "飞行器（串口 · 8775）",
  },
  fly: {
    base: "http://127.0.0.1:8773", attitude: "/fly/attitude", capture: "/fly/capture",
    telemetry: "/fly/telemetry", gnss: "http://127.0.0.1:8772",
    label: "飞行器（WiFi · 8773）",
  },
};
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const number = (value, places, suffix = "") =>
  Number.isFinite(value) ? value.toFixed(places) + suffix : "—";
// A measured ground track is one point per distinct GNSS fix.  Consecutive
// fixes closer than the movement floor are dropped as receiver noise, and a
// link gap above the timeout starts a new segment so the polyline is not
// bridged across missing data.
const trackLimit = 1800, trackGapMs = 6000, trackMoveM = 0.4;

// Real measured motion for the flight page: the newest fix not later than
// `utc` is zero-order held (never interpolated) into `frame`, and the ENU
// velocity is a finite difference of the two newest distinct fixes (category
// `derived`; null while only one distinct fix exists, never 0).  Returns null
// when no fix falls inside the same 2 s hold window `fixAt` uses, so the caller
// treats the epoch as missing instead of inventing one.  Kept pure (the fix log
// is passed in) so it is unit-testable without a DOM; `measuredAt` supplies the
// live `recentFixes`.
export function holdFix(fixes, frame, utc) {
  const held = fixes.findLast(fix => fix.utc <= utc && utc - fix.utc <= 2000);
  if (!held) return null;
  const previous = fixes.findLast(fix => fix.utc < held.utc) ?? null;
  const dtSeconds = previous ? (held.utc - previous.utc) / 1000 : 0;
  const position = frame(held.ecef);
  const prior = previous ? frame(previous.ecef) : null;
  return {
    position, ecef: held.ecef, fix_utc: held.utc, age_ms: utc - held.utc,
    velocity: prior && dtSeconds > 0
      ? position.map((value, i) => (value - prior[i]) / dtSeconds) : null,
    source: "gnss_zero_order_hold",
  };
}

export function usbNavigation(refresh, skyVisible, source = "usb") {
  let link = sources[source] ?? sources.usb;
  async function fetchJson(url, session) {
    const response = await fetch(url, {
      cache: "no-store", signal: AbortSignal.any([session, AbortSignal.timeout(2500)]),
    });
    if (!response.ok) throw Error(link.label + "服务不可用");
    return response.json();
  }
  const request = (path, session) => fetchJson(link.base + path, session);
  // GPS／北斗 reads the 8772 USB bridge even when the attitude comes from fly.
  const requestGnss = session => fetchJson(link.gnss + "/gnss", session);
  const el = id => document.getElementById("usb-" + id);
  const fixFields = document.querySelectorAll("[data-usb-fix]");
  const fixTimeLabels = document.querySelectorAll("[data-usb-fix-time-label]");
  const filter = el("sky-system");
  const chart = skyplot(el("sky"), el("sky-rows"), el("sky-selection"));
  const history = attitudeHistory(el("attitude-chart"), {
    roll: el("history-roll"), pitch: el("history-pitch"), yaw: el("history-yaw"),
  });
  // Keep the persistent "source" label next to the attitude readout in sync.
  const showSource = () => {
    el("attitude-source-note").textContent = "姿态来源：" + link.label;
  };
  let attitude, reference, gnss, gnssEcef, origin, starlink, skyState, skyObserver, hybridSky;
  let priorSample, attitudeReceivedAt, gnssReceivedAt, modulePosition;
  let streamSession, streamCursor, breakMeasuredTrack = false;
  const recentFixes = [];
  // Raw measured GNSS fixes, resolved lazily against the same local frame
  // `livePose` latches, so the measured track head coincides with the live
  // aircraft.  `break` marks the first point of each segment after a gap.
  const measuredFixes = [];
  let latestPointAt = -Infinity;
  let imuSession, gnssSession;
  // Latest aircraft telemetry frame (fly source only), snapshotted for logging.
  let aircraftData, aircraftReceivedAt, aircraftSession;

  const skyLegends = {
    STARLINK: "青色 Starlink 仿真星位",
    HYBRID: "蓝色 GPS · 橙色北斗",
    GNSS: "蓝色 GPS · 橙色北斗 · 紫色 QZSS",
    GPS: "蓝色 GPS", BDS: "橙色北斗", QZSS: "紫色 QZSS",
  };

  const selectSky = () => {
    const legend = el("sky-legend");
    const fixKey = el("sky-legend-fix");
    const text = skyLegends[filter.value] ?? "";
    const fixText = filter.value === "HYBRID" ? "实心表示参与当窗 IQ 定位" : "实心表示模块 GSA 标记参与定位";
    if (legend.textContent !== text) legend.textContent = text;
    if (fixKey.textContent !== fixText) fixKey.textContent = fixText;
    fixKey.hidden = filter.value === "STARLINK";
    const rows = filter.value === "STARLINK" ? starlink ?? []
      : filter.value === "HYBRID" ? hybridSky ?? []
      : (gnss?.satellites ?? []).filter(row => filter.value === "GNSS" || row.system === filter.value);
    const plotted = chart.draw(rows, filter.value);
    const active = rows.filter(row => row.used).length;
    el("sky-note").textContent = filter.value === "STARLINK"
      ? starlink == null ? "等待当前仿真历元的 HPOP 或 OCM 星位"
        : (skyState === "hpop" ? "HPOP" : "OCM") + " 仿真 · 地平线以上 " + plotted + " 颗 · " + skyObserver
      : filter.value === "HYBRID" ? (hybridSky?.length
        ? "广播星历仿真 · 以模拟无人机为观测点 · " + plotted + " 路下行"
        : "等待 GPS／北斗混合仿真生成链路")
      : gnss?.status !== "available" ? "等待 GPS／北斗模块输出卫星观测"
        : "模块实测 · 图中 " + plotted + " / " + rows.length + " 颗 · GSA 标记参与 " + active + " 颗";
  };
  filter.onchange = () => {
    latestPointAt = -Infinity;
    selectSky();
    refresh();
  };
  el("live").onchange = () => {
    origin = null;
    measuredFixes.length = 0;
    refresh();
  };
  el("align").onclick = () => {
    if (!attitude?.sample) return;
    reference = attitude.sample.slice(1);
    history.clear();
    refresh();
  };

  async function readAttitude(signal) {
    if (signal.aborted) return;
    try {
      const result = await request(link.attitude, signal);
      if (signal.aborted) return;
      if (attitude?.session && result.session !== attitude.session) history.clear();
      if (result.session !== attitude?.session || !result.sample) {
        reference = null;
        priorSample = null;
      } else if (attitude?.sample && result.sample[0] > attitude.sample[0]) {
        priorSample = attitude.sample;
      }
      attitude = result;
      attitudeReceivedAt = performance.now();
      if (attitude.sample) reference ??= attitude.sample.slice(1);
      if (attitude.sample) {
        const [tick, ...q] = attitude.sample;
        history.push(tick, usbPose(reference, q, q, 0, null, levelNorth, null, null));
      } else history.unavailable();
      el("attitude-status").textContent = attitude.sample
        ? "姿态已接收 · 相对对准 · 收件龄 " + number((attitude.now_us - attitude.sample[0]) / 1000, 0, " ms")
        : "姿态不可用 · 等待有效机体四元数";
    } catch {
      if (signal.aborted) return;
      attitude = null;
      priorSample = null;
      reference = null;
      history.unavailable();
      el("attitude-status").textContent = "姿态未连接 · 等待本机 " + link.label + " 服务";
    } finally {
      if (!signal.aborted) {
        el("align").disabled = !attitude?.sample;
        refresh();
        // Live pose updates must fit inside the attitude freshness window.
        const fast = el("live").value !== "off";
        setTimeout(() => readAttitude(signal), fast ? 65 : 250);
      }
    }
  }

  // Poll the aircraft's full telemetry frame so the log export can attach it
  // to each recorded observation.  Only the fly source exposes this endpoint.
  async function readAircraft(signal) {
    if (signal.aborted) return;
    try {
      const result = await request(link.telemetry, signal);
      if (signal.aborted) return;
      aircraftData = result?.telemetry
        ? { ...result.telemetry, received_at: new Date().toISOString(), age_ms: result.age_ms ?? null,
          bridge_session: result.session ?? null, bridge_telemetry_received_us: result.bridge_telemetry_received_us ?? null,
          telemetry_transport: result.telemetry_transport ?? null }
        : null;
      aircraftReceivedAt = performance.now();
    } catch {
      if (!signal.aborted) aircraftData = null;
    } finally {
      if (!signal.aborted) setTimeout(() => readAircraft(signal), 200);
    }
  }

  // Append one distinct GNSS fix to the measured track.  A fix is dropped when
  // it repeats the previous epoch or when it barely moved; a long gap starts a
  // new segment.  The list stays bounded so the longest walk remains cheap.
  function appendMeasuredFix(utc, ecef) {
    const last = measuredFixes.at(-1);
    if (last && utc <= last.utc) return;
    if (last && !breakMeasuredTrack && utc - last.utc <= trackGapMs &&
        Math.hypot(ecef[0] - last.ecef[0], ecef[1] - last.ecef[1], ecef[2] - last.ecef[2]) < trackMoveM)
      return;
    measuredFixes.push({ utc, ecef, break: breakMeasuredTrack || !last || utc - last.utc > trackGapMs });
    breakMeasuredTrack = false;
    if (measuredFixes.length > trackLimit)
      measuredFixes.splice(0, measuredFixes.length - trackLimit);
  }

  function positionEcef(fix) {
    if (fix?.status !== "available" || !Number.isFinite(fix.ellipsoid_m)) return null;
    if (fix.source === "casic_nav_sol") {
      const ecef = fix.position_ecef_m;
      return Array.isArray(ecef) && ecef.length === 3 && ecef.every(Number.isFinite) ? ecef : null;
    }
    return calculateSimulationCore("gnss_ecef", fix);
  }

  function positionReceipt(fix) {
    return fix?.timing?.nav_sol ?? fix?.timing?.gga;
  }

  function rememberDatedFix(fix, ecef) {
    const utc = Date.parse(fix?.utc);
    if (!ecef || !Number.isFinite(utc)) return;
    const at = recentFixes.findIndex(row => row.utc >= utc);
    if (at >= 0 && recentFixes[at].utc === utc) return;
    recentFixes.splice(at < 0 ? recentFixes.length : at, 0, { utc, ecef });
    if (recentFixes.length > 16) recentFixes.shift();
    appendMeasuredFix(utc, ecef);
  }

  function showModuleFix(fix, ecef, session, stamp, connected) {
    if (session && session === modulePosition?.session && stamp < modulePosition.stamp) return;
    const available = fix?.status === "available";
    const sigma = fix?.receiver_position_quality?.gst?.reported_sigma_enu_m;
    const gst = Array.isArray(sigma) && sigma.length === 3 && sigma.every(Number.isFinite)
      ? "GST 东／北／垂直 σ " + sigma.map(value => number(value, 1)).join("／") + " m" : null;
    modulePosition = { fix: available ? fix : null, session, stamp, receivedAt: performance.now() };
    gnssEcef = ecef;
    showGnss(available
      ? ["GPS／北斗模块定位", fix.dimension ? fix.dimension + "D" : null,
        fix.used_count != null ? fix.used_count + " 颗" : null,
        fix.source === "casic_nav_sol" ? "NAV-SOL" : fix.used_count != null ? "GGA" : null,
        gst,
        fix.hdop != null ? "HDOP " + number(fix.hdop, 1) : null].filter(Boolean).join(" · ")
      : connected ? "模块已连接 · 当前无定位解" : "GPS／北斗未连接", available);
    updateFixFields(available ? fix : null);
  }

  function openFixStream(signal) {
    if (signal.aborted) return;
    const streamUrl = () => link.gnss + "/gnss-fixes" + (streamCursor ? "?after=" + streamCursor : "");
    const onEvent = {
      ready(row) { streamSession = row.session; },
      gap() {
        recentFixes.length = 0;
        breakMeasuredTrack = true;
      },
      fix(row) {
        if (row.session !== streamSession) return;
        const ecef = positionEcef(row.fix);
        rememberDatedFix(row.fix, ecef);
        const age = row.bridge_sent_us - positionReceipt(row.fix)?.bridge_received_us;
        if ((row.latest_fix_at_ready ?? row.latest_gga_at_ready) && age >= 0 && age <= 3_000_000) {
          showModuleFix(row.fix, ecef, row.session, row.bridge_ready_us, true);
        }
        if (el("live").value !== "off") refresh();
      },
    };
    const types = Object.keys(onEvent);
    const receive = ({ type, data, lastEventId }) => {
      if (signal.aborted) return;
      onEvent[type](JSON.parse(data));
      if (/^\d+:\d+$/.test(lastEventId)) streamCursor = lastEventId;
    };
    let closeTransport;
    const close = () => closeTransport?.();
    const disconnected = closed => {
      if (signal.aborted) return;
      streamSession = null;
      if (!closed) return;
      close();
      signal.removeEventListener("abort", close);
      // A definitive HTTP error needs a new EventSource, with the last ID
      // this page processed. Fetch-only bridges continue to supply snapshots.
      setTimeout(() => openFixStream(signal), 2500);
    };
    function openOnPage() {
      const stream = new EventSource(streamUrl());
      closeTransport = () => stream.close();
      for (const type of types) stream.addEventListener(type, receive);
      stream.onerror = () => disconnected(stream.readyState === EventSource.CLOSED);
    }

    signal.addEventListener("abort", close, { once: true });
    try {
      const worker = new Worker(new URL("./gnss-fix-stream-worker.mjs", import.meta.url), { type: "module" });
      closeTransport = () => worker.terminate();
      worker.onmessage = ({ data }) => {
        if (data.type === "disconnect") disconnected(data.closed);
        else receive(data);
      };
      worker.onerror = event => {
        event.preventDefault();
        close();
        if (signal.aborted) return;
        streamSession = null;
        openOnPage();
      };
      worker.postMessage({ url: streamUrl(), types });
    } catch {
      close();
      openOnPage();
    }
  }

  async function readGnss(signal) {
    if (signal.aborted) return;
    try {
      const result = await requestGnss(signal);
      if (signal.aborted) return;
      gnss = result;
      gnssReceivedAt = performance.now();
      const fix = result.fix;
      const ecef = positionEcef(fix);
      showModuleFix(fix, ecef, result.session, result.bridge_snapshot_us, result.status === "available");
      if (!streamSession && ecef) {
        const dated = fix.utc ? fix : result.confirmed_fix;
        rememberDatedFix(dated, dated === fix ? ecef : positionEcef(dated));
      }
    } catch {
      if (signal.aborted) return;
      gnss = null;
      if (!modulePosition || performance.now() - modulePosition.receivedAt > 1800 || !streamSession) {
        showModuleFix(null, null, null, null, false);
      }
    }
    if (!["STARLINK", "HYBRID"].includes(filter.value)) selectSky();
    if (el("live").value !== "off") refresh();
    const fast = ["gnss", "hybrid"].includes(el("live").value);
    setTimeout(() => readGnss(signal), fast && !streamSession ? 100 : 500);
  }

  function showGnss(status, available = false) {
    el("gnss-status").textContent = status;
    el("module-position-status").hidden = available;
    if (!available) el("module-position-status").textContent = status;
    el("gnss-values").hidden = !available;
    el("module-position-values").hidden = !available;
  }

  function updateFixFields(fix) {
    const fixTime = localTimeFields(fix?.utc);
    const useReceiptTime = Boolean(fix && !fixTime);
    const serialReceived = positionReceipt(fix)?.host_received_unix_ms;
    const hasSerialReceipt = Number.isFinite(serialReceived);
    const shownTime = useReceiptTime
      ? localTimeFields(new Date(hasSerialReceipt ? serialReceived : Date.now()).toISOString()) : fixTime;
    const label = useReceiptTime
      ? (hasSerialReceipt ? "串口接收时间（本地）" : "网页接收时间（本地）")
      : "定位历元（本地）";
    const values = {
      lon: number(fix?.longitude_deg, 7, "°"),
      lat: number(fix?.latitude_deg, 7, "°"),
      height: number(fix?.ellipsoid_m, 2, " m"),
      msl: number(fix?.msl_m, 2, " m"),
      date: shownTime?.date ?? "—",
      utc: shownTime?.time ?? "—",
    };
    for (const field of fixFields) {
      const text = values[field.dataset.usbFix];
      if (field.textContent !== text) field.textContent = text;
    }
    for (const field of fixTimeLabels) if (field.textContent !== label) field.textContent = label;
  }

  return {
    get live() { return el("live").value !== "off"; },
    // Latest aircraft telemetry frame, or null when stale/unavailable.
    aircraft() {
      if (!aircraftData || performance.now() - aircraftReceivedAt > 1500) return null;
      return aircraftData;
    },
    // Latest module fix snapshot, or null when stale or unavailable.
    // Exposes the same receiver fields displayed in the device window
    // so the 5 Hz trial log can attach the reference quality per epoch.
    moduleFix() {
      if (!modulePosition || performance.now() - modulePosition.receivedAt > 1800) return null;
      return modulePosition.fix;
    },
    get usingGnss() { return el("live").value === "gnss"; },
    get starlinkRequested() { return skyVisible() && filter.value === "STARLINK"; },
    // Count and elapsed span of the accumulated measured track, cheap enough
    // for a per-frame status line.
    measuredSummary() {
      return {
        count: measuredFixes.length,
        span_s: measuredFixes.length ? (measuredFixes.at(-1).utc - measuredFixes[0].utc) / 1000 : 0,
      };
    },
    // Resolve the measured fixes into the local ENU frame `livePose` uses.
    // Points are grouped into segments that are not joined across a link gap.
    measuredTrack(frameFor) {
      if (!measuredFixes.length) return null;
      origin ??= frameFor(measuredFixes[0].ecef);
      const segments = [];
      for (const fix of measuredFixes) {
        if (fix.break || !segments.length) segments.push([]);
        segments.at(-1).push(origin(fix.ecef));
      }
      return { segments, origin_ecef: origin.origin.slice() };
    },
    // Switch the attitude source at runtime.  Aborts both attitude streams,
    // drops the alignment reference and history, then lets the caller's
    // `refreshDeviceInputs()` reconnect against the new link.  The GNSS link
    // stays on the 8772 USB bridge regardless of the attitude source.
    setSource(name) {
      const next = sources[name] ?? sources.usb;
      if (next === link) return;
      link = next;
      imuSession?.abort();
      imuSession = null;
      aircraftSession?.abort();
      aircraftSession = null;
      aircraftData = null;
      attitude = reference = priorSample = null;
      origin = null;
      measuredFixes.length = 0;
      history.clear();
      el("align").disabled = true;
      showSource();
    },
    setInputs(imu, navigation) {
      el("module-position").hidden = !navigation;
      showSource();
      if (imu && !imuSession) {
        imuSession = new AbortController();
        el("attitude-status").textContent = "正在连接 " + link.label;
        void readAttitude(imuSession.signal);
        if (link.telemetry && !aircraftSession) {
          aircraftSession = new AbortController();
          void readAircraft(aircraftSession.signal);
        }
      } else if (!imu) {
        imuSession?.abort();
        imuSession = null;
        aircraftSession?.abort();
        aircraftSession = null;
        aircraftData = null;
        attitude = reference = priorSample = null;
        history.clear();
        el("align").disabled = true;
        el("attitude-status").textContent = link.label + " 姿态输入未启用";
      }
      if (navigation && !gnssSession) {
        gnssSession = new AbortController();
        showGnss("正在连接 GPS／北斗");
        openFixStream(gnssSession.signal);
        void readGnss(gnssSession.signal);
      } else if (!navigation) {
        gnssSession?.abort();
        gnssSession = null;
        modulePosition = streamSession = streamCursor = null;
        breakMeasuredTrack = false;
        gnss = gnssEcef = origin = null;
        recentFixes.length = 0;
        measuredFixes.length = 0;
        updateFixFields(null);
        showGnss("USB 定位输入未启用");
        if (!["STARLINK", "HYBRID"].includes(filter.value)) selectSky();
      }
      refresh();
    },
    updateHybridSky(links) {
      if (links === hybridSky) return;
      hybridSky = links;
      if (filter.value === "HYBRID") selectSky();
    },
    clearLive() {
      el("live").value = "off";
      origin = null;
      measuredFixes.length = 0;
      el("measured-status").textContent = "等待 GPS／北斗定位点";
      el("measured-status").hidden = true;
      el("measured-flight-status").hidden = true;
    },
    async liveFix() {
      const signal = gnssSession?.signal;
      if (!signal) throw Error("请在设备窗口启用 GPS／北斗输入");
      for (let attempt = 0; attempt < 8; attempt++) {
        const result = await requestGnss(signal);
        const latest = result.fix;
        const fix = latest?.utc ? latest : result.confirmed_fix;
        if (latest?.status === "available" && fix?.status === "available" && fix.utc && Number.isFinite(fix.ellipsoid_m)
          && result.satellites?.some(row => row.system === "GPS" || row.system === "BDS")) {
          const ecef = positionEcef(fix);
          if (ecef) return { fix, satellites: result.satellites, ecef,
            selection: fix.source === "casic_nav_sol" ? "latest_nav_sol" : fix === latest ? "latest_gga" : "confirmed_gga" };
        }
        await pause(250);
      }
      throw Error("缺少同一历元的三维定位、已核对的 UTC 日期或 GPS／北斗观测");
    },
    currentSatellites() {
      if (gnss?.status !== "available" || performance.now() - gnssReceivedAt > 1800) return null;
      return gnss.satellites.filter(row => (row.system === "GPS" || row.system === "BDS") &&
        Number.isInteger(row.id) && Number.isFinite(row.cn0_db_hz) && row.cn0_db_hz > 0).map(row =>
        (row.system === "GPS" ? "G" : "C") + String(row.id).padStart(2, "0"));
    },
    fixAt(utc) {
      if (gnss?.status !== "available" || performance.now() - gnssReceivedAt > 1800) return null;
      return recentFixes.findLast(fix => fix.utc <= utc && utc - fix.utc <= 2000) ?? null;
    },
    // Zero-order hold the live GNSS fix log into the local frame for the flight
    // page (see `holdFix` for the contract).
    measuredAt(frame, utc) {
      return holdFix(recentFixes, frame, utc);
    },
    livePose(frameFor, model, simulatedPosition, simulatedVelocity = null) {
      if (!attitude?.sample || !reference) return null;
      const ageMs = (attitude.now_us - attitude.sample[0]) / 1000 + performance.now() - attitudeReceivedAt;
      if (ageMs > 150) return null;
      let position = simulatedPosition;
      if (el("live").value === "gnss") {
        if (!gnssEcef) return null;
        origin ??= frameFor(gnssEcef);
        position = origin(gnssEcef);
      }
      const [tick, ...q] = attitude.sample;
      const interval = priorSample ? (tick - priorSample[0]) / 1e6 : null;
      const useRates = simulatedVelocity && interval > 0 && interval <= 0.15;
      const pose = usbPose(reference, useRates ? priorSample.slice(1) : q, q,
        useRates ? 1 : 0, useRates ? interval : null, levelNorth, model, {
        position, velocity: useRates ? simulatedVelocity : null,
      });
      return { ...pose, position, tick, ageMs };
    },
    // Diagnose which live-pose input is missing so the flight page can say why
    // the aircraft is hidden (same gate as `livePose`, read-only).
    poseState() {
      if (!attitude) return "no_service";
      if (!attitude.sample) return "no_sample";
      if (!reference) return "unaligned";
      const ageMs = (attitude.now_us - attitude.sample[0]) / 1000 + performance.now() - attitudeReceivedAt;
      return ageMs > 150 ? "stale" : "ok";
    },
    // Latest valid module fix in ECEF; used to latch the real start point that
    // anchors the measured flight frame.  Null while no fix is available.
    liveEcef() { return gnssEcef ?? null; },
    updateStarlink(time, layer, frame, observer, archive, flying) {
      if (filter.value !== "STARLINK") return;
      const state = layer ? "hpop" : archive ? "ocm" : null;
      if (state === skyState && Math.abs(time - latestPointAt) < 1) return;
      latestPointAt = time;
      skyState = state;
      skyObserver = flying ? "观测点为模拟无人机" : "观测点为算例锚点";
      const names = layer?.names ?? Object.keys(archive ?? {});
      const positions = layer
        ? names.map((_, i) => [layer.ecef[3 * i], layer.ecef[3 * i + 1], layer.ecef[3 * i + 2]])
        : names.map(name => archive[name]);
      starlink = !frame || !state ? null : calculateSimulationCore("sky_directions", {
        observer_ecef_m: frame.toECEF(observer), satellites_ecef_m: positions,
      }).map(([i, azimuth_deg, elevation_deg]) => ({
        id: names[i], system: "STARLINK", azimuth_deg, elevation_deg,
      }));
      selectSky();
    },
    async record(duration, signal, progress) {
      if (!imuSession) throw Error("请在设备窗口启用 IMU 输入");
      signal = AbortSignal.any([signal, imuSession.signal]);
      const first = await request(link.attitude, signal);
      if (!first.sample) throw Error("开始录制前需要有效的实测姿态数据");
      const aligned = first.session === attitude?.session && reference ? reference : first.sample.slice(1);
      const start = first.sample[0] + 100_000;
      const through = start + duration * 1e6 + 50_000;
      const deadline = performance.now() + (duration + 5) * 1000;
      for (;;) {
        signal.throwIfAborted();
        const now = await request(link.attitude, signal);
        if (now.session !== first.session) throw Error(link.label + " 服务已重启，录制中断");
        if (!now.sample) throw Error("实测姿态中断，录制已停止");
        progress(Math.max(0, Math.min(duration, (now.sample[0] - start) / 1e6)));
        if (now.sample[0] >= through) break;
        if (performance.now() > deadline) throw Error("实测姿态录制超时");
        await pause(200);
      }
      const result = await request(link.capture + "?from_us=" + (start - 50_000) + "&through_us=" + through, signal);
      signal.throwIfAborted();
      const samples = result.samples;
      if (result.session !== first.session || !samples?.length)
        throw Error("驱动没有保留完整的实测姿态");
      for (let i = 1; i < samples.length; i++) {
        const gap = samples[i][0] - samples[i - 1][0];
        if (!(gap > 0 && gap <= 150_000)) throw Error("实测姿态间隔超过 150 ms，试验未启动");
      }
      return { start_us: start, reference: aligned, samples, duration,
        timing_scope: result.timing_scope ?? first.timing_scope ?? "host_bridge_read_completion",
        sensor_acquisition_time: null };
    },
  };
}
