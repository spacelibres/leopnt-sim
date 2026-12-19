import { mountedModel, rigidSupport, withPssPaths } from "./antenna-fem.mjs";
import {
  runEarthFlight,
  code5FlightEvidence,
  flightPacketId,
  orbitPacketEvidence,
  flightPoseEnvelope,
  airborneReceptionSummary,
} from "./earth-flight.mjs?v=1.0.6";
import {
  movingPss,
  movingTimingDescription,
  mountAtDelay,
} from "./light-time.mjs";
import {
  code5TransmitterInput,
  code5CenterLimitsHz,
  code5PortSettings,
  checkCode5Center,
} from "./code5-port.mjs?v=0.9.7";
import { burstPacketKey, readRecordingExcerpt } from "./iq-receiver.mjs";
import { loadBroadcastReference } from "./broadcast.mjs";
import { geodetic, loadGeoid, verticalHeight, heightColumn } from "./geoid.mjs";
import { dynamicMission } from "./airframe.mjs";
import { scenario, mission, sample } from "./flight-model.mjs";
import { encodeGate } from "./gate-recording.mjs";
import { flightPortReceiver } from "./flight-port.mjs";
import { scenePose } from "./flight-evidence.mjs";
import { receiverView, fourSatelliteSummary } from "./iq-view.mjs?v=0.9.7&station-evidence=3&ku-reference=1";
import {
  branchSummary,
  portOverlapDetail,
  rangeFitSummary,
  loggedRangeSummary,
  ellipsoidSummary,
  projectionSummary,
  rangeResponseSummary,
} from "./flight-evidence.mjs";
import { renderer, attitudeViewport } from "./flight-renderer.mjs?v=1.0.4";
import { flightDeck, flightRunHistory } from "./flight-deck.mjs?v=0.9.7";
import { tangentFrame } from "./navigation.mjs";
import { replayFlightArchive } from "./recording-sources.mjs";
import { loadOrbitIndex } from "./archived-replay.mjs";
import { continuousOrbits } from "./orbit-display.mjs";
import { scheduleFlightEpoch } from "./dynamic-selection.mjs?v=0.2.0";
import { archiveVerification, constellationIndex } from "./constellation.mjs";
import { bindWaterfall } from "./waterfall.mjs";
import { h3SeedSource } from "./code5-h3.mjs";
import { validPositionSigma } from "./pose-reception.mjs";
import { drawPacketSpectrum } from "./packet-spectrum.mjs";
import { drawDwells, firstFourSummary } from "./dwell-chart.mjs";
import { timingAt, timingSummary } from "./flight-timing.mjs";
import { calculateSimulationCore } from "./navigation-core.mjs";
// The page and its nested workers load the same modeled-orbit selection API.
import { passiveAircraft } from "./passive-flight.mjs?v=0.9.7";
import { passiveFlightView } from "./passive-view.mjs?v=0.9.7";
import { usbNavigation } from "./usb-nav-view.mjs?v=1.0.6&imu-receipts=2&snapshot-reconnect=1&nav-sol=2";
import { remoteControl } from "./remote-control.mjs?v=1.1.0";
import { gnssBroadcastView } from "./gnss-broadcast-view.mjs?atmosphere=1&weights=1&dual-code=7&rinex-validation=8&iq-atmosphere=1&serial-evidence=4&code-separation=1&tdcp-overlap=2&velocity-handoff=1";
import { bindGnssKuTrial, bindSatellitePositionReplay } from "./gnss-ku-view.mjs?ku-position=7&atmosphere=1&weights=1&dual-code=7&rinex-validation=5&iq-atmosphere=1&satellite-replay=6";

const el = (id) => document.getElementById(id);
function measuredFlightOn() { return el("usb-live").value === "gnss"; }
const entry = new URLSearchParams(location.search);
const reuseCode5Worker = entry.get("worker") === "reuse";
const overlapPass =
  entry.get("view") === "flight" && entry.get("pass") === "overlap";
let refreshWaterfall;
const canvas = el("airspace"),
  orbitKey = document.querySelector(".orbit-key"),
  flightPosition = el("flight-position"),
  form = el("settings"),
  fields = form.elements;
document.body.classList.add("flight-deck");
const deck = flightDeck(() => { pending = true; });
const stagedButtons = document.createElement("div");
stagedButtons.className = "deck-panel-actions";
stagedButtons.append(el("open-iq"), el("close-iq"), el("open-waterfall"));
el("signal-diagnostics").append(stagedButtons, el("iq-panel"), el("capture-timing"),
  el("signal-rinex-tools"), el("signal-gnss-replay"));
const routeActions = document.createElement("div");
routeActions.className = "deck-panel-actions";
routeActions.append(el("start-joint"));
deck.create("signal", "信号配置与运行", [el("signal-input-hint"), el("usb-hybrid"), el("gnss-ku-trial"), el("passive-flight-tools"), el("signal-diagnostics")],
  { width: 480, maxWidth: 860 });
deck.create("route", "航线与设备模型", [routeActions, el("flight-settings"), el("fem-readout"), el("airframe-readout")],
  { left: true, width: 410, maxWidth: 520 });
deck.create("device", "真实模块输入", [el("usb-navigation")], { width: 390, maxWidth: 520 });
deck.create("remote", "飞行器遥控", [el("remote-panel")], { width: 390, maxWidth: 560 });
const skySelector = el("usb-sky-system").closest("label");
const skyLayout = document.querySelector(".usb-sky-layout");
deck.create("satellite", "卫星与天空图", [skySelector, el("usb-sky-note"), skyLayout, el("orbit-inspector")],
  { width: 440, maxWidth: 660 });
deck.create("position", "定位与历元", [el("gnss-ku-position"), el("satellite-position-replay"), el("usb-module-position"), flightPosition, el("passive-flight-result"),
  el("usb-hybrid-report"), document.querySelector(".nav-result"), el("receiver-timing"), el("inspect-last-window")],
  { width: 485, maxWidth: 790 });
bindSatellitePositionReplay(el("satellite-position-replay"));
deck.create("view", "镜头与图层", [document.querySelector(".views"), el("geoid-toggle"),
  el("passive-trail-toggle"), el("inspect-height"), document.querySelector(".key"), document.querySelector(".deck-legacy-nav a")],
  { left: true, width: 305 });
el("show-passive-trail").onchange = () => { pending = true; };
const poseCanvas = document.createElement("canvas");
poseCanvas.id = "deck-attitude-preview";
poseCanvas.tabIndex = 0;
poseCanvas.setAttribute("aria-label", "可旋转的飞行器姿态三维预览");
const poseSource = document.createElement("p");
poseSource.id = "deck-attitude-source";
poseSource.textContent = "等待飞行器姿态";
const poseAxes = document.createElement("p");
poseAxes.id = "deck-attitude-axes";
poseAxes.textContent = "机体轴 · 蓝 前 · 橙 右 · 绿 下";
const attitudeReadout = document.querySelector(".telemetry");
attitudeReadout.prepend(...["roll", "pitch", "yaw"].map(id => el(id).parentElement));
deck.create("attitude", "飞行器姿态", [poseSource, poseCanvas, poseAxes, attitudeReadout],
  { left: true, width: 360, maxWidth: 465 });
const renderAttitude = attitudeViewport(poseCanvas);
let poseDrawnAt = -Infinity;
function updateAttitudePreview(state, source, epoch = null) {
  if (!deck.isOpen("attitude")) return;
  const now = performance.now();
  if (now - poseDrawnAt < 32) return;
  poseDrawnAt = now;
  poseSource.textContent = !state ? source : [
    source, Number.isFinite(epoch) ? "观测 " + epoch.toFixed(3) + " s" : null,
    Number.isFinite(state.ageMs) ? "样本龄 " + state.ageMs.toFixed(0) + " ms" : null,
  ].filter(Boolean).join(" · ");
  renderAttitude(state?.basis ?? null);
}
const deckHistory = flightRunHistory(deck.create("log", "运行日志", [],
  { left: true, bottom: true, width: 550, maxWidth: 780 }), deck.reset);
let passiveHistory, hybridHistory, hybridReview;
for (const [k, v] of Object.entries(scenario))
  if (fields.namedItem(k)) fields.namedItem(k).value = v;
const sigmaKeys = ["horizontalSigma", "verticalSigma", "velocitySigma"];
let inspectedCapture = null;
function closeArrival() {
  if (!inspectedCapture) return;
  el("channels").after(el("antenna-wave"));
  el("arrival-inspector").hidden = true;
  inspectedCapture = null;
  pending = true;
}
function showTools(open) {
  closeArrival();
  document.body.classList.toggle("tools-open", open);
  el("flight-tools").setAttribute("aria-expanded", String(open));
  if (open) deck.open("route");
  else deck.close("route");
  pending = true;
}
el("flight-tools").onclick = () =>
  showTools(!document.body.classList.contains("tools-open"));
deck.atClose("route", () => document.body.classList.remove("tools-open"));
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && document.querySelector(":popover-open")) return;
  if (event.key === "Escape" && inspectedCapture) {
    event.preventDefault();
    el("close-arrival").click();
    return;
  }
  if (
    event.key === "Escape" &&
    !el("waterfall").open &&
    !iqView.active &&
    document.body.classList.contains("tools-open")
  ) {
    showTools(false);
    el("flight-tools").focus();
  }
});
const camera = { mode: "follow", yaw: -1.04, pitch: 0.37, zoom: 1 };
const minCameraDistance = 0.45, maxCameraDistance = 3.5;
let m = mission(scenario),
  time = 0,
  playing = !matchMedia("(prefers-reduced-motion: reduce)").matches;
let before = performance.now(),
  scene,
  pending = true;
let activeModel = null,
  mountAt = null;
let heightFrame;
let geoidGrid = null,
  geoidNodes = null,
  geoidError = "",
  picked = null;
let running = false,
  previewSatellites = [];
let constellation, previewSky, constellationError;
let scanningSky, scanTimer, listedFlexureRows;
function scanConstellation(sky) {
  if (scanningSky === sky) return;
  clearTimeout(scanTimer);
  scanningSky = sky;
  const scan = sky?.arrivals;
  if (!scan || scan.summary) return;
  function advance() {
    scan.advance(5);
    if (scan.summary) {
      pending = true;
      scanTimer = null;
    } else scanTimer = setTimeout(advance, 0);
  }
  scanTimer = setTimeout(advance, 0);
}
function catalogueReceiver(epoch) {
  if (!epoch.code5Mode || !epoch.mount || !mountAt) return null;
  const atDelay = mountAtDelay(mountAt, epoch.t, m.duration);
  const body = m, model = activeModel;
  return {
    mountAt: delay => delay === 0 ? epoch.mount : atDelay(delay),
    rigidMountAt: mountAtDelay(t => rigidSupport(sample(body, t), model), epoch.t, body.duration),
    emitters: epoch.modelEmitters,
  };
}
function showConstellation(epoch) {
  const label = el("constellation-count");
  if (!constellation) {
    label.textContent = constellationError ?? "正在载入全星座 OCM 索引";
    return;
  }
  const utc = epoch?.utc ?? dataset.epochs[0].utc;
  const sky = epoch
    ? (epoch.constellation ??= constellation.at(
        utc,
        heightFrame,
        epoch.aperture ? epoch.receiverECEF : null,
        epoch.mount,
        activeModel,
        navSettings.attitudeBoundDeg,
        epoch.navigationOrbits,
        catalogueReceiver(epoch),
      ))
    : (previewSky ??= constellation.at(utc, heightFrame, null));
  scanConstellation(sky);
  const changed = sky?.arrivals?.changedRows;
  if (listedFlexureRows !== changed) {
    listedFlexureRows = changed;
    const list = el("flexure-stars");
    list.hidden = !changed?.size;
    list.replaceChildren();
    for (const [i, change] of changed ?? []) {
      const sat = sky.record(i), button = document.createElement("button");
      button.type = "button";
      button.textContent = (change === "gained" ? "挠曲后新增 " : "挠曲后移出 ") + sat.name;
      button.onclick = () => inspectSatellite({...sat, layer: sky,
        sight: sky.sightAt(i), arrival: sky.arrivals.at(i)});
      list.append(button);
    }
  }
  const count = (v) => v.toLocaleString("en-US");
  const parts = [
    "官方清单 " + count(constellation.listed) + " 星",
    "轨道快照 " + utc.replace(".000000Z", "Z"),
    sky ? count(sky.count) + " 星有同刻 OCM" : "缺少同刻 OCM",
  ];
  if (sky?.missing) parts.push(count(sky.missing) + " 星缺同刻样本");
  if (epoch) {
    const arrivals = sky?.arrivals?.summary;
    parts.push(
      sky?.above != null
        ? "已知轨道中地平线上方 " + count(sky.above) + " 星" +
          (arrivals?.above != null ? "（抵达时 " + count(arrivals.above) + " 星）" : "")
        : "天线地平线上方数量未知",
    );
    if (sky?.passes != null)
      parts.push("名义姿态过天线相对门限 " + count(sky.passes) + " 星");
    if (arrivals?.passes != null) {
      let text = "按抵达姿态过相对门限 " + count(arrivals.passes) + " 星";
      if (arrivals.passing_with_allocation !== null)
        text += "（" + count(arrivals.passing_with_allocation) + " 星有播发报文，" +
          count(arrivals.passing_without_allocation) + " 星未配置）";
      if (arrivals.passing_without_allocation > 0 && sky.poseThresholdBounds.status !== "available")
        text += " · 橙点为未配置的候选星";
      parts.push(text);
    } else if (sky?.arrivals) {
      parts.push(arrivals?.reason ?? "正在逐星计算抵达时的天线响应");
      if (arrivals?.unassessed_count > 0) parts.push(count(arrivals.unassessed_count) + " 星抵达门限未知");
    }
    const support = arrivals?.support_comparison;
    if (support?.status === "available") {
      let change = "同机体刚性支架过门限 " + count(support.rigid_pass_count) +
        " 星 · 挠曲后新增 " + count(support.gained_count) + " 星、移出 " + count(support.lost_count) + " 星";
      if (support.gained_count || support.lost_count) change += "（绿环新增，红环移出）";
      parts.push(change);
    } else if (support) parts.push("支架对照不可用 · " + support.reason);
    if (arrivals?.pose_count_bounds) {
      const b = arrivals.pose_count_bounds;
      parts.push("各星抵达时位置 1σ、转角 ≤" + navSettings.attitudeBoundDeg +
        "° 的门限保守界 " + count(b.minimum_count) + "–" + count(b.maximum_count) + " 星");
    } else if (arrivals && navSettings.attitudeBoundDeg != null)
      parts.push("抵达时的数量范围未知 · " + arrivals.pose_bounds_reason);
    if (sky?.nominalReason) parts.push(sky.nominalReason);
    const bounds = sky?.poseThresholdBounds;
    if (bounds?.status === "available")
      parts.push(
        "位置 1σ、共同转角 ≤" +
          navSettings.attitudeBoundDeg +
          "° 时过门限保守界 " +
          count(bounds.minimum_count) +
          "–" +
          count(bounds.maximum_count) +
          " 星（紫色待定）",
      );
    else if (sky)
      parts.push(
        navSettings.attitudeBoundDeg == null
          ? "星座门限范围未知（未指定姿态转角）"
          : "星座门限范围未知",
      );
    if (epoch.code5Mode) {
      if (!epoch.capture?.fleets) parts.push(epoch.capture?.reason ?? "等待可核验的解码");
      else if (epoch.allDecodedObjectsMatched)
        parts.push("模拟接收机解码 " + epoch.decodedObjects.size + " 星");
      else parts.push("模拟接收机解出 " + epoch.capture.fleets.length + " 个 fleet · 已与 OCM 配对 " +
        epoch.decodedObjects.size + " 颗，完整星数未知");
    }
    if (sky?.navigationRows.length)
      parts.push(
        "本窗定位采用 " +
          count(sky.navigationRows.length) +
          " 颗同版 OCM 对应星（金环）",
      );
    if (epoch.firstPeak?.sources.length >= 4)
      parts.push(
        "首个重叠峰 " + epoch.firstPeak.sources.length + " 路（粉色菱形）",
      );
  }
  const value = parts.join(" · ");
  if (label.textContent !== value) {
    label.textContent = value;
    label.title = sky
      ? "原文缺失或无效 " +
        sky.missingFiles +
        " 星，消息覆盖区间外 " +
        sky.outsideCoverage +
        " 星，区间内缺少该 UTC 样本 " +
        sky.betweenSamples +
        " 星。" +
        (epoch ? sky.poseThresholdBounds.reason : "") +
        (sky.arrivals?.summary ? " 抵达名义计数覆盖有同刻星位的对象，逐星采用运动相位中心和当地地平面。" : "") +
        (sky.arrivals?.vertices && sky.poseThresholdBounds.status !== "available"
          ? " 橙点为抵达时过门限且未配置报文的候选星。" : "")
      : "";
  }
}
let dataset,
  orbitIndexPromise,
  code5Source = null,
  code5Flight = false,
  code5Worker = null,
  flownThrough = 0,
  navigation = [],
  displayed,
  refreshPort = false;
function orbitCatalogue() {
  orbitIndexPromise ??= loadOrbitIndex().catch(error => {
    orbitIndexPromise = null;
    throw error;
  });
  return orbitIndexPromise;
}
const orbitalDisplay = continuousOrbits(orbitCatalogue, () => { pending = true; });
const receiverTimings = new Map();
let passiveMode = false;
let usbCapture, hardwareModel;
let lastUsbFollowFrame;
let inputMode = entry.has("hardware") ? "live" : "sim";
const hardware = entry.get("hardware");
const usbSource = hardware === "fly" || hardware === "usb2" ? hardware : "usb";
el("usb-attitude-source").value = usbSource;
const usbNav = usbNavigation(() => { pending = true; }, () => deck.isOpen("satellite"), usbSource);
// 遥控面板独立于「姿态来源」：键盘／摇杆／油门控制真实飞机走 8773 Web RC。
// 不再复用 usbSource（那是 8772/8775 姿态串口通道），否则默认会误连不存在的 8774。
const remote = remoteControl(el("remote-panel"), {
  source: "fly",
  isOpen: () => deck.isOpen("remote"),
  refresh: () => { pending = true; },
});
const gnssKu = bindGnssKuTrial(el("gnss-ku-trial"), el("gnss-ku-position"),
  () => usbNav.liveFix(), (...args) => usbNav.record(...args), () => deck.open("position"));
const hybrid = gnssBroadcastView(() => usbNav.liveFix(), utc => usbNav.fixAt(utc),
  () => { pending = true; }, ({ event, details }) => {
    if (event === "epoch") {
      const seconds = details.step / 5, fix = details.outcome === "fix";
      hybridHistory?.add({
        kind: fix ? "fix" : "missing", epoch: seconds, epoch_utc: details.epoch_utc,
        cycle: details.step + 1, status: details.outcome, reason: details.reason ?? null,
        message: "第 " + (details.step + 1) + " 窗 · " + (fix ? "IQ 定位" : "缺测"),
        latency_ms: details.publication_delay_ms,
        horizontal_error_m: details.horizontal_error_m ?? null,
        spatial_error_m: details.spatial_error_m ?? null,
        height_error_m: details.height_error_m ?? null,
        major_sigma_m: details.major_sigma_m ?? null,
        residual_rms_m: details.residual_rms_m ?? null,
        satellite_diagnostics: details.satellite_diagnostics ?? null,
        aircraft: usbNav.aircraft(),
        seek: () => {
          const snapshot = hybrid.historyAt(details.step);
          if (!snapshot) return false;
          hybridReview = snapshot;
          hybrid.review(snapshot);
          el("deck-live-playhead").hidden = false;
          pending = true;
          return true;
        },
      });
    } else if (event === "end") hybridHistory?.end();
  }, { aircraft: () => usbNav.aircraft(), module: () => usbNav.moduleFix() });
let beforeHybrid, hybridStarted, hybridTimer, inputRevision = 0;
if (entry.get("hardware") === "1") el("usb-live").value = "gnss";
if (entry.get("hardware") === "fly" || entry.get("hardware") === "usb2") {
  // The aircraft supplies the attitude (over WiFi or its own serial link);
  // GPS／北斗 position still comes from the 8772 USB bridge, so both live
  // inputs stay enabled.
  el("usb-live").value = "gnss";
}
if (entry.get("hardware") === "hybrid") {
  el("usb-hybrid").open = true;
  if (entry.get("duration") === "600") el("usb-hybrid-duration").value = "600";
  if (entry.get("motion") === "stationary") el("usb-live").value = "stationary";
  syncReceiverMotion();
}
function staticSolvers(moving, fixed, labels) {
  const select = el(fixed);
  select.replaceChildren(...Array.from(el(moving).options, option =>
    new Option(labels[option.value] ?? option.textContent, option.value)));
  select.value = "robust";
}
staticSolvers("usb-hybrid-moving", "usb-hybrid-static", {
  "1": "静止联合解", robust: "静止鲁棒联合解",
  quality: "质量加权鲁棒解", "quality-recovery": "质量加权与扩窗回退（1–1.6 秒）",
  screen: "整窗筛选", age: "时间降权", "screen-age": "整窗筛选和时间降权",
});
staticSolvers("passive-flight-solver", "passive-flight-static-solver", {
  joint: "1 秒静止联合解", robust: "1 秒静止鲁棒联合解",
});
el("usb-hybrid-motion").onchange = el("usb-hybrid-static").onchange = () => {
  const stationary = el("usb-hybrid-motion").value === "stationary";
  const solver = el("usb-hybrid-static").value;
  el("usb-hybrid-window-label").hidden = !stationary || ["0", "adaptive", "quality-recovery"].includes(solver);
  el("usb-hybrid-moving-label").hidden = stationary;
  el("usb-hybrid-static-label").hidden = !stationary;
  el("usb-hybrid-tracking").disabled = stationary || el("usb-hybrid-moving").value === "0";
};
el("usb-hybrid-moving").onchange = el("usb-hybrid-motion").onchange;
el("usb-hybrid-motion").onchange();
el("open-usb-sky").onclick = () => {
  deck.open("satellite");
};
function setInputMode(mode, initial = false) {
  if (!initial && mode === inputMode) return;
  if (!initial) {
    inputRevision++;
    lastUsbFollowFrame = null;
    usbCapture?.abort();
    if (passiveMode) {
      stopPassiveFlight();
      applyJoint();
    }
    endHybrid(true);
    usbNav.clearLive();
  }
  inputMode = mode;
  document.body.dataset.inputMode = mode;
  deckHistory.setMode(mode);
  const live = mode === "live";
  el("deck-sim").setAttribute("aria-pressed", String(!live));
  el("deck-live").setAttribute("aria-pressed", String(live));
  el("passive-flight-tools").open = !live;
  el("usb-hybrid").open = live;
  el("usb-sky-system").value = live ? "GNSS" : "STARLINK";
  refreshDeviceInputs();
  if (live) {
    deck.open("device");
  } else {
    deck.close("device");
    if (initial) deck.open("signal");
  }
  pending = true;
}

function refreshSignalControls() {
  const live = inputMode === "live";
  const imu = live && el("deck-use-imu").checked;
  const gnss = live && el("deck-use-gnss").checked;
  const ku = el("passive-flight-tools");
  const gps = el("usb-hybrid");
  const kuAvailable = canStartPassiveFlight() || (!running && Boolean(dataset));
  const kuVisible = passiveMode || usbCapture || (kuAvailable && (!live || imu));
  const gpsVisible = live && (imu && gnss || hybrid.active);
  if (ku.hidden && kuVisible) ku.open = !gpsVisible || passiveMode || Boolean(usbCapture);
  if (gps.hidden && gpsVisible) {
    gps.open = true;
    if (!passiveMode && !usbCapture) ku.open = false;
  }
  ku.hidden = !kuVisible;
  gps.hidden = !gpsVisible;
  el("gnss-ku-trial").hidden = !gnss && !gnssKu.active;
  el("start-passive-flight").hidden = passiveMode;
  el("usb-record-flight").hidden = passiveMode;
  el("exit-passive-flight").hidden = !passiveMode;
  const hint = el("signal-input-hint");
  hint.hidden = !live || imu || hybrid.active;
  const message = gnss ? "在「设备」启用 IMU，即可运行 GPS／北斗混合定位。"
    : "在「设备」启用 IMU，可运行 Ku 姿态联调。同时启用 GPS／北斗可运行混合定位。";
  if (hint.textContent !== message) hint.textContent = message;
}

function refreshSkySources() {
  const filter = el("usb-sky-system");
  const live = inputMode === "live";
  const gnss = live && el("deck-use-gnss").checked;
  const wasGnssAvailable = !filter.querySelector('option[value="GNSS"]').disabled;
  for (const option of filter.options) {
    const visible = option.value === "STARLINK" || (option.value === "HYBRID" ? live && hybrid.active : gnss);
    option.hidden = option.disabled = !visible;
  }
  if (gnss && !wasGnssAvailable && !hybrid.active) filter.value = "GNSS";
  else if (!filter.selectedOptions.length || filter.selectedOptions[0].disabled)
    filter.value = gnss ? "GNSS" : "STARLINK";
  skySelector.hidden = !gnss && !(live && hybrid.active);
  filter.onchange();
}

function refreshDeviceInputs() {
  const live = inputMode === "live";
  // The real-route choice (usb-live = gnss) also drives real inputs outside live
  // mode so the Ku／Code5 joint trial can run on a real GNSS position and attitude.
  const measured = measuredFlightOn();
  const imu = (live || measured) && el("deck-use-imu").checked;
  const gnss = (live || measured) && el("deck-use-gnss").checked;
  usbNav.setInputs(imu, gnss);
  el("usb-record-flight").disabled = !imu;
  el("usb-attitude-history").hidden = !imu;
  const summary = el("passive-flight-summary");
  summary.textContent = live ? "Ku＋实测姿态" : "Ku 仿真定位";
  summary.title = live ? "录制实测姿态，并用仿真的 Ku IQ 解算位置"
    : "用仿真的 Ku 卫星信号生成 IQ，并从伪距解算位置";
  const inputs = [imu ? "IMU" : "", gnss ? "GPS／北斗" : ""].filter(Boolean).join("＋");
  el("deck-input-state").textContent = live ? inputs ? "已启用 " + inputs : "待启用实测模块" : "Ku 仿真 · 虚拟 IQ";
  if (!hybrid.active && (!imu || usbNav.usingGnss && !gnss))
    usbNav.clearLive();
  refreshSkySources();
  refreshSignalControls();
}
el("deck-use-imu").onchange = el("deck-use-gnss").onchange = refreshDeviceInputs;
el("deck-sim").onclick = () => setInputMode("sim");
el("deck-live").onclick = () => setInputMode("live");
el("deck-live-playhead").onclick = () => {
  hybridReview = null;
  hybrid.review(null);
  el("deck-live-playhead").hidden = true;
  pending = true;
};
function scheduleHybridEpoch() {
  if (!hybrid.active || !playing) return;
  const now = performance.now();
  const elapsed = Math.min(hybrid.duration, Math.max(0, now - hybridStarted) / 1000);
  const at = hybrid.measured
    ? seconds => {
        const held = usbNav.measuredAt(hybrid.anchor, hybrid.planUtcMs + Math.round(seconds * 1000));
        return held ? { position: held.position, velocity: held.velocity } : null;
      }
    : seconds => sample(m, seconds);
  hybrid.update(elapsed, at, (position, velocity) =>
    usbNav.livePose(tangentFrame, usbMountModel(), position, velocity),
    () => usbNav.currentSatellites(), hybridStarted);
  pending = true;
  if (elapsed >= hybrid.duration) {
    time = hybrid.duration;
    motion(false);
    return;
  }
  const next = hybridStarted + (Math.floor(elapsed * 5 + 1e-8) + 1) * 200;
  hybridTimer = setTimeout(scheduleHybridEpoch, Math.max(1, next - performance.now()));
}

function endHybrid(leaveUsb = false, resumeArchive = true) {
  if (!hybrid.active) return;
  clearTimeout(hybridTimer);
  hybrid.stop();
  hybridReview = null;
  el("deck-live-playhead").hidden = true;
  usbNav.updateHybridSky(null);
  if (leaveUsb) usbNav.clearLive();
  const { restartArchive, rate, skySystem } = beforeHybrid;
  ({ aircraft: m, time } = beforeHybrid);
  beforeHybrid = null;
  if (restartArchive && resumeArchive) calculateNavigation(m, activeModel, navSettings);
  scene.route(m, camera.dynamicTracking);
  el("time").max = m.duration;
  el("time").disabled = false;
  el("rate").disabled = false;
  el("rate").value = rate;
  el("usb-sky-system").value = skySystem;
  refreshSkySources();
  el("usb-hybrid-duration").disabled = false;
  el("usb-hybrid-motion").disabled = false;
  el("usb-hybrid-window").disabled = false;
  el("usb-hybrid-moving").disabled = false;
  el("usb-hybrid-static").disabled = false;
  el("usb-hybrid-integration-ms").disabled = false;
  el("usb-hybrid-receiver-noise").disabled = false;
  el("usb-hybrid-noise-seed").disabled = false;
  el("usb-hybrid-motion").onchange();
  el("usb-hybrid-stop").hidden = true;
  el("usb-hybrid-start").hidden = false;
  el("usb-hybrid-start").disabled = false;
  refreshSignalControls();
  if (leaveUsb && !running) {
    el("phase").textContent = "OCM 轨道快照 · 点选卫星查看原文信息";
    el("coord-frame").textContent = "ITRF2000 · WGS84 地球";
    el("clock").textContent = "—";
  }
  motion(false);
  pending = true;
}

el("usb-hybrid-stop").onclick = () => endHybrid(true);
async function startHybrid(duration) {
  const button = el("usb-hybrid-start");
  if (hybrid.active || button.disabled) return;
  if (inputMode !== "live") {
    el("usb-hybrid-source").textContent = "请先切到「仿真＋真实输入」再运行实时试验";
    deck.open("device");
    return;
  }
  if (!el("deck-use-imu").checked || !el("deck-use-gnss").checked) {
    el("usb-hybrid-source").textContent = "请在设备窗口启用 IMU 与 GPS／北斗";
    deck.open("device");
    return;
  }
  const currentHistory = deckHistory.start("GPS／北斗混合 IQ", () => hybrid.active && hybridHistory === currentHistory);
  hybridHistory = currentHistory;
  button.disabled = true;
  button.textContent = "正在准备试验…";
  const startingRevision = inputRevision;
  el("usb-hybrid").open = true;
  el("usb-hybrid-duration").value = String(duration);
  const aircraft = running ? m : passiveAircraft();
  const measured = measuredFlightOn();
  // Measured flight keeps the real position as the error reference, but the
  // receiver-motion choice still applies: 「静止定点」 stays a static point on
  // a real fix instead of being forced into flight.
  const stationary = el("usb-hybrid-motion").value === "stationary";
  const movingMode = el(stationary ? "usb-hybrid-static" : "usb-hybrid-moving").value;
  const moving = {
    adaptive: movingMode === "adaptive",
    robust: ["robust", "quality", "quality-recovery"].includes(movingMode),
    quality: movingMode === "quality" || movingMode === "quality-recovery",
    recover_short: movingMode === "quality-recovery",
    screen: movingMode === "screen" || movingMode === "screen-age",
    age_weight: movingMode === "age" || movingMode === "screen-age",
    tracking: !stationary && movingMode !== "0" && el("usb-hybrid-tracking").checked,
  };
  const windowSeconds = movingMode === "0" ? 0 : stationary && !moving.adaptive && !moving.recover_short
    ? Number(el("usb-hybrid-window").value) : 1;
  el("usb-hybrid-duration").disabled = true;
  el("usb-hybrid-motion").disabled = true;
  el("usb-hybrid-window").disabled = true;
  el("usb-hybrid-moving").disabled = true;
  el("usb-hybrid-static").disabled = true;
  el("usb-hybrid-integration-ms").disabled = true;
  el("usb-hybrid-tracking").disabled = true;
  el("usb-hybrid-receiver-noise").disabled = true;
  el("usb-hybrid-noise-seed").disabled = true;
  try {
    if (measured) el("usb-hybrid-source").textContent = "实测飞行（真实位置驱动）";
    await hybrid.start(duration, sample(aircraft, 0), stationary, windowSeconds, moving, measured);
    if (inputMode !== "live" || inputRevision !== startingRevision ||
        !el("deck-use-imu").checked || !el("deck-use-gnss").checked) {
      hybrid.stop();
      throw Error("输入已切换，重新选择模块后可启动试验");
    }
    const restartArchive = running && (passiveMode || !!code5Worker);
    stopPassiveFlight();
    code5Worker?.terminate();
    code5Worker = null;
    beforeHybrid = { aircraft: m, time, restartArchive, rate: el("rate").value,
      skySystem: el("usb-sky-system").value };
    m = aircraft;
    time = 0;
    el("usb-sky-system").value = "HYBRID";
    refreshSkySources();
    el("usb-hybrid-stop").hidden = false;
    button.hidden = true;
    el("rate").value = "1";
    el("rate").disabled = true;
    el("time").min = 0;
    el("time").max = duration;
    el("time").disabled = true;
    scene.route(m, false);
    hybridStarted = performance.now();
    motion(true);
    deck.open("position");
    scheduleHybridEpoch();
  } catch (error) {
    el("usb-hybrid").open = true;
    el("usb-hybrid-source").textContent = "无法启动试验 · " + error.message;
    button.disabled = false;
    el("usb-hybrid-duration").disabled = false;
    el("usb-hybrid-motion").disabled = false;
    el("usb-hybrid-window").disabled = false;
    el("usb-hybrid-moving").disabled = false;
    el("usb-hybrid-static").disabled = false;
    el("usb-hybrid-integration-ms").disabled = false;
    el("usb-hybrid-motion").onchange();
    el("usb-hybrid-receiver-noise").disabled = false;
    el("usb-hybrid-noise-seed").disabled = false;
  } finally {
    button.textContent = "运行 GPS／北斗试验";
    refreshSignalControls();
  }
}
el("usb-hybrid-start").onclick = () => startHybrid(Number(el("usb-hybrid-duration").value));
const passive = passiveFlightView(el("passive-flight-result"), el("passive-error-inset"), () => {
  pending = true;
}, seconds => {
  motion(false);
  time = seconds;
  pending = true;
}, entry => passiveHistory?.add({ ...entry, aircraft: usbNav.aircraft() }));
function stopPassiveFlight() {
  if (!passiveMode) return;
  passiveMode = false;
  passive.stop();
  passiveHistory?.end();
  document.body.classList.remove("passive-flight-active");
  el("time").min = 0;
  el("time").disabled = false;
  el("rate").disabled = false;
  el("rate").hidden = false;
  refreshSignalControls();
}
function canStartPassiveFlight() {
  return running && code5Flight && code5Source?.snapshots && dataset?.epochs[1];
}
function passiveDurationChanged() {
  const duration = el("passive-flight-duration").value;
  const mode = el("passive-flight-mode");
  mode.disabled = duration === "600";
  if (mode.disabled) mode.value = "paced";
  el("start-passive-flight").textContent = "运行 " + duration + " 秒试验";
  el("passive-flight-error").hidden = true;
}
function startPassiveFlight(recording = null) {
  if (!running && dataset) el("start-joint").click();
  if (!canStartPassiveFlight() || inputMode === "live" && !recording) return;
  endHybrid(true, false);
  const duration = Number(el("passive-flight-duration").value);
  const long = duration === 600;
  let plan = null;
  let frontEnd = null;
  const error = el("passive-flight-error");
  el("passive-flight-tools").open = true;
  try {
    if (long) plan = calculateSimulationCore("passive_schedule", { anchors_utc: dataset.epochs.map(e => e.utc) });
    if (el("passive-flight-hfss-through").checked) frontEnd = calculateSimulationCore("ku_frontend_info", {});
  } catch (err) {
    error.textContent = err.message;
    error.hidden = false;
    return;
  }
  error.hidden = true;
  el("usb-record-status").hidden = !recording;
  usbNav.clearLive();
  code5Worker?.terminate();
  code5Worker = null;
  receiverTimings.clear();
  passiveMode = true;
  flightPosition.hidden = true;
  refreshSignalControls();
  document.body.classList.add("passive-flight-active");
  const stationary = el("passive-flight-motion").value === "stationary";
  const solverField = el(stationary ? "passive-flight-static-solver" : "passive-flight-solver");
  const solver = solverField.value, solverName = solverField.selectedOptions[0].textContent;
  const satellites = Number(el("passive-flight-satellites").value);
  m = passiveAircraft(stationary);
  activeModel = mountedModel(code5PortSettings.antenna);
  camera.dynamicTracking = false;
  if (camera.mode === "fix" || camera.mode === "height") setCamera("mission");
  publishNavigation(runEarthFlight(dataset, m, activeModel, navSettings, new Map()));
  scene.route(m, false);
  scene.portPattern(activeModel);
  motion(false);
  time = navigation[long ? 0 : 1].t;
  el("time").min = time;
  el("time").max = time;
  el("time").disabled = true;
  el("rate").disabled = true;
  el("rate").hidden = true;
  const currentHistory = deckHistory.start((stationary ? "Ku 静止定点" : "Ku 仿真航线")
    + " · 最多 " + satellites + " 星 · " + solverName
    + (recording ? " · USB 姿态回放" : " · 仿真姿态"),
    () => passiveMode && passiveHistory === currentHistory);
  passiveHistory = currentHistory;
  passive.start(dataset, code5Source, m, {
    paced: el("passive-flight-mode").value === "paced", useHfss: el("passive-flight-antenna").value === "hfss",
    timing: el("passive-flight-timing").value, plan, recording, stationary, solver, solverName, satellites, frontEnd,
  });
  deck.open("position");
}
if (passive) {
  el("capture-timing").addEventListener("toggle", async ({ currentTarget }) => {
    const table = el("capture-timing-table");
    const status = el("capture-timing-status");
    if (!currentTarget.open || !table.hidden) return;
    status.textContent = "读取公开实录复算结果";
    try {
      const response = await fetch(new URL("./ku-capture-timing-v007.json", import.meta.url));
      if (!response.ok) throw Error("实录时序报告不可用");
      const report = await response.json();
      const trial = report.series[0]?.trials.find(row => row.training_frames === 5);
      const labels = {
        constant: "固定时差", affine_least_squares: "固定线性趋势",
        theil_sen: "稳健线性趋势", causal_affine: "逐帧更新线性趋势",
      };
      if (!trial?.models.length || trial.models.some(row =>
        !labels[row.method] || !Number.isFinite(row.held_out_rms_ns))) {
        throw Error("实录缺少同一卫星的留出验证");
      }
      const body = table.tBodies[0];
      body.replaceChildren();
      for (const model of trial.models) {
        const row = body.insertRow();
        row.insertCell().textContent = labels[model.method];
        row.insertCell().textContent = model.held_out_rms_ns.toFixed(1);
      }
      status.textContent = "公开 50 ms 录波，前五帧拟合。只验证相对时差，接收机绝对时标缺失。";
      table.hidden = false;
    } catch (error) {
      status.textContent = error.message;
    }
  });
  el("start-passive-flight").onclick = () => startPassiveFlight();
  el("passive-flight-motion").onchange = () => {
    const stationary = el("passive-flight-motion").value === "stationary";
    el("passive-flight-moving-solver-label").hidden = stationary;
    el("passive-flight-static-solver-label").hidden = !stationary;
  };
  el("passive-flight-motion").onchange();
  el("passive-flight-duration").onchange = passiveDurationChanged;
  el("launch-passive-flight").onclick = () => startPassiveFlight();
  el("exit-passive-flight").onclick = () => {
    stopPassiveFlight();
    applyJoint();
  };
  el("usb-record-flight").onclick = async () => {
    if (usbCapture) {
      usbCapture.abort();
      return;
    }
    if (inputMode !== "live" || !el("deck-use-imu").checked) return;
    if (!running && dataset) el("start-joint").click();
    if (!canStartPassiveFlight()) return;
    const duration = +el("passive-flight-duration").value;
    const button = el("usb-record-flight");
    const status = el("usb-record-status");
    usbCapture = new AbortController();
    button.textContent = "取消姿态录制";
    for (const id of ["start-passive-flight", "passive-flight-duration"])
      el(id).disabled = true;
    status.hidden = false;
    try {
      const recording = await usbNav.record(duration, usbCapture.signal, elapsed => {
        status.textContent = "正在录制实测姿态 · " + elapsed.toFixed(1) + " / " + duration + " 秒";
      });
      if (!canStartPassiveFlight() || +el("passive-flight-duration").value !== duration)
        throw Error("试验条件已改变，请重新录制");
      status.textContent = "已采用实测姿态 · " + recording.samples.length + " 帧 · 刚性天线支架";
      startPassiveFlight(recording);
    } catch (error) {
      status.textContent = usbCapture.signal.aborted ? "已取消姿态录制" : error.message;
    } finally {
      usbCapture = null;
      button.textContent = "录制实测姿态并运行";
      for (const id of ["start-passive-flight", "passive-flight-duration"])
        el(id).disabled = false;
    }
  };
}
function syncReceiverMotion() {
  const v = el("usb-live").value;
  if (v === "hybrid") return;                       // 运行态不回灌
  const flight = v === "stationary" ? "stationary" : "flight";
  el("usb-hybrid-motion").value = flight;
  const ku = el("gnss-ku-motion"); if (ku) ku.value = flight;
  el("passive-flight-motion").value = flight;
  el("usb-hybrid-motion").onchange?.();
  el("passive-flight-motion").onchange?.();
}
el("usb-live").addEventListener("change", () => {
  lastUsbFollowFrame = null;
  if (!measuredFlightOn()) {
    el("usb-measured-status").hidden = true;
    el("usb-measured-flight-status").hidden = true;
  }
  if (inputMode !== "live") {
    usbNav.clearLive();
    return;
  }
  if (["attitude", "gnss"].includes(el("usb-live").value)) el("deck-use-imu").checked = true;
  if (el("usb-live").value === "gnss") el("deck-use-gnss").checked = true;
  refreshDeviceInputs();
  endHybrid();
  if (passiveMode && usbNav.live) {
    stopPassiveFlight();
    applyJoint();
  }
  if (usbNav.live) motion(false);
  syncReceiverMotion();
});
el("usb-align").addEventListener("click", () => { lastUsbFollowFrame = null; });
// A live-session change invalidates the latched start point; drop it so the
// next apply re-anchors to the new session's first valid fix.
el("usb-live").addEventListener("change", () => {
  measureAnchorEcef = null;
  measureAnchor = null;
  refreshAnchor();
  syncReceiverMotion();
});
// Switch the measured-attitude source at runtime: the USB serial attitude
// module (8772) or the aircraft's own WiFi telemetry (8773).  GNSS stays on
// the 8772 USB bridge either way, so only the attitude streams reconnect.
el("usb-attitude-source").addEventListener("change", () => {
  lastUsbFollowFrame = null;
  if (passiveMode) {
    stopPassiveFlight();
    applyJoint();
  }
  endHybrid(true);
  usbNav.setSource(el("usb-attitude-source").value);
  refreshDeviceInputs();
  if (usbNav.live) motion(false);
});
const livePort = flightPortReceiver(() => {
  refreshPort = true;
  pending = true;
});
let navSettings = {
  bias: fields.clockBias.valueAsNumber,
  sigma: fields.rangeSigma.valueAsNumber,
  reportDelaySigma: fields.reportDelaySigma.checked,
  seed: fields.seed.valueAsNumber,
  disabled: new Set(),
};
const fmt = (v, places) =>
  Math.abs(v) < 0.5 * 10 ** -places ? (0).toFixed(places) : v.toFixed(places);

function showFlightPosition(state, correction) {
  if (!flightPosition) return;
  flightPosition.hidden = !running || !heightFrame?.toECEF;
  if (flightPosition.hidden) return;
  const earthFixed = position => position?.length === 3 && position.every(Number.isFinite)
    ? heightFrame.toECEF(position) : null;
  let result;
  try {
    result = calculateSimulationCore("flight_position", {
      truth_ecef_m: earthFixed(state.position),
      estimate_ecef_m: earthFixed(state.navPosition),
    });
  } catch {
    result = null;
  }
  const mode = !result
    ? "当前坐标计算不可用"
    : !result.estimate
      ? "当前无机载导航估计"
      : !correction
        ? "惯性推算 · 等待首次 Starlink 校正"
        : state.t === correction.appliedAt
          ? "刚完成 Starlink 校正"
          : "惯性推算 · 已接受 Starlink 校正";
  el("flight-position-status").textContent = "飞行 " + fmt(state.t, 1) + " s · " + mode;
  const text = (value, decimals, unit, signed = false) => {
    if (!Number.isFinite(value)) return "—";
    const formatted = fmt(value, decimals);
    return (signed && Number(formatted) > 0 ? "+" : "") + formatted + unit;
  };
  for (const key of ["estimate", "truth"]) {
    const position = result?.[key];
    el(key + "-lon").textContent = text(position?.longitude_deg, 7, "°");
    el(key + "-lat").textContent = text(position?.latitude_deg, 7, "°");
    el(key + "-height").textContent = text(position?.ellipsoid_height_m, 2, " m");
  }
  const error = result?.error;
  el("flight-error-horizontal").textContent = text(error?.horizontal_m, 2, " m");
  el("flight-error-height").textContent = text(error?.height_difference_m, 2, " m", true);
  el("flight-error-spatial").textContent = text(error?.spatial_m, 2, " m");
}

function showReceiverTiming() {
  const panel = el("receiver-timing");
  if (panel.hidden) return;
  if (!running || !code5Flight) {
    el("timing-state").textContent = running ? "当前飞行未启用单天线 IQ" : "等待开始飞行";
    return;
  }
  const { current, record, state, age, usingInertial } =
    timingAt(navigation, time, receiverTimings);
  const { count, p95 } = timingSummary(receiverTimings);
  const duration = (value, unit) => Number.isFinite(value) ? fmt(value, unit === "s" ? 3 : 1) + " " + unit : "—";
  const set = (id, text) => {
    if (el(id).textContent !== text) el(id).textContent = text;
  };
  set("timing-state", state + (usingInertial ? " · 惯导推算" : ""));
  set("timing-age", duration(age, "s"));
  set("timing-epoch", current?.utc ?? "—");
  set("timing-observation", duration(current?.t, "s"));
  set("timing-available", duration(current?.availableAt, "s"));
  set("timing-applied", duration(current?.appliedAt <= time ? current.appliedAt : null, "s"));
  set("timing-selection", duration(record?.selectionMs, "ms"));
  set("timing-wasm", record?.reusedModule ? "已复用" : duration(record?.wasmMs, "ms"));
  set("timing-synth", duration(record?.synthesisMs, "ms"));
  set("timing-decode", duration(record?.decodeMs, "ms"));
  set("timing-verify", duration(record?.validationMs, "ms"));
  set("timing-excerpt", duration(record?.excerptMs, "ms"));
  set("timing-nav", duration(record?.navigationMs, "ms"));
  set("timing-total", duration(record?.totalMs, "ms"));
  set("timing-p95", count ? duration(p95, "ms") + " · " + count + " 窗" : "—");
}

function openReceiverTiming(open) {
  el("receiver-timing").hidden = !open;
  el("toggle-receiver-timing").setAttribute("aria-expanded", String(open));
  showReceiverTiming();
}
el("toggle-receiver-timing").onclick = () => openReceiverTiming(el("receiver-timing").hidden);
el("timing-mode").textContent = reuseCode5Worker ? "复用 Worker / WASM" : "逐窗重建基线";
{
  const other = new URL(location.href);
  other.searchParams.set("view", "flight");
  other.searchParams.set("timing", "1");
  if (reuseCode5Worker) other.searchParams.delete("worker");
  else other.searchParams.set("worker", "reuse");
  el("timing-switch").href = other.href;
  el("timing-switch").textContent = reuseCode5Worker ? "运行逐窗重建基线" : "运行复用对照";
}
openReceiverTiming(entry.get("timing") === "1");
function rangeCountLabel(epoch, missing) {
  if (epoch.code5Mode ? !epoch.capture?.observations : !epoch.iq)
    return missing;
  const ranges = epoch.observations.length;
  const decoded = epoch.capture?.fleets?.length;
  return epoch.code5Mode && decoded != null && ranges !== decoded
    ? "解码 " + decoded + " 星 · 有效测距 " + ranges + " 星"
    : ranges + " 星";
}
// Measured-flight ENU frame.  While real GNSS drives the aircraft (the
// GPS／北斗 trial and the joint trial alike), the whole local frame is
// re-anchored to the latched real start point so the aircraft begins at the
// scene origin.  The anchor is fed to `runEarthFlight` and reused by every ENU
// producer here; the physical error reference stays correct because
// `toENU.toECEF(...)` still reconstructs the true ECEF.  Turning measured flight
// off restores the dataset's virtual launch site.
let measureAnchorEcef = null, measureAnchor = null;
function measuredAnchorFrame() {
  return measureAnchor ?? tangentFrame(dataset.anchor_ecef_m);
}
function refreshAnchor() {
  if (measuredFlightOn()) {
    if (!measureAnchorEcef) {
      const ecef = usbNav.liveEcef?.();
      if (!ecef) return;                 // wait for a valid fix; keep the dataset anchor
      measureAnchorEcef = ecef;
      measureAnchor = tangentFrame(ecef);
    }
  } else if (measureAnchorEcef) {
    measureAnchorEcef = null;
    measureAnchor = null;
  } else {
    return;
  }
  if (!dataset) return;
  heightFrame = measuredAnchorFrame();
  scene.earthFrame(heightFrame);
  pending = true;
}
function calculateNavigation(
  nextMission = m,
  model = activeModel,
  settings = navSettings,
) {
  if (!dataset) return;
  code5Worker?.terminate();
  code5Worker = null;
  receiverTimings.clear();
  flownThrough = 0;
  // Real measured motion for the joint trial: the receiver and the error
  // reference come from the held GNSS fix at each epoch's own UTC.  While
  // measured flight is on, the ENU frame is the latched real start point, so
  // the aircraft begins at the scene origin like the GPS／北斗 trial.
  refreshAnchor();
  const measuredFrame = measuredAnchorFrame();
  const measuredInputs = measuredFlightOn()
    ? {
        positionAt: utc => usbNav.measuredAt(measuredFrame, utc),
        mountAt: utc => {
          const held = usbNav.measuredAt(measuredFrame, utc);
          return held
            ? usbNav.livePose(measuredFrame, usbMountModel(), held.position, held.velocity)?.mount ?? null
            : null;
        },
      }
    : null;
  const captures = code5Flight ? new Map() : null;
  const dynamic = captures && code5Source?.snapshots && entry.get("selection") !== "pinned";
  camera.dynamicTracking = !!dynamic;
  const flightData = dynamic ? {...dataset, dynamicSelection: true, code5Emitters: null, sources: [...dataset.sources],
    epochs: dataset.epochs.map(e => ({...e, positions_ecef_m: {...e.positions_ecef_m},
      velocities_ecef_m_s: {...e.velocities_ecef_m_s}}))} : dataset;
  let previousAssignments = [];
  let previousDecoded = null;
  if (captures && code5Source) {
    for (const epoch of dataset.epochs) {
      captures.set(
        epoch.utc,
        model
          ? {
              pending: true,
              reason: "等待本历元的单天线 Code 5 接收",
              acquisition_duration_s:
                dataset.broadcast.sample_count /
                dataset.broadcast.sample_rate_hz,
            }
          : {
              reason: "播发历元缺少机载天线响应",
              missing_inputs: ["airborne_antenna_response"],
            },
      );
    }
  }
  publishNavigation(
    runEarthFlight(flightData, nextMission, model, settings, captures, null, measuredInputs, measureAnchorEcef),
  );
  if (!captures) return;
  receiveNext();
  async function receiveNext() {
    const epoch = navigation.find((e) => e.capture?.pending && e.aperture);
    if (!epoch) {
      code5Worker?.terminate();
      code5Worker = null;
      return;
    }
    const timing = { start: performance.now() };
    receiverTimings.set(epoch.utc, timing);
    const worker = code5Worker ?? new Worker(new URL("./iq-worker.mjs?v=0.9.7", import.meta.url), {
      type: "module",
    });
    code5Worker = worker;
    let selection;
    const finish = (record, workerFailed = false) => {
      if (code5Worker !== worker) return;
      if (!reuseCode5Worker || workerFailed) {
        worker.terminate();
        code5Worker = null;
      }
      record.flownThrough = flownThrough;
      if (selection) {
        record.selection = selection.report;
        record.modelEmitters = new Set(selection.assignments.map(p => p.object));
        previousAssignments = selection.assignments;
      }
      captures.set(epoch.utc, record);
      const index = navigation.indexOf(epoch);
      const navigationStarted = performance.now();
      publishNavigation(
        runEarthFlight(flightData, nextMission, model, settings, captures, {
          prefix: navigation.slice(0, index),
          trajectory: mountAt,
        }, measuredInputs),
      );
      timing.navigationMs = performance.now() - navigationStarted;
      if (dynamic) {
        const now = navigation[index];
        const verified = now.allDecodedObjectsMatched ? now.decodedObjects : null;
        if (selection && verified && previousDecoded) {
          selection.report.decoded_entered = [...verified].filter(name => !previousDecoded.has(name));
          selection.report.decoded_left = [...previousDecoded].filter(name => !verified.has(name));
        }
        previousDecoded = verified;
      }
      if (navigation[index].corrected) scene.route(nextMission, camera.dynamicTracking);
      timing.totalMs = performance.now() - timing.start;
      showReceiverTiming();
      receiveNext();
    };
    worker.onerror = (e) => finish({ reason: e.message || "单天线接收机异常" }, true);
    worker.onmessage = async ({ data }) => {
      if (code5Worker !== worker) return;
      if (data.performanceStages) Object.assign(timing, data.performanceStages);
      if (data.kind === "error") return finish({ reason: data.reason });
      if (data.kind !== "complete") return;
      try {
        const excerptStarted = performance.now();
        const fixed = entry.get("reception") === "fixed";
        const capture = code5FlightEvidence(data.result, epoch.utc, fixed);
        if (!fixed)
          capture.fourSatelliteCheck = data.result.four_satellite_check;
        capture.sequentialReception = data.result.sequential_reception;
        capture.spectrumMetadata = data.result.end;
        capture.simulationCheck = data.result.simulation_check;
        capture.modelEmitters = new Set(data.modelEmitters);
        capture.portResponses = data.portResponses;
        capture.iq = data.iqFile;
        capture.meta = data.metaFile;
        const replay =
          fixed && data.result.end.receiver_policy !== "fixed_single_adc_dwells"
            ? data.result.fixed_acquisition
            : data.result;
        capture.waterfallDataset = { end: replay.end, windows: replay.windows };
        const records = replay.windows.flatMap((window) =>
          window.verified_code5_records.map((record) => ({ window, record })),
        );
        const traces = await Promise.all(
          records.map(async ({ window, record }) => {
            const { trace } = await readRecordingExcerpt(
              capture.iq,
              replay,
              window,
              record,
            );
            return {
              ...trace,
              id: flightPacketId(record),
              replayKey: burstPacketKey(replay.end, record),
              fleet: record.fleet_number,
              spectrum: record.pss_spectrum,
              allocation: record.allocation_sha256,
              symbolIntervalPpm:
                record.pilot_symbol_interval?.offset_ppm ?? null,
              receiveTick:
                record.window_sample_start +
                Math.round(record.pss_sample_offset),
            };
          }),
        );
        capture.traces = new Map(traces.map((trace) => [trace.id, trace]));
        capture.firstTrace = traces[0];
        timing.excerptMs = performance.now() - excerptStarted;
        timing.completed = true;
        finish(capture);
      } catch (e) {
        finish({ reason: e.message });
      }
    };
    let aperture = epoch.aperture;
    if (dynamic) {
      const selectionStarted = performance.now();
      try {
        const catalogue = await orbitCatalogue();
        if (!catalogue) {
          orbitIndexPromise = null;
          throw Error("缺少全星座 OCM 索引");
        }
        if (code5Worker !== worker) return;
        const index = navigation.indexOf(epoch);
        selection = await scheduleFlightEpoch({catalogue, base: dataset, raw: dataset.epochs[index],
          frame: heightFrame, mount: epoch.mount, model, mountAt: mountAtDelay(mountAt, epoch.t, nextMission.duration),
          templates: code5Source.snapshots[0].channels, previous: previousAssignments, previousDecoded,
          disabled: settings.disabled, cancelled: () => code5Worker !== worker});
        if (code5Worker !== worker) return;
        const raw = flightData.epochs[index];
        for (const {source, position, velocity} of selection.selected) {
          if (!flightData.sources.some(s => s.object === source.object)) flightData.sources.push(source);
          raw.positions_ecef_m[source.object] = position;
          raw.velocities_ecef_m_s[source.object] = velocity;
        }
        aperture = {...aperture, links: selection.links};
      } catch (err) {
        timing.selectionMs = performance.now() - selectionStarted;
        return finish({reason: "本窗动态选星不可用 · " + err.message});
      }
      timing.selectionMs = performance.now() - selectionStarted;
    }
    worker.postMessage({
      codedPort: true,
      fixedDwells: entry.get("reception") === "fixed",
      transmission: code5Source,
      orbits: flightData,
      epoch: { utc: epoch.utc, aperture, ...(selection && {templateAssignments: selection.assignments}) },
      settings,
    });
  }
}

function publishNavigation({ result, trajectory }) {
  navigation = result;
  livePort.stop();
  const solved = result.filter((entry) => entry.solution.position_enu_m).length;
  el("epoch-summary").textContent =
    (code5Flight
      ? "已校验 " +
        result.filter((e) => e.capture?.dataset_sha512).length +
        " / " +
        result.length +
        " 窗 · "
      : "") +
    "唯一定位 " +
    solved +
    " / " +
    result.length +
    " 历元" +
    (code5Flight
      ? " · 空中校正 " + result.filter((e) => e.corrected).length + " 次"
      : "");
  el("epochs").replaceChildren(
    ...result.map((entry) => {
      const button = document.createElement("button"),
        valid = entry.solution.status === "available";
      button.type = "button";
      button.textContent = rangeCountLabel(entry, "—");
      button.classList.toggle("has-fix", valid);
      button.title =
        entry.utc +
        " · 飞行 " +
        entry.t +
        " s · " +
        (valid ? "三维导航解" : entry.solution.reason);
      button.setAttribute(
        "aria-label",
        button.title +
          (entry.code5Mode ? " · 单天线 Code 5 " : " · 理想分离通道 ") +
          button.textContent,
      );
      button.onclick = () => {
        time = entry.availableAt ?? entry.t;
        pending = true;
        motion(false);
      };
      return button;
    }),
  );
  mountAt = trajectory;
  displayed = undefined;
  pending = true;
}
function paintHeights(last) {
  const result = verticalHeight(
    last.solution.position_ecef_m,
    geoidGrid,
    "同刻三维定位不可用",
  );
  last.solution.vertical = result;
  last.heightColumn = heightColumn(
    last.solution.position_ecef_m,
    result,
    undefined,
    undefined,
    last.solution.uncertainty.local_projection,
  );
  const cell = (v) => (v == null ? "—" : fmt(v, 2) + " m");
  el("vertical-result").textContent =
    "导航高程 · EGM2008\n椭球高 h " +
    cell(result.ellipsoid_height_m) +
    " · 起伏 N " +
    cell(result.geoid_undulation_m) +
    "\n正高 H " +
    cell(result.orthometric_height_m) +
    (result.status === "available"
      ? ""
      : " · " + (geoidError || result.reason));
}
function updateGeoid() {
  const visible = !running || camera.mode === "orbital";
  el("geoid-toggle").hidden = !visible;
  el("geoid-legend").hidden = !visible || !camera.geoid;
  if (!picked) return;
  const n = geoidGrid?.query(picked.lat, picked.lon);
  el("geoid-picked").textContent =
    picked.lat.toFixed(3) +
    "°, " +
    picked.lon.toFixed(3) +
    "° · N " +
    (n?.value == null ? "不可用" : fmt(n.value, 2) + " m");
}
let evidenceHeightChoice = null;
el("inspect-height").onclick = () => {
  camera.heightInset = !camera.heightInset;
  if (iqView.active) evidenceHeightChoice = camera.heightInset;
  el("inspect-height").setAttribute("aria-pressed", String(camera.heightInset));
  pending = true;
};
el("use-geoid").onchange = () => {
  camera.geoid = el("use-geoid").checked;
  pending = true;
};
function drawFrameWave(frame, panel, missingReason) {
  const count = frame?.lanes.length ?? 0;
  const svg = panel.querySelector("svg");
  svg.replaceChildren();
  panel.querySelector("small").textContent = count
    ? "I 青 · Q 黄 · " +
      (frame.storage_sample_start != null
        ? "文件样点 " + frame.storage_sample_start
        : "共用起点 " + frame.start_tick + " tick") +
      " · 每通道 " +
      frame.samples +
      " 复数样点"
    : (missingReason ?? "此历元无输入通道");
  svg.style.display = count ? "block" : "none";
  if (!count) return;
  svg.setAttribute("viewBox", "0 0 246 " + 34 * count);
  const data = new DataView(
    frame.bytes.buffer,
    frame.bytes.byteOffset,
    frame.bytes.byteLength,
  );
  let peak = 0;
  for (let i = 0; i < data.byteLength; i += 2)
    peak = Math.max(peak, Math.abs(data.getInt16(i, true)));
  const ns = "http://www.w3.org/2000/svg";
  frame.lanes.forEach(({ name }, lane) => {
    const label = document.createElementNS(ns, "text");
    label.setAttribute("x", "2");
    label.setAttribute("y", lane * 34 + 10);
    label.textContent = name;
    svg.append(label);
    for (const channel of [0, 1]) {
      const path = document.createElementNS(ns, "path");
      const d = Array.from({ length: frame.samples }, (_, t) => {
        const value = data.getInt16(4 * (t * count + lane) + 2 * channel, true);
        return (
          (t ? "L" : "M") +
          ((245 * t) / Math.max(1, frame.samples - 1)).toFixed(2) +
          " " +
          (lane * 34 + 22 - (peak ? (value * 10) / peak : 0)).toFixed(2)
        );
      });
      path.setAttribute("class", channel ? "quadrature" : "inphase");
      path.setAttribute("d", d.join(" "));
      svg.append(path);
    }
  });
  panel.querySelector("small").textContent += " · 共用纵轴 ±" + peak + " 计数";
}
function skyAngles(sky) {
  const az =
    sky.azimuth_rad === null
      ? "不可用 · " + sky.azimuth_reason
      : fmt((sky.azimuth_rad * 180) / Math.PI, 3) + "°";
  return (
    "当地仰角 " +
    fmt((sky.elevation_rad * 180) / Math.PI, 3) +
    "° · 真北方位 " +
    az
  );
}
function skyCount(sky, stage) {
  const bounds = sky?.count_bounds[stage];
  if (!bounds) return "—";
  return bounds.minimum_count === bounds.maximum_count
    ? String(bounds.minimum_count)
    : bounds.minimum_count + "–" + bounds.maximum_count;
}
function showCode5Port(last) {
  const record = last.capture;
  const status = el("antenna-reception");
  status.hidden = false;
  const sky = last.nominalReception;
  const overlap = record?.simulationCheck?.port_overlap;
  status.textContent =
    (code5Source?.filename ? "诊断重播 · 本地 IQ " + code5Source.filename + "\n" : "") +
    "启用播发源 " +
    (sky.enabled_count ?? "—") +
    " · 地平线上 " +
    skyCount(sky, "above_horizon") +
    " · 端口正面 " +
    skyCount(sky, "front") +
    " · 中心频率过门限 " +
    skyCount(sky, "threshold") +
    "\n" +
    (record?.fleets
      ? (record.reception_policy === "fixed_single_adc_dwells"
          ? "固定驻留独立解码 "
          : "模拟单天线已解码 ") +
        record.fleets.length +
        " 个 fleet · 参与测距 " +
        last.observations.length +
        " 颗"
      : (record?.reason ?? last.solution.reason)) +
    " · 实机同时锁定数未知" +
    (overlap?.status === "available"
      ? "\n量化前同样点最多叠加 " +
        overlap.peak_sources +
        " 路 · 四路及以上 " +
        overlap.samples_with_four_or_more +
        " 个样点"
      : "");
  if (overlap?.peak_sources >= 4) {
    const names = last.firstPeakDecodedSources;
    status.textContent +=
      "\n首个重叠峰的 " +
      overlap.peak_sources +
      " 个源 · 本窗成功配对解码 " +
      (names ? names.length + " 个" : "数量未知");
    const four = record.fourSatelliteCheck;
    if (four && names?.length === 4 && overlap.first_peak?.sources.length === 4) {
      const ranges = last.observations.filter(o => names.includes(o.display_object));
      const matches = [four, ...(four.other_four_satellite_subsets ?? [])].filter(s =>
        ranges.length === 4 && new Set(ranges.map(r => r.display_object)).size === 4 &&
        s.used?.length === 4 && ranges.every(r => s.used.includes(r.name)));
      if (matches.length === 1)
        status.textContent += "\n仅用重叠四星的伪距 · " + matches[0].reason;
    }
    for (const r of last.parityAtSourceTick.values()) {
      if (overlap.first_peak?.sources.includes(r.object))
        status.textContent += "\n" + r.object + " 排程样点 " + r.tick +
          " · 匿名峰 H1 通过 · Code 5 校验失败 " + r.words_failed + "/" + r.words_checked;
    }
  }
  if (record?.selection) {
    const plan = record.selection;
    const names = [...last.navigationOrbits.keys()];
    const usedObjects = new Set();
    for (const epoch of navigation) {
      if (epoch.solution.status === "available" && epoch.capture?.selection)
        for (const name of epoch.navigationOrbits.keys()) usedObjects.add(name);
      if (epoch === last) break;
    }
    status.textContent = "动态选星 · 已核对过门限 " + plan.passed + " 颗 · 本窗试收 " +
      plan.assignments.length + " 颗 · 成功解码 " + (record.fleets?.length ?? "未知") +
      " · 联合定位采用 " + names.length + " 颗" +
      (names.length ? "（" + names.join("、") + "）" : "") +
      (plan.decoded_entered ? "\n解码集合 · 转入 " + (plan.decoded_entered.join("、") || "无") +
        " · 转出 " + (plan.decoded_left.join("、") || "无") : "") +
      " · 本架次累计采用 " + usedObjects.size + " 颗不同卫星 · 诊断播发模板";
    if (record.reason && !record.fleets) status.textContent += " · " + record.reason;
  }
  for (const packet of last.packets) {
    const recovery = packet.interference_cancellation;
    if (recovery)
      status.textContent += "\n" + (packet.display_object ?? "fleet " + packet.fleet_number) +
        " · 首次校验失败 " + recovery.initial_failed_words + "/" + recovery.checked_words +
        " · 抵消已解码波形后通过";
  }
  status.title = [
    sky.reason ??
      "按每颗信号抵达时的天线姿态、有限元响应和量化前的链路门限统计。",
    record?.dataset_sha512 ?? last.solution.reason,
    portOverlapDetail(overlap),
  ].join("\n");
  const panel = el("antenna-wave");
  const trace = record?.traces?.get(record.selectedTrace) ?? record?.firstTrace;
  const event = trace && last.packets.find((p) => p.traceId === trace.id);
  const response =
    event?.display_object && record.portResponses?.get(trace.allocation);
  drawDwells(
    panel.querySelector(".dwell-chart"),
    record?.sequentialReception,
    trace?.receiveTick,
  );
  drawPacketSpectrum(
    panel.querySelector(".packet-spectrum"),
    trace?.spectrum,
    record?.spectrumMetadata,
    response,
  );
  panel.querySelector("figcaption").textContent = trace
    ? "单天线端口 · fleet " +
      trace.fleet +
      " 同步峰处的叠加 IQ · 观测历元 " +
      last.t +
      " s"
    : "单天线端口 · 模拟同频叠加 IQ";
  if (trace) {
    const values = trace.iq;
    const bytes = new Uint8Array(values.length * 2);
    const view = new DataView(bytes.buffer);
    values.forEach((v, i) => view.setInt16(2 * i, v, true));
    drawFrameWave(
      {
        lanes: [{ name: "ADC 1" }],
        bytes,
        samples: values.length / 2,
        storage_sample_start: trace.sample,
      },
      panel,
    );
    const hit = last.observations.find((o) => o.traceId === trace.id);
    if (hit) {
      const fit = last.solution.fit;
      const residual = fit?.residuals.find((r) => r.name === hit.name);
      const rangeResponse =
        last.solution.uncertainty.local_projection?.range_responses.find(
          (r) => r.name === hit.name,
        );
      panel
        .querySelector("small")
        .append(
          document.createElement("br"),
          "模拟发射 " +
            hit.utc +
            " · 接收 tick " +
            hit.pss_receive_tick +
            " · 伪距 " +
            fmt(hit.pseudorange_m, 2) +
            " m · 1σ " +
            fmt(hit.sigma_m, 2) +
            " m",
        );
      if (residual)
        panel
          .querySelector("small")
          .append(
            document.createElement("br"),
            "伪距拟合残差 " +
              fmt(residual.residual_m, 3) +
              " m · 加权残差平方和 / 自由度 " +
              rangeFitSummary(fit),
          );
      if (rangeResponse)
        panel
          .querySelector("small")
          .append(
            document.createElement("br"),
            "本星伪距增大 1σ 的线性化位置变化 · " +
              rangeResponseSummary(rangeResponse),
          );
      panel.querySelector("small").title = "Code 5 SHA-256 " + trace.allocation;
      const arrival =
        record.envelope_model === "constant_receive_time_range_rate";
      const port = response;
      const rate = arrival
        ? port?.range_rate_m_s
        : last.aperture?.links.get(hit.display_object)?.rangeRateMps;
      if (arrival && Number.isFinite(port?.incidence_rad)) {
        const sky = last.aperture?.links.get(hit.display_object)?.pssReception
          ?.arrivalSky;
        panel
          .querySelector("small")
          .append(
            document.createElement("br"),
            "同步峰到达时 · 天线入射角 " +
              fmt((port.incidence_rad * 180) / Math.PI, 3) +
              "° · 光路距离变化率 " +
              fmt(rate, 3) +
              " m/s",
          );
        if (sky)
          panel
            .querySelector("small")
            .append(
              document.createElement("br"),
              "模拟到达来向 · " + skyAngles(sky),
            );
        const channelState = last.poseReception?.channels.get(
          hit.display_object,
        );
        const sigma = last.aperture?.links.get(hit.display_object)?.pssMount
          ?.bodyPositionSigmaM;
        if (validPositionSigma(sigma))
          panel
            .querySelector("small")
            .append(
              document.createElement("br"),
              "到达时天线平移 1σ（东 / 北 / 天） " +
                sigma.map((x) => fmt(x, 3)).join(" / ") +
                " m · 固定姿态",
            );
        const description = {
          passes: "整个范围均过门限",
          unresolved: "范围内过门限情况待定",
          excluded: "整个范围均未过门限",
        }[channelState];
        if (description)
          panel
            .querySelector("small")
            .append(
              document.createElement("br"),
              "该星到达时的姿态与位置范围 · " + description,
            );
      }
      const modeled =
        (arrival || record.envelope_model === "one_way_constant_range_rate") &&
        Number.isFinite(rate)
          ? fmt((1e6 * rate) / (299792458 - rate), 2) + " ppm"
          : "不可用";
      const fitted = Number.isFinite(trace.symbolIntervalPpm)
        ? fmt(trace.symbolIntervalPpm, 2) + " ppm"
        : "不可用";
      const motion = last.arrivalMotion?.get(hit.code5_allocation_sha256);
      if (motion) {
        panel
          .querySelector("small")
          .append(
            document.createElement("br"),
            "距本窗首峰 " +
              (motion.elapsed_s * 1000).toFixed(6) +
              " ms · 同期模拟天线位移 " +
              (motion.displacement_enu_m
                ? (Math.hypot(...motion.displacement_enu_m) * 1000).toFixed(3) +
                  " mm"
                : "不可用"),
          );
        const path = motion.vacuum_path;
        const pathLabel =
          last.capture.epoch_model === movingPss
            ? "同步峰传播路径"
            : "真空光路对照";
        panel
          .querySelector("small")
          .append(
            document.createElement("br"),
            path.status === "available"
              ? pathLabel +
                  " " +
                  fmt(path.transit_s * 1000, 6) +
                  " ms · 地球自转距离项 " +
                  fmt(path.earth_rotation_delta_m, 3) +
                  " m · 天线运动距离项 " +
                  fmt(path.receiver_motion_delta_m * 1000, 3) +
                  " mm"
              : pathLabel + "不可用 · " + path.reason,
          );
        if (last.capture.epoch_model === movingPss)
          panel
            .querySelector("small")
            .append(
              document.createElement("br"),
              "运动与固定天线的同步峰排程差 " +
                (motion.motion_tick_delta === null
                  ? "不可用"
                  : motion.motion_tick_delta + " 样点"),
            );
        panel
          .querySelector("small")
          .append(
            document.createElement("br"),
            motion.clock_corrected_pss_m === null
              ? "同步峰距离对照不可用 · " + motion.timing_reason
              : "IQ 伪距扣除虚拟钟差 " +
                  fmt(motion.clock_corrected_pss_m, 3) +
                  " m",
          );
        if (motion.clock_corrected_pss_m !== null)
          panel
            .querySelector("small")
            .append(
              document.createElement("br"),
              motion.pss_minus_moving_path_m === null
                ? "运动光路残差不可用 · " + motion.timing_reason
                : "同步峰距离减运动光路 " +
                    fmt(motion.pss_minus_moving_path_m, 3) +
                    " m",
            );
      }
      panel
        .querySelector("small")
        .append(
          document.createElement("br"),
          "符号周期偏差 · 传播模型 " + modeled + " · IQ 导频拟合 " + fitted,
        );
    } else {
      const details = panel.querySelector("small");
      details.title = "Code 5 SHA-256 " + trace.allocation;
      details.append(
        document.createElement("br"),
        "接收 tick " +
          trace.receiveTick +
          " · 已解码 · 无独立伪距" +
          (record.missingDelaySigma ? " · 缺少测距时延不确定度" : ""),
      );
    }
  } else {
    panel.querySelector("small").removeAttribute("title");
    panel.querySelector("svg").replaceChildren();
    panel.querySelector("small").textContent = record?.iq
      ? "本窗没有通过校验的同步报文"
      : status.textContent;
  }
  for (const id of [
    "save-port-meta",
    "save-port-iq",
    "replay-port",
    "replay-gate",
  ])
    el(id).disabled = !record?.iq;
}
function showChannelizedPort(last) {
  drawDwells(el("antenna-wave").querySelector(".dwell-chart"), null);
  drawPacketSpectrum(
    el("antenna-wave").querySelector(".packet-spectrum"),
    null,
  );
  if (playing || time >= m.duration) {
    for (const epoch of navigation) {
      if (epoch.t > last.t) break;
      livePort.follow(epoch);
    }
  } else livePort.follow(last, true);
  const port = last.iq?.antenna_port;
  const portPlot = el("antenna-wave");
  portPlot.querySelector("figcaption").textContent =
    "单天线端口 · 模拟同频叠加 IQ";
  portPlot.querySelector("small").removeAttribute("title");
  drawFrameWave(
    { ...port, lanes: port?.bytes ? [{ name: "ADC 1" }] : [] },
    portPlot,
  );
  const reception = last.portReception ?? last.solution;
  const portStatus = el("antenna-reception");
  portStatus.hidden = false;
  portStatus.textContent =
    "单天线同频收星数未知 · " +
    (reception.status === "unavailable"
      ? "波形不可用"
      : reception.status === "template_compatible"
        ? "与单模板相容"
        : "无唯一模板匹配");
  portStatus.title = reception.reason;
  if (last.decodedPort) {
    portStatus.textContent +=
      " · 有效 Code 5 " + last.decodedPort.count + " 条";
    if (last.decodedPort.fleets.length)
      portStatus.textContent +=
        " · 参考录波 fleet " + last.decodedPort.fleets.join("、");
  } else if (last.portDecodeError)
    portStatus.textContent += " · 解码失败：" + last.portDecodeError;
  else if (port?.bytes) {
    portStatus.textContent += livePort.isReading(last)
      ? " · 正在解码连续端口 IQ"
      : " · 本窗等待解码";
    const earlier = navigation.findLast(
      (epoch) => epoch.t < last.t && epoch.decodedPort,
    );
    if (earlier)
      portStatus.textContent +=
        " · 上次完成 " +
        earlier.t +
        " s 窗，" +
        earlier.decodedPort.count +
        " 条 Code 5";
  }
  if (!port?.bytes)
    portPlot.querySelector("small").textContent = reception.reason;
  else if (reception.template_start_sample !== null)
    portPlot.querySelector("small").textContent +=
      " · 匹配参考样点 " + reception.template_start_sample;
  for (const id of ["replay-port", "save-port-iq", "save-port-meta"])
    el(id).disabled = !port?.bytes;
  drawFrameWave(
    last.iq,
    el("frame-wave"),
    last.iq ? null : last.solution.reason,
  );
  for (const id of ["replay-gate", "save-gate-iq", "save-gate-meta"])
    el(id).disabled = !last.iq?.lanes.length;
}
function navReadout(last) {
  last ??= null;
  if (camera.catalogueStar && camera.catalogueStar.layer !== last?.constellation)
    clearOrbitSelection();
  if (inspectedCapture && inspectedCapture !== last?.capture) closeArrival();
  if (last === displayed && !refreshPort) return;
  refreshPort = false;
  displayed = last;
  refreshWaterfall?.(true);
  if (!last) {
    const reason = "等待首个接收窗口结束";
    el("nav-state").textContent = reason;
    for (const id of [
      "nav-coordinate",
      "pose-reception",
      "antenna-reception",
      "airborne-reception",
    ]) {
      el(id).hidden = true;
      el(id).textContent = "";
    }
    for (const id of ["nav-utc", "nav-metrics", "vertical-result"])
      el(id).textContent = "";
    el("geometry-details").textContent = reason;
    for (const id of ["frame-wave", "antenna-wave"]) {
      if (id === "antenna-wave")
        drawPacketSpectrum(el(id).querySelector(".packet-spectrum"), null);
      const panel = el(id);
      panel.querySelector("svg").replaceChildren();
      panel.querySelector("small").textContent = reason;
      panel.querySelector("small").removeAttribute("title");
    }
    el("antenna-wave").querySelector("figcaption").textContent =
      "单天线端口 · 模拟同频叠加 IQ";
    el("range-table").tBodies[0].replaceChildren();
    el("range-table").hidden = true;
    el("receive-coded-port").hidden = true;
    for (const id of [
      "save-port-iq",
      "save-port-meta",
      "save-gate-iq",
      "save-gate-meta",
      "replay-port",
      "replay-gate",
    ])
      el(id).disabled = true;
    for (const button of el("epochs").children)
      button.setAttribute("aria-pressed", "false");
    el("next-fix").disabled = !navigation.length;
    return;
  }
  if (last.code5Mode) showCode5Port(last);
  else showChannelizedPort(last);
  el("receive-coded-port").hidden =
    last.code5Mode || !last.aperture || !code5Source;
  el("frame-wave").hidden = last.code5Mode;
  el("save-gate-meta").parentElement.hidden = last.code5Mode;
  for (const [i, button] of Array.from(el("epochs").children).entries())
    button.setAttribute("aria-pressed", String(navigation[i] === last));
  const sol = last.solution,
    pos = sol.position_enu_m;
  const statistics =
    last.code5Mode && airborneReceptionSummary(navigation, last.availableAt);
  const coverage = el("airborne-reception");
  coverage.hidden =
    !statistics ||
    !(statistics.verified_windows || statistics.unavailable_windows);
  if (!coverage.hidden)
    coverage.textContent =
      (statistics.verified_windows
        ? "已飞空中窗 " +
          statistics.verified_windows +
          " · 四星以上解码 " +
          (statistics.four_or_more_decoded_windows ??
            statistics.decoded_count_reason) +
          " · 四星以上测距 " +
          statistics.four_or_more_range_windows +
          " · 唯一定位 " +
          statistics.unique_fix_windows
        : "尚无已校验空中窗") +
      (statistics.unavailable_windows
        ? " · 采集不可用 " + statistics.unavailable_windows
        : "") +
      (statistics.paired_windows
        ? "｜同参考 " +
          statistics.paired_windows +
          " 窗三维 RMS · H3 " +
          fmt(statistics.h3_rms_m, 2) +
          " m · 联合解 " +
          fmt(statistics.navigation_rms_m, 2) +
          " m"
        : "") +
      (statistics.ellipsoid_checked_windows
        ? "｜参考天线在导航 1σ 内或边界 " +
          statistics.reference_inside_ellipsoid_windows +
          " / " +
          statistics.ellipsoid_checked_windows +
          " 窗"
        : "");
  else coverage.textContent = "";
  el("nav-state").textContent =
    (last.code5Mode ? "单天线 Code 5 " : "理想分离通道 ") +
    rangeCountLabel(last, "收星数未知") +
    " · " +
    (pos ? "三维导航解" : last.capture?.pending ? "IQ 解码中" : "无定位解") +
    (last.iq?.unavailable_lanes?.length
      ? " · " + last.iq.unavailable_lanes.length + " 路缺少有效运动输入"
      : "");
  const coordinates = geodetic(sol.position_ecef_m);
  el("nav-coordinate").hidden = !coordinates;
  el("nav-coordinate").textContent = coordinates
    ? "本窗定位 " +
      fmt(Math.abs(coordinates.lat), 5) +
      (coordinates.lat < 0 ? "° S" : "° N") +
      "  " +
      fmt(Math.abs(coordinates.lon), 5) +
      (coordinates.lon < 0 ? "° W" : "° E")
    : "";
  const envelope = last.poseReception,
    available = envelope.status === "available";
  const joint = envelope.shared_enu_pose_bounds,
    angular = envelope.shared_enu_bias_bounds;
  const fixedPose =
    joint &&
    "整窗同一 ENU 位移及偏角 " +
      joint.minimum_count +
      "–" +
      joint.maximum_count +
      " 星";
  el("pose-reception").hidden = false;
  el("pose-reception").dataset.available = String(available);
  el("pose-reception").textContent = available
    ? (envelope.time_scope === "nominal_pss_arrivals" ? "逐星到达时 · " : "") +
      "姿态转角 ≤ " +
      Number(((envelope.attitude_limit_rad * 180) / Math.PI).toPrecision(6)) +
      "° · 模型通过 " +
      envelope.minimum_count +
      "–" +
      envelope.maximum_count +
      " 星" +
      (envelope.shared_enu_bias_bounds
        ? " · 整窗同一 ENU 偏角 " +
          envelope.shared_enu_bias_bounds.minimum_count +
          "–" +
          envelope.shared_enu_bias_bounds.maximum_count +
          " 星"
        : "") +
      (joint &&
      (joint.minimum_count !== angular.minimum_count ||
        joint.maximum_count !== angular.maximum_count)
        ? " · " + fixedPose
        : "") +
      (envelope.unassessed_sources?.length
        ? " · 未评估 " +
          envelope.unassessed_sources.map((s) => s.name).join("、")
        : "")
    : "姿态范围内的通过数不可用 · " + envelope.reason;
  el("pose-reception").title = [envelope.reason, fixedPose]
    .filter(Boolean)
    .join("\n");
  el("nav-utc").textContent =
    (last.code5Mode
      ? last.capture?.observations
        ? "模拟发射历元 "
        : "轨道历元 "
      : "最近观测 ") +
    last.utc +
    " · 飞行 " +
    last.t +
    " s · " +
    (last.code5Mode && last.mount
      ? last.capture?.observations
        ? "有限元机载天线 · 单端口 IQ"
        : "有限元机载天线 · 缺少已校验 IQ"
      : last.mount
        ? activeModel.params.budget
          ? "有限元与链路预算"
          : "有限元相对门限"
        : last.code5Mode
          ? "缺少机载天线响应"
          : "理想半球");
  const difference = last.code5Mode
    ? last.referenceDistances?.navigation_m
    : pos &&
      last.receiverPosition &&
      Math.hypot(...pos.map((v, i) => v - last.receiverPosition[i]));
  el("nav-metrics").textContent = pos
    ? "秩 " +
      sol.rank +
      "/4 · 条件数 " +
      fmt(sol.condition_number, 1) +
      " · 三维误差 " +
      (difference == null ? "不可用" : fmt(difference, 2) + " m") +
      "\n" +
      "钟差 " +
      fmt(sol.clock_bias_m, 2) +
      " m · 1σ 主半轴 " +
      sol.uncertainty.axes.map((v) => fmt(v, 1)).join(" / ") +
      " m\n" +
      "解算 E / N / U  " +
      pos.map((v) => fmt(v, 2)).join(" / ") +
      " m"
    : "秩 " + (sol.rank ?? "—") + "/4 · " + sol.reason;
  if (last.referenceDistances?.navigation_ellipsoid?.status === "available")
    el("nav-metrics").textContent +=
      "\n模拟天线相对导航 1σ · " +
      ellipsoidSummary(last.referenceDistances.navigation_ellipsoid);
  const u = sol.uncertainty;
  if (u.local_projection)
    el("nav-metrics").textContent +=
      "\n定位点处伪距 1σ · " + projectionSummary(u.local_projection);
  const directions = pos
    ? u.principal_directions_enu.map(
        (direction, i) =>
          "轴 " +
          (i + 1) +
          " · " +
          fmt(u.axes[i], 2) +
          " m · [" +
          direction.map((v) => fmt(v, 3)).join(", ") +
          "]",
      )
    : (u.observable_modes ?? []).map(
        (mode, i) =>
          "方向 " +
          (i + 1) +
          " · " +
          fmt(mode.sigma_m, 2) +
          " m · [" +
          mode.direction_enu_clock.map((v) => fmt(v, 3)).join(", ") +
          "]",
      );
  el("dwell-replay-link").hidden =
    !last.code5Mode || entry.get("reception") === "fixed" || overlapPass;
  el("overlap-pass-link").hidden = !last.code5Mode || overlapPass;
  el("geometry-details").textContent = [
    "距首个 OCM 历元 " + last.ocm_elapsed_ns + " ns（TAI 时差）",
    ...(last.capture?.selection ? [
      "本窗试收的 OCM 对象 ← 诊断模板：" +
        last.capture.selection.assignments.map(p => p.object + " ← " + p.template).join("、"),
      "已核对门限 " + last.capture.selection.assessed + " / " + last.capture.selection.examined +
        " 颗 · 可在端口采集窗内试收 " + last.capture.selection.candidates + " 颗 · 实机锁定数未知",
    ] : []),
    ...(last.nominalReception?.unassessed_sources ?? []).map(
      ({ name, reason }) => name + " · 天线门限待定 · " + reason,
    ),
    ...(last.code5Mode
      ? []
      : [
          "连续 ADC 锁存 tick " +
            (last.iq?.latch_tick ?? "不可用 · " + last.solution.reason),
        ]),
    ...(fixedPose
      ? [fixedPose + " · 各到达时位置椭球的交集，按有限元中心频率门限计数"]
      : []),
    last.code5Mode
      ? last.capture?.fleets?.length
        ? "诊断播发历元 " + last.utc + " · Code 5 ECEF"
        : "OCM 原文历元 " + last.utc + " · 该窗缺少已解码星位"
      : "共同接收时刻 " + last.utc + " · ITRF2000",
    ...(statistics
      ? [
          "已到窗末的空中观测 · 逐窗等权，未采样时段无覆盖率依据",
          statistics.reason ??
            "H3 与联合解的三维均方根距离均相对于同窗模拟天线，仅使用两者均可核对的历元。",
        ]
      : []),
    ...(last.capture?.dataset_sha512
      ? [
          "单天线 IQ SHA-512 " + last.capture.dataset_sha512,
          "端口量化前重叠 · " +
            portOverlapDetail(last.capture.simulationCheck?.port_overlap),
          last.capture.epoch_model === movingPss
            ? movingTimingDescription(last.capture.snapshot_ticks_equivalent)
            : last.capture.propagation_model === "wgs84_rotating_earth"
              ? "IQ 时延与导航解算均按逐星光行时校正地球自转 · 窗内相位中心固定"
              : "此录波的伪距采用原始冻结几何",
          "采样窗结束时刻（飞行秒） " +
            (last.availableAt ?? "不可用 · 缺少虚拟时钟对应关系"),
        ]
      : []),
    ...(m.airframe
      ? [
          last.corrected
            ? "满秩位置已校正飞控导航 · 飞控应用定位时刻（仿真飞行秒） " +
              last.appliedAt
            : "飞控未注入本次位置观测 · " + last.appliedAtReason,
        ]
      : []),
    "相位中心真值 XYZ（m） " +
      (last.receiverECEF?.map((v) => fmt(v, 3)).join(" / ") ?? "不可用"),
    "导航解 XYZ（m） " +
      (sol.position_ecef_m
        ? sol.position_ecef_m.map((v) => fmt(v, 3)).join(" / ")
        : "不可用"),
    ...(sol.search_reference
      ? [
          "搜索起点 H3 波束中心 · " +
            h3SeedSource(sol.search_reference) +
            " · 仅用于初始化",
          "H3 中心至模拟天线相位中心的三维距离 " +
            (last.referenceDistances?.h3_m != null
              ? fmt(last.referenceDistances.h3_m, 2) + " m"
              : "不可用"),
          "联合导航解至同一模拟相位中心的三维距离 " +
            (difference == null ? "不可用" : fmt(difference, 2) + " m"),
        ]
      : []),
    ...(Number.isFinite(
      last.capture?.simulationCheck?.same_iq_without_rotation_error_m,
    )
      ? [
          "同一 IQ 忽略地球自转的三维误差 " +
            fmt(
              last.capture.simulationCheck.same_iq_without_rotation_error_m,
              2,
            ) +
            " m",
        ]
      : []),
    ...(last.capture?.fourSatelliteCheck
      ? [
          "同窗四星子集 " +
            last.capture.fourSatelliteCheck.used.join("、") +
            " · " +
            fourSatelliteSummary(last.capture.fourSatelliteCheck),
        ]
      : []),
    ...(last.capture?.sequentialReception
      ? [
          ...(last.capture.sequentialReception.dwells
            ? [
                "按同步峰划窗重解 · " +
                  (last.capture.sequentialReception.distinct_decoded_fleets
                    ?.length ?? "未知") +
                  " 颗 · " +
                  (last.capture.sequentialReception.localization?.reason ??
                    last.capture.sequentialReception.reason),
              ]
            : []),
          ...(last.capture.sequentialReception.fixed_schedule
            ? [
                "固定驻留单 ADC · " +
                  last.capture.sequentialReception.fixed_schedule
                    .distinct_decoded_fleets.length +
                  " 颗 · " +
                  (last.capture.sequentialReception.fixed_schedule.localization
                    ?.reason ?? "缺少逐星收发时标，定位不可用"),
                "首批四星 · " +
                  firstFourSummary(
                    last.capture.sequentialReception.fixed_schedule
                      .first_four_fleet_scan,
                  ),
              ]
            : []),
        ]
      : []),
    "三维位置与钟差秩 " + (sol.rank ?? "—") + "/4",
    ...(sol.fit ? ["加权残差平方和 / 自由度 " + rangeFitSummary(sol.fit)] : []),
    ...(sol.four_range_branches
      ? [branchSummary(sol.four_range_branches)]
      : []),
    "可观测子空间条件数 " +
      (sol.observable_condition_number === null
        ? "不可用"
        : fmt(sol.observable_condition_number, 2)),
    ...(pos
      ? [
          "主轴方向（E、N、U）",
          ...directions,
          "位置协方差（m²）",
          ...u.covariance_enu_m2.map((row) =>
            row.map((n) => fmt(n, 3)).join("   "),
          ),
        ]
      : [
          directions.length
            ? "线性化点的可观测联合方向与 1σ（E、N、U、钟差）"
            : "可观测方向不可用",
          ...directions,
          sol.reason,
        ]),
  ].join("\n");
  el("replay-gate").textContent = last.code5Mode
    ? "查看导航所用 IQ"
    : "从 IQ 重算";
  el("next-fix").disabled = last === navigation.at(-1);
  const table = el("range-table");
  const body = table.tBodies[0],
    head = table.tHead.rows[0];
  body.replaceChildren();
  const headings = last.mount
    ? [
        "卫星",
        activeModel.params.budget ? "链路预算" : "相对功率",
        last.code5Mode ? "Code 5 伪距" : "分离通道测距",
      ]
    : ["卫星", "伪距（m）"];
  const showBounds =
    available ||
    (!!last.mount &&
      [...envelope.channels.values()].some((s) => s !== "unavailable"));
  if (showBounds) headings.push("姿态范围内");
  const sensitivity = (name) =>
    ({
      passes: "全域通过",
      excluded: "全域排除",
      unresolved: "待定",
      unavailable: "不可用",
    })[envelope.channels.get(name)];
  head.replaceChildren(
    ...headings.map((text) => {
      const th = document.createElement("th");
      th.textContent = text;
      return th;
    }),
  );
  table.hidden = !last.mount && !last.observations.length && !available;
  el("fem-readout").hidden = !last.mount;
  if (!last.mount) {
    const ranges = new Map(
      last.observations.map((o) => [o.name, o.pseudorange_m]),
    );
    for (const name of available ? envelope.channels.keys() : ranges.keys()) {
      const row = body.insertRow();
      row.insertCell().textContent = name;
      row.insertCell().textContent = ranges.has(name)
        ? fmt(ranges.get(name), 2)
        : "—";
      if (available) row.insertCell().textContent = sensitivity(name);
    }
    return;
  }
  const hits = new Map(
    last.observations.map((o) => [o.display_object ?? o.name, o]),
  );
  for (const [name, snapshot] of last.aperture.links) {
    if (last.capture?.selection && !last.modelEmitters.has(name)) continue;
    const link = last.code5Mode ? snapshot.pssReception : snapshot;
    const row = body.insertRow(),
      hit = hits.get(name);
    row.insertCell().textContent = name;
    const powerCell = row.insertCell();
    const orbitOnly =
      last.code5Mode && last.modelEmitters && !last.modelEmitters.has(name);
    powerCell.textContent =
      orbitOnly || !link
        ? "—"
        : activeModel.params.budget
          ? link.receivedDbm === null
            ? "无直达波"
            : fmt(link.receivedDbm, 2) + " dBm"
          : link.power > 0
            ? fmt(10 * Math.log10(link.power), 2) + " dB"
            : "零响应";
    powerCell.title = !link
      ? (snapshot.pssPath?.reason ?? "缺少到达时刻的天线姿态")
      : orbitOnly
        ? "只有轨道记录"
        : "斜距 " +
          fmt(link.rangeM, 2) +
          " m · 自由空间损耗 " +
          fmt(link.pathLossDb, 2) +
          " dB" +
          (link.rangeRateMps == null
            ? ""
            : " · 斜距变化率 " +
              fmt(link.rangeRateMps, 2) +
              " m/s · 模型频移 " +
              fmt(link.modelDopplerHz / 1000, 2) +
              " kHz");
    if (!orbitOnly && link?.arrivalSky)
      powerCell.title += " · 到达时" + skyAngles(link.arrivalSky);
    row.insertCell().textContent = orbitOnly
      ? "仅 OCM"
      : navSettings.disabled.has(name)
        ? "已关闭"
        : last.decodedObjects?.has(name) && !hit
          ? "已解码 · 无独立伪距"
          : !link
            ? "到达时刻几何不可用"
            : !Number.isFinite(link.modelDopplerHz)
              ? "缺少速度"
              : !link.aboveHorizon
                ? "地平线下"
                : !link.front
                  ? "端口背面"
                  : hit
                    ? fmt(hit.pseudorange_m, 2) + " m"
                    : last.code5Mode && !last.capture?.observations
                      ? "无接收观测"
                      : last.code5Mode ? "本窗无配对报文" : "未检出";
    if (hit?.fitted_template_scale_bounds) {
      const bounds = document.createElement("small");
      bounds.textContent =
        "幅比 " +
        hit.fitted_template_scale_bounds.map((v) => v.toPrecision(6)).join("–");
      row.lastElementChild.append(document.createElement("br"), bounds);
    }
    const packet = hit ?? last.packets.find((p) => p.display_object === name);
    if (last.code5Mode && last.capture?.traces?.has(packet?.traceId)) {
      const cell = row.lastElementChild,
        button = document.createElement("button");
      button.type = "button";
      button.className = "range-link";
      button.textContent = hit
        ? fmt(hit.pseudorange_m, 2) + " m"
        : "已解码 · 无独立伪距";
      button.setAttribute(
        "aria-label",
        "查看 fleet " +
          packet.fleet_number +
          (hit ? " 的伪距与原始 IQ" : " 的原始 IQ"),
      );
      button.setAttribute(
        "aria-pressed",
        String(last.capture.selectedTrace === packet.traceId),
      );
      button.onclick = () => inspectArrival(last, packet.traceId, false);
      cell.replaceChildren(button);
    }
    if (
      hit?.iq_frequency_shift_hz_bounds &&
      Number.isFinite(link?.modelDopplerHz)
    ) {
      const frequency = document.createElement("small");
      frequency.textContent =
        "IQ 频移 " +
        hit.iq_frequency_shift_hz_bounds
          .map((v) => fmt(v / 1000, 2))
          .join(" 至 ") +
        " kHz";
      frequency.title =
        "量化误差界 · 模型频移 " +
        fmt(link.modelDopplerHz / 1000, 2) +
        " kHz · 斜距变化率 " +
        fmt(link.rangeRateMps, 2) +
        " m/s";
      row.lastElementChild.append(document.createElement("br"), frequency);
    }
    if (showBounds) row.insertCell().textContent = sensitivity(name) ?? "—";
  }
}
function inspectArrival(epoch, traceId, fromScene) {
  if (
    !epoch?.capture?.traces?.has(traceId) ||
    displayed !== epoch ||
    iqView.active
  )
    return;
  epoch.capture.selectedTrace = traceId;
  // Dismissing the waveform clears its flight overlay. A later file replay
  // still needs the user's last packet selection for this particular capture.
  epoch.capture.replayPacketKey = epoch.capture.traces.get(traceId).replayKey;
  motion(false);
  const inline = fromScene && !document.body.classList.contains("tools-open");
  if (inline) {
    const panel = el("arrival-inspector"),
      chooser = el("arrival-fleet");
    if (inspectedCapture !== epoch.capture) {
      chooser.replaceChildren(
        ...epoch.packets.map((p) => {
          const repeated = epoch.packets.some(
            (other) => other !== p && other.fleet_number === p.fleet_number,
          );
          const label =
            "fleet " +
            p.fleet_number +
            (repeated
              ? " · 样点 " + epoch.capture.traces.get(p.traceId).sample
              : "");
          return new Option(label, p.traceId);
        }),
      );
    }
    inspectedCapture = epoch.capture;
    chooser.value = traceId;
    panel.append(el("antenna-wave"));
    panel.hidden = false;
  } else if (fromScene) {
    el("antenna-wave").closest("details").open = true;
  }
  refreshPort = true;
  pending = true;
  navReadout(epoch);
  if (inline) {
    el("arrival-fleet").focus({ preventScroll: true });
    return;
  }
  el("range-table")
    .querySelector('[aria-pressed="true"]')
    ?.focus({ preventScroll: true });
  if (fromScene) el("antenna-wave").scrollIntoView({ block: "nearest" });
}
el("arrival-fleet").onchange = (e) =>
  inspectArrival(displayed, e.target.value, true);
el("inspect-last-window").onclick = () => {
  const record = displayed?.capture;
  if (record)
    inspectArrival(
      displayed,
      record.selectedTrace ?? record.firstTrace?.id,
      true,
    );
};
el("toggle-flight-globe").onclick = () => {
  setCamera(camera.mode === "orbital" ? "mission" : "orbital");
};
el("close-arrival").onclick = () => {
  if (inspectedCapture) delete inspectedCapture.selectedTrace;
  closeArrival();
  refreshPort = true;
  canvas.focus({ preventScroll: true });
};
function motion(value) {
  if (passiveMode) {
    playing = false;
    passive.setFollowing(value);
    pending = true;
    return;
  }
  playing = value;
  before = performance.now();
  const play = el("play");
  play.disabled = hybrid.active || !running;
  play.textContent = hybrid.active && playing
    ? "5 Hz 试验运行中"
    : playing
    ? "暂停"
    : hybrid.active && time >= hybrid.duration
      ? "5 Hz 试验结束"
      : time >= m.duration
      ? "重飞"
      : "播放";
}
function setCameraZoom(distance) {
  camera.zoom = Math.max(minCameraDistance, Math.min(maxCameraDistance, distance));
  const percent = Math.round(100 / camera.zoom) + "%";
  const reset = el("zoom-reset");
  reset.textContent = percent;
  reset.setAttribute("aria-label", "还原镜头缩放，当前 " + percent);
  el("zoom-in").disabled = camera.zoom === minCameraDistance;
  el("zoom-out").disabled = camera.zoom === maxCameraDistance;
  pending = true;
}
el("zoom-in").onclick = () => setCameraZoom(camera.zoom / 1.25);
el("zoom-out").onclick = () => setCameraZoom(camera.zoom * 1.25);
el("zoom-reset").onclick = () => setCameraZoom(1);

function setCamera(mode) {
  if (mode === "orbital") camera.pitch = 1.17;
  else if (camera.mode === "orbital") camera.pitch = 0.37;
  camera.mode = mode;
  setCameraZoom(1);
  if (mode === "mission") camera.pitch = 0.37;
  el("toggle-flight-globe").textContent = mode === "orbital" ? "返回跟飞" : "展开星座";
  for (const id of ["mission", "follow", "route", "fix", "orbital", "mount"])
    el(id).setAttribute("aria-pressed", String(mode === id));
  pending = true;
}
function configuredMission() {
  const p = { gravity: scenario.gravity };
  for (const k of Object.keys(scenario)) {
    const input = fields.namedItem(k);
    if (input) p[k] = input.disabled ? null : input.valueAsNumber;
  }
  const command = mission(p);
  return el("use-dynamics").checked
    ? dynamicMission(
        command,
        Object.fromEntries(
          Array.from(el("airframe-fields").querySelectorAll("input"), (e) => [
            e.name,
            e.valueAsNumber,
          ]),
        ),
      )
    : command;
}
const femForm = el("fem-settings");
let appliedFlightInputs = null;
function applyJoint() {
  endHybrid(true, false);
  const wasPassive = passiveMode;
  stopPassiveFlight();
  const boundDeg =
    fields.attitudeBoundDeg.value === "" || fields.attitudeBoundDeg.disabled
      ? null
      : fields.attitudeBoundDeg.valueAsNumber;
  // All other enabled controls can change the commanded flight, sensor or
  // feedback. The emitter checkboxes outside the form start their own run.
  const flightInputs = JSON.stringify([
    code5Flight,
    ...Array.from(form.querySelectorAll("input:not(:disabled)"))
      .filter((input) => input !== fields.attitudeBoundDeg)
      .map((input) => [
        input.name || input.id,
        input.type === "checkbox"
          ? input.checked
          : input.type === "number"
            ? input.valueAsNumber
            : input.value,
      ]),
  ]);
  if (
    !wasPassive &&
    navigation.length &&
    flightInputs === appliedFlightInputs &&
    boundDeg !== navSettings.attitudeBoundDeg
  ) {
    const frame = measuredAnchorFrame();
    const bounds = navigation.map((e) =>
      flightPoseEnvelope(e, frame, activeModel, boundDeg, navSettings.disabled),
    );
    for (const [i, e] of navigation.entries()) {
      e.poseReception = bounds[i];
      delete e.constellation;
    }
    // Pending windows use this same run's settings when they complete.
    navSettings.attitudeBoundDeg = boundDeg;
    displayed = undefined;
    el("error").textContent = "";
    pending = true;
    return;
  }
  const next = configuredMission(),
    model = el("use-fem").checked ? configuredAntenna() : null;
  const settings = {
    ...navSettings,
    bias: fields.clockBias.valueAsNumber,
    sigma: fields.rangeSigma.valueAsNumber,
    reportDelaySigma: fields.reportDelaySigma.checked,
    seed: fields.seed.valueAsNumber,
    attitudeBoundDeg: boundDeg,
  };
  calculateNavigation(next, model, settings);
  scene.route(next, camera.dynamicTracking);
  scene.portPattern(model);
  m = next;
  activeModel = model;
  navSettings = settings;
  appliedFlightInputs = flightInputs;
  time = Math.min(time, next.duration);
  el("time").max = m.duration;
  el("sigma-key").hidden = m.horizontalSigma == null;
  el("mount").disabled = !model;
  if (!model && camera.mode === "mount") setCamera("orbital");
  el("error").textContent = "";
  motion(false);
  pending = true;
}
el("use-fem").onchange = () => {
  femForm.disabled = !el("use-fem").checked;
};
function configuredAntenna() {
  const p = Object.fromEntries(
    Array.from(femForm.querySelectorAll("input"), (e) => [
      e.name,
      e.valueAsNumber,
    ]),
  );
  const budget = el("use-budget").checked
    ? Object.fromEntries(
        Array.from(el("budget-fields").querySelectorAll("input"), (e) => [
          e.name,
          e.valueAsNumber,
        ]),
      )
    : null;
  const {
    frequencyGHz,
    spanM,
    mountHeightM,
    tipMassKg,
    dampingRatio,
    rigidityNm2,
    widthM,
    heightM,
    thresholdDb,
  } = p;
  if (code5Flight) checkCode5Center(frequencyGHz * 1e9);
  return mountedModel({
    frequencyHz: frequencyGHz * 1e9,
    spanM,
    mountHeightM,
    tipMassKg,
    dampingRatio,
    rigidityNm2,
    widthM,
    heightM,
    thresholdDb: budget ? null : thresholdDb,
    budget,
    mountYawPitchRollDeg: [p.mountYaw, p.mountPitch, p.mountRoll],
  });
}
el("use-budget").onchange = () => {
  const enabled = el("use-budget").checked,
    fields = el("budget-fields");
  fields.hidden = !enabled;
  fields.disabled = !enabled;
  form.elements.thresholdDb.disabled = enabled;
};
el("mount").onclick = () => setCamera("mount");
form.onsubmit = (e) => {
  e.preventDefault();
  try {
    applyJoint();
    running = true;
  } catch (e) {
    el("error").textContent =
      "设置未应用。" + e.message + "。仍显示上次联合解算结果。";
  }
};
function dynamicsFields() {
  const enabled = el("use-dynamics").checked;
  el("airframe-panel").hidden = !enabled;
  el("airframe-fields").disabled = !enabled;
}
el("use-dynamics").onchange = dynamicsFields;
el("uncertainty").onchange = () => {
  for (const k of [...sigmaKeys, "attitudeBoundDeg"])
    fields.namedItem(k).disabled = !el("uncertainty").checked;
};
el("guidance-details").parentElement.addEventListener("toggle", () => {
  pending = true;
});
el("follow").onclick = () => setCamera("follow");
el("mission").onclick = () => setCamera("mission");
el("route").onclick = () => setCamera("route");
el("fix").onclick = () => setCamera("fix");
el("orbital").onclick = () => setCamera("orbital");
el("next-fix").onclick = () => {
  const next = navigation.find(
    (e) => e.availableAt !== null && e.availableAt > time,
  );
  if (next) {
    time = next.availableAt;
    pending = true;
    motion(false);
  }
};
el("play").onclick = () => {
  if (passiveMode) {
    const playback = passive.playback(performance.now());
    if (playback.following && playback.atEnd) {
      el("passive-flight-duration").value = String(playback.duration);
      passiveDurationChanged();
      startPassiveFlight(passive.recording);
    } else motion(!playback.following);
    return;
  }
  if (time >= m.duration) time = 0;
  pending = true;
  motion(!playing);
};
el("time").oninput = () => {
  const slider = el("time");
  if (passiveMode) {
    passive.setFollowing(false, true);
    time = slider.valueAsNumber;
    pending = true;
    return;
  }
  // A range control serializes fewer decimal digits than a JS double. Recover
  // an actual latch only when it serializes to exactly the selected value.
  const formatted = slider.cloneNode(false);
  const epoch = navigation.find((e) => {
    if (e.availableAt === null || e.availableAt > m.duration) return false;
    formatted.value = String(e.availableAt);
    return formatted.value === slider.value;
  });
  time = epoch?.availableAt ?? slider.valueAsNumber;
  pending = true;
  motion(false);
};
el("rate").onchange = () => {
  before = performance.now();
};
let drag = null,
  downAt = null,
  orbitHit = null;
canvas.onpointerdown = (e) => {
  orbitHit = null;
  canvas.setPointerCapture(e.pointerId);
  drag = [e.clientX, e.clientY];
  downAt = drag;
};
canvas.onpointermove = (e) => {
  if (!drag) return;
  camera.yaw -= (e.clientX - drag[0]) * 0.007;
  camera.pitch = Math.min(
    1.46,
    Math.max(
      iqView.active || camera.mode === "orbital" || !running ? -1.46 : 0.04,
      camera.pitch + (e.clientY - drag[1]) * 0.007,
    ),
  );
  drag = [e.clientX, e.clientY];
  pending = true;
};
canvas.onpointerup = (e) => {
  if (
    downAt &&
    Math.hypot(e.clientX - downAt[0], e.clientY - downAt[1]) < 4
  ) {
    const rect = canvas.getBoundingClientRect(),
      x = e.clientX - rect.left,
      y = e.clientY - rect.top;
    const inset = el("local-inset").getBoundingClientRect();
    if (
      el("local-inset").hidden ||
      e.clientX < inset.left ||
      e.clientX > inset.right ||
      e.clientY < inset.top ||
      e.clientY > inset.bottom
    ) {
      if (!iqView.active && scene.aircraftAt(x, y)) {
        deck.open("attitude");
      } else {
        if (camera.geoid) picked = geodetic(scene.globePoint(x, y));
        orbitHit = !iqView.active && (!running || camera.mode === "orbital") && scene.satelliteAt(x, y);
      }
      pending = true;
    }
  }
  drag = downAt = null;
};
canvas.onclick = () => {
  if (!orbitHit) return;
  const sat = orbitHit;
  orbitHit = null;
  inspectSatellite(sat);
};
function inspectSatellite(sat) {
  const dialog = el("orbit-inspector");
  const epoch = running && !iqView.active ? displayed : null;
  if (epoch && sat.layer !== epoch.constellation) return;
  const evidence = orbitPacketEvidence(sat, epoch);
  el("orbit-heading").textContent = sat.name;
  const details = [["轨道快照 UTC", sat.utc]];
  if (Number.isFinite(sat.orbitTime))
    details.unshift(["点选的传播星位", "飞行 " + fmt(sat.orbitTime, 1) + " s · HPOP 6×6 · 画面模型"]);
  const sight = sat.sight;
  if (sight.look) {
    details.push(["模拟天线处的 OCM 来向", skyAngles(sight.look)],
      ["同刻几何斜距", fmt(sight.look.range_m / 1000, 3) + " km"]);
    const port = [];
    if (sight.off_boresight_rad !== null)
      port.push("偏离口面法线 " + fmt(sight.off_boresight_rad * 180 / Math.PI, 3) + "°");
    if (sight.relative_power !== null)
      port.push(sight.relative_power === 0 ? "模型端口功率为零" :
        "相对轴向功率 " + fmt(10 * Math.log10(sight.relative_power), 2) + " dB");
    if (sight.look.elevation_rad <= 0) port.push("当地地平线处或以下");
    else if (sight.passes_threshold !== null) port.push(sight.passes_threshold ? "通过相对门限" : "低于相对门限或在口面背侧");
    if (sight.reason) port.push(sight.reason);
    details.push(["名义姿态", port.join(" · ")]);
  } else details.push(["天线处的 OCM 来向", sight.reason]);
  if (sat.arrival) {
    const a = sat.arrival;
    const description = [];
    if (a.transit_s !== null) description.push("真空传播 " + fmt(a.transit_s * 1000, 4) + " ms");
    if (a.look) description.push(skyAngles(a.look));
    if (a.relative_power !== null)
      description.push(a.relative_power === 0 ? "端口相对功率为零"
        : "端口相对轴向功率 " + fmt(10 * Math.log10(a.relative_power), 2) + " dB");
    if (a.passes !== null) description.push(a.passes ? "通过相对门限" : "未通过相对门限");
    if (a.pose_threshold_state)
      description.push({passes: "误差范围内均通过", excluded: "误差范围内均排除", unresolved: "误差范围内待定"}[a.pose_threshold_state]);
    if (a.reason) description.push(a.reason);
    details.push(["假设在此历元发射，抵达运动天线时", description.join(" · ")]);
    const rigid = a.rigid_support;
    if (rigid) {
      const comparison = [];
      if (Number.isFinite(rigid.transit_s)) comparison.push("刚性光行时 " + fmt(rigid.transit_s * 1000, 6) + " ms");
      if (Number.isFinite(a.path_change_m)) comparison.push("挠曲引起的光程差 " + fmt(a.path_change_m * 1000, 3) + " mm");
      if (Number.isFinite(rigid.relative_power) && Number.isFinite(a.relative_power))
        comparison.push("刚性 / 挠曲相对功率 " + fmt(rigid.relative_power, 6) + " / " + fmt(a.relative_power, 6));
      if (a.threshold_change === "gained") comparison.push("挠曲后进入门限");
      if (a.threshold_change === "lost") comparison.push("挠曲后移出门限");
      if (a.threshold_change === "unchanged") comparison.push(a.passes ? "两者均通过" : "两者均未通过");
      if (a.threshold_change === null) comparison.push(a.support_comparison_reason);
      details.push(["同一机体的刚性支架对照", comparison.join(" · ")]);
    } else if (a.support_comparison_reason) details.push(["刚性支架对照", a.support_comparison_reason]);
  }
  if (sat.poseThresholdState) {
    const states = {
      passes: "全范围通过",
      excluded: "全范围排除",
      unresolved: "范围内待定",
    };
    details.push([
      "位置与姿态范围内的天线相对门限",
      states[sat.poseThresholdState],
    ]);
  }
  if (epoch) {
    if (evidence.firstPeak?.sources.length >= 4) {
      const peak = evidence.firstPeak;
      details.push([
        "量化前的端口叠加",
        peak.sources.length +
          " 路首个重叠峰 · 文件样点 [" +
          peak.start_sample +
          ", " +
          peak.end_sample_exclusive +
          ")",
      ]);
    }
    if (evidence.reason) details.push(["本窗模拟接收", evidence.reason]);
    if (evidence.parityRejection) {
      const r = evidence.parityRejection;
      details.push(["与模拟排程同样点的匿名同步峰", "tick " + r.tick +
        " · H1 帧头 CRC 通过 · Code 5 校验失败 " + r.words_failed + "/" +
        r.words_checked + " 个码字 · 解码身份未知"]);
    }
    for (const { packet, range, used, sourceRecording } of evidence.packets) {
      const trace = epoch.capture.traces?.get(packet.traceId);
      const label =
        "fleet " +
        packet.fleet_number +
        " · PSS 接收 tick " +
        packet.pss_receive_tick;
      details.push(["同窗 IQ 解码", label]);
      if (sourceRecording) {
        details.push(["播发报文来自本地录波", sourceRecording.utc + " · 原文件通道 " +
          sourceRecording.channel_index + " · 原文件复样点 " + sourceRecording.storage_index],
          ["原报文 SHA-256", sourceRecording.allocation_sha256],
          ["原报文匹配的 OCM", sourceRecording.message_id + " · " + sourceRecording.ocm_sha256],
          ["原录波 SHA-512", sourceRecording.dataset_sha512],
          ["原元数据 SHA-256", sourceRecording.metadata_sha256]);
      }
      if (packet.interference_cancellation) {
        const recovery = packet.interference_cancellation;
        details.push(["干扰抵消", "首次校验失败 " + recovery.initial_failed_words + "/" +
          recovery.checked_words + " 个码字 · 抵消后全部通过"],
          ["用于抵消的已校验报文 SHA-256", recovery.source_allocation_sha256.join(" / ")]);
      }
      details.push([
        "独立伪距",
        range ? loggedRangeSummary(range) : "本窗没有配对的独立伪距",
      ]);
      if (range)
        details.push([
          "联合定位",
          used
            ? "该窗唯一三维解采用了这条伪距"
            : "该窗没有采用这条伪距的唯一三维解",
        ]);
      details.push(["Code 5 分配 SHA-256", packet.code5_allocation_sha256]);
      if (!trace?.replayKey) continue;
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = "查看这次接收的 IQ";
      button.setAttribute("aria-label", "查看 " + label + " 的 IQ");
      button.onclick = () => {
        const current = navigation.find((e) => e.utc === epoch.utc);
        const fresh = orbitPacketEvidence(sat, current).packets.find(
          (e) => e.packet.traceId === packet.traceId,
        );
        if (
          !fresh ||
          current.capture.traces?.get(packet.traceId)?.replayKey !==
            trace.replayKey ||
          !Number.isFinite(current.availableAt)
        ) {
          button.textContent = "接收窗已更换，请重新选择星点";
          button.disabled = true;
          return;
        }
        dialog.hidePopover();
        time = current.availableAt;
        motion(false);
        navReadout(current);
        inspectArrival(current, packet.traceId, true);
      };
      details.push(["原始波形", button]);
    }
  }
  details.push(
    ["ITRF2000 · X / Y / Z（m）", sat.position.join(" / ")],
    [sat.archiveComparison?.source ? "本窗采用的 SpaceX OCM 消息" : "SpaceX OCM 消息", sat.source.message_id],
    ["发布 UTC", sat.source.creation_utc],
    ["覆盖 UTC", sat.source.start_utc + " 至 " + sat.source.stop_utc],
    ["原文 SHA-256", sat.source.sha256],
  );
  const revision = sat.archiveComparison;
  if (revision) {
    if (revision.source)
      details.push(
        ["整批下载的 OCM 消息", revision.source.message_id],
        ["归档版本发布 UTC", revision.source.creation_utc],
        ["归档版本覆盖 UTC", revision.source.start_utc + " 至 " + revision.source.stop_utc],
        ["归档原文 SHA-256", revision.source.sha256],
      );
    details.push(["两版同刻预报星位的三维距离", revision.status === "available"
      ? fmt(revision.separation_m, 3) + " m · ITRF2000" : revision.reason]);
  }
  dialog.querySelector("dl").replaceChildren(
    ...details.flatMap(([k, v]) => {
      const dt = document.createElement("dt"),
        dd = document.createElement("dd");
      dt.textContent = k;
      dd.append(v);
      return [dt, dd];
    }),
  );
  dialog.hidden = false;
  deck.open("satellite");
  camera.catalogueStar = sat;
  pending = true;
}
function clearOrbitSelection() {
  el("orbit-inspector").hidden = true;
  camera.catalogueStar = null;
  pending = true;
}
el("clear-orbit-inspector").onclick = clearOrbitSelection;
deck.atClose("satellite", clearOrbitSelection);
canvas.onpointercancel = () => {
  drag = downAt = null;
};
canvas.addEventListener(
  "wheel",
  (e) => {
    if (!e.deltaY) return;
    e.preventDefault();
    const unit = e.deltaMode === 1 ? 18 : e.deltaMode === 2 ? canvas.clientHeight : 1;
    setCameraZoom(camera.zoom * Math.exp(e.deltaY * unit * 0.0015));
  },
  { passive: false },
);
canvas.onkeydown = (e) => {
  if (
    !["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "+", "=", "-"].includes(
      e.key,
    )
  )
    return;
  e.preventDefault();
  if (e.key === "ArrowLeft" || e.key === "ArrowRight")
    camera.yaw += e.key === "ArrowLeft" ? 0.12 : -0.12;
  if (e.key === "ArrowUp" || e.key === "ArrowDown")
    camera.pitch = Math.max(
      iqView.active || camera.mode === "orbital" || !running ? -1.46 : 0.04,
      Math.min(1.46, camera.pitch + (e.key === "ArrowUp" ? 0.1 : -0.1)),
    );
  if (["+", "=", "-"].includes(e.key))
    setCameraZoom(camera.zoom * (e.key === "-" ? 1.25 : 0.8));
  pending = true;
};
const resizeHandle = el("scene-resize");
const workspace = canvas.closest(".workspace");
const sceneHeightLimits = () => [Math.min(220, Math.round(window.innerHeight / 2)),
  Math.max(220, window.innerHeight - 100)];
function setSceneHeight(height) {
  const [min, max] = sceneHeightLimits();
  const resized = height !== null;
  workspace.style.gridTemplateRows = resized
    ? Math.round(Math.max(min, Math.min(max, height))) + "px"
    : "";
  workspace.classList.toggle("scene-resized", resized);
}
let heightDrag;
resizeHandle.onpointerdown = e => {
  if (e.button !== 0 || heightDrag) return;
  heightDrag = { id: e.pointerId, y: e.clientY, height: canvas.clientHeight };
  resizeHandle.setPointerCapture(e.pointerId);
};
resizeHandle.onpointermove = e => {
  if (e.pointerId === heightDrag?.id)
    setSceneHeight(heightDrag.height + e.clientY - heightDrag.y);
};
resizeHandle.onlostpointercapture = () => { heightDrag = null; };
resizeHandle.ondblclick = () => setSceneHeight(null);
resizeHandle.onkeydown = e => {
  if (e.key === "Home") setSceneHeight(null);
  else if (e.key === "ArrowUp" || e.key === "ArrowDown")
    setSceneHeight(canvas.clientHeight + (e.key === "ArrowDown" ? 32 : -32));
  else return;
  e.preventDefault();
};
new ResizeObserver(() => {
  const [min, max] = sceneHeightLimits();
  const height = canvas.clientHeight;
  resizeHandle.setAttribute("aria-valuemin", String(Math.min(min, height)));
  resizeHandle.setAttribute("aria-valuemax", String(Math.max(max, height)));
  resizeHandle.setAttribute("aria-valuenow", String(height));
  resizeHandle.setAttribute("aria-valuetext", height + " 像素");
  pending = true;
}).observe(canvas);
window.addEventListener("resize", () => {
  if (workspace.classList.contains("scene-resized")) setSceneHeight(canvas.clientHeight);
});
document.addEventListener("visibilitychange", () => {
  before = performance.now();
});
let labelCache = "";
let inspectedRangeResponse = null;
el("range-inspector").addEventListener("toggle", () => {
  if (!el("range-inspector").matches(":popover-open"))
    inspectedRangeResponse = null;
  pending = true;
});
function showRangeEvidence({
  observation: row,
  event,
  response,
  diagnostic,
  antennaRoutingSource,
}) {
  inspectedRangeResponse = response ?? null;
  pending = true;
  const panel = el("range-inspector");
  el("range-heading").textContent =
    "fleet " +
    row.fleet_number +
    (diagnostic ? " · 诊断日志伪距" : " · 接收机日志伪距");
  const fields = [
    ["校正伪距与 1σ", loggedRangeSummary(row)],
    ...(event?.corrected_range_at_latch?.offset_from_first_ranged_peak_ticks !=
    null
      ? [
          [
            "距首个已配对测距峰",
            event.corrected_range_at_latch.offset_from_first_ranged_peak_ticks +
              " 个接收机 tick",
          ],
        ]
      : []),
    ...(response
      ? [["本星伪距增大 1σ 的线性化位置变化", rangeResponseSummary(response)]]
      : []),
    ["锁存 UTC", row.utc],
    ["通道与锁存 tick", row.channel_id + " · " + row.latch_tick],
    [
      "伪距通道的锁存端口",
      row.antenna_port_id ??
        (row.antenna_input_reason
          ? "未核实 · 端口标识或接线来源缺失"
          : "未提供该通道的锁存接线记录"),
    ],
    ...(antennaRoutingSource ? [["接线依据", antennaRoutingSource]] : []),
    ...(row.phase_centre_id ? [["伪距归算相位中心", row.phase_centre_id]] : []),
    ["发射时标依据", row.timing_reference_source],
    ["伪距校正依据", row.correction_source],
    ["1σ 依据", row.uncertainty_source],
    [
      "原始 IQ 同步峰",
      event
        ? "ADC " +
          (event.adc_channel_index + 1) +
          " · 接收 tick " +
          event.receiver_tick
        : "当前输入中没有配对的原始样点",
    ],
  ];
  panel.querySelector("dl").replaceChildren(
    ...fields.flatMap(([key, value]) => {
      const dt = document.createElement("dt"),
        dd = document.createElement("dd");
      dt.textContent = key;
      dd.textContent = value ?? "不可用";
      return [dt, dd];
    }),
  );
  const raw = el("range-raw");
  raw.hidden = !event;
  raw.onclick = event ? () => iqView.showRaw(event.record_index) : null;
}
function placeLabels(labels) {
  const layer = el("sat-labels"),
    width = layer.clientWidth,
    height = layer.clientHeight;
  const used = [];
  const inspector = el("arrival-inspector");
  const sceneBounds = layer.getBoundingClientRect();
  for (const element of [
    inspector,
    el("inset-caption"),
    el("deck-tools"),
    ...deck.visible,
  ]) {
    const rect = element.getBoundingClientRect();
    if (!rect.width || !rect.height) continue;
    used.push({
      x: rect.left - sceneBounds.left,
      y: rect.top - sceneBounds.top,
      w: rect.width,
      h: rect.height,
    });
  }
  const cache = JSON.stringify([width, height, used, labels]);
  if (cache === labelCache) return;
  labelCache = cache;
  layer.replaceChildren();
  const panelEdge =
    !inspector.hidden && used.length ? [used[0].x + used[0].w + 4] : [];
  for (const { name, x, y, packet, rangeEvidence } of labels) {
    if (x < 0 || y < 0 || x > width || y > height) continue;
    const tag = document.createElement(
        packet || rangeEvidence ? "button" : "span",
      ),
      leader = document.createElement("i");
    leader.setAttribute("aria-hidden", "true");
    if (packet) {
      tag.type = "button";
      tag.title = "查看 fleet " + packet.fleet + " 的同步峰与原始 IQ";
      tag.setAttribute("aria-label", tag.title);
      if (packet.replayKey || Number.isInteger(packet.recordIndex))
        tag.setAttribute("aria-pressed", String(packet.selected));
      tag.onclick = () => {
        if (Number.isInteger(packet.recordIndex)) {
          if (iqView.active) iqView.showRaw(packet.recordIndex, packet.generation);
        } else if (packet.replayKey) {
          if (iqView.active) iqView.showPacket(packet.replayKey);
        } else if (
          displayed?.capture?.dataset_sha512 === packet.dataset &&
          displayed.capture.metadata_sha256 === packet.metadata
        )
          inspectArrival(displayed, packet.traceId, true);
      };
    } else if (rangeEvidence) {
      tag.type = "button";
      tag.title =
        "查看 fleet " +
        rangeEvidence.observation.fleet_number +
        " 的日志伪距依据";
      tag.setAttribute("aria-label", tag.title);
      tag.setAttribute("popovertarget", "range-inspector");
      tag.setAttribute("popovertargetaction", "show");
      tag.onclick = () => showRangeEvidence(rangeEvidence);
    } else tag.setAttribute("aria-hidden", "true");
    tag.textContent = name;
    layer.append(leader, tag);
    const w = tag.offsetWidth,
      h = tag.offsetHeight;
    let box;
    for (let step = 0; step <= labels.length && !box; step++) {
      for (const dy of step ? [step, -step] : [0])
        for (const left of [x + 12, x - 12 - w, ...panelEdge]) {
          const px = Math.min(Math.max(2, left), width - w - 2),
            py = Math.min(Math.max(2, y - h + dy * (h + 3)), height - h - 2);
          if (
            !used.some(
              (b) =>
                px < b.x + b.w + 3 &&
                px + w + 3 > b.x &&
                py < b.y + b.h + 3 &&
                py + h + 3 > b.y,
            )
          ) {
            box = { x: px, y: py, w, h };
            break;
          }
        }
    }
    if (!box) {
      tag.remove();
      leader.remove();
      continue;
    }
    used.push(box);
    tag.style.transform =
      "translate(" + Math.round(box.x) + "px," + Math.round(box.y) + "px)";
    const dx = Math.max(box.x, Math.min(x, box.x + w)) - x,
      dy = Math.max(box.y, Math.min(y, box.y + h)) - y;
    leader.style.width = Math.hypot(dx, dy) + "px";
    leader.style.transform =
      "translate(" +
      Math.round(x) +
      "px," +
      Math.round(y) +
      "px) rotate(" +
      Math.atan2(dy, dx) +
      "rad)";
  }
}
for (const id of [
  "replay-gate",
  "save-gate-iq",
  "save-gate-meta",
  "replay-port",
  "save-port-iq",
  "save-port-meta",
]) {
  el(id).onclick = async () => {
    const epoch = displayed;
    const port = id.includes("-port");
    if (
      epoch?.code5Mode
        ? !epoch.capture?.iq
        : port
          ? !epoch?.iq?.antenna_port.bytes
          : !epoch?.iq?.lanes.length
    )
      return;
    motion(false);
    try {
      const files = epoch.code5Mode
        ? epoch.capture
        : port
          ? await livePort.filesFor(epoch)
          : await encodeGate(epoch.iq, dataset);
      if (id.startsWith("replay-")) {
        if (displayed !== epoch || iqView.active) return;
        iqView.load(
          [files.meta, files.iq],
          epoch.code5Mode
            ? undefined
            : (count, fleets) => {
                epoch.decodedPort = { count, fleets };
                delete epoch.portDecodeError;
                refreshPort = true;
                pending = true;
              },
          epoch.capture?.reception_policy === "fixed_single_adc_dwells",
          epoch.code5Mode ? files.replayPacketKey : undefined,
        );
        return;
      }
      const file = id.endsWith("-iq") ? files.iq : files.meta;
      const a = document.createElement("a"),
        url = URL.createObjectURL(file);
      a.href = url;
      a.download = file.name;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (e) {
      if (e.name !== "AbortError") el("error").textContent = e.message;
    }
  };
}
function focusRecord(record) {
  const ecef =
    record?.actor ??
    record?.arrivalMarkers?.[0]?.ecef ??
    record?.beamCenters?.[0]?.ecef ??
    (record?.ocm_match && record.satellite_position_ecef_m) ??
    record?.positions?.[0]?.ecef ??
    record?.ground_vector_ecef_m ??
    record?.satellite_position_ecef_m;
  if (ecef && heightFrame) {
    // Oblique camera angle separates the decoded satellite and surface point
    // in projection. Only the camera moves; both points retain their ECEF.
    const length = Math.hypot(...ecef),
      radial = ecef.map((v) => v / length);
    const lon = Math.atan2(ecef[1], ecef[0]);
    const east = [-Math.sin(lon), Math.cos(lon), 0];
    const direction = heightFrame.vectorToENU(
      radial.map((v, i) => v + 0.65 * east[i]),
    );
    camera.pitch = Math.max(
      -1.56,
      Math.min(
        1.56,
        Math.atan2(direction[2], Math.hypot(...direction.slice(0, 2))),
      ),
    );
    camera.yaw = Math.atan2(direction[1], direction[0]);
    camera.recordFocus = { yaw: camera.yaw, pitch: camera.pitch };
  }
  pending = true;
}
let previousCamera;
function showEvidenceWave(frame) {
  const panel = el("replay-wave");
  panel.hidden = !frame;
  if (!frame) return;
  panel.querySelector("figcaption").textContent =
    frame.storage_sample_start != null
      ? "同一文件样点 · 各 ADC 原始 IQ"
      : frame.reference_sha256
        ? "单天线端口 · 模拟同频 IQ"
        : "虚拟接收门 · 原始 IQ";
  drawFrameWave(frame, panel);
}
const iqView = receiverView({
  changeMode(open) {
    if (open && passiveMode) applyJoint();
    el("range-inspector").hidePopover();
    closeArrival();
    livePort.stop();
    displayed = undefined;
    el("flight-tools").hidden = open;
    if (open) {
      el("signal-diagnostics").open = true;
      deck.open("signal");
      el("flight-trail-key").hidden = true;
      previousCamera = { ...camera };
      evidenceHeightChoice = null;
      camera.heightInset = true;
      el("inspect-height").setAttribute("aria-pressed", "true");
      motion(false);
      setCamera("orbital");
      document.querySelector("aside").inert = false;
      el("phase").textContent = "接收机 IQ";
      el("coord-frame").textContent = "解码 ECEF · WGS84 地球";
      el("airspace").setAttribute(
        "aria-label",
        "三维地球与选中 IQ 记录中的卫星及地面向量",
      );
    } else {
      setCamera(previousCamera.mode);
      Object.assign(camera, previousCamera, { geoid: el("use-geoid").checked });
      el("inspect-height").setAttribute(
        "aria-pressed",
        String(!!camera.heightInset),
      );
      document.querySelector("aside").inert = !running;
      el("airspace").setAttribute(
        "aria-label",
        "可旋转的三维无人机、已飞轨迹与位置不确定度",
      );
      if (!running) {
        el("inspect-height").hidden = true;
        el("local-inset").hidden = true;
        el("phase").textContent = dataset ? "OCM 原文历元" : "轨道不可用";
        el("coord-frame").textContent = "ITRF2000 · WGS84 地球";
      }
    }
    picked = null;
    el("geoid-picked").textContent = "点击地球查询当地起伏";
    pending = true;
  },
  changeWave: showEvidenceWave,
  changeRecord(record) {
    refreshWaterfall?.();
    el("range-inspector").hidePopover();
    if (iqView.active) {
      camera.heightInset =
        evidenceHeightChoice ??
        (record?.separationMetres == null && !record?.pssTelemetry);
      el("inspect-height").setAttribute(
        "aria-pressed",
        String(camera.heightInset),
      );
    }
    showEvidenceWave(record?.iq);
    focusRecord(record);
  },
});
refreshWaterfall = bindWaterfall(() => {
  if (iqView.active) return iqView.waterfallSource;
  if (location.hash === "#subcarriers") return null;
  if (
    !running &&
    !["flight", "simulation", "receiver", "joint"].includes(entry.get("view"))
  )
    return null;
  if (running && !code5Flight)
    return { reason: "当前飞行模式没有已校验的单天线 Code 5 采样窗" };
  const capture = displayed?.capture;
  if (!capture?.iq || !capture.waterfallDataset)
    return { reason: "等待本飞行历元的单天线 IQ 完成校验" };
  const trace = capture.traces?.get(capture.selectedTrace);
  const windowIndex = trace
    ? capture.waterfallDataset.windows.findIndex(
        (w) =>
          BigInt(trace.sample) >= BigInt(w.sample_start) &&
          BigInt(trace.sample) <
            BigInt(w.sample_start) + BigInt(w.sample_count),
      )
    : 0;
  if (windowIndex < 0) return { reason: "当前同步峰无法与本窗 IQ 配对" };
  return {
    file: capture.iq,
    dataset: capture.waterfallDataset,
    windowIndex,
    lane: 0,
    overlap: capture.simulationCheck?.port_overlap,
  };
});
function updateUsbSky(state, orbit) {
  if (!usbNav.starlinkRequested) return;
  const epoch = navigation.find(e => e.t === time);
  const archive = (!running ? dataset?.epochs[0] : epoch && dataset?.epochs.find(e => e.utc === epoch.utc))
    ?.positions_ecef_m;
  usbNav.updateStarlink(time, orbit?.layer, heightFrame, running ? state.position : [0, 0, 0], archive, running);
}

function usbMountModel() {
  if (!activeModel && !hardwareModel) {
    hardwareModel = mountedModel(code5PortSettings.antenna);
    scene.portPattern(hardwareModel);
  }
  return activeModel ?? hardwareModel;
}

function paintUsbAircraft(state, historical = null) {
  const measured = hybrid.active && hybrid.measured;
  const position = hybrid.active
    ? measured ? hybrid.livePosition ?? hybrid.position(state) : hybrid.position(state)
    : state.position;
  let pose = historical ? historical.pose
    : usbNav.livePose(tangentFrame, usbMountModel(), position, measured ? hybrid.liveVelocity : null);
  if (hybrid.stationary && pose?.mount) {
    const centre = pose.mount.position;
    const relative = point => point.map((value, i) => value - centre[i]);
    pose = { ...pose, position: relative(pose.position), phase: "已着陆",
      mount: { ...pose.mount, position: relative(centre), points: pose.mount.points.map(relative) } };
  }
  const source = measured ? "实测 GPS／北斗位置 · 实测姿态"
    : hybrid.stationary ? "静止定点 · 5 Hz 模块卫星 · IMU 实测姿态"
    : hybrid.active ? "5 Hz 模块卫星 · IMU 实测姿态"
    : usbNav.usingGnss ? "GPS／北斗位置 · 实测姿态" : "仿真位置 · 实测姿态";
  const followContext = hybrid.active ? beforeHybrid : el("usb-live").value;
  if (lastUsbFollowFrame?.context !== followContext) lastUsbFollowFrame = null;
  if (pose && !historical) lastUsbFollowFrame = { context: followContext, pose };
  const displayPose = pose ?? (historical ? null : lastUsbFollowFrame?.pose);
  const holdingPose = !pose && Boolean(displayPose);
  // Name the exact missing live-pose input so a hidden aircraft is actionable
  // instead of a single opaque "等待有效的 USB 数据".
  const missingPoseReason = () => {
    if (!el("deck-use-imu").checked) return "未启用 IMU 姿态（设备窗口勾选）";
    switch (usbNav.poseState?.()) {
      case "no_service": return "IMU 服务未连接（检查 8772／8773 桥）";
      case "no_sample": return "等待有效的机体四元数";
      case "unaligned": return "请点「对准」建立姿态参考";
      case "stale": return "IMU 姿态陈旧 >150 ms";
      default: return "等待有效的 USB 数据";
    }
  };
  document.body.classList.add("usb-preview");
  el("phase").textContent = historical ? "回看模块联调 · 第 " + (historical.step + 1) + " 窗"
    : pose ? source : holdingPose ? "保留上次机身画面 · " + missingPoseReason() : missingPoseReason();
  el("usb-hybrid-flight-reference").hidden = !(hybrid.active && hybrid.measured);
  el("coord-frame").textContent = measured ? "以实测 GNSS 位置为原点的 ENU · 实测航线"
    : hybrid.active ? "以实测 GNSS 位置为原点的 ENU"
    : usbNav.usingGnss ? "实测定位点附近的局部 ENU" : "仿真 ENU · USB 相对姿态";
  el("clock").textContent = hybrid.active ? fmt(historical ? historical.step / 5 : time, 1) + " / " + hybrid.duration + " s" : "USB 实时";
  const receiveMode = el("flight-receive-mode");
  receiveMode.hidden = false;
  receiveMode.textContent = hybrid.active ? historical
    ? historical.status + " · 回看 " + (historical.step / 5).toFixed(3) + " s"
    : "5 Hz 混合信号 · 实时"
    : "USB 实测输入";
  el("alt-label").textContent = (measured || usbNav.usingGnss) ? "WGS84 椭球高" : "相对高度";
  el("yaw-label").textContent = "基准相对航向";
  el("alt").textContent = (measured || usbNav.usingGnss) ? el("usb-height").textContent : fmt(position[2], 1) + " m";
  el("vel").textContent = measured
    ? hybrid.liveVelocity ? fmt(Math.hypot(...hybrid.liveVelocity.slice(0, 2)), 1) + " m/s" : "—"
    : hybrid.stationary ? "0.0 m/s"
    : hybrid.active ? fmt(Math.hypot(...state.velocity.slice(0, 2)), 1) + " m/s" : "—";
  for (const k of ["roll", "pitch", "yaw"])
    el(k).textContent = pose ? fmt(pose[k], 1) + "°" : "—";
  updateAttitudePreview(pose, pose ? historical ? "该历元的 USB 姿态" : "USB 实测姿态" : "该时刻缺少有效 USB 姿态",
    hybrid.active ? historical ? historical.step / 5 : time : null);
  const archiveUtc = dataset?.epochs[0]?.utc;
  if (!previewSky && constellation && heightFrame && archiveUtc)
    previewSky = constellation.at(archiveUtc, heightFrame, null);
  const archive = {
    constellation: previewSky,
    satellites: previewSky?.count ? null : previewSatellites,
  };
  const showGlobe = Boolean(heightFrame && (archive.constellation?.count || archive.satellites?.length));
  const orbital = camera.mode === "orbital";
  const globeButton = el("toggle-flight-globe");
  globeButton.hidden = !showGlobe && !orbital;
  globeButton.textContent = orbital ? "返回跟飞" : "展开归档星座";
  globeButton.title = "查看本地 OCM 归档的 Starlink 星座";
  const sceneElement = document.querySelector(".scene");
  sceneElement.classList.toggle("pursuit", !orbital);
  sceneElement.classList.toggle("orbital", orbital);
  if (orbitKey) orbitKey.textContent = "Starlink OCM 归档";
  // Overlay the measured GNSS ground track when requested, resolved into the
  // same local ENU frame the aircraft is drawn in.  The simulated flight trail
  // stays on screen beside it for comparison.  Selecting 「真实航线」 (usb-live
  // = gnss) always shows it, so the real route is visible without starting the
  // IQ trial.
  const measuredTrack = measuredFlightOn() || usbNav.usingGnss
    ? usbNav.measuredTrack(tangentFrame) : null;
  if (measuredTrack && displayPose?.position) measuredTrack.head = displayPose.position;
  const trackSummary = usbNav.measuredSummary();
  el("usb-measured-status").hidden = !measuredTrack;
  el("usb-measured-status").textContent = trackSummary.count
    ? "已累积 " + trackSummary.count + " 个定位点 · " + fmt(trackSummary.span_s, 1) + " s"
    : "等待 GPS／北斗定位点";
  const realRoute = usbNav.usingGnss || (hybrid.active && hybrid.measured);
  const realPositionDriving = measured && hybrid.livePosition || !hybrid.active && usbNav.usingGnss && pose;
  el("usb-measured-flight-status").hidden = !(measuredFlightOn() || realRoute);
  el("usb-measured-flight-status").textContent = realPositionDriving
    ? "实测飞行进行中 · 真实位置驱动 · 姿态来源 " + el("usb-attitude-source").selectedOptions[0].textContent
    : realRoute && !measuredFlightOn()
      ? "真实航线 · 飞行器按实测 GPS／北斗定位 · 航迹随定位点累积"
      : "已启用实测飞行 · 等待 GPS／北斗定位";
  // Missing sensor data affects the aircraft presentation, never the selected camera.
  placeLabels(!orbital
    ? scene.frame(m, { ...state, ...displayPose, sigma: [null, null, null], navPosition: null },
      { ...camera, mode: "mission", hardware: holdingPose ? "上次有效画面" : source,
        hideAircraft: !displayPose, hybrid: hybrid.active && !hybrid.stationary,
        globeArchive: showGlobe ? archive : null,
        gnssScene: historical ? historical.scene : hybrid.scene,
        measuredTrack, simState: state,
        dynamicTracking: false }, [], displayPose?.mount) ?? []
    : heightFrame ? scene.preview(camera, archive.satellites, [], null, [], archive.constellation) : []);
  flightPosition.hidden = true;
  for (const id of ["airframe-readout", "local-inset", "inspect-last-window", "inspect-height"])
    el(id).hidden = true;
}

function paint(now) {
  if (scene.software && playing && !iqView.active && now - before < 1000 / 20) {
    requestAnimationFrame(paint);
    return;
  }
  if (usbNav.live && !passiveMode) {
    if (hybrid.active && playing) {
      time = Math.min(hybrid.duration, Math.max(0, now - hybridStarted) / 1000);
      pending = true;
    }
    if (pending) {
      const state = sample(m, time);
      const orbit = usbNav.starlinkRequested && code5Flight && heightFrame
        ? orbitalDisplay(dataset.epochs, time, heightFrame, true) : null;
      updateUsbSky(state, orbit);
      if (hybrid.active) {
        usbNav.updateHybridSky(hybrid.sky);
        el("time").value = hybridReview ? hybridReview.step / 5 : time;
      }
      paintUsbAircraft(hybridReview ? sample(m, hybridReview.step / 5) : state, hybridReview);
      pending = false;
    }
    before = now;
    requestAnimationFrame(paint);
    return;
  }
  if (document.body.classList.contains("usb-preview")) {
    document.body.classList.remove("usb-preview");
    document.querySelector(".scene").classList.remove("pursuit");
    lastUsbFollowFrame = null;
    el("toggle-flight-globe").textContent = camera.mode === "orbital" ? "返回跟飞" : "展开星座";
    el("toggle-flight-globe").removeAttribute("title");
    canvas.style.visibility = "";
    el("alt-label").textContent = "相对高度";
    el("yaw-label").textContent = "航向";
  }
  if (iqView.active) {
    if (pending && heightFrame) {
      if (orbitKey) orbitKey.textContent = "卫星记录位置";
      el("inspect-last-window").hidden = true;
      const record = iqView.record,
        sat = record?.satellite_position_ecef_m,
        ground = record?.ground_vector_ecef_m;
      const groundMarkers = (record?.beamCenters ?? []).map(
        ({ ecef, label }) => ({
          position: heightFrame(ecef),
          label,
        }),
      );
      if (ground)
        groundMarkers.push({
          position: heightFrame(ground),
          label: record.groundLabel ?? "Code 5 地面向量",
          satellite: sat ? heightFrame(sat) : null,
        });
      updateGeoid();
      const pose = record?.actor ? scenePose(record, heightFrame) : null;
      if (pose)
        pose.selectedRangeResponse = el("range-inspector").matches(
          ":popover-open",
        )
          ? inspectedRangeResponse
          : record.selectedRangeResponse;
      const h = pose && verticalHeight(record.actor, geoidGrid);
      if (pose)
        pose.heightColumn = heightColumn(
          record.actor,
          h,
          undefined,
          record.heightConstraint,
          record.solution?.uncertainty.local_projection,
        );
      el("inspect-height").hidden = !pose?.heightColumn;
      const sats = record?.positions
        ? record.positions.map(
            ({
              name,
              ecef,
              geometry,
              used,
              broadcastState,
              searchSource,
              commonLock,
              antennaPorts,
              dwellOrder,
              residual_m,
              pssTicks,
              rangeEvidence,
              rawPacket,
              iq_frequency_shift_hz_bounds,
            }) => ({
              name:
                name +
                (broadcastState
                  ? used
                    ? " · 参与测距" + (searchSource ? " · H3 起点来源" : "")
                    : searchSource
                      ? " · 仅提供 H3 起点"
                      : " · 仅广播星位"
                  : record.hardwareRanging
                    ? used
                      ? " · 参与测距"
                      : " · OCM"
                    : record.solution
                      ? used
                        ? " · 已接收"
                        : " · 未检出"
                      : geometry?.passes_nominal_link_model === true
                        ? " · 模型通过"
                        : " · OCM") +
                (dwellOrder ? " · 驻留第 " + dwellOrder + " 颗" : "") +
                (antennaPorts?.length
                  ? " · 带内端口 " + antennaPorts.join("、")
                  : "") +
                (rangeEvidence &&
                antennaPorts?.some(
                  (port) => port !== rangeEvidence.observation.antenna_port_id,
                )
                  ? " · 伪距通道端口 " +
                    (rangeEvidence.observation.antenna_port_id ?? "未核实")
                  : "") +
                (pssTicks?.length
                  ? " · 接收 tick " + pssTicks.join("、")
                  : "") +
                (rangeEvidence?.event ? " · 伪距报文已核对" : "") +
                (rangeEvidence?.peakLabel
                  ? " · " + rangeEvidence.peakLabel
                  : "") +
                (rawPacket?.selected ? " · 已选同步峰" : "") +
                (Number.isFinite(residual_m)
                  ? " · 伪距拟合残差 " + residual_m.toFixed(3) + " m"
                  : ""),
              position: heightFrame(ecef),
              rangeEvidence,
              rawPacket,
              commonLock,
              iq_frequency_shift_hz_bounds,
              geometry,
              used,
            }),
          )
        : sat
          ? [
              {
                name:
                  "fleet " +
                  record.fleet_number +
                  (record.donorState ? " · 参考录波星位" : " · 解码卫星"),
                position: heightFrame(sat),
              },
            ]
          : [];
      el("phase").textContent = record?.headline ?? "接收机 IQ";
      el("coord-frame").textContent = record?.pssTelemetry
        ? "遥测天线 ITRF2000 · 广播星位 ECEF"
        : record?.code5Geometry
          ? record.hasOcm
            ? "OCM 与 Code 5 广播星位 · 各自历元 ECEF"
            : "Code 5 广播星位 ECEF · WGS84 地球"
          : record?.positions
            ? "ITRF2000 原文历元 · WGS84 地球"
            : "解码 ECEF · WGS84 地球";
      const profile = camera.heightInset && pose?.heightColumn;
      const inset =
        profile ||
        (pose &&
          (pose.latchOffsets?.length ||
            pose.referenceOffset ||
            pose.body ||
            pose.antenna ||
            pose.covariance));
      el("local-inset").hidden = !inset;
      if (inset)
        el("inset-caption").textContent = profile
          ? "同刻放大 · 高程基准（m）"
          : [
              pose.latchOffsets?.length
                ? "天线遥测放大 · 峰至锁存位移 " +
                  record.latchDisplacements
                    .map((d) => fmt(d.distance_m, 3) + " m")
                    .join(" / ")
                : "同刻放大",
              pose.searchSeparationMetres != null &&
                "H3 起点距天线 " + fmt(pose.searchSeparationMetres, 2) + " m",
              pose.referenceOffset &&
                "相位中心差 " + fmt(pose.separationMetres, 2) + " m",
              pose.body && "机体轴",
              pose.antenna && "天线轴",
              pose.latchOffsets?.some((p) => p.covariance) && "锁存位置 1σ",
              pose.covariance &&
                (record?.solution ? "导航解 1σ" : "相位中心 1σ"),
              pose.ellipsoidCheck?.status === "available" &&
                (pose.ellipsoidCheck.inside_or_on
                  ? "参考点在导航椭球内或边界"
                  : "参考点在导航椭球外"),
              (pose.navigationProjection || pose.referenceProjection) &&
                projectionSummary(
                  pose.navigationProjection ?? pose.referenceProjection,
                  true,
                ),
            ]
              .filter(Boolean)
              .join(" · ");
      else el("inset-caption").textContent = "";
      el("evidence-heights").hidden = !pose;
      if (pose) {
        const cell = (v) => (v == null ? "—" : fmt(v, 2) + " m");
        el("evidence-heights").textContent =
          record.actorLabel +
          " · 椭球高 " +
          cell(h.ellipsoid_height_m) +
          " · 起伏 " +
          cell(h.geoid_undulation_m) +
          " · 正高 " +
          cell(h.orthometric_height_m) +
          (h.status === "available" ? "" : " · " + h.reason);
      }
      const arrivalMarkers = record?.arrivalMarkers?.map(({ ecef, label }) => ({
        position: heightFrame(ecef),
        label,
      }));
      placeLabels(
        scene.preview(camera, sats, groundMarkers, pose, arrivalMarkers),
      );
      pending = false;
    }
    before = now;
    requestAnimationFrame(paint);
    return;
  }
  if (!running) {
    if (pending && dataset) {
      updateUsbSky(null, null);
      updateGeoid();
      showConstellation(null);
      placeLabels(
        scene.preview(
          camera,
          previewSky?.count ? [] : previewSatellites,
          [],
          null,
          [],
          previewSky,
        ),
      );
      pending = false;
    }
    before = now;
    requestAnimationFrame(paint);
    return;
  }
  const passiveClock = passiveMode ? passive.playback(now) : null;
  if (passiveClock?.following && !document.hidden &&
      (pending || Math.abs(passiveClock.time - time) >= 0.025 || passiveClock.atEnd && passiveClock.time !== time)) {
    pending ||= passiveClock.time !== time;
    time = passiveClock.time;
  } else if (playing && !document.hidden) {
    time = Math.min(
      m.duration,
      time + Math.max(0, (now - before) / 1000) * Number(el("rate").value),
    );
    flownThrough = Math.max(flownThrough, time);
    if (time >= m.duration) motion(false);
    pending = true;
  }
  before = now;
  if (pending) {
    let s = sample(m, time);
    const orbitForSky = usbNav.starlinkRequested && code5Flight && heightFrame
      ? orbitalDisplay(dataset.epochs, time, heightFrame, true) : null;
    updateUsbSky(s, orbitForSky);
    const measured = passiveMode && passive.recording ? passive.attitude(time) : null;
    if (measured) {
      const { mount, ...pose } = measured;
      s = { ...s, ...pose, phase: s.phase + " · 实测姿态回放" };
    }
    const history = navigation.filter(
        (e) => e.availableAt !== null && e.availableAt <= time,
      );
    if (code5Flight && m.navigationUncertaintyAt)
      s.navUncertainty = m.navigationUncertaintyAt(time);
    const last = history.at(-1),
      currentMount = camera.mode === "mount";
    // Measured motion: draw the aircraft and report the error against the real
    // GNSS position of the latest applied joint epoch instead of the simulation.
    if (measuredFlightOn() && !passiveMode && last?.truth?.position) {
      s = { ...s, position: last.truth.position,
        navPosition: last.solution?.position_enu_m ?? s.navPosition };
    }
    if (!passiveMode) showConstellation(last);
    let support = last?.mount;
    const activePacket =
      currentMount && last?.code5Mode && time === last.availableAt
        ? last.packets.find(
            (o) =>
              o.traceId ===
              (last.capture?.selectedTrace ?? last.capture?.firstTrace?.id),
          )
        : null;
    const arrivalLink =
      activePacket && last.aperture?.links.get(activePacket.display_object);
    if (arrivalLink?.pssMount) support = arrivalLink.pssMount;
    if (
      !measured && mountAt &&
      camera.mode !== "fix" &&
      !(currentMount && time === last?.availableAt)
    ) {
      try {
        support = mountAt(time);
      } catch (e) {
        support = null;
        el("error").textContent = "此刻天线结构响应不可用 · " + e.message;
      }
    }
    if (measured) support = measured.mount;
    if (last) paintHeights(last);
    el("inspect-height").hidden =
      camera.mode !== "orbital" ||
      time !== last?.availableAt ||
      !last?.heightColumn;
    const inFlight = camera.mode === "mission";
    const liveOrbit = code5Flight && entry.get("orbit") !== "ocm" &&
      (inFlight || camera.mode === "orbital");
    const display = liveOrbit ? orbitForSky ?? orbitalDisplay(dataset.epochs, time, heightFrame) : null;
    const orbitLayer = display?.layer ?? null;
    const passiveScene = passiveMode ? passive.inspect(time, el("show-passive-trail").checked) : null;
    const labels = scene.frame(m, s, { ...camera, orbitLayer, passiveScene, usbAttitude: !!measured }, history, support) || [];
    updateAttitudePreview(s, measured ? "实测 IMU 姿态回放" : "飞行动力学仿真姿态", time);
    if (orbitKey) orbitKey.textContent = orbitLayer ? "HPOP 传播星位" : "OCM 卫星位置";
    el("toggle-flight-globe").hidden = !last || (!inFlight && camera.mode !== "orbital");
    el("inspect-last-window").hidden =
      !inFlight ||
      !el("arrival-inspector").hidden ||
      time === last?.availableAt ||
      !last?.capture?.traces?.size;
    const correction = history.findLast(
      (e) => e.corrected && e.appliedAt <= time,
    );
    if (!passiveMode) showFlightPosition(s, correction);
    const showNavigationTrail =
      !passiveMode &&
      (!!correction || camera.dynamicTracking) &&
      !!s.navPosition &&
      ["mission", "route", "follow", "orbital"].includes(camera.mode);
    el("flight-trail-key").hidden = !showNavigationTrail;
    el("fix-trail-symbol").hidden = !camera.dynamicTracking;
    document.querySelector(".scene").classList.toggle("pursuit", inFlight);
    el("local-inset").hidden =
      (!inFlight && camera.mode !== "orbital") || !last;
    if (inFlight && last) {
      const shifts = last.observations
        .map((o) => o.iq_frequency_shift_hz_bounds)
        .filter(Boolean);
      const approaching = shifts.filter((b) => b[0] > 0).length,
        receding = shifts.filter((b) => b[1] < 0).length;
      const uncertain = shifts.length - approaching - receding;
      const overlap = last.capture?.simulationCheck?.port_overlap;
      const firstFour =
        last.capture?.reception_policy === "fixed_single_adc_dwells" &&
        last.capture.sequentialReception?.fixed_schedule?.first_four_fleet_scan;
      el("inset-caption").textContent =
        (time !== last.availableAt
          ? last.code5Mode && !last.capture?.observations
            ? "最近 OCM 历元 · "
            : "最近接收窗 · "
          : "") +
        (last.code5Mode
          ? last.capture?.reception_policy === "fixed_single_adc_dwells"
            ? "固定驻留 Code 5 · 飞行 "
            : "单天线 Code 5 · 飞行 "
          : "理想分离通道 · 飞行 ") +
        fmt(last.t, 0) +
        " s · " +
        rangeCountLabel(last, "缺少接收观测") +
        (last.nominalReception?.count_bounds.threshold &&
        !last.capture?.observations
          ? " · 模型过门限 " +
            skyCount(last.nominalReception, "threshold") +
            " 星（虚线标出已知通过源）" +
            (last.poseReception?.unassessed_sources?.length &&
            last.poseReception.status === "available"
              ? " · 姿态范围内 " +
                last.poseReception.minimum_count +
                "–" +
                last.poseReception.maximum_count +
                " 星"
              : "")
          : "") +
        (overlap?.status === "available"
          ? " · 同样点最多 " + overlap.peak_sources + " 路"
          : "") +
        (Number.isFinite(last.capture?.receive_span_ms)
          ? " · 测距首末峰 " + last.capture.receive_span_ms.toFixed(6) + " ms"
          : "") +
        (firstFour?.status === "available"
          ? " · 驻留顺序 " +
            firstFour.arrivals.map((a) => a.fleet_number).join(" → ")
          : "") +
        (shifts.length
          ? " · 青 接近 " +
            approaching +
            " / 紫 远离 " +
            receding +
            (uncertain ? " / 待定 " + uncertain : "")
          : "");
    }
    const guidance = el("guidance-state");
    const guidanceDetails = el("guidance-details");
    guidanceDetails.hidden = passiveMode || !code5Flight || !m.airframe;
    if (!guidanceDetails.hidden && guidanceDetails.parentElement.open) {
      const update = correction?.guidanceUpdate;
      const v = (row) => row.map((n) => fmt(n, 4)).join(" / ");
      guidanceDetails.textContent = [
        "当前飞控惯性导航 · 飞行 " + fmt(time, 4) + " s",
        "机体参考点 ENU（m） " + v(s.navPosition),
        "飞控速度 ENU（m/s） " + v(s.navVelocity),
        "最近一次空中更新 " +
          (update?.method === "position_velocity_update"
            ? "位置与速度联合更新"
            : update
              ? "独立位置更新 · 缺少联合误差模型"
              : "尚无"),
        ...(update?.velocity_change_enu_m_s
          ? ["该次速度修正 ENU（m/s） " + v(update.velocity_change_enu_m_s)]
          : []),
        ...(s.navUncertainty
          ? [
              "飞控位置 1σ 主半轴（m） " + v(s.navUncertainty.axes),
              "状态协方差 · 顺序 E、N、U、vE、vN、vU（位置 m、速度 m/s）",
              ...s.navUncertainty.state_covariance.map((row) => v(row)),
              "模型采用理想惯性输入、已知杆臂、各窗独立的伪距误差与恒定速度偏差。",
            ]
          : ["飞控联合协方差不可用 · 缺少完整的先验或有效的更新协方差"]),
      ].join("\n");
    }
    guidance.hidden = passiveMode || !(inFlight || (camera.dynamicTracking && camera.mode === "orbital")) || !last;
    if (!guidance.hidden) {
      const elapsed = correction
        ? Math.floor(time - correction.appliedAt)
        : null;
      guidance.textContent = !m.airframe
        ? "按设定航线飞行"
        : !correction
          ? "飞控按起飞点初始化 · 等待空中首次定位"
          : last === correction
            ? "Starlink 已校正飞控 · " +
              elapsed +
              " 秒前 · 位置修正 " +
              fmt(last.correctionDistanceM, 2) +
              " m"
            : "Starlink 已校正飞控 · 飞控继续推算 · 距上次校正 " +
              elapsed +
              " 秒";
      if (last.capture?.pending) guidance.textContent += " · IQ 正在解码";
      else if (last.corrected && time < last.appliedAt)
        guidance.textContent += " · 定位结果尚未送达飞控";
      if (last === correction && time !== correction.appliedAt)
        guidance.textContent += " · 当前惯性推算";
      if (code5Flight && m.airframe)
        guidance.textContent +=
          "\n飞控位置 1σ 半轴 " +
          (s.navUncertainty
            ? s.navUncertainty.axes.map((v) => fmt(v, 2)).join(" / ") + " m"
            : "不可用");
    }
    if (camera.mode === "orbital" && last) {
      let caption =
        time !== last.availableAt
          ? "机身放大 · 此刻无 OCM 采样"
          : last.solution.position_ecef_m
            ? camera.heightInset && last.heightColumn
              ? "同刻放大 · 高程基准（m）"
              : "同刻放大 · 机体示意 / 导航解 1σ" +
                (last.solution.uncertainty.local_projection
                  ? " · " +
                    projectionSummary(
                      last.solution.uncertainty.local_projection,
                      true,
                    )
                  : "")
            : "同刻放大 · 接收机 · 无导航解";
      const distances = last.referenceDistances;
      if (
        time === last.availableAt &&
        Number.isFinite(distances?.h3_m) &&
        Number.isFinite(distances?.navigation_m)
      ) {
        caption +=
          " · 距同一模拟天线，H3 起点 " +
          fmt(distances.h3_m, 2) +
          " m，" +
          last.solution.used.length +
          " 星联合解 " +
          fmt(distances.navigation_m, 2) +
          " m";
      }
      el("inset-caption").textContent = camera.dynamicTracking && !(camera.heightInset && time === last.availableAt && last.heightColumn)
        ? "航迹放大 · 飞控连续推算 · 已验证定位 " +
          history.filter(e => e.capture?.selection && e.solution.rank === 4 && e.navigationOrbits.size >= 4).length + " 点"
        : caption;
    }
    placeLabels(labels);
    document
      .querySelector(".scene")
      .classList.toggle("orbital", camera.mode === "orbital");
    document
      .querySelector(".scene")
      .classList.toggle("mount-view", camera.mode === "mount");
    const sceneElement = document.querySelector(".scene");
    sceneElement.classList.toggle("fix-view", camera.mode === "fix");
    sceneElement.classList.toggle(
      "has-position",
      !!last?.solution.position_enu_m,
    );
    navReadout(last);

    updateGeoid();
    if (activeModel) {
      const p = activeModel.params;
      el("fem-readout").textContent = measured
        ? "实测姿态驱动刚性天线支架 · 挠度与载荷未测量"
        : support ? "波导 " +
          fmt(p.frequencyHz / 1e9, 3) +
          " GHz · TE₁₀ 截止 " +
          fmt(activeModel.port.cutoffHz / 1e9, 3) +
          " GHz · 支架固有频率 " +
          fmt(activeModel.beam.omega / (2 * Math.PI), 2) +
          " Hz · 端部挠度 " +
          fmt(support.bendM * 1000, 3) +
          " mm · 转角 " +
          fmt((support.angleRad * 180) / Math.PI, 3) +
          "° · " +
          (support.normalLoadN == null
            ? "等效冲量 " + support.normalImpulseNs.toPrecision(3) + " N·s"
            : "等效弯曲载荷 " +
              fmt(support.normalLoadN, 4) +
              " N · 转动分量 " +
              support.rotationalLoadN.toPrecision(3) +
              " N")
        : "支架响应不可用";
    }
    const orbital = camera.mode === "orbital";
    el("phase").textContent = camera.mode === "fix" ? "最近接收历元" : s.phase;
    const frameCaption = inFlight
      ? "虚拟飞行 · Starlink 机会信号导航"
      : orbital
        ? time === last?.availableAt
          ? last.code5Mode
            ? !last.capture?.fleets?.length
              ? "WGS84 地球 · OCM 星位 / 天线模型"
              : last.capture.epoch_model === movingPss
                ? "WGS84 地球 · Code 5 发射星位 / 运动天线"
                : "WGS84 地球 · Code 5 ECEF（窗内冻结）"
            : "WGS84 地球 · ITRF2000 同刻观测"
          : "WGS84 地球 · 此刻无轨道采样"
        : camera.mode === "fix"
          ? "导航解 · 局部 ENU"
          : currentMount
            ? time === last?.availableAt
              ? arrivalLink?.pssMount
                ? "天线口面 · fleet " +
                  activePacket.fleet_number +
                  " 同步峰到达时 · 模拟光行时 " +
                  fmt(arrivalLink.pssPath.transit_s * 1000, 6) +
                  " ms"
                : last?.code5Mode
                  ? "天线口面 · 发射历元参考姿态"
                  : "天线口面 · 同刻观测"
              : "天线口面 · 此刻无轨道采样"
            : "局部 ENU";
    el("coord-frame").textContent = !display ? frameCaption : display.layer
      ? display.layer.lastUtc ? "星座 · HPOP 6×6 连续轨道" : "星座 · HPOP 6×6 末历元短推"
      : "星座 · OCM 快照 · " + display.reason;
    const receiveMode = el("flight-receive-mode");
    receiveMode.hidden = !code5Flight;
    const receiveCaption = passiveClock
      ? passiveClock.period === null
        ? "5 Hz 仿真 · 正在准备虚拟 IQ" + (passiveClock.duration > 10 ? " · 600 秒" : "")
        : "5 Hz 仿真 · 播发周期 " + fmt(passiveClock.period * 1000, 0) + " ms"
          + (passiveClock.playable ? " · 实时回放 1×" : " · 离线评估")
          + (passiveClock.duration > 10 ? " · 600 秒" : "")
      : "OCM 历元回放";
    if (receiveMode.textContent !== receiveCaption) receiveMode.textContent = receiveCaption;
    const canStartPassive = canStartPassiveFlight();
    el("launch-passive-flight").hidden = !canStartPassive || passiveMode;
    refreshSignalControls();
    const flightReadout = el("airframe-readout"),
      shown = camera.mode === "fix" && last ? last.truth : s;
    flightReadout.hidden = !m.airframe;
    if (m.airframe)
      flightReadout.textContent =
        "六自由度 · 电机推力 " +
        shown.rotorThrustN.map((f) => fmt(f, 2)).join(" / ") +
        " N · 东向外力 " +
        fmt(shown.eastForceN, 2) +
        " N · 总质量 " +
        fmt(m.airframe.mass, 3) +
        " kg · 主惯量 " +
        m.airframe.inertia.map((v) => fmt(v, 4)).join(" / ") +
        " kg·m²";
    if (passiveClock) {
      const play = el("play");
      play.disabled = passiveClock.failed || !passiveClock.ready || !passiveClock.playable;
      play.textContent = passiveClock.failed ? "试验中止" : !passiveClock.ready ? "准备回放"
        : passiveClock.following ? passiveClock.atEnd ? "再运行 " + passiveClock.duration + " 秒" : "暂停画面" : "跟随实时";
      el("time").disabled = !passiveClock.ready;
      el("time").min = passiveClock.anchor;
      el("time").max = passiveClock.playable ? passiveClock.time : passiveClock.end;
    }
    el("time").value = time;
    el("clock").textContent = passiveClock ? "飞行 " + fmt(time, 2) + " s"
      : fmt(time, 1) + " / " + fmt(m.duration, 1) + " s";
    showReceiverTiming();
    el("alt").textContent = fmt(shown.position[2], 1) + " m";
    el("vel").textContent =
      fmt(Math.hypot(shown.velocity[0], shown.velocity[1]), 1) + " m/s";
    el("yaw-label").textContent = measured ? "仿真对准航向" : "航向";
    for (const k of ["roll", "pitch", "yaw"])
      el(k).textContent = fmt(shown[k], 1) + "°";
    pending = false;
  }
  requestAnimationFrame(paint);
}
try {
  scene = renderer(canvas, () => {
    pending = true;
  }, entry.get("render") === "software");
  el("render-mode").hidden = !scene.software;
  el("time").max = m.duration;
  motion(playing);
  requestAnimationFrame(paint);
} catch (e) {
  el("error").textContent = e.message;
  el("play").disabled = true;
  el("phase").textContent = e.message;
  el("nav-state").textContent = "三维视图不可用";
}
function renderChannels(channelNames) {
  el("channels").replaceChildren();
  for (const name of channelNames) {
    const label = document.createElement("label"),
      check = document.createElement("input");
    check.type = "checkbox";
    check.checked = true;
    check.onchange = () => {
      const disabled = new Set(navSettings.disabled);
      if (check.checked) disabled.delete(name);
      else disabled.add(name);
      const settings = { ...navSettings, disabled };
      try {
        const next = m.fresh ? m.fresh() : m;
        calculateNavigation(next, activeModel, settings);
        if (next !== m) scene.route(next, camera.dynamicTracking);
        m = next;
        navSettings = settings;
      } catch (e) {
        check.checked = !check.checked;
        el("error").textContent = e.message;
      }
    };
    label.append(check, name);
    el("channels").append(label);
  }
}

let baseFlightArchive, replayWorker;
const replayStatus = el("replay-source-status");
el("replay-source-files").onchange = event => {
  const files = Array.from(event.target.files);
  event.target.value = "";
  if (!files.length || !baseFlightArchive || !code5Flight) return;
  replayWorker?.terminate();
  const worker = new Worker(new URL("./iq-worker.mjs?v=0.9.7", import.meta.url), {type: "module"});
  replayWorker = worker;
  const details = el("replay-source-details");
  details.hidden = true;
  const active = () => code5Source?.filename ?? (code5Source ? "内置诊断报文" : "无");
  const failure = reason => {
    if (replayWorker !== worker) return;
    worker.terminate();
    replayWorker = null;
    replayStatus.textContent = reason + " · 当前飞行播发源仍为 " + active();
  };
  replayStatus.textContent = "正在从本地 IQ 校验 Code 5 报文";
  worker.onerror = e => failure(e.message || "录波播发源导入失败");
  worker.onmessage = ({data}) => {
    if (replayWorker !== worker) return;
    if (data.kind === "error") return failure(data.reason);
    if (data.kind === "matching_orbits") {
      replayStatus.textContent = "正在用 Code 5 历元、位置和速度核对归档星座";
      return;
    }
    if (data.kind !== "replay_sources") return;
    const {report, channels, additions} = data.plan;
    details.querySelector("pre").textContent = JSON.stringify(report, null, 2);
    details.hidden = false;
    const scope = report.orbit_search;
    const outside = scope.packet_epochs_outside_index ? " · " + scope.packet_epochs_outside_index + " 个报文历元在归档索引外" : "";
    if (!channels.length) return failure((report.excluded[0]?.reason ?? report.reason) + outside +
      (scope.archived_objects === null ? " · " + scope.reason : ""));
    const previous = {dataset, code5Source, m, navSettings};
    try {
      dataset = replayFlightArchive(baseFlightArchive, additions);
      dataset.code5Emitters = new Set(channels.map(c => c.channel_id));
      code5Source = {schema: "leopnt-iq-replay/v1", diagnostic: true, channels,
        filename: report.filename, dataset_sha512: report.dataset_sha512, metadata_sha256: report.metadata_sha256};
      m = m.fresh ? m.fresh() : m;
      navSettings = {...navSettings, disabled: new Set()};
      calculateNavigation(m, activeModel, navSettings);
      scene.route(m, camera.dynamicTracking);
      renderChannels(dataset.code5Emitters);
      pending = true;
      replayStatus.textContent = "已采用 " + channels.length + " 颗星的录波报文 · " + report.filename +
        (scope.status === "available" ? " · 在 " + scope.searched_packet_epochs + " 个报文历元核对 " +
          scope.searched_states.toLocaleString("en-US") + " 条归档星位与速度" : " · " + scope.reason) + outside;
    } catch (err) {
      ({dataset, code5Source, m, navSettings} = previous);
      calculateNavigation(m, activeModel, navSettings);
      return failure(err.message);
    }
    worker.terminate();
    replayWorker = null;
  };
  worker.postMessage({files, replayArchive: baseFlightArchive});
};
async function loadNavigation() {
  const res = await fetch(
    new URL(
      overlapPass ? "./overlap-flight.json" : "./navigation-case.json",
      import.meta.url,
    ),
  );
  if (!res.ok) throw Error("无法读取 OCM 算例");
  const data = await res.json();
  const joint = new URLSearchParams(location.search).get("view") === "joint";
  if (
    data.schema !== "leopnt-navigation-case/v1" ||
    !data.diagnostic ||
    data.frame !== "ITRF2000" ||
    data.time_system !== "UTC" ||
    !data.epochs?.length ||
    data.broadcast?.sample_rate_hz !== 250000000 ||
    (joint && data.pulse?.sample_rate_hz !== 250000000)
  )
    throw Error("OCM 或 IQ 算例元数据无效");
  if (joint) data.broadcastReference = await loadBroadcastReference(data);
  try {
    const r = await fetch(
      new URL("./four-code5-diagnostic.json", import.meta.url),
    );
    if (r.ok) {
      code5Source = code5TransmitterInput(await r.json());
      data.code5Emitters = new Set(
        code5Source.snapshots[0].channels.map((ch) => ch.channel_id),
      );
    }
  } catch {
    /* The orbit preview and inertial flight still have their own inputs. */
  }
  baseFlightArchive = data;
  dataset = data;
  heightFrame = tangentFrame(dataset.anchor_ecef_m);
  const indexName = overlapPass ? "./overlap-constellation.json" : "./constellation.json";
  el("ocm-index-link").href = new URL(indexName, import.meta.url).href;
  el("ocm-flight-link").href = new URL(
    overlapPass ? "./overlap-flight.json" : "./navigation-case.json", import.meta.url).href;
  fetch(new URL(indexName, import.meta.url))
    .then(async (r) => {
      if (!r.ok) throw Error("缺少星座索引");
      const index = await r.json();
      constellation = constellationIndex(index);
      fetch(new URL("./ocm-verification.json", import.meta.url))
        .then(response => response.ok ? response.json() : null)
        .then(report => {
          const summary = archiveVerification(report, index);
          el("ocm-archive-summary").textContent = summary ?? "缺少与当前星座清单相符的下载核验记录。";
          el("ocm-archive-report").hidden = !summary;
        })
        .catch(() => { el("ocm-archive-summary").textContent = "归档核验记录不可用。"; });
    })
    .catch((e) => {
      constellationError = "星座覆盖不可用 · " + e.message;
    })
    .finally(() => {
      pending = true;
    });
  scene.earthFrame(heightFrame);
  if (geoidNodes) scene.geoidGeometry(geoidNodes);
  if (iqView.active) focusRecord(iqView.record);
  el("orbital").disabled = false;
  el("fix").disabled = false;
  el("apply-joint").disabled = false;
  renderChannels(joint ? data.sources.map(s => s.object) :
    entry.get("selection") === "pinned" ? data.code5Emitters ?? [] : []);
  const query = new URLSearchParams(location.search);
  const frame = tangentFrame(data.anchor_ecef_m);
  previewSatellites = Object.entries(data.epochs[0].positions_ecef_m ?? {})
    .filter(
      ([, xyz]) =>
        Array.isArray(xyz) && xyz.length === 3 && xyz.every(Number.isFinite),
    )
    .map(([name, xyz]) => ({ name, position: frame(xyz) }));
  if (!iqView.active && query.has("view") && query.get("view") !== "receiver")
    startJoint(query);
  else {
    document.body.classList.add("preview");
    el("flight-settings").inert = false;
    if (!iqView.active) {
      el("phase").textContent = "OCM 轨道快照 · 点选卫星查看原文信息";
      el("coord-frame").textContent = "ITRF2000 · WGS84 地球";
    }
    el("nav-state").textContent = "Starlink 机会信号飞行仿真";
    el("nav-utc").textContent =
      "六自由度无人机 · OCM 轨道 · 虚拟接收机 250 MS/s · 诊断中心 " +
      code5PortSettings.antenna.frequencyHz / 1e9 +
      " GHz";
    el("start-joint").hidden = false;
    motion(false);
    pending = true;
  }
  refreshSignalControls();
}
function startJoint(query) {
  code5Flight = query.get("view") !== "joint";
  el("replay-source-input").hidden = !code5Flight;
  fields.reportDelaySigma.closest("label").hidden = !code5Flight;
  if (code5Flight) {
    if (query.get("delayCalibration") === "missing")
      fields.reportDelaySigma.checked = false;
    const [min, max] = code5CenterLimitsHz.map((v) => v / 1e9);
    fields.frequencyGHz.min = min;
    fields.frequencyGHz.max = max;
    fields.frequencyGHz.placeholder = min + "–" + max;
  }
  el("start-joint").hidden = true;
  document.querySelector("aside").inert = false;
  document.body.classList.remove("preview");

  const flightCase =
    query.get("view") === "flight" ||
    query.get("view") === "simulation" ||
    (!query.has("motion") &&
      !query.has("frequencyGHz") &&
      !query.has("camera"));
  if (flightCase || query.get("motion") === "dynamic") {
    el("use-dynamics").checked = true;
    dynamicsFields();
  }
  const mode = query.get("camera") || "mission";
  if (query.has("camera") && mode !== "mission") showTools(true);
  camera.heightInset = mode !== "orbital";
  el("inspect-height").setAttribute("aria-pressed", String(camera.heightInset));
  if (query.has("frequencyGHz") || flightCase) {
    fields.frequencyGHz.value =
      query.get("frequencyGHz") ??
      String(code5PortSettings.antenna.frequencyHz / 1e9);
    el("use-fem").checked = true;
    femForm.disabled = false;
  }
  if (query.has("attitudeBoundDeg"))
    fields.attitudeBoundDeg.value = query.get("attitudeBoundDeg");
  try {
    applyJoint();
  } catch (err) {
    motion(false);
    showTools(true);
    el("fem-panel").open = true;
    el("error").textContent = err.message;
    el("nav-state").textContent = "导航不可用";
    el("nav-metrics").textContent = err.message;
    return;
  }
  el("fem-panel").open = mode === "mount";
  running = true;
  setCamera(
    [
      "mission",
      "orbital",
      "fix",
      "follow",
      "route",
      ...(activeModel ? ["mount"] : []),
    ].includes(mode)
      ? mode
      : "mission",
  );
  motion(
    mode === "mission" || (code5Flight && mode === "orbital") ||
      (!matchMedia("(prefers-reduced-motion: reduce)").matches &&
        mode === "follow"),
  );
  const epoch = query.get("epoch");
  const at = query.get("time");
  const seconds = at?.trim() ? Number(at) : null;
  if (epoch !== null && /^\d+$/.test(epoch) && navigation[Number(epoch)]) {
    time = navigation[Number(epoch)].availableAt ?? navigation[Number(epoch)].t;
    pending = true;
    motion(false);
  } else if (
    Number.isFinite(seconds) &&
    seconds >= 0 &&
    seconds <= m.duration
  ) {
    time = seconds;
    pending = true;
    motion(false);
  }
  if (query.get("receive") === "5hz" && canStartPassiveFlight()) {
    if (query.get("duration") === "600") {
      el("passive-flight-duration").value = "600";
      passiveDurationChanged();
    }
    if (query.get("antenna") === "hfss") el("passive-flight-antenna").value = "hfss";
    if (query.get("timing") === "fractional") el("passive-flight-timing").value = "fractional";
    startPassiveFlight();
  }
}
el("receive-coded-port").onclick = () => {
  if (!displayed?.aperture || !code5Source) return;
  motion(false);
  const raw = dataset.epochs.find((epoch) => epoch.utc === displayed.utc);
  const at = mountAtDelay(mountAt, displayed.t, m.duration);
  iqView.codedPort(
    {
      utc: displayed.utc,
      aperture: withPssPaths(
        displayed.aperture,
        raw,
        measuredAnchorFrame(),
        activeModel,
        at,
      ),
    },
    navSettings, code5Source, dataset,
  );
};
el("start-joint").onclick = () => {
  const query = new URLSearchParams(entry);
  query.set("view", "flight");
  try {
    startJoint(query);
    history.replaceState(null, "", "?" + query);
  } catch (e) {
    el("error").textContent = e.message;
    el("start-joint").hidden = false;
  }
};
setInputMode(inputMode, true);
document.body.classList.remove("deck-mounting");
if (scene) {
  loadGeoid(() => {
    pending = true;
  })
    .then(({ grid, nodes, surfaceError }) => {
      geoidGrid = grid;
      geoidNodes = nodes;
      scene.geoidGeometry(nodes);
      camera.geoid = !!nodes;
      el("use-geoid").checked = !!nodes;
      el("use-geoid").disabled = !nodes;
      if (surfaceError)
        el("geoid-toggle").title = "显示网格不可用 · " + surfaceError;
      pending = true;
    })
    .catch((e) => {
      geoidError = e.message;
      el("use-geoid").checked = false;
      el("geoid-toggle").title = e.message;
      pending = true;
    });
  if (entry.get("view") === "receiver") {
    iqView.open();
    if (entry.get("recording") === "reference") iqView.reference();
    else if (entry.get("case") === "four-code5") iqView.code5Example();
    else if (entry.get("case") === "code5-port") iqView.codedPort();
  }
}
if (scene) loadNavigation().catch((e) => {
  // A real recording has no dependency on the virtual mission origin.
  if (scene && !heightFrame) {
    const ecef = (v) => v.slice();
    heightFrame = Object.assign(ecef, { vectorToENU: ecef, toECEF: ecef });
    scene.earthFrame(heightFrame);
    if (geoidNodes) scene.geoidGeometry(geoidNodes);
    focusRecord(iqView.record);
  }
  el("nav-state").textContent = "导航不可用";
  el("nav-metrics").textContent = e.message;
});
