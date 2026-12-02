import { calculateSimulationCore } from "./navigation-core.mjs";
import { tangentFrame } from "./navigation.mjs";

const bridge = "http://127.0.0.1:8772";

function dayKey(date) {
  const start = Date.UTC(date.getUTCFullYear(), 0, 1);
  return String(date.getUTCFullYear()) + String(1 + Math.floor((date.getTime() - start) / 86400000)).padStart(3, "0");
}

async function archive(day) {
  const response = await fetch(bridge + "/gnss-broadcast?day=" + day, {
    signal: AbortSignal.timeout(22000), cache: "no-store",
  });
  if (!response.ok) throw Error("BKG 广播星历下载失败（UTC 年／年积日 " + day + "）");
  return new Response(response.body.pipeThrough(new DecompressionStream("gzip"))).text();
}

async function filesFor(utc) {
  const date = new Date(utc);
  const current = archive(dayKey(date));
  if (date.getUTCHours() >= 4) return [await current];
  const yesterday = new Date(date.getTime() - 86400000);
  const results = await Promise.allSettled([current, archive(dayKey(yesterday))]);
  const available = results.filter(r => r.status === "fulfilled").map(r => r.value);
  if (!available.length) throw results[0].reason;
  return available;
}

async function fileText(file) {
  return file.name.toLowerCase().endsWith(".gz")
    ? new Response(file.stream().pipeThrough(new DecompressionStream("gzip"))).text()
    : file.text();
}

function download(band, utc, elapsed) {
  const data = new DataView(new ArrayBuffer(band.iq.length * 2));
  band.iq.forEach((x, i) => data.setInt16(i * 2, x, true));
  const url = URL.createObjectURL(new Blob([data.buffer], { type: "application/octet-stream" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = band.system + "_" + band.center_hz + "Hz_" + band.sample_rate_hz +
    "sps_" + utc.replace(/[:.]/g, "-") + "_" + elapsed.toFixed(1) + "s.iq16le";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 500);
}

export function gnssBroadcastView(panel, readFix, invalidate) {
  const el = id => panel.querySelector("#usb-hybrid-" + id);
  let run;
  const preview = el("iq");
  const ctx = preview.getContext("2d");

  function draw(band) {
    const w = preview.width, h = preview.height;
    ctx.fillStyle = "#10222a";
    ctx.fillRect(0, 0, w, h);
    ctx.strokeStyle = "#3c5962";
    ctx.beginPath();
    ctx.moveTo(0, h / 2);
    ctx.lineTo(w, h / 2);
    ctx.stroke();
    if (!band) return;
    const n = 100;
    for (const [component, color] of [[0, "#5ad9ff"], [1, "#ffc470"]]) {
      ctx.strokeStyle = color;
      ctx.beginPath();
      for (let i = 0; i < n; i++) {
        const x = w * i / (n - 1), y = h / 2 - band.iq[2 * i + component] / 32767 * (h / 2 - 4);
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.stroke();
    }
  }

  function showBand() {
    const band = run?.signal?.bands.find(b => b.system === el("band").value);
    draw(band);
    el("export").disabled = !band;
    el("band-status").textContent = band
      ? (band.system === "GPS" ? "GPS L1 C/A" : "北斗 B1I") + " · "
        + (band.center_hz / 1e6).toFixed(3) + " MHz · " + (band.sample_rate_hz / 1e6).toFixed(3)
        + " MS/s · 1 ms 测距码样段 · I 蓝／Q 橙"
      : "当前频段无有效仿真链路";
  }
  el("band").onchange = showBand;
  el("export").onclick = () => {
    const band = run?.signal?.bands.find(b => b.system === el("band").value);
    if (band) download(band, run.plan.utc, run.signal.elapsed_s);
  };

  return {
    get active() { return !!run; },
    get sky() { return run?.signal?.links ?? []; },
    async start(duration, initial) {
      el("source").textContent = "正在核验模块 UTC 和广播星历";
      const files = Array.from(el("file").files);
      const snapshot = await readFix();
      const rinex = files.length ? await Promise.all(files.map(fileText)) : await filesFor(snapshot.fix.utc);
      const { fix, satellites, ecef } = await readFix();
      if (!files.length && dayKey(new Date(snapshot.fix.utc)) !== dayKey(new Date(fix.utc)))
        throw Error("UTC 日界已切换，请按新历元重新开始");
      const plan = calculateSimulationCore("prepare_gnss_broadcast", { input: {
        utc: fix.utc, origin_ecef_m: ecef, duration_s: duration, observed: satellites, rinex,
      }});
      run = { plan, anchor: tangentFrame(ecef), signal: null, step: null, initial };
      el("source").textContent = "实测起点 " + fix.longitude_deg.toFixed(7) + "°, "
        + fix.latitude_deg.toFixed(7) + "° · 椭球高 " + fix.ellipsoid_m.toFixed(2)
        + " m · " + plan.utc + " · " + (files.length ? "本地 RINEX" : "BKG RINEX");
      const stats = ["GPS", "BDS"].map(system =>
        system + " " + plan.tracks.filter(t => t.eph.system === system).length + " 颗");
      const max = Math.max(...plan.tracks.map(t => t.angular_residual_deg));
      el("matched").textContent = stats.join(" · ") + " · 最大实测天空方向差 " + max.toFixed(2) + "°";
      el("missing").textContent = plan.missing.map(row => row.id + " " + row.reason).join(" · ");
      el("report").hidden = false;
      invalidate();
    },
    stop() {
      run = null;
      el("report").hidden = true;
      el("source").textContent = "";
    },
    position(state) {
      return state.position.map((x, i) => x - run.initial.position[i]);
    },
    update(time, at) {
      if (!run) return;
      const step = Math.floor(Math.max(0, time) * 5 + 1e-8);
      if (run.step === step) return;
      run.step = step;
      const t = step / 5;
      const state = at(t);
      const reference = this.position(state);
      const receiver_ecef_m = run.anchor.toECEF(reference);
      const receiver_velocity_ecef_m_s = run.anchor.vectorToECEF(state.velocity);
      try {
        run.signal = calculateSimulationCore("gnss_broadcast_burst", { input: {
          plan: run.plan, elapsed_s: t, receiver_ecef_m, receiver_velocity_ecef_m_s,
        }});
      } catch (error) {
        run.signal = null;
        el("epoch").textContent = error.message;
      }
      if (run.signal) {
        el("epoch").textContent = "模拟航线 " + t.toFixed(1) + " s · " + run.signal.links.length + " 路信号";
      }
      el("rows").replaceChildren(...(run.signal?.links ?? []).map(link => {
        const tr = document.createElement("tr");
        for (const value of [link.id, link.elevation_deg.toFixed(1), link.propagation_ms.toFixed(3), link.doppler_hz.toFixed(1)]) {
          const td = document.createElement("td");
          td.textContent = value;
          tr.append(td);
        }
        return tr;
      }));
      showBand();
    },
  };
}
