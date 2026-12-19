const assert = require("node:assert/strict");
const { createServer } = require("node:http");
const { test } = require("node:test");
const { chromium } = require("playwright");

test("the flight deck starts with a stale clock module and shows module fixes in local time", async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage({ timezoneId: "Asia/Shanghai" });
    await page.route(url => url.pathname.endsWith("/ocm-clock.mjs") && !url.search, async route => {
      const response = await route.fetch();
      // Reproduce the old module interface for requests keyed by the unversioned URL.
      const body = (await response.text()).replace(
        "export function formatLocalMilliseconds(", "function formatLocalMilliseconds(",
      ).replace("export function localTimeFields(", "function localTimeFields(");
      await route.fulfill({ response, body });
    });
    await page.route("https://tile.openstreetmap.org/**", route => route.abort());
    let utc = "2026-12-04T09:57:07.123456Z";
    let timing;
    await page.route("http://127.0.0.1:8772/**", route => {
      const isGnss = new URL(route.request().url()).pathname === "/gnss";
      return route.fulfill({
        headers: { "Access-Control-Allow-Origin": "*" },
        json: isGnss
          ? { status: "available", fix: { status: "available", utc, utc_hhmmss: "095707.123", timing }, satellites: [] }
          : { session: "test", sample: null },
      });
    });
    const url = new URL(
      "?view=flight&pass=overlap&hardware=test&render=software",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    await page.waitForSelector("body[data-input-mode] #deck-signal, body > section[role=alert]", {
      state: "attached",
    });
    assert.equal(await page.locator("body > section[role=alert]").count(), 0,
      await page.locator("body > section[role=alert]").allTextContents());
    const waitForFixTime = (date, time) => page.waitForFunction(({ date, time }) => {
      const fieldsMatch = (key, text) => {
        const fields = Array.from(document.querySelectorAll('[data-usb-fix="' + key + '"]'));
        return fields.length === 2 && fields.every(field => field.textContent === text);
      };
      return fieldsMatch("date", date) && fieldsMatch("utc", time);
    }, { date, time });
    await waitForFixTime("2026-12-04", "17:57:07.123 +08:00");
    await page.evaluate(() => {
      document.body.dataset.dateWrites = "0";
      const observer = new MutationObserver(records => {
        document.body.dataset.dateWrites = String(Number(document.body.dataset.dateWrites) + records.length);
      });
      for (const field of document.querySelectorAll('[data-usb-fix="date"]')) {
        observer.observe(field, { childList: true, characterData: true, subtree: true });
      }
    });
    await page.clock.setFixedTime(new Date("2026-12-04T10:12:10.456Z"));
    utc = null;
    await waitForFixTime("2026-12-04", "18:12:10.456 +08:00");
    assert.deepEqual(await page.locator("[data-usb-fix-time-label]").allTextContents(),
      ["网页接收时间（本地）", "网页接收时间（本地）"]);
    timing = { gga: { host_received_unix_ms: Date.parse("2026-12-04T10:12:08.321Z") } };
    await waitForFixTime("2026-12-04", "18:12:08.321 +08:00");
    assert.deepEqual(await page.locator("[data-usb-fix-time-label]").allTextContents(),
      ["串口接收时间（本地）", "串口接收时间（本地）"]);
    utc = "2026-12-04T09:57:08.000Z";
    await waitForFixTime("2026-12-04", "17:57:08.000 +08:00");
    assert.deepEqual(await page.locator("[data-usb-fix-time-label]").allTextContents(),
      ["定位历元（本地）", "定位历元（本地）"]);
    assert.equal(await page.locator("body").getAttribute("data-date-writes"), "0");
    utc = "2026-12-04T16:00:00.000Z";
    await waitForFixTime("2026-12-05", "00:00:00.000 +08:00");
    await page.locator("#deck-signal").click();
    await page.locator("#deck-window-signal").waitFor();
  } finally {
    await browser.close();
  }
});

test("the measured GNSS track accumulates fixes and resets when GNSS input is disabled", async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage();
    let tick = 0, step = 0, advancing = true;
    const epoch = Date.parse("2026-12-04T09:57:07.000Z");
    await page.route("https://tile.openstreetmap.org/**", route => route.abort());
    await page.route("http://127.0.0.1:8772/**", route => {
      const path = new URL(route.request().url()).pathname;
      const headers = { "Access-Control-Allow-Origin": "*" };
      if (path === "/attitude") {
        tick += 65_000;
        return route.fulfill({ headers, json: { session: "test", sample: [tick, 1, 0, 0, 0], now_us: tick } });
      }
      if (path === "/gnss") {
        // Each request is one walk step until the walk is frozen.
        if (advancing) step += 1;
        return route.fulfill({ headers, json: { status: "available", fix: {
          status: "available", utc: new Date(epoch + step * 1000).toISOString(),
          latitude_deg: 31.0 + step * 1e-5, longitude_deg: 121.0, ellipsoid_m: 20,
          dimension: 3, used_count: 6, hdop: 1.0 }, satellites: [] } });
      }
      return route.fulfill({ headers, json: {} });
    });
    const url = new URL(
      "?view=flight&pass=overlap&hardware=test&render=software",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    await page.waitForSelector("body[data-input-mode] #deck-signal, body > section[role=alert]",
      { state: "attached" });
    assert.equal(await page.locator("body > section[role=alert]").count(), 0,
      await page.locator("body > section[role=alert]").allTextContents());
    await page.locator("#usb-live").selectOption("gnss");
    await page.waitForFunction(() => {
      const match = document.querySelector("#usb-measured-status")?.textContent
        ?.match(/已累积 (\d+) 个定位点/);
      return match && Number(match[1]) >= 4;
    });
    // A stationary receiver must not keep growing the measured track.
    advancing = false;
    await page.waitForTimeout(1500);
    const held = await page.locator("#usb-measured-status").textContent();
    await page.waitForTimeout(900);
    assert.equal(await page.locator("#usb-measured-status").textContent(), held,
      "a frozen receiver must not add measured points");
    await page.locator("#deck-use-gnss").evaluate(el => {
      el.checked = false;
      el.dispatchEvent(new Event("change"));
    });
    await page.waitForFunction(() =>
      document.querySelector("#usb-measured-status")?.textContent === "等待 GPS／北斗定位点");
  } finally {
    await browser.close();
  }
});

test("the GNSS stream gives the flight track every fix in a batch and resumes from the last ID", async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  const sse = createServer();
  try {
    const page = await browser.newPage();
    let begin, resumedFrom, resumeRequests = 0;
    const requests = [], errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const ready = new Promise(resolve => { begin = resolve; });
    const start = Date.parse("2026-12-04T09:57:07.000Z");
    const frame = n => {
      const stamp = n * 200_000;
      const binary = n === 3;
      const data = { session: "42", sequence: n, latest_gga_at_ready: !binary,
        bridge_ready_us: stamp, bridge_sent_us: stamp, fix: {
          status: "available", utc: new Date(start + n * 200).toISOString(),
          latitude_deg: 31 + n * 1e-5, longitude_deg: 121, ellipsoid_m: 20, dimension: 3,
          timing: { gga: { bridge_received_us: stamp } },
        } };
      if (binary) {
        data.latest_fix_at_ready = true;
        Object.assign(data.fix, {source:"casic_nav_sol",position_ecef_m:[-2818350,4691950,3265900],
          timing:{nav_sol:{bridge_received_us:stamp}},
          receiver_position_quality:{gst:{reported_sigma_enu_m:[1.2,2.3,4.5]},fusion_covariance_ecef_m2:null}});
      }
      return `event: fix\nid: 42:${n}\ndata: ${JSON.stringify(data)}\n\n`;
    };
    sse.on("request", async (request, response) => {
      await ready;
      const open = 'retry: 50\n\nevent: ready\ndata: {"session":"42"}\n\n';
      const last = request.headers["last-event-id"];
      const after = new URL(request.url, "http://127.0.0.1").searchParams.get("after");
      requests.push([request.method, last ?? null, after]);
      response.setHeader("Access-Control-Allow-Origin", "*");
      response.setHeader("Content-Type", "text/event-stream");
      if (!last && !after) return response.end(open + frame(1) + frame(2));
      if (last === "42:2") {
        response.statusCode = 503;
        return response.end();
      }
      if (after === "42:2") {
        resumedFrom = after;
        resumeRequests++;
        return response.end(open + frame(3));
      }
      response.statusCode = 204;
      response.end();
    });
    await new Promise((resolve, reject) => sse.once("error", reject).listen(0, "127.0.0.1", resolve));
    await page.addInitScript(port => {
      const BrowserWorker = window.Worker;
      window.Worker = class extends BrowserWorker {
        postMessage(message, ...options) {
          if (message?.url?.includes(":8772/gnss-fixes")) {
            message = { ...message, url: message.url.replace(":8772/gnss-fixes", `:${port}/gnss-fixes`) };
          }
          return super.postMessage(message, ...options);
        }
      };
    }, sse.address().port);
    await page.route("https://tile.openstreetmap.org/**", route => route.abort());
    await page.route("http://127.0.0.1:8772/**", route => {
      const path = new URL(route.request().url()).pathname;
      return route.fulfill({ headers: { "Access-Control-Allow-Origin": "*" }, json: path === "/gnss"
        ? { status: "available", session: "42", bridge_snapshot_us: 1, fix: null, satellites: [] } : {} });
    });
    const url = new URL("?view=flight&pass=overlap&hardware=test&render=software",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/");
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => typeof document.querySelector("#usb-live")?.onchange === "function");
    await page.locator("#usb-live").selectOption("gnss");
    begin();
    await page.waitForFunction(() => document.querySelector("#usb-measured-status")?.textContent.includes("已累积 3 个定位点"),
      null, { timeout: 9000 }).catch(async error => {
      assert.fail(JSON.stringify({ requests, errors, status: await page.locator("#usb-measured-status").textContent(),
        cause: error.message }));
    });
    assert.ok(requests.some(([,last]) => last === "42:2"));
    assert.equal(resumedFrom, "42:2");
    assert.equal(resumeRequests, 1);
    assert.deepEqual(await page.locator('[data-usb-fix="lat"]').allTextContents(), ["31.0000300°", "31.0000300°"]);
    assert.match(await page.locator("#usb-gnss-status").textContent(), /NAV-SOL/);
    assert.match(await page.locator("#usb-gnss-status").textContent(), /GST 东／北／垂直 σ 1\.2／2\.3／4\.5 m/);
    await page.locator("#deck-use-gnss").evaluate(el => {
      el.checked = false;
      el.dispatchEvent(new Event("change"));
    });
    await page.waitForFunction(() =>
      document.querySelector("#usb-measured-status")?.textContent === "等待 GPS／北斗定位点");
  } finally {
    await browser.close();
    sse.close();
  }
});

test("GNSS snapshots fill the track during a native EventSource reconnect", async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  const sse = createServer();
  let startStream, releaseReconnect;
  const ready = new Promise(resolve => { startStream = resolve; });
  const held = new Promise(resolve => { releaseReconnect = resolve; });
  try {
    const page = await browser.newPage();
    let resumeCursor = null, fallbackReplies = 0;
    const start = Date.parse("2026-12-04T09:57:07.000Z");
    const fix = n => ({
      status: "available", utc: new Date(start + n * 200).toISOString(),
      latitude_deg: 31 + n * 1e-5, longitude_deg: 121, ellipsoid_m: 20, dimension: 3,
      timing: { gga: { bridge_received_us: n * 200_000 } },
    });
    const frame = n => {
      const stamp = n * 200_000;
      const row = { session: "42", sequence: n, latest_gga_at_ready: true,
        bridge_ready_us: stamp, bridge_sent_us: stamp, fix: fix(n) };
      return `event: fix\nid: 42:${n}\ndata: ${JSON.stringify(row)}\n\n`;
    };
    sse.on("request", async (request, response) => {
      await ready;
      response.setHeader("Access-Control-Allow-Origin", "*");
      response.setHeader("Content-Type", "text/event-stream");
      const open = 'retry: 50\n\nevent: ready\ndata: {"session":"42"}\n\n';
      if (!request.headers["last-event-id"]) {
        response.end(open + frame(1));
      } else if (request.headers["last-event-id"] === "42:1") {
        resumeCursor = request.headers["last-event-id"];
        await held;
        response.end(open + frame(2) + frame(3));
      } else {
        // Keep the recovered stream open without a further test observation.
        response.write(open);
      }
    });
    await new Promise((resolve, reject) => sse.once("error", reject).listen(0, "127.0.0.1", resolve));
    await page.addInitScript(port => {
      const BrowserWorker = window.Worker;
      window.Worker = class extends BrowserWorker {
        constructor(url, options) {
          if (new URL(url, location.href).pathname.endsWith("/gnss-fix-stream-worker.mjs")) {
            throw new DOMException("GNSS test disables the dedicated worker", "SecurityError");
          }
          super(url, options);
        }
      };
      const Native = window.EventSource;
      window.EventSource = class extends Native {
        constructor(url) { super(url.replace(":8772/gnss-fixes", `:${port}/gnss-fixes`)); }
      };
    }, sse.address().port);
    await page.route("https://tile.openstreetmap.org/**", route => route.abort());
    await page.route("http://127.0.0.1:8772/**", route => {
      const isGnss = new URL(route.request().url()).pathname === "/gnss";
      if (isGnss && resumeCursor) fallbackReplies++;
      return route.fulfill({ headers: { "Access-Control-Allow-Origin": "*" }, json: isGnss
        ? { status: "available", session: "42", bridge_snapshot_us: 450_000,
          fix: resumeCursor ? fix(2) : null, satellites: [] } : {} });
    });
    const url = new URL("?view=flight&pass=overlap&hardware=test&render=software",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/");
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => typeof document.querySelector("#usb-live")?.onchange === "function");
    await page.locator("#usb-live").selectOption("gnss");
    startStream();
    await page.waitForFunction(() =>
      document.querySelector("#usb-measured-status")?.textContent.includes("已累积 2 个定位点"), null, { timeout: 5000 })
      .catch(async error => assert.fail(JSON.stringify({ resumeCursor, fallbackReplies,
        status: await page.locator("#usb-measured-status").textContent(), cause: error.message })));
    assert.equal(resumeCursor, "42:1");
    releaseReconnect();
    await page.waitForFunction(() =>
      document.querySelector("#usb-measured-status")?.textContent.includes("已累积 3 个定位点"), null, { timeout: 5000 });
    assert.deepEqual(await page.locator('[data-usb-fix="lat"]').allTextContents(), ["31.0000300°", "31.0000300°"]);
  } finally {
    startStream();
    releaseReconnect();
    await browser.close();
    sse.close();
  }
});

test("the measured route reports when the real GNSS drives the aircraft", async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage();
    let tick = 0, step = 0, haveFix = false;
    const epoch = Date.parse("2026-12-04T09:57:07.000Z");
    await page.route("https://tile.openstreetmap.org/**", route => route.abort());
    await page.route("http://127.0.0.1:8772/**", route => {
      const path = new URL(route.request().url()).pathname;
      const headers = { "Access-Control-Allow-Origin": "*" };
      if (path === "/attitude") {
        tick += 65_000;
        return route.fulfill({ headers, json: { session: "test", sample: [tick, 1, 0, 0, 0], now_us: tick } });
      }
      if (path === "/gnss") {
        if (!haveFix) return route.fulfill({ headers, json: { status: "available", fix: null, satellites: [] } });
        step += 1;
        return route.fulfill({ headers, json: { status: "available", fix: {
          status: "available", utc: new Date(epoch + step * 1000).toISOString(),
          latitude_deg: 31.0 + step * 1e-5, longitude_deg: 121.0, ellipsoid_m: 20,
          dimension: 3, used_count: 6, hdop: 1.0 }, satellites: [] } });
      }
      return route.fulfill({ headers, json: {} });
    });
    const url = new URL(
      "?view=flight&pass=overlap&hardware=test&render=software",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    await page.waitForSelector("body[data-input-mode] #deck-signal, body > section[role=alert]",
      { state: "attached" });
    assert.equal(await page.locator("body > section[role=alert]").count(), 0,
      await page.locator("body > section[role=alert]").allTextContents());
    assert.equal(await page.locator("#usb-measured-flight-status").evaluate(el => el.hidden), true);
    await page.locator("#usb-live").selectOption("gnss");
    await page.waitForFunction(() =>
      document.querySelector("#usb-measured-flight-status")?.textContent
        === "已启用实测飞行 · 等待 GPS／北斗定位");
    haveFix = true;
    await page.waitForFunction(() => document.querySelector("#usb-measured-flight-status")?.textContent.includes("真实位置驱动"));
    await page.locator("#usb-live").selectOption("off");
    await page.waitForFunction(() =>
      document.querySelector("#usb-measured-flight-status")?.hidden === true);
  } finally {
    await browser.close();
  }
});

for (const render of ["software", "webgl"]) {
  test(`the USB follow view preserves its camera when the attitude is missing or stale (${render})`, async () => {
    const browser = await chromium.launch({
      executablePath: process.env.CHROME_BIN,
      args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
    });
    try {
      const page = await browser.newPage();
      let attitude = "missing", tick = 0;
      await page.route("http://127.0.0.1:8772/**", route => {
        tick += 65_000;
        const sample = attitude === "missing" ? null : [tick, 1, 0, 0, 0];
        const json = new URL(route.request().url()).pathname === "/attitude"
          ? { session: "test", sample, now_us: tick + (attitude === "stale" ? 400_000 : 0) }
          : { status: "unavailable", fix: null, satellites: [] };
        return route.fulfill({ headers: { "Access-Control-Allow-Origin": "*" }, json });
      });
      await page.route("https://tile.openstreetmap.org/**", route => route.abort());
      const url = new URL(
        `?view=flight&pass=overlap&hardware=test&render=${render}`,
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      );
      await page.goto(url.href);
      const phase = text => page.waitForFunction(
        prefix => document.querySelector("#phase").textContent.startsWith(prefix),
        text,
      );
      const scene = page.locator(".scene");
      const toggle = page.locator("#toggle-flight-globe");
      await page.locator("#usb-live").selectOption("attitude");
      await phase("等待有效的 USB 数据");
      assert.equal(await page.locator("#airspace").evaluate(
        (canvas, context) => Boolean(canvas.getContext(context)), render === "software" ? "2d" : "webgl",
      ), true);
      assert.match(await scene.getAttribute("class"), /\bpursuit\b/);
      assert.equal(await page.locator("#sat-labels").getByText(/无人机 ·/).count(), 0);

      await toggle.click();
      await page.locator(".scene.orbital").waitFor();
      await toggle.click();
      await page.locator(".scene.pursuit").waitFor();

      attitude = "fresh";
      await phase("仿真位置 · 实测姿态");
      assert.match(await page.locator("#roll").textContent(), /°$/);
      attitude = "stale";
      await phase("等待有效的 USB 数据 · 保留上次机身画面");
      assert.match(await scene.getAttribute("class"), /\bpursuit\b/);
      assert.doesNotMatch(await scene.getAttribute("class"), /\borbital\b/);
      assert.equal(await page.locator("#roll").textContent(), "—");
      assert.match(await page.locator("#sat-labels").textContent(), /无人机 · 上次有效画面/);

      attitude = "fresh";
      await phase("仿真位置 · 实测姿态");
      assert.match(await scene.getAttribute("class"), /\bpursuit\b/);
    } finally {
      await browser.close();
    }
  });
}

test("adjacent nanosecond epochs clear and restore the 3D flight observations on the exact ADC ticks", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({ reducedMotion: "reduce" });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.route("**/navigation-case.json", async (route) => {
      const response = await route.fetch(),
        data = await response.json();
      const [start, sample, after] = data.epochs;
      // Only the fixture label changes, to isolate clock handling on the same sky.
      data.epochs = [
        start,
        ...["004", "005"].map((tail) => ({
          ...sample,
          utc: sample.utc.replace(".000000Z", ".000000" + tail + "Z"),
        })),
        after,
      ];
      await route.fulfill({ json: data });
    });
    await page.goto(
      new URL(
        "?view=joint&epoch=1&camera=orbital",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    const content = (id) => page.locator("#" + id).textContent();
    await page.waitForFunction(() =>
      document
        .querySelector("#geometry-details")
        ?.textContent.includes("60000000004 ns"),
    );
    assert.match(
      await content("geometry-details"),
      /连续 ADC 锁存 tick 15000000001/,
    );
    assert.equal(await page.locator("#save-gate-meta").isEnabled(), true);
    await page.locator("#next-fix").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#geometry-details")
        ?.textContent.includes("60000000005 ns"),
    );
    assert.match(await content("nav-utc"), /\.000000005Z/);
    assert.match(
      await content("geometry-details"),
      /连续 ADC 锁存 tick 不可用/,
    );
    assert.match(await content("nav-metrics"), /秩 —\/4/);
    assert.equal(await page.locator("#nav-coordinate").isHidden(), true);
    assert.equal(await page.locator("#frame-wave svg path").count(), 0);
    assert.equal(await page.locator("#save-gate-meta").isDisabled(), true);
    await page.locator("#next-fix").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#geometry-details")
        ?.textContent.includes("连续 ADC 锁存 tick 30000000000"),
    );
    assert.equal(await page.locator("#save-gate-meta").isEnabled(), true);
    assert.ok((await page.locator("#frame-wave svg path").count()) > 0);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("flying UAV, IQ ranging and rank loss in a real WebGL browser", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(
      new URL(
        "?view=joint&camera=follow",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(() =>
      document.querySelector("#nav-state")?.textContent.includes("6 星"),
    );
    assert.match(await page.locator("#nav-metrics").textContent(), /秩 4\/4/);
    await page.locator("#play").click();
    await page.waitForFunction(
      () => parseFloat(document.querySelector("#alt").textContent) > 1,
    );
    await page.locator("#next-fix").click();
    await page.waitForFunction(() =>
      document.querySelector("#nav-utc").textContent.includes("飞行 60 s"),
    );
    assert.match(await page.locator("#nav-state").textContent(), /7 星/);
    assert.equal(await page.locator("#phase").textContent(), "盘旋返航");
    if (process.env.LAB_SCREENSHOT)
      await page.screenshot({ path: process.env.LAB_SCREENSHOT });
    await page.locator("#orbital").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("无人机 · 已定位"),
    );
    if (process.env.ORBITAL_SCREENSHOT)
      await page.screenshot({ path: process.env.ORBITAL_SCREENSHOT });
    await page.locator("#route").click();
    assert.equal(
      await page.locator("#route").getAttribute("aria-pressed"),
      "true",
    );
    await page.locator("#time").evaluate((e) => {
      e.value = 480;
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(() =>
      document.querySelector("#nav-state").textContent.includes("4 星"),
    );
    assert.match(
      await page.locator("#nav-metrics").textContent(),
      /秩 4\/4.*多个/,
    );
    assert.equal(await page.locator("#nav-coordinate").isHidden(), true);
    await page.getByText("选择接收通道", { exact: true }).click();
    const channelCount = await page.locator("#channels input").count();
    assert.equal(
      await page.locator("#frame-wave svg text").count(),
      channelCount,
    );
    assert.equal(
      await page.locator("#frame-wave svg path").count(),
      2 * channelCount,
    );
    assert.match(
      await page.locator("#frame-wave small").textContent(),
      /共用起点/,
    );
    const locked = await page
      .locator("#range-table tbody tr")
      .first()
      .locator("td")
      .first()
      .textContent();
    await page.getByLabel(locked, { exact: true }).uncheck();
    await page.waitForFunction(() =>
      document
        .querySelector("#nav-state")
        .textContent.includes("3 星 · 无定位解"),
    );
    assert.match(await page.locator("#nav-metrics").textContent(), /秩 3\/4/);
    for (const c of await page.locator("#channels input").all())
      await c.uncheck();
    await page.waitForFunction(() =>
      document
        .querySelector("#nav-state")
        .textContent.includes("0 星 · 无定位解"),
    );
    assert.match(await page.locator("#nav-metrics").textContent(), /秩 0\/4/);
    await page.locator("#settings input[name=height]").fill("22");
    await page.getByRole("button", { name: "应用全部参数并联合解算" }).click();
    await page.waitForFunction(() =>
      document.querySelector("#nav-utc").textContent.includes("飞行 480 s"),
    );
    await page.setViewportSize({ width: 390, height: 800 });
    assert.equal(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
      true,
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("mounted antenna FEM changes actual simulated receive gates and the WebGL close-up", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    const url = new URL(
      "?view=joint&camera=mount&frequencyGHz=12.7&epoch=1",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    await page.waitForFunction(() =>
      document.querySelector("#nav-state")?.textContent.includes("5 星"),
    );
    assert.match(
      await page.locator("#fem-readout").textContent(),
      /端部挠度 1\.430 mm/,
    );
    assert.match(await page.locator("#nav-metrics").textContent(), /秩 4\/4/);
    assert.equal(
      await page.locator("#mount").getAttribute("aria-pressed"),
      "true",
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("波导口面中心"),
    );
    await page.locator("#fem-panel > summary").click();
    assert.equal(
      await page.locator("#epoch-summary").textContent(),
      "唯一定位 6 / 11 历元",
    );
    assert.equal(await page.locator("#epochs button").count(), 11);
    assert.match(
      await page.locator("#fem-readout").textContent(),
      /等效弯曲载荷 0\.4415 N · 转动分量 3\.22e-9 N/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /弯曲载荷 0\.441 N/,
    );
    if (process.env.FEM_SCREENSHOT)
      await page.screenshot({ path: process.env.FEM_SCREENSHOT });
    await page.locator("#fem-panel > summary").click();
    await page.locator("#fix").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("四星以上导航解"),
    );
    if (process.env.FIX_SCREENSHOT)
      await page.screenshot({ path: process.env.FIX_SCREENSHOT });
    await page.locator("#epochs button").nth(8).click();
    await page.waitForFunction(() =>
      document.querySelector("#nav-state").textContent.includes("2 星"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /四星以上导航解/,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /可观测联合方向/,
    );
    await page.locator("#epochs button").nth(1).click();
    await page.locator("#mount").click();
    await page.locator("#use-budget").check();
    for (const [name, value] of Object.entries({
      eirpDbm: 60,
      boresightDbi: 10,
      additionalLossDb: 3,
      templateDbm: -100,
      sensitivityDbm: -115,
    })) {
      await page
        .locator('#budget-fields input[name="' + name + '"]')
        .fill(String(value));
    }
    await page.locator("#apply-joint").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#nav-utc")
        .textContent.includes("有限元与链路预算"),
    );
    assert.match(await page.locator("#range-table").textContent(), /dBm/);
    await page.locator("#use-budget").uncheck();
    await page.locator("#fem-settings details summary").click();
    await page.locator("input[name=mountRoll]").fill("180");
    await page.locator("#apply-joint").click();
    await page.waitForFunction(() =>
      document.querySelector("#nav-state").textContent.includes("0 星"),
    );
    await page.locator("input[name=mountRoll]").fill("0");
    await page.locator("#apply-joint").click();
    await page.waitForFunction(() =>
      document.querySelector("#nav-state")?.textContent.includes("5 星"),
    );
    await page.locator("#fem-panel > summary").click();
    await page.locator("#mount").scrollIntoViewIfNeeded();
    await page.locator("#time").evaluate((e) => {
      e.value = 432;
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(() =>
      document.querySelector("#coord-frame").textContent.includes("无轨道采样"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /STARLINK/,
    );
    await page.locator("#next-fix").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#nav-state")
        .textContent.includes("2 星 · 无定位解"),
    );
    assert.match(await page.locator("#nav-metrics").textContent(), /秩 2\/4/);
    await page.locator("#fem-panel > summary").click();
    await page.locator("#fem-settings input[name=widthM]").fill("0.04");
    await page.locator("#apply-joint").click();
    assert.match(await page.locator("#error").textContent(), /未应用.*单模/);
    await page.locator("#use-fem").uncheck();
    await page.locator("#apply-joint").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#nav-state")
        .textContent.includes("4 星 · 无定位解"),
    );
    assert.equal(await page.locator("#mount").isDisabled(), true);
    assert.equal(await page.locator("#fem-readout").isHidden(), true);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("Earth homepage starts one coupled run in place; all cameras use the same UTC and ECEF solution", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    const archiveRequests = [];
    page.on("request", (r) => {
      if (r.url().includes("_bg.wasm")) archiveRequests.push(r.url());
    });
    await page.goto(new URL("?selection=pinned", process.env.VIEWER_URL || "http://127.0.0.1:8769/").href, {
      waitUntil: "domcontentloaded",
    });
    await page.waitForSelector("#start-joint");
    assert.equal(await page.locator("canvas").count(), 1);
    assert.equal(await page.locator("#epochs button").count(), 0);
    assert.doesNotMatch(
      await page.locator("#sat-labels").innerText(),
      /无人机/,
    );
    assert.equal(await page.locator("#flight-settings").isVisible(), false);
    await page.locator("#flight-tools").click();
    await page.waitForFunction(
      () => !document.querySelector("#use-geoid").disabled,
    );
    await page.locator("#use-geoid").uncheck();
    await page.waitForFunction(
      () => document.querySelector("#geoid-legend").hidden,
    );
    await page.locator("#use-geoid").check();
    const canvas = page.locator("canvas"),
      rect = await canvas.boundingBox();
    await canvas.click({
      position: { x: rect.width * 0.5, y: rect.height * 0.56 },
    });
    await page.waitForFunction(() =>
      /· N -?[\d.]+ m/.test(
        document.querySelector("#geoid-picked").textContent,
      ),
    );
    const surface = await canvas.elementHandle();
    await page.locator("#start-joint").click();
    await page.locator("#epochs button").nth(1).click();
    await page.locator("#orbital").click();
    await page.waitForFunction(
      () =>
        document.querySelector("#nav-state")?.textContent.includes("5 星") &&
        document.querySelector("#nav-utc")?.textContent.includes("飞行 60 s"),
      null,
      { timeout: 120000 },
    );
    assert.equal(await page.locator("#local-inset").isVisible(), true);
    await page.waitForFunction(() => /正高 H -?[\d.]+ m/.test(document.querySelector("#vertical-result").textContent));
    const heights = await page.evaluate(async () => {
      const { geodetic, loadGeoidGrid } = await import("/reports/geoid.mjs");
      const text = document.querySelector("#geometry-details").textContent;
      const xyz = text.match(/导航解 XYZ（m） ([^\n]+)/)[1].split(" / ").map(Number);
      const { lat, lon, h } = geodetic(xyz);
      const grid = await loadGeoidGrid();
      await grid.prefetch(lat, lon);
      const n = grid.query(lat, lon).value;
      const shown = [...document.querySelector("#vertical-result").textContent.matchAll(/([\d.-]+) m/g)].map(m=>Number(m[1]));
      return { expected: [h,n,h-n], shown };
    });
    assert.equal(heights.shown.length, 3);
    heights.expected.forEach((v,i)=>assert.ok(Number.isFinite(v) && Math.abs(v-heights.shown[i])<0.007));
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("EGM2008 水准面"),
    );
    const reference = await page.locator("#geometry-details").textContent();
    assert.match(reference, /满秩位置已校正飞控导航/);
    assert.match(reference, /导航解 XYZ（m）/);
    const enu = await page.locator("#nav-metrics").textContent();
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("STARLINK-35417 · 仅 OCM"),
    );
    if (process.env.EARTH_SCREENSHOT) {
      await page
        .waitForFunction(
          () => document.querySelector("#airspace").dataset.basemap === "ready",
          null,
          { timeout: 5000 },
        )
        .catch(() => {});
      await page.screenshot({ path: process.env.EARTH_SCREENSHOT });
    }
    for (const id of ["fix", "mount", "orbital"]) {
      await page.locator("#" + id).click();
      assert.equal(
        await page.locator("#geometry-details").textContent(),
        reference,
      );
      assert.equal(await page.locator("#nav-metrics").textContent(), enu);
      assert.ok(
        await surface.evaluate((e) => e === document.querySelector("canvas")),
      );
    }
    await page.locator("#epochs button").nth(3).click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#local-inset")
          .textContent.includes("无导航解") &&
        document.querySelector("#nav-metrics").textContent.includes("多个"),
      null,
      { timeout: 150000 },
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /导航解 XYZ（m） 不可用/,
    );
    assert.match(
      await page.locator("#vertical-result").textContent(),
      /正高 H —/,
    );
    await page.locator("#time").evaluate((e) => {
      e.value = 181;
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(() =>
      document
        .querySelector("#coord-frame")
        .textContent.includes("此刻无轨道采样"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /STARLINK/,
    );
    assert.deepEqual(archiveRequests, []);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("same Earth displays only verified raw IQ, then restores the joint flight epoch", async (t) => {
  const fs = require("node:fs"),
    path = require("node:path");
  const dir = path.resolve(__dirname, "../../data"),
    stem = "Starlink_Downlink_IQ_250MSps";
  if (!fs.existsSync(path.join(dir, stem + ".bin")))
    return t.skip("reference IQ not installed");
  const ref = JSON.parse(
    fs.readFileSync(
      path.resolve(__dirname, "../web/reports/reference-flight.json"),
    ),
  ).acquisitions[0];
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage({
        viewport: { width: 1440, height: 900 },
        reducedMotion: "reduce",
      }),
      errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.route("**/reports/reference-flight.json", (route) =>
      route.abort(),
    );
    await page.goto(
      new URL(
        "?view=joint&motion=dynamic&frequencyGHz=12.7&epoch=1",
        process.env.VIEWER_URL || "http://127.0.0.1:8769",
      ).href,
    );
    await page.waitForFunction(() =>
      document.querySelector("#nav-state")?.textContent.includes("5 星"),
    );
    const original = await page.locator("#airspace").elementHandle();
    await page.locator("#flight-tools").click();
    await page.locator("#open-iq").click();
    await page
      .locator("#iq-files")
      .setInputFiles([
        path.join(dir, stem + ".sigmf-meta"),
        path.join(dir, stem + ".bin"),
      ]);
    await page.waitForFunction(
      () => document.querySelector("#iq-count").textContent.startsWith("10 条"),
      null,
      { timeout: 180000 },
    );
    const measuredSpectrum = page.locator("#iq-wave .packet-spectrum");
    await measuredSpectrum.waitFor({ state: "visible" });
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /各天线端口带内同锁不可用/,
    );
    assert.match(
      await measuredSpectrum.textContent(),
      /相对基带功率谱.*-125.*125/,
    );
    assert.doesNotMatch(await measuredSpectrum.textContent(), /GHz/);
    assert.equal(await measuredSpectrum.locator(".spectrum-port").count(), 0);
    await page.getByRole("button", { name: "录波瀑布图", exact: true }).click();
    const waterfall = page.locator("#waterfall");
    await waterfall.locator("canvas").waitFor({state:"visible"});
    assert.match(await waterfall.locator(".wf-source").textContent(), /Starlink_Downlink_IQ_250MSps.bin.*ADC 1.*段起点 UTC 未提供/);
    assert.equal(await waterfall.locator("#waterfall-peak").isVisible(), false);
    assert.equal(await waterfall.locator("#waterfall-method").getAttribute("title"),
      "交错采样窗 SHA-256 " + require("node:crypto").createHash("sha256").update(fs.readFileSync(path.join(dir, stem + ".bin"))).digest("hex"));
    assert.deepEqual(await waterfall.locator("canvas").evaluate(c => [c.width, c.height]), [1024, 500]);
    if (process.env.IMPORTED_WATERFALL_SCREENSHOT)
      await waterfall.screenshot({path:process.env.IMPORTED_WATERFALL_SCREENSHOT});
    await page.keyboard.press("Escape");
    await measuredSpectrum.press("Home");
    assert.match(await measuredSpectrum.textContent(), /-125\.000000 MHz/);
    assert.ok(
      await original.evaluate(
        (c) =>
          c === document.querySelector("canvas") &&
          document.querySelectorAll("canvas").length === 1,
      ),
    );
    assert.equal(await page.locator("#vertical-result").isVisible(), false);
    assert.ok(
      (await page.locator("#iq-digests code").textContent()).includes(
        ref.dataset.dataset_sha512,
      ),
    );
    for (const [i, r] of ref.segments[0].verified_code5_records.entries()) {
      await page.locator("#iq-record").selectOption(String(i));
      assert.match(
        await page.locator("#iq-utc").textContent(),
        new RegExp(r.message_utc.replaceAll(".", "\\.")),
      );
      assert.match(
        await page.locator("#iq-evidence").textContent(),
        new RegExp(r.satellite_position_ecef_m[0].toFixed(2)),
      );
    }
    await page.waitForFunction(() =>
      document.querySelector("#sat-labels").textContent.includes("31848"),
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /地面向量 · H3 波束中心/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /匹配分辨率 6、7、8、9、10、11、12、13、14、15/,
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /无人机/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 0\/4/);
    assert.ok(await page.locator("#iq-wave").isVisible());
    if (process.env.IQ_SCREENSHOT)
      await page.screenshot({ path: process.env.IQ_SCREENSHOT });
    const meta = {
      global: {
        "core:version": "1.2.6",
        "core:datatype": "ci16_le",
        "core:sample_rate": 250000000,
        "core:sha512": "a".repeat(128),
      },
      captures: [],
      annotations: [],
    };
    await page.locator("#iq-files").setInputFiles([
      {
        name: "bad.sigmf-meta",
        mimeType: "application/json",
        buffer: Buffer.from(JSON.stringify(meta)),
      },
      {
        name: "bad.sigmf-data",
        mimeType: "application/octet-stream",
        buffer: Buffer.alloc(16),
      },
    ]);
    await page.waitForFunction(() =>
      document.querySelector("#iq-status").textContent.includes("接收失败"),
    );
    assert.equal(await page.locator("#iq-record option").count(), 0);
    assert.equal(await page.locator("#sat-labels").textContent(), "");
    await page.locator("#close-iq").click();
    await page.waitForFunction(() =>
      document.querySelector("#sat-labels").textContent.includes("无人机"),
    );
    assert.match(await page.locator("#nav-utc").textContent(), /飞行 60 s/);
    assert.equal(
      await original.evaluate((c) => c === document.querySelector("canvas")),
      true,
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("raw capture entry works without a virtual OCM case", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage();
    await page.route("**/navigation-case.json", (r) => r.abort());
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL || "http://127.0.0.1:8769",
      ).href,
    );
    await page.locator("#iq-files").waitFor({ state: "visible" });
    await page.locator("#iq-files").setInputFiles([
      {
        name: "empty.sigmf-meta",
        mimeType: "application/json",
        buffer: Buffer.from(
          JSON.stringify({
            global: {
              "core:version": "1.2.6",
              "core:datatype": "ci16_le",
              "core:sample_rate": 250000000,
            },
            captures: [],
            annotations: [],
          }),
        ),
      },
      {
        name: "empty.sigmf-data",
        mimeType: "application/octet-stream",
        buffer: Buffer.alloc(16),
      },
    ]);
    await page.waitForFunction(() =>
      document.querySelector("#iq-count").textContent.startsWith("0 条"),
    );
    assert.match(
      await page.locator("#iq-status").textContent(),
      /未提供参考摘要/,
    );
    assert.equal(await page.locator("#sat-labels").textContent(), "");
    assert.equal(await page.locator("#iq-wave").isVisible(), false);
    assert.equal(await page.locator("#use-geoid").isVisible(), true);
    let referenceRequests = 0;
    await page.route("**/reference-waterfall.bin", (route) => {
      referenceRequests++;
      return route.abort();
    });
    const waterfall = page.getByRole("dialog", {name: "原始 IQ 瀑布图"});
    const openWaterfall = page.getByRole("button", {name: "录波瀑布图", exact: true});
    await openWaterfall.click();
    await waterfall.getByText(/本窗只有 4 个连续复样点/).waitFor();
    assert.match(await waterfall.locator(".wf-source").textContent(), /empty.sigmf-data/);
    assert.equal(await waterfall.locator("#waterfall-figure").isVisible(), false);
    await page.keyboard.press("Escape");

    // Two short diagnostic acquisition segments on one disk, with a gap on the ADC counter.
    const start = 9007199254741009n, counts = [2503, 1000];
    const samples = Buffer.alloc((counts[0] + counts[1]) * 8);
    for (let i = 0; i < counts[0]; i++) samples.writeInt16LE(64, 8 * i + 4);
    const metadata = JSON.stringify({
      global: {"core:version":"1.2.6", "core:datatype":"ci16_le", "core:offset":"START",
        "core:num_channels":2, "core:sample_rate":250000000},
      captures: [{"core:sample_start":"START", "core:global_index":0,
        "core:datetime":"2025-01-01T00:00:00Z", "core:frequency":12000000000},
        {"core:sample_start":"SECOND", "core:global_index":counts[0] + 17}], annotations: [],
    }).replaceAll('"START"', String(start)).replace('"SECOND"', String(start + BigInt(counts[0])));
    await page.locator("#iq-files").setInputFiles([
      {name:"gap.sigmf-meta", mimeType:"application/json", buffer:Buffer.from(metadata)},
      {name:"gap.sigmf-data", mimeType:"application/octet-stream", buffer:samples},
    ]);
    await page.locator("#iq-evidence").getByText("gap.sigmf-data").waitFor();
    await openWaterfall.click();
    await waterfall.locator("#waterfall-limits").getByText("零功率", {exact:true}).waitFor();
    assert.match(await waterfall.locator(".wf-source").textContent(), /ADC 1.*2025-01-01T00:00:00Z/);
    await waterfall.getByLabel("采集通道").selectOption("1");
    await waterfall.getByText(/0\.000 MHz · -19\.62 dB/).waitFor();
    assert.match(await waterfall.locator("#waterfall-method").textContent(), /窗尾 3 个样点/);
    assert.match(await waterfall.locator("#waterfall-cell").textContent(), /9007199254741009, 9007199254742009/);
    assert.equal(await waterfall.locator("#subcarriers").isVisible(), false);
    await waterfall.getByLabel("采样窗口").selectOption("1");
    await waterfall.locator("#waterfall-limits").getByText("零功率", {exact:true}).waitFor();
    assert.match(await waterfall.locator(".wf-source").textContent(), /ADC 2.*段起点 UTC 未提供.*段前缺失 17/);
    assert.doesNotMatch(await waterfall.locator(".wf-source").textContent(), /2025|12000000000/);
    assert.equal(await waterfall.locator("canvas").evaluate((c) => c.height), 1);
    await page.keyboard.press("Escape");
    assert.equal(referenceRequests, 0);
    assert.equal(await page.locator("#sat-labels").textContent(), "");
    assert.match(await page.locator("#iq-fix").textContent(), /秩 0\/4/);
    const corrupt = metadata.replace('"core:version"', '"core:sha512":"' + "0".repeat(128) + '","core:version"');
    await page.locator("#iq-files").setInputFiles([
      {name:"gap.sigmf-meta", mimeType:"application/json", buffer:Buffer.from(corrupt)},
      {name:"gap.sigmf-data", mimeType:"application/octet-stream", buffer:samples},
    ]);
    await page.locator("#iq-status").filter({hasText: /接收失败/}).waitFor();
    await openWaterfall.click();
    await waterfall.getByText(/当前没有已完成校验的 SigMF 采样窗/).waitFor();
    assert.equal(await waterfall.locator("#waterfall-figure").isVisible(), false);
    assert.equal(referenceRequests, 0);
  } finally {
    await browser.close();
  }
});

test("the globe preserves decoded locks but clears positions for invalid or reversed latch UTCs", async () => {
  const { readFileSync } = require("node:fs");
  const path = require("node:path");
  const input = JSON.parse(
    readFileSync(
      path.join(__dirname, "../web/reports/four-code5-diagnostic.json"),
    ),
  );
  const original = input.snapshots[0];
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    const files = page.locator("#iq-files");
    await page.waitForFunction(
      () => typeof document.querySelector("#iq-files")?.onchange === "function",
    );
    const load = (tags) => {
      input.snapshots = tags.map((utc, i) => {
        const row = structuredClone(original);
        row.utc = utc;
        row.tick = 100 + i;
        row.height_constraint.tick = row.tick;
        for (const c of row.channels)
          if (c.corrected_range) c.corrected_range.tick = row.tick;
        return row;
      });
      return files.setInputFiles({
        name: "diagnostic-clock.json",
        mimeType: "application/json",
        buffer: Buffer.from(JSON.stringify(input)),
      });
    };
    const labels = page.locator("#sat-labels");
    await load([original.utc]);
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("机载天线导航解"),
    );
    for (const [tags, reason] of [
      [["2026-11-29T13:42:60Z"], "无效的 UTC 日期或秒标签"],
      [
        ["2026-11-29T13:42:42.000000001Z", original.utc],
        "UTC 与同一接收机计数的先后顺序矛盾",
      ],
    ]) {
      await load(tags);
      await page.waitForFunction(
        (reason) =>
          document.querySelector("#iq-evidence")?.textContent.includes(reason),
        reason,
      );
      assert.match(
        await page.locator("#phase").textContent(),
        /带内锁定 5 颗 · 锁存 UTC 不可用/,
      );
      assert.match(await labels.textContent(), /仅广播星位/);
      assert.doesNotMatch(
        await labels.textContent(),
        /机载天线导航解|参与测距|搜索起点/,
      );
      if (process.env.CLOCK_ORDER_SCREENSHOT && tags.length === 2)
        await page.screenshot({ path: process.env.CLOCK_ORDER_SCREENSHOT });
    }
    await load([original.utc]);
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("机载天线导航解"),
    );
    assert.doesNotMatch(
      await page.locator("#phase").textContent(),
      /锁存 UTC 不可用/,
    );
  } finally {
    await browser.close();
  }
});

test("the globe distinguishes five receiver locks from the locks at each physical antenna input", async () => {
  const fs = require("node:fs"),
    path = require("node:path");
  const raw = fs.readFileSync(
    path.resolve(__dirname, "../web/reports/four-code5-diagnostic.json"),
    "utf8",
  );
  // Preserve the original 64-bit hardware counter when adding test-only wiring.
  let index = 0;
  const routed = raw.replace(/"channel_id":/g, () => {
    const port = index++ < 3 ? "机顶" : "机侧";
    return (
      '"antenna_input":' +
      JSON.stringify({
        port_id: port,
        source: "diagnostic RF switch at this latch",
      }) +
      ',"channel_id":'
    );
  });
  assert.equal(index, 5);
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    const files = page.locator("#iq-files");
    await files.waitFor({ state: "visible" });
    const load = (body) =>
      files.setInputFiles({
        name: "test-only-routing.json",
        mimeType: "application/json",
        buffer: Buffer.from(body),
      });
    const labels = page.locator("#sat-labels");
    const evidence = page.locator("#iq-evidence");
    await load(routed);
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("带内端口 机侧"),
    );
    assert.match(
      await evidence.textContent(),
      /诊断天线端口 机顶 · 带内同锁3 颗 · fleet 0、1、2/,
    );
    assert.match(
      await evidence.textContent(),
      /诊断天线端口 机侧 · 带内同锁2 颗 · fleet 3、4/,
    );
    assert.match(await evidence.textContent(), /诊断带内锁定5 颗/);
    assert.match(await evidence.textContent(), /诊断单端口带内四星未达到/);
    assert.match(await evidence.textContent(), /整机带内四星接收条件已证实/);
    assert.match(await evidence.textContent(), /伪距参考点缺项/);
    assert.doesNotMatch(
      await evidence.textContent(),
      /联合解采用的 Code 5 伪距 · 锁存端口/,
    );
    assert.doesNotMatch(await labels.textContent(), /机载天线导航解/);
    if (process.env.ANTENNA_PORT_SCREENSHOT)
      await page.screenshot({ path: process.env.ANTENNA_PORT_SCREENSHOT });
    const corrected = routed
      .replace(
        /"corrected_range": \{/g,
        '"corrected_range": {"phase_centre_id":"test reference",',
      )
      .replace(
        '"schema":',
        '"antenna_phase_centre_id":"test reference","schema":',
      );
    await load(corrected);
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("机载天线导航解"),
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    assert.match(await labels.textContent(), /参与测距[^\n]*带内端口 机侧/);
    assert.match(
      await evidence.textContent(),
      /联合解采用的 Code 5 伪距 · 锁存端口机顶 3 颗（fleet 0、1、2） · 机侧 1 颗（fleet 3）/,
    );
    await page
      .getByRole("button", { name: "查看 fleet 3 的日志伪距依据" })
      .click();
    const inspector = page.locator("#range-inspector");
    await inspector.waitFor({ state: "visible" });
    assert.match(
      await inspector.textContent(),
      /伪距通道的锁存端口机侧接线依据diagnostic RF switch at this latch伪距归算相位中心test reference/,
    );
    if (process.env.RANGE_PORT_SCREENSHOT)
      await page.screenshot({ path: process.env.RANGE_PORT_SCREENSHOT });
    await page.keyboard.press("Escape");
    await load(corrected.replace('"source":"diagnostic RF switch at this latch"', '"source":null'));
    await page.waitForFunction(() =>
      document.querySelector("#iq-evidence")?.textContent.includes("端口未核实（fleet 0）"),
    );
    await page.getByRole("button", { name: "查看 fleet 0 的日志伪距依据" }).click();
    assert.match(await inspector.textContent(), /伪距通道的锁存端口未核实 · 端口标识或接线来源缺失/);
    await page.keyboard.press("Escape");
    await load(raw);
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-evidence")
          ?.textContent.includes("缺少锁存时各跟踪通道的天线接线记录") &&
        document
          .querySelector("#sat-labels")
          ?.textContent.includes("机载天线导航解") &&
        !document.querySelector("#sat-labels").textContent.includes("带内端口"),
    );
    assert.doesNotMatch(await labels.textContent(), /带内端口/);
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    assert.match(
      await evidence.textContent(),
      /联合解采用的 Code 5 伪距 · 锁存端口端口未核实（fleet 0、1、2、3）/,
    );
  } finally {
    await browser.close();
  }
});

test("the globe links a hardware PSS counter to its selected original ADC lane", async (t) => {
  if (
    !require("node:fs").existsSync(
      require("node:path").resolve(
        __dirname,
        "../../data/Starlink_Downlink_IQ_250MSps.bin",
      ),
    )
  )
    return t.skip("reference IQ not installed");
  const { adcPoseFixture, diagnosticRecordedPacketRange, file } = await import(
    "./flight-inputs.mjs"
  );
  const { locks, bytes, metadata, telemetry } = adcPoseFixture({ withLatch: true });
  const latch = locks.snapshots[0];
  latch.channels[0].corrected_range = diagnosticRecordedPacketRange(
    latch.channels[0],
    latch.tick,
  );
  const log = file("clock.json", locks);
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    await page.locator("#iq-files").setInputFiles([
      {
        name: "four.sigmf-meta",
        mimeType: "application/json",
        buffer: metadata,
      },
      {
        name: "four.sigmf-data",
        mimeType: "application/octet-stream",
        buffer: bytes,
      },
      {
        name: log.name,
        mimeType: "application/json",
        buffer: Buffer.from(await log.arrayBuffer()),
      },
      {
        name: "flight.json",
        mimeType: "application/json",
        buffer: Buffer.from(await file("flight.json", telemetry).arrayBuffer()),
      },
    ]);
    await page
      .locator("#evidence-kind")
      .selectOption("lock", { timeout: 120000 });
    const hit = page
      .locator("#iq-evidence button")
      .filter({ hasText: "接收 tick 125000" });
    await hit.waitFor({ timeout: 120000 });
    assert.equal(await hit.count(), 1);
    assert.match(await hit.textContent(), /ADC 2.*9007199254866199/);
    assert.match(await page.locator("#iq-evidence").textContent(), /通道 A 峰至锁存位移5\.000 m · 间隔 50000000 tick/);
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /已配对伪距首末峰间隔不可用 · 需要两颗不同卫星的伪距与原始样点配对/,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("诊断遥测天线 · tick 125000 · fleet 31848"),
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /fleet 31848.*接收 tick 125000/,
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解/,
    );
    if (process.env.ADC_CLOCK_SCREENSHOT)
      await page.screenshot({ path: process.env.ADC_CLOCK_SCREENSHOT });
    await page
      .getByRole("button", { name: "查看 fleet 31848 的日志伪距依据" })
      .click();
    const rangePanel = page.locator("#range-inspector");
    await rangePanel.waitFor({ state: "visible" });
    assert.match(
      await rangePanel.textContent(),
      /诊断日志伪距.*550000\.000 m · 1σ 2\.000 m/s,
    );
    assert.match(await rangePanel.textContent(), /ADC 2 · 接收 tick 125000/);
    await rangePanel.getByRole("button", { name: "查看对应的原始 IQ" }).click();
    await rangePanel.waitFor({ state: "hidden" });
    await page
      .locator("#iq-record option:checked")
      .waitFor({ state: "attached" });
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-evidence")
        .textContent.includes("已核对同步峰 · 通道 A"),
    );
    assert.match(
      await page.locator("#iq-record option:checked").textContent(),
      /ADC 2/,
    );
    await page.getByRole("button", {name: "录波瀑布图", exact: true}).click();
    const spectrumDialog = page.locator("#waterfall");
    await spectrumDialog.locator("canvas").waitFor({state: "visible"});
    assert.equal(await spectrumDialog.getByLabel("采集通道").inputValue(), "1");
    assert.match(await spectrumDialog.locator(".wf-source").textContent(), /four.sigmf-data · ADC 2/);
    await page.keyboard.press("Escape");
    await page.locator("#replay-wave").waitFor({ state: "visible" });
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("诊断遥测天线 · 同步峰 tick 125000"),
    );
    assert.match(
      await page.locator("#local-inset").textContent(),
      /机体轴.*天线轴.*相位中心 1σ/,
    );
    assert.match(await page.locator("#inset-caption").textContent(), /峰至锁存位移 5\.000 m/);
    assert.match(await page.locator("#inset-caption").textContent(), /锁存位置 1σ/);
    assert.match(await page.locator("#sat-labels").textContent(), /锁存天线 · tick 50125000/);
    assert.match(await page.locator("#iq-fix").textContent(), /伪距观测秩 0/);
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /诊断日志校正伪距.*diagnostic timing contract.*test assumption/s,
    );
    if (process.env.PSS_TELEMETRY_SCREENSHOT)
      await page.screenshot({ path: process.env.PSS_TELEMETRY_SCREENSHOT });
    await page.locator("#iq-record").selectOption({
      label: (await page.locator("#iq-record option").allTextContents()).find(
        (v) => v.includes("ADC 1"),
      ),
    });
    await page.waitForFunction(
      () =>
        !document
          .querySelector("#iq-evidence")
          .textContent.includes("已核对同步峰 · 通道 A"),
    );
    await page.waitForFunction(
      () =>
        !document
          .querySelector("#sat-labels")
          .textContent.includes("诊断遥测天线") &&
        document.querySelector("#evidence-heights").hidden,
    );
    assert.doesNotMatch(
      await page.locator("#iq-evidence").textContent(),
      /诊断日志校正伪距/,
    );
    assert.doesNotMatch(await page.locator("#sat-labels").textContent(), /锁存天线 · tick/);
  } finally {
    await browser.close();
  }
});

test("missing globe mesh preserves EGM2008 heights from the full-resolution model", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage({ reducedMotion: "reduce" });
    await page.route("**/egm2008/surface.f32le", (r) => r.abort());
    await page.goto(
      new URL(
        "?view=joint&motion=dynamic&frequencyGHz=12.7&epoch=1",
        process.env.VIEWER_URL || "http://127.0.0.1:8769",
      ).href,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#vertical-result")
        ?.textContent.includes("42.82 m"),
    );
    assert.equal(await page.locator("#use-geoid").isDisabled(), true);
    assert.equal(await page.locator("#use-geoid").isChecked(), false);
    assert.match(await page.locator("#nav-metrics").textContent(), /秩 4\/4/);
  } finally {
    await browser.close();
  }
});

test("local source files drive the shared globe, a paired lock and the supplied pose covariance", async () => {
  const { testInputs, ocmText, file } = await import("./flight-inputs.mjs");
  const { telemetry, locks } = testInputs();
  const descriptor = async (f) => ({
    name: f.name,
    mimeType: "application/octet-stream",
    buffer: Buffer.from(await f.arrayBuffer()),
  });
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage({
        viewport: { width: 1440, height: 900 },
        reducedMotion: "reduce",
      }),
      errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL || "http://127.0.0.1:8769",
      ).href,
    );
    const selector = page.locator("#iq-files");
    await selector.waitFor({ state: "visible" });
    await selector.setInputFiles(
      await Promise.all(
        [
          file("track.json", telemetry),
          file("locks.json", locks),
          file("state.txt", ocmText),
        ].map(descriptor),
      ),
    );
    await page.waitForFunction(() =>
      document.querySelector("#sat-labels").textContent.includes("飞控遥测"),
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /同刻锁定1 颗/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /STARLINK-31848 · 同刻轨道几何当地仰角 [-\d.]+° · 真北方位 [\d.]+°/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /STARLINK-31848[^·]* · [^\n]*当地仰角/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /STARLINK-31848/,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("EGM2008 水准面"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /导航位置/,
    );
    await page.locator("#inspect-height").click();
    await page.waitForFunction(() =>
      /天线轴.*1σ/.test(document.querySelector("#local-inset").textContent),
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 0\/4/);
    assert.equal(await page.locator("canvas").count(), 1);
    await page.locator("#evidence-kind").selectOption("lock");
    await page.locator("#evidence-index").fill("1");
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-evidence")
          .textContent.includes("同刻锁定0 颗") &&
        !document.querySelector("#sat-labels").textContent,
    );
    assert.equal(await page.locator("#evidence-heights").isVisible(), false);
    assert.equal(await page.locator("#inspect-height").isVisible(), false);
    await page.locator("#evidence-kind").selectOption("orbit");
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("STARLINK-31848"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /相位中心/,
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("current flight exports both SigMF files and recomputes the original five-star fix solely from replayed IQ", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage({
        viewport: { width: 1440, height: 900 },
        reducedMotion: "reduce",
      }),
      errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(
      new URL(
        "?view=joint&motion=dynamic&frequencyGHz=12.7&epoch=1",
        process.env.VIEWER_URL || "http://127.0.0.1:8769",
      ).href,
    );
    await page.waitForFunction(() =>
      document.querySelector("#nav-state")?.textContent.includes("5 星"),
    );
    const original = await page.locator("canvas").elementHandle();
    await page.locator("#flight-tools").click();
    await page.getByText("选择接收通道", { exact: true }).click();
    const uploads = [];
    for (const id of ["save-gate-meta", "save-gate-iq"]) {
      const [download] = await Promise.all([
        page.waitForEvent("download"),
        page.locator("#" + id).click(),
      ]);
      uploads.push({
        name: download.suggestedFilename(),
        buffer: require("node:fs").readFileSync(await download.path()),
        mimeType: "application/octet-stream",
      });
    }
    await page.locator("#open-iq").click();
    await page.locator("#iq-files").setInputFiles(uploads);
    const matches = () =>
      document
        .querySelector("#iq-count")
        .textContent.includes("虚拟 IQ 重算 · 接收 5 星");
    await page.waitForFunction(matches);
    assert.match(
      await page.locator("#flight-evidence-details pre").textContent(),
      /iq_frequency_shift_hz_bounds/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    await page.waitForFunction(() =>
      document
        .querySelector("#evidence-heights")
        .textContent.includes("42.82 m"),
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /虚拟 IQ · 联合导航解/,
    );
    const recordedChannels = JSON.parse(uploads[0].buffer).global[
      "core:num_channels"
    ];
    assert.ok(recordedChannels >= 5);
    assert.equal(
      await page.locator("#replay-wave svg text").count(),
      recordedChannels,
    );
    assert.ok(
      await original.evaluate((c) => c === document.querySelector("canvas")),
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("EGM2008 水准面"),
    );
    assert.match(await page.locator("#sat-labels").textContent(), /WGS84 椭球/);
    if (process.env.GATE_SCREENSHOT)
      await page.screenshot({ path: process.env.GATE_SCREENSHOT });
    await page.locator("#inspect-height").click();
    await page.waitForFunction(() =>
      document.querySelector("#local-inset").textContent.includes("导航解 1σ"),
    );
    await page.locator("#close-iq").click();
    await page.locator("#epochs button").nth(8).click();
    await page.waitForFunction(() =>
      document.querySelector("#nav-state").textContent.includes("2 星"),
    );
    await page.locator("#replay-gate").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-count")
        .textContent.includes("虚拟 IQ 重算 · 接收 2 星"),
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 2\/4/);
    assert.equal(await page.locator("#evidence-heights").isVisible(), false);
    assert.equal(await page.locator("#inspect-height").isVisible(), false);
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /联合导航解/,
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("globe draws the current body attitude at receiver close and the earlier attitude in the emission snapshot", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage();
    await page.goto(
      new URL(
        "/reports/flight-model.mjs",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    const states = await page.evaluate(async () => {
      const { mission, scenario, sample } = await import("./flight-model.mjs");
      const { renderer } = await import("./flight-renderer.mjs");
      const { tangentFrame } = await import("./navigation.mjs");
      const archive = await (await fetch("./navigation-case.json")).json();
      const canvas = document.body.appendChild(
        document.createElement("canvas"),
      );
      const gl = canvas.getContext("webgl", { alpha: true, antialias: true });
      const draw = gl.drawArrays.bind(gl);
      const scene = renderer(canvas);
      scene.earthFrame(tangentFrame(archive.anchor_ecef_m));
      const program = gl.getParameter(gl.CURRENT_PROGRAM);
      const basis = gl.getUniformLocation(program, "basis");
      const stretch = gl.getUniformLocation(program, "stretch");
      let drawn;
      gl.drawArrays = (mode, first, count) => {
        const size = gl.getUniform(program, stretch);
        // Only the schematic aircraft uses a uniform sub-unit scale among the globe triangles.
        if (
          mode === gl.TRIANGLES &&
          size[0] > 0 &&
          size[0] < 1 &&
          size.every((v) => v === size[0])
        )
          drawn = Array.from(gl.getUniform(program, basis));
        draw(mode, first, count);
      };
      const flight = mission(scenario);
      const utc0 = Date.parse(archive.epochs[0].utc);
      const tx = sample(
        flight,
        (Date.parse(archive.epochs[1].utc) - utc0) / 1000,
      );
      const current = sample(
        flight,
        tx.t +
          archive.broadcast.sample_count / archive.broadcast.sample_rate_hz,
      );
      const event = {
        code5Mode: true,
        t: tx.t,
        truth: tx,
        availableAt: current.t,
        observations: [],
        satelliteStates: [],
      };
      const camera = { mode: "orbital", pitch: 1.17, yaw: -1.04, zoom: 1 };
      scene.frame(flight, current, camera, [event]);
      const live = drawn;
      drawn = null;
      scene.frame(flight, tx, { ...camera, snapshotOnly: true }, [event]);
      return {
        live,
        snapshot: drawn,
        current: current.basis.flat().map(Math.fround),
        tx: tx.basis.flat().map(Math.fround),
      };
    });
    assert.notDeepEqual(states.tx, states.current);
    assert.deepEqual(states.live, states.current);
    assert.deepEqual(states.snapshot, states.tx);
  } finally {
    await browser.close();
  }
});

test("one start flies the joint mission, incorporates Starlink fixes, then coasts through rank loss", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    // Inspect the metric navigation trail submitted to WebGL, independently
    // of the legend or status text. The unit 1σ glyph shares its colour.
    await page.addInitScript(() => {
      const gl = WebGLRenderingContext.prototype,
        paths = new WeakMap();
      const bind = gl.bindBuffer,
        upload = gl.bufferData,
        draw = gl.drawArrays;
      const stretchUniforms = new WeakSet();
      const uniformLocation = gl.getUniformLocation,
        setVector = gl.uniform3fv;
      let bound, scale;
      gl.getUniformLocation = function (program, name) {
        const loc = uniformLocation.call(this, program, name);
        if (name === "stretch" && loc) stretchUniforms.add(loc);
        return loc;
      };
      gl.uniform3fv = function (loc, value) {
        if (stretchUniforms.has(loc)) scale = value[0];
        return setVector.call(this, loc, value);
      };
      gl.bindBuffer = function (target, buffer) {
        if (target === this.ARRAY_BUFFER) bound = buffer;
        return bind.call(this, target, buffer);
      };
      gl.bufferData = function (target, data, usage) {
        if (
          target === this.ARRAY_BUFFER &&
          bound &&
          data instanceof Float32Array &&
          data.length >= 18 &&
          Math.hypot(data[0], data[1], data[2]) > 2 &&
          data[3] === 1 &&
          Math.abs(data[4] - 0.77) < 1e-6 &&
          Math.abs(data[5] - 0.28) < 1e-6
        )
          paths.set(bound, data.length / 9);
        return upload.call(this, target, data, usage);
      };
      gl.drawArrays = function (mode, first, count) {
        if (paths.has(bound) && mode === this.LINES) {
          window.flightTrailDraw ??= {};
          window.flightTrailDraw[scale] = { count, total: paths.get(bound) };
        }
        return draw.call(this, mode, first, count);
      };
    });
    await page.goto(new URL("?selection=pinned", process.env.VIEWER_URL || "http://127.0.0.1:8769/").href);
    const canvas = await page.locator("#airspace").elementHandle();
    const start = page.getByRole("button", { name: "开始飞行", exact: true });
    await start.waitFor();
    assert.equal(await page.locator("#flight-trail-key").isVisible(), false);
    for (const id of [
      "flight-settings",
      "follow",
      "orbital",
      "open-iq",
      "next-fix",
    ])
      assert.equal(await page.locator("#" + id).isVisible(), false);
    await start.click();
    await page.waitForFunction(
      () => Number.parseFloat(document.querySelector("#alt").textContent) > 1,
      null,
      { timeout: 90000 },
    );
    assert.equal(await page.locator("#play").textContent(), "暂停");
    // This replay checks the canonical zero-processing-delay flight against
    // its exact reference distances. Give the receiver time to process the
    // first airborne windows before traversing their simulated close times.
    await page.locator("#play").click();
    await page.waitForFunction(() =>
      Number(document.querySelector("#epoch-summary").textContent.match(/已校验 (\d+)/)?.[1]) >= 3,
      null, { timeout: 300000 });
    await page.locator("#rate").selectOption("12");
    await page.locator("#play").click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#guidance-state")
          .textContent.includes("Starlink 已校正"),
      null,
      { timeout: 90000 },
    );
    await page.locator("#play").click();
    // Inspect the recorded solution at window close. Playback can already
    // be several seconds past the fixed rays when the button receives focus.
    const times = await page.locator("#geometry-details").textContent();
    const close = Number(times.match(/采样窗结束时刻（飞行秒） ([\d.]+)/)[1]);
    await page.locator("#time").evaluate((e, value) => {
      e.value = String(value);
      e.dispatchEvent(new Event("input"));
    }, close);
    await page.waitForFunction(
      () =>
        document.querySelector("#clock").textContent.startsWith("60.0 /") &&
        document
          .querySelector("#guidance-state")
          .textContent.includes("0 秒前") &&
        document
          .querySelector("#sat-labels")
          .textContent.includes("接收来向 · 60 s"),
    );
    assert.match(
      await page.locator("#local-inset").textContent(),
      /单天线 Code 5 · 飞行 60 s · 5 星/,
    );
    assert.match(
      await page.locator("#antenna-reception").textContent(),
      /模拟单天线已解码 5 个 fleet/,
    );
    assert.match(
      await page.locator("#guidance-state").textContent(),
      /位置修正 0.50 m[\s\S]*飞控位置 1σ 半轴 1.60 \/ 1.28 \/ 0.72 m/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /接收来向 · 60 s/,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#vertical-result")
        .textContent.includes("正高 H 43.42 m"),
    );
    assert.match(await page.locator("#nav-coordinate").innerText(), /° N.*° W/);
    assert.match(await page.locator("#sat-labels").textContent(), /机载天线/);
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /H3 波束中心 · 搜索起点/,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /H3 中心至模拟天线相位中心的三维距离 20\.01 m/,
    );
    assert.match(
      await page.locator("#airborne-reception").textContent(),
      /已飞空中窗 1 · 四星以上解码 1 · 四星以上测距 1 · 唯一定位 1.*1 窗三维 RMS · H3 20\.01 m · 联合解 2\.60 m/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /Code 5 伪距解 · 天线相位中心/,
    );
    if (process.env.MISSION_SCREENSHOT)
      await page.screenshot({ path: process.env.MISSION_SCREENSHOT });
    // Changing an angular sensitivity bound while the following IQ window
    // is pending preserves the existing epoch buttons and their captured data.
    await page.locator("#flight-tools").click();
    await page.locator("input[name=attitudeBoundDeg]").fill("2");
    const preserved = await page.evaluate(() => {
      const button = document.querySelector("#epochs button"),
        summary = document.querySelector("#epoch-summary").textContent;
      document.querySelector("#settings").requestSubmit();
      return (
        button.isConnected &&
        document.querySelector("#epoch-summary").textContent === summary
      );
    });
    assert.ok(preserved);
    await page.waitForFunction(() =>
      document.querySelector("#pose-reception").textContent.includes("≤ 2°"),
    );
    await page.locator("#flight-tools").click();
    await page.locator("#guidance-details").evaluate((e) => {
      e.parentElement.open = true;
    });
    await page.waitForFunction(() =>
      document
        .querySelector("#guidance-details")
        .textContent.includes("状态协方差"),
    );
    const stateDetails = await page.locator("#guidance-details").textContent();
    assert.match(stateDetails, /位置与速度联合更新/);
    assert.match(stateDetails, /该次速度修正 ENU/);
    await page.locator("#time").evaluate((e) => {
      e.value = "481";
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(
      () =>
        document
          .querySelector("#guidance-state")
          .textContent.includes("距上次校正 360 秒") &&
        document.querySelector("#nav-utc").textContent.includes("飞行 480 s") &&
        document.querySelector("#nav-state").textContent.includes("0 星"),
      null,
      { timeout: 240000 },
    );
    assert.equal(await page.locator("#nav-coordinate").isVisible(), false);
    const coastAxes = (
      await page.locator("#guidance-state").textContent()
    ).match(/1σ 半轴 ([\d.]+) \/ ([\d.]+) \/ ([\d.]+) m/);
    assert.ok(
      coastAxes && Number(coastAxes[1]) > 10 && Number(coastAxes[3]) > 3,
    );
    assert.equal(await page.locator("#flight-trail-key").isVisible(), true);
    assert.match(
      await page.locator("#guidance-state").textContent(),
      /飞控距模拟机体 8\.04 m/,
    );
    const trail = await page.evaluate(() => window.flightTrailDraw);
    for (const scale of [1, 1e-6])
      assert.ok(
        trail[scale].count > 2 && trail[scale].count < trail[scale].total,
      );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /Code 5 伪距解|H3 波束中心/,
    );
    if (process.env.COAST_SCREENSHOT)
      await page.screenshot({ path: process.env.COAST_SCREENSHOT });
    assert.match(
      await page.locator("#nav-state").textContent(),
      /单天线 Code 5 0 星 · 无定位解/,
    );
    assert.match(
      await page.locator("#local-inset").textContent(),
      /飞行 480 s · 0 星/,
    );
    assert.match(
      await page.locator("#vertical-result").textContent(),
      /正高 H —/,
    );
    await page.waitForFunction(
      () =>
        document
          .querySelector("#epoch-summary")
          .textContent.includes("已校验 11 / 11 窗"),
      null,
      { timeout: 150000 },
    );
    assert.deepEqual(
      await page.locator("#epochs button").allTextContents(),
      [5, 5, 5, 4, 4, 2, 2, 1, 0, 0, 0].map((n) => n + " 星"),
    );
    assert.match(
      await page.locator("#epoch-summary").textContent(),
      /空中校正 2 次/,
    );
    await page.locator("#time").evaluate((e) => {
      e.value = "181";
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(() =>
      document.querySelector("#nav-metrics").textContent.includes("多个"),
    );
    assert.match(
      await page.locator("#airborne-reception").textContent(),
      /已飞空中窗 3 · 四星以上解码 3 · 四星以上测距 3 · 唯一定位 2.*同参考 2 窗三维 RMS · H3 56\.28 m · 联合解 4\.05 m/,
    );
    if (process.env.AIRBORNE_SUMMARY_SCREENSHOT)
      await page.screenshot({ path: process.env.AIRBORNE_SUMMARY_SCREENSHOT });
    assert.match(
      await page.locator("#guidance-state").textContent(),
      /距上次校正 60 秒/,
    );
    assert.equal(await page.locator("#nav-coordinate").isHidden(), true);
    assert.match(await page.locator("#pose-reception").textContent(), /≤ 2°/);
    if (process.env.FOUR_BRANCH_TRAIL_SCREENSHOT)
      await page.screenshot({ path: process.env.FOUR_BRANCH_TRAIL_SCREENSHOT });
    await page.locator("#flight-tools").click();
    await page.locator("input[name=attitudeBoundDeg]").fill("5");
    await page.locator("#apply-joint").click();
    assert.match(
      await page.locator("#epoch-summary").textContent(),
      /已校验 11 \/ 11 窗/,
    );
    await page.locator("#mount").click();
    await page.locator("#epochs button").nth(1).click();
    await page.waitForFunction(() =>
      document.querySelector("#sat-labels").textContent.includes("姿态转角界"),
    );
    assert.match(
      await page.locator("#pose-reception").textContent(),
      /模型通过 \d+–\d+ 星/,
    );
    await page.locator("#flight-tools").click();
    assert.equal(await page.locator("#flight-settings").isVisible(), false);
    assert.ok(
      await canvas.evaluate((el) => el === document.querySelector("canvas")),
    );
    await page.setViewportSize({ width: 390, height: 844 });
    assert.equal(await page.locator("#play").isVisible(), true);
    assert.ok(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    assert.deepEqual(errors, []);
    // A change to a physical IQ input still starts a fresh acquisition.
    await page.locator("#flight-tools").click();
    await page.locator("input[name=rangeSigma]").fill("2.75");
    await page.locator("#apply-joint").click();
    assert.match(
      await page.locator("#epoch-summary").textContent(),
      /已校验 0 \/ 11 窗/,
    );
  } finally {
    await browser.close();
  }
});

test("the flight reports a missing Doppler lane and withholds a four-range ambiguous correction", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage();
    await page.route("**/reports/navigation-case.json", async (route) => {
      const upstream = await route.fetch(),
        payload = await upstream.json();
      delete payload.epochs[1].velocities_ecef_m_s["STARLINK-31548"];
      await route.fulfill({ response: upstream, json: payload });
    });
    await page.goto(
      new URL(
        "?view=joint&motion=dynamic&frequencyGHz=12.7&epoch=1",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#nav-state")
        ?.textContent.includes("1 路缺少有效运动输入"),
    );
    assert.match(
      await page.locator("#nav-state").textContent(),
      /4 星 · 无定位解/,
    );
    assert.match(
      await page.locator("#antenna-reception").textContent(),
      /波形不可用/,
    );
    assert.equal(await page.locator("#antenna-wave svg path").count(), 0);
    assert.ok(await page.locator("#replay-port").isDisabled());
    const row = page
      .locator("#range-table tr")
      .filter({ hasText: "STARLINK-31548" });
    assert.match(await row.textContent(), /缺少速度/);
    assert.match(
      await page.locator("#guidance-state").textContent(),
      /等待空中首次定位/,
    );
    assert.equal(await page.locator("#flight-trail-key").isVisible(), false);
    assert.doesNotMatch(
      await page.locator("#guidance-state").textContent(),
      /飞控距模拟机体/,
    );
    assert.match(
      await page.locator("#nav-metrics").textContent(),
      /秩 4\/4.*多个/,
    );
    assert.equal(await page.locator("#nav-coordinate").isHidden(), true);
  } finally {
    await browser.close();
  }
});

test("flying decodes continuous single-antenna IQ and independently replays its donor PDUs on Earth", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(
      new URL(
        "?view=joint&motion=dynamic&frequencyGHz=12.7&epoch=1",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#antenna-reception")
        ?.textContent.includes("同频收星数未知"),
    );
    assert.match(
      await page.locator("#nav-state").textContent(),
      /理想分离通道 5 星/,
    );
    await page.waitForFunction(
      () =>
        document
          .querySelector("#antenna-reception")
          ?.textContent.includes("有效 Code 5"),
      null,
      { timeout: 90000 },
    );
    const live = await page.locator("#antenna-reception").textContent();
    await page.locator("#flight-tools").click();
    await page.getByText("选择接收通道", { exact: true }).click();
    assert.equal(await page.locator("#antenna-wave svg path").count(), 2);
    await page.locator("#replay-port").click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-status")
          ?.textContent.includes("单天线 IQ 完整"),
      null,
      { timeout: 90000 },
    );
    const count = Number(live.match(/有效 Code 5 (\d+) 条/)[1]);
    assert.match(
      await page.locator("#iq-count").textContent(),
      new RegExp(count + " 条校验通过"),
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 0\/4/);
    const data = JSON.parse(
      await page.locator("#flight-evidence-details pre").textContent(),
    );
    assert.equal(data.localization.position_ecef_m, null);
    assert.equal(data.diagnostic, true);
    assert.deepEqual(data.ranging.observations, []);
    assert.equal(data.actual_simultaneously_received_count, null);
    assert.equal(
      data.simulation_port.end_tick_exclusive - data.simulation_port.start_tick,
      2989848,
    );
    if (count) {
      assert.equal(data.record.fleet_number, 31848);
      await page.waitForFunction(() =>
        document
          .querySelector("#sat-labels")
          .textContent.includes("参考录波星位"),
      );
    } else {
      assert.equal(data.record, null);
      assert.doesNotMatch(
        await page.locator("#sat-labels").textContent(),
        /参考录波星位/,
      );
    }
    await page.locator("#iq-wave").waitFor({ state: "visible" });
    assert.equal(
      await page.locator("#iq-wave figcaption").textContent(),
      count ? "单天线 ADC 1 · 同步峰处 IQ" : "单天线 ADC 1 · 录波末尾 IQ",
    );
    assert.ok(await page.locator("#iq-i").getAttribute("d"));
    assert.ok(await page.locator("#iq-q").getAttribute("d"));
    assert.equal(await page.locator("#replay-wave").isVisible(), false);
    await page.locator("#close-iq").click();
    assert.match(
      await page.locator("#nav-state").textContent(),
      /理想分离通道 5 星/,
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("four-lane SigMF shows all synchronous stored IQ traces and the verified satellite on the same Earth", async (t) => {
  const fs = require("node:fs");
  if (
    !fs.existsSync(
      require("node:path").resolve(
        __dirname,
        "../../data/Starlink_Downlink_IQ_250MSps.bin",
      ),
    )
  )
    return t.skip("Original IQ unavailable");
  const { fourLaneRecording, testInputs, file } = await import(
    "./flight-inputs.mjs"
  );
  const { metadata, bytes, records } = fourLaneRecording();
  const { locks } = testInputs();
  locks.diagnostic = true;
  const lockFile = file("diagnostic-lock.json", locks);
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
        viewport: { width: 1440, height: 900 },
      }),
      errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    const canvas = await page.locator("#airspace").elementHandle();
    await page.locator("#iq-panel").waitFor({ state: "visible" });
    await page.locator("#iq-files").setInputFiles([
      {
        name: "four.sigmf-meta",
        mimeType: "application/json",
        buffer: metadata,
      },
      {
        name: "four.sigmf-data",
        mimeType: "application/octet-stream",
        buffer: bytes,
      },
      {
        name: lockFile.name,
        mimeType: "application/json",
        buffer: Buffer.from(await lockFile.arrayBuffer()),
      },
    ]);
    const hit = page
      .locator("#iq-evidence button")
      .filter({ hasText: "ADC 1" });
    await hit.waitFor({ timeout: 120000 });
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /录波采样与日志锁存的时钟关系未知/,
    );
    const hitSample = (await hit.textContent()).match(/样点 (\d+)/)[1];
    await hit.click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-count")
          ?.textContent.includes("4 条校验通过"),
      null,
      { timeout: 120000 },
    );
    await page.locator("#replay-wave").waitFor({ state: "visible" });
    assert.match(
      await page.locator("#iq-wave small").textContent(),
      new RegExp(hitSample),
    );
    assert.deepEqual(
      await page.locator("#replay-wave svg text").allTextContents(),
      ["ADC 1", "ADC 2", "ADC 3", "ADC 4"],
    );
    assert.equal(await page.locator("#replay-wave svg path").count(), 8);
    const options = await page.locator("#iq-record option").allTextContents();
    await page
      .locator("#iq-record")
      .selectOption({ label: options.find((o) => o.includes("ADC 4")) });
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-evidence")
          .textContent.includes("ADC 4 / 4") &&
        !document.querySelector("#replay-wave").hidden,
    );
    assert.match(
      await page.locator("#iq-record option:checked").textContent(),
      new RegExp("计数 " + records[3].counter),
    );
    assert.match(
      await page.locator("#replay-wave small").textContent(),
      /文件样点 9007199254\d+/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /不同 fleet 编号1 · 31848/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 0\/4/);
    await page.waitForFunction(() =>
      document.querySelector("#sat-labels").textContent.includes("31848"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /无人机|联合导航解/,
    );
    assert.ok(
      await canvas.evaluate(
        (c) =>
          c === document.querySelector("canvas") &&
          document.querySelectorAll("canvas").length === 1,
      ),
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("the 3D flown trail ends at the current simulated position on playback and rewind", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage();
    await page.goto(
      new URL(
        "/reports/flight-renderer.mjs",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    const traces = await page.evaluate(async () => {
      const { renderer } = await import("/reports/flight-renderer.mjs");
      const { mission, sample, scenario } = await import(
        "/reports/flight-model.mjs"
      );
      const canvas = document.body.appendChild(
        document.createElement("canvas"),
      );
      const scene = renderer(canvas);
      const m = mission(scenario);
      scene.route(m);
      const gl = canvas.getContext("webgl");
      const program = gl.getParameter(gl.CURRENT_PROGRAM);
      const origin = gl.getUniformLocation(program, "origin");
      const basis = gl.getUniformLocation(program, "basis");
      const draw = gl.drawArrays.bind(gl);
      let ends;
      gl.drawArrays = (mode, start, count) => {
        if (mode === gl.LINES && count === 2) {
          const p = Array.from(gl.getUniform(program, origin));
          const axes = gl.getUniform(program, basis);
          ends.push(p.map((x, i) => x + axes[6 + i]));
        }
        draw(mode, start, count);
      };
      return [0, 200.125, 200.25, 216.6, 200.125, m.duration].map((t) => {
        ends = [];
        const state = sample(m, t);
        scene.frame(m, state, { mode: "route", yaw: 0, pitch: 1, zoom: 1 });
        return { ends, position: state.position };
      });
    });
    assert.deepEqual(traces[0].ends, []);
    assert.deepEqual(traces.at(-1).ends, []);
    for (const { ends, position } of traces.slice(1, -1)) {
      assert.equal(ends.length, 1);
      assert.ok(Math.hypot(...ends[0].map((x, i) => x - position[i])) < 0.0001);
    }
  } finally {
    await browser.close();
  }
});

test("a calibrated receiver log shows a joint navigation fix and removes it on rank loss on the same Earth", async () => {
  const { diagnosticRangeInput, file } = await import("./flight-inputs.mjs");
  const { locks, orbits } = await diagnosticRangeInput();
  const second = structuredClone(locks.snapshots[0]);
  second.tick = "NEXT";
  second.channels.forEach((c, i) => {
    if (i < 3) c.corrected_range.tick = "NEXT";
    else delete c.corrected_range;
  });
  locks.snapshots.push(second);
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    const original = await page.locator("#airspace").elementHandle();
    await page.locator("#iq-files").setInputFiles(
      await Promise.all(
        [file("diagnostic-locks.json", locks), ...orbits].map(async (f) => ({
          name: f.name,
          mimeType: "application/octet-stream",
          buffer: Buffer.from(await f.arrayBuffer()),
        })),
      ),
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("诊断伪距 · 机载天线导航解"),
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    const used = (await page.locator("#sat-labels").textContent()).match(
      /参与测距/g,
    );
    assert.equal(used.length, locks.channel_ids.length);
    await page.waitForFunction(() =>
      /正高 [-\d.]+ m/.test(
        document.querySelector("#evidence-heights")?.textContent,
      ),
    );
    if (process.env.RANGE_SCREENSHOT)
      await page.screenshot({ path: process.env.RANGE_SCREENSHOT });
    await page.locator("#evidence-index").evaluate((e) => {
      e.value = 1;
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(
      () =>
        document.querySelector("#iq-fix")?.textContent.includes("秩 3/4") &&
        document.querySelector("#evidence-heights").hidden &&
        !document
          .querySelector("#sat-labels")
          .textContent.includes("机载天线导航解"),
    );
    assert.equal(
      await original.evaluate((c) => c === document.querySelector("canvas")),
      true,
    );
  } finally {
    await browser.close();
  }
});

test("imported four-star ranges and a paired flight file share one metric inset only while the frames match", async () => {
  const { diagnosticCode5RangeInput, testInputs, file } = await import(
    "./flight-inputs.mjs"
  );
  const { telemetry } = testInputs();
  const { locks, simulatedPhaseCentre } = await diagnosticCode5RangeInput();
  const snap = locks.snapshots[0];
  delete snap.channels.at(-1).corrected_range;
  snap.height_constraint = {
    tick: snap.tick,
    datum: "WGS84_ellipsoid",
    bounds_m: [-1000, 1000],
    source: "independent diagnostic altitude interval",
  };
  telemetry.antenna_phase_centre_id = locks.antenna_phase_centre_id =
    "diagnostic port";
  locks.code5_itrf2000_source =
    "diagnostic transmitter copies the original ITRF2000 states";
  telemetry.samples[0].utc = snap.utc;
  telemetry.samples[0].antenna_position_ecef_m = simulatedPhaseCentre;
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage();
    await page.goto(
      new URL(
        "?view=receiver",
        process.env.VIEWER_URL || "http://127.0.0.1:8769",
      ).href,
    );
    await page.locator("#iq-panel").waitFor({ state: "visible" });
    const upload = async () =>
      page.locator("#iq-files").setInputFiles(
        await Promise.all(
          [file("ranges.json", locks), file("pose.json", telemetry)].map(
            async (f) => ({
              name: f.name,
              mimeType: "application/json",
              buffer: Buffer.from(await f.arrayBuffer()),
            }),
          ),
        ),
      );
    await upload();
    await page.waitForFunction(() =>
      document
        .querySelector("#local-inset")
        ?.textContent.includes("相位中心差 6.35 m"),
    );
    const details = page.locator("#iq-evidence");
    assert.match(await details.textContent(), /水平 5\.54 m · 向上 -3\.09 m/);
    assert.match(
      await details.textContent(),
      /H3 起点距同刻飞行相位中心20\.01 m/,
    );
    assert.match(
      await page.locator("#local-inset").textContent(),
      /H3 起点距天线 20\.01 m/,
    );
    await page.locator("#evidence-kind").selectOption("lock");
    await page.waitForFunction(() =>
      document.querySelector("#local-inset").textContent.includes("导航解 1σ"),
    );
    assert.ok(
      (await page.locator("#sat-labels span").allTextContents()).includes(
        "飞行记录",
      ),
    );
    assert.ok(
      (await page.locator("#sat-labels span").allTextContents()).includes(
        "H3 起点",
      ),
    );
    delete locks.code5_itrf2000_source;
    await upload();
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-evidence")
        .textContent.includes("缺少 Code 5 星位与飞行记录同属 ITRF2000 的依据"),
    );
    await page.locator("#evidence-kind").selectOption("lock");
    await page.waitForFunction(
      () =>
        document.querySelector("#iq-fix").textContent.includes("秩 4/4") &&
        !document
          .querySelector("#local-inset")
          .textContent.includes("相位中心差"),
    );
    assert.ok(
      !(await page.locator("#sat-labels span").allTextContents()).includes(
        "飞行记录",
      ),
    );
  } finally {
    await browser.close();
  }
});

test("reference recording waterfall covers the entire file and stays unavailable on missing data", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    const base = process.env.VIEWER_URL || "http://127.0.0.1:8769/";
    await page.goto(base);
    await page.getByRole("button", { name: "录波瀑布图", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "原始 IQ 瀑布图" });
    const plot = dialog.locator("canvas");
    await plot.waitFor({ state: "visible" });
    assert.match(
      await dialog.locator("#waterfall-status").textContent(),
      /250 MS\/s · 12,500,000 个复样点 · 全长 50 ms/,
    );
    assert.deepEqual(
      await plot.evaluate((c) => [c.width, c.height]),
      [1024, 500],
    );
    assert.deepEqual(
      await dialog.locator(".wf-x-ticks span").allTextContents(),
      ["−125", "−62.5", "0", "62.5", "125"],
    );
    const contrast = await plot.evaluate((c) => {
      const p = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
      const colors = new Set();
      for (let i = 0; i < p.length; i += 4)
        colors.add(p[i] * 65536 + p[i + 1] * 256 + p[i + 2]);
      return colors.size;
    });
    assert.ok(contrast > 180);
    await plot.focus();
    await plot.press("ArrowDown");
    assert.match(
      await dialog.locator("#waterfall-cell").textContent(),
      /0\.1–0\.2 ms · 0\.000 MHz/,
    );
    const box = await plot.boundingBox();
    await page.mouse.move(
      box.x + box.width * 0.5002,
      box.y + box.height * 0.5005,
    );
    // Row 250, DC, independently evaluated from the original file using NumPy.
    assert.match(
      await dialog.locator("#waterfall-cell").textContent(),
      /25\.0–25\.1 ms · 0\.000 MHz · -32\.48 dB/,
    );
    if (process.env.WATERFALL_SCREENSHOT)
      await dialog.screenshot({ path: process.env.WATERFALL_SCREENSHOT });
    await page.keyboard.press("Escape");
    assert.equal(await dialog.count(), 0);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(new URL("/#waterfall", base).href);
    await plot.waitFor({ state: "visible" });
    assert.ok(
      await dialog.evaluate(
        (d) =>
          d.scrollWidth <= d.clientWidth + 1 && d.clientWidth <= innerWidth,
      ),
    );
    await dialog.getByRole("button", { name: "关闭瀑布图" }).click();
    await page.waitForURL((url) => !url.hash);
    await page.route("**/reference-waterfall.bin", (route) =>
      route.fulfill({ status: 404, body: "" }),
    );
    await page.reload();
    await page.getByRole("button", { name: "录波瀑布图", exact: true }).click();
    await page.waitForFunction(() =>
      document
        .getElementById("waterfall-status")
        .textContent.includes("不可用"),
    );
    assert.equal(await plot.isVisible(), false);
  } finally {
    await browser.close();
  }
});

test("verified 1004-carrier IQ is selectable down to the last observed slot", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1365, height: 900 },
    });
    const base = process.env.VIEWER_URL || "http://127.0.0.1:8769/";
    await page.goto(new URL("/#subcarriers", base).href);
    const figure = page.locator("#sc-figure"),
      k = page.locator("#sc-carrier"),
      slot = page.locator("#sc-slot"),
      readout = page.locator("#sc-cell");
    await figure.waitFor({ state: "visible" });
    assert.equal(await page.locator("#sc-frame option").count(), 10);
    await k.fill("100");
    // Independent polyphase resampling, fractional-delay mixing and NumPy FFT.
    assert.match(
      await readout.textContent(),
      /23\.437500 MHz.*I 92\.414 · Q 6\.869/,
    );
    assert.equal(
      await page.locator("#sc-image").evaluate((img) => img.naturalWidth),
      1024,
    );
    assert.equal(
      (await page.locator("#sc-i").getAttribute("d")).match(/[ML]/g).length,
      300,
    );
    await k.fill("0");
    assert.match(await readout.textContent(), /中心空载波/);
    assert.equal(await page.locator("#sc-series").isVisible(), false);
    await k.fill("-496");
    assert.match(await readout.textContent(), /边缘导频/);
    await k.fill("100");
    await slot.fill("301");
    assert.match(await readout.textContent(), /I -21\.754 · Q -76\.587/);
    if (process.env.SUBCARRIER_SCREENSHOT)
      await page
        .locator("#subcarriers")
        .screenshot({ path: process.env.SUBCARRIER_SCREENSHOT });
    await page.locator("#sc-frame").selectOption("9");
    await page.waitForFunction(() =>
      document
        .querySelector("#sc-status")
        .textContent.includes("录波在帧内截断"),
    );
    assert.equal(await slot.getAttribute("max"), "36");
    await slot.fill("36");
    assert.match(await readout.textContent(), /I 95\.295 · Q -42\.924/);
    await slot.fill("37");
    assert.match(await readout.textContent(), /请输入帧内/);
    await page.route("**/*.cf32le", (route) =>
      route.fulfill({ status: 404, body: "" }),
    );
    await page.locator("#sc-frame").selectOption("1");
    await page.waitForFunction(() =>
      document.querySelector("#sc-status").textContent.includes("不可用"),
    );
    assert.equal(await figure.isVisible(), false);
    assert.equal(await page.locator("#waterfall-figure").isVisible(), true);
  } finally {
    await browser.close();
  }
});

test("four diagnostic Code 5 states and independent height produce a fix with the H3 search reference on the same Earth", async () => {
  const { diagnosticCode5RangeInput, file } = await import(
    "./flight-inputs.mjs"
  );
  const { locks } = await diagnosticCode5RangeInput();
  const first = locks.snapshots[0];
  const fifthRange = first.channels.at(-1).corrected_range;
  delete first.channels.at(-1).corrected_range;
  first.height_constraint = {
    tick: first.tick,
    datum: "WGS84_ellipsoid",
    source: "independent diagnostic height interval",
    bounds_m: [-1000, 1000],
  };
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    await page.goto(
      new URL(
        "?view=receiver&case=four-code5",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    await page.locator("#iq-panel").waitFor({ state: "visible" });
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("机载天线导航解"),
    );
    assert.match(
      await page.locator("#coord-frame").textContent(),
      /Code 5 广播星位/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /Code 5 星位参与测距4 颗/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /H3 起点距模拟天线20.01 m四星定位三维误差6.35 m/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /诊断四星共同锁定至少 9007199254740994 tick · \[1, 9007199254740995\] · 青环 fleet 0、1、2、3、4/,
    );
    if (process.env.LOCK_INTERVAL_SCREENSHOT)
      await page.screenshot({ path: process.env.LOCK_INTERVAL_SCREENSHOT });
    const cards = page.locator(
      '#sat-labels button[aria-label*="日志伪距依据"]',
    );
    assert.equal(await cards.count(), 4);
    await page
      .getByRole("button", { name: "查看 fleet 0 的日志伪距依据" })
      .click();
    const rangePanel = page.locator("#range-inspector");
    await rangePanel.waitFor({ state: "visible" });
    assert.match(
      await rangePanel.textContent(),
      /诊断日志伪距.*校正伪距与 1σ.*9007199254740995.*发射时标依据.*伪距校正依据.*1σ 依据.*没有配对的原始样点/s,
    );
    assert.equal(await page.locator("#range-raw").isVisible(), false);
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("fleet 0 · +1σ 位置响应"),
    );
    assert.match(
      await rangePanel.textContent(),
      /本星伪距增大 1σ 的线性化位置变化水平 5\.40 m · 椭球高 -2\.31 m/,
    );
    if (process.env.RANGE_EVIDENCE_SCREENSHOT)
      await page.screenshot({ path: process.env.RANGE_EVIDENCE_SCREENSHOT });
    await page.keyboard.press("Escape");
    await rangePanel.waitFor({ state: "hidden" });
    await page.waitForFunction(
      () =>
        !document
          .querySelector("#sat-labels")
          .textContent.includes("+1σ 位置响应"),
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /H3 起点减模拟天线水平 8\.40 m · 向上 -18\.16 m/,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#local-inset")
        .textContent.includes("相位中心差 6.35 m"),
    );
    for (const name of ["H3 起点", "模拟天线", "导航解"])
      assert.ok(
        (await page.locator("#sat-labels span").allTextContents()).includes(
          name,
        ),
      );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /伪距解 1σ 边界 · 5\.47 m/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /椭球外 · 归一化距离 1\.160/,
    );
    if (process.env.PHASE_CENTRE_SCREENSHOT)
      await page.screenshot({ path: process.env.PHASE_CENTRE_SCREENSHOT });
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /水平 10\.83 × 1\.02 m · 椭球高 ±2\.68 m/,
    );
    assert.match(
      await page.locator("#local-inset").textContent(),
      /水平青环 10\.83 × 1\.02 m · 椭球高金线 ±2\.68 m/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /已解出 Code 5 星位5 颗/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /诊断椭球高约束-1000 至 1000 m/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /四星分支正传播距离分支 2 个 · 独立高度界内 1 个/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /H3 波束中心/,
    );
    assert.ok(
      await page
        .locator("#iq-evidence")
        .evaluate(
          (list) =>
            list.querySelector("dd").clientWidth >=
            list.querySelector("dt").clientWidth,
        ),
    );
    if (process.env.CODE5_GEOMETRY_SCREENSHOT)
      await page.screenshot({ path: process.env.CODE5_GEOMETRY_SCREENSHOT });
    const reload = async (name) => {
      const input = file(name, locks);
      await page.locator("#iq-files").setInputFiles({
        name,
        mimeType: "application/json",
        buffer: Buffer.from(await input.arrayBuffer()),
      });
    };
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /无冗余伪距可供检验/,
    );
    assert.match(
      await page.locator("#iq-fix").textContent(),
      /无冗余伪距可供检验/,
    );
    first.channels.at(-1).corrected_range = fifthRange;
    first.range_fit_limit = {
      tick: first.tick,
      degrees_of_freedom: 1,
      max_weighted_sum_squares: 4,
      provenance: "derived",
      source: "browser diagnostic acceptance test",
    };
    await reload("five-consistent.json");
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-evidence")
        ?.textContent.includes("通过验收限"),
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解/,
    );
    first.channels[0].corrected_range.value_m += 100;
    await reload("five-inconsistent.json");
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-evidence")
        ?.textContent.includes("超过验收限"),
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /导航相位中心 ECEF不可用/,
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /伪距拟合残差/,
    );
    first.channels[0].corrected_range.value_m -= 100;
    delete first.range_fit_limit;
    const firstRange = first.channels[0].corrected_range;
    delete first.channels[0].corrected_range;
    first.channels.at(-1).corrected_range = fifthRange;
    await reload("unranged-h3-source.json");
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-evidence")
          ?.textContent.includes("H3 起点来源fleet 0 · 本包仅提供搜索起点") &&
        document
          .querySelector("#sat-labels")
          ?.textContent.includes("fleet 0 · 仅提供 H3 起点"),
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /Code 5 星位参与测距4 颗/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /fleet 1 · 参与测距/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    if (process.env.UNRANGED_H3_SCREENSHOT)
      await page.screenshot({ path: process.env.UNRANGED_H3_SCREENSHOT });
    first.channels[0].corrected_range = firstRange;
    delete first.channels.at(-1).corrected_range;
    const fifth = first.channels.pop();
    await reload("four-reported-of-five.json");
    await page.waitForFunction(() =>
      document.querySelector("#phase")?.textContent.includes("带内锁定 4–5 颗"),
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /带内四星接收条件已证实/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    if (process.env.PARTIAL_LATCH_SCREENSHOT)
      await page.screenshot({ path: process.env.PARTIAL_LATCH_SCREENSHOT });
    const rfSource = first.channels[3].rf_measurement_source;
    delete first.channels[3].rf_measurement_source;
    await reload("ambiguous-fourth-rf.json");
    await page.waitForFunction(() =>
      document.querySelector("#phase")?.textContent.includes("带内锁定 3–5 颗"),
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /带内四星接收条件证据不足/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 3\/4/);
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解/,
    );
    first.channels[3].rf_measurement_source = rfSource;
    first.channels.push(fifth);
    first.height_constraint.bounds_m = [1000, 100000000];
    await reload("four-other-branch.json");
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-evidence")
        ?.textContent.includes("1000 至 100000000 m"),
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /正传播距离分支 2 个 · 独立高度界内 1 个/,
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    assert.doesNotMatch(
      await page.locator("#iq-evidence").textContent(),
      /四星定位三维误差/,
    );
    first.height_constraint.datum = "EGM2008_orthometric";
    first.height_constraint.bounds_m = [40, 44];
    first.height_constraint.source =
      "diagnostic interval for testing the orthometric branch";
    await reload("four-orthometric.json");
    await page.waitForFunction(
      () =>
        document
          .querySelector("#sat-labels")
          ?.textContent.includes("独立正高范围") &&
        document
          .querySelector("#iq-evidence")
          ?.textContent.includes("诊断EGM2008 正高约束40 至 44 m"),
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /正传播距离分支 2 个 · 独立高度界内 1 个/,
    );
    if (process.env.CODE5_ORTHOMETRIC_SCREENSHOT)
      await page.screenshot({ path: process.env.CODE5_ORTHOMETRIC_SCREENSHOT });
    assert.match(await page.locator("#sat-labels").textContent(), /伪距解椭球高 1σ · ±2\.68 m/);
    // The surveyed height and differential sensor are independent test inputs.
    // Use precisely the same four ranges as the absolute-height case above.
    const phaseCentre = "test mounted antenna";
    locks.antenna_phase_centre_id = phaseCentre;
    for (const c of first.channels)
      if (c.corrected_range) c.corrected_range.phase_centre_id = phaseCentre;
    locks.height_references = [
      {
        id: "test takeoff mark",
        datum: "EGM2008_orthometric",
        bounds_m: [28, 30],
        source: "survey interval for this diagnostic",
      },
    ];
    delete first.height_constraint.bounds_m;
    first.height_constraint.relative_height = {
      reference_id: "test takeoff mark",
      phase_centre_id: phaseCentre,
      bounds_m: [12, 14],
    };
    await reload("four-relative-orthometric.json");
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("参考高程 · 本地尺投影 · 28 至 30 m"),
    );
    const relativeEvidence = await page.locator("#iq-evidence").textContent();
    assert.match(relativeEvidence, /参考点高程28 至 30 m/);
    assert.match(relativeEvidence, /天线相对参考点的高度差12 至 14 m/);
    assert.match(relativeEvidence, /诊断EGM2008 正高约束40 至 44 m/);
    assert.match(relativeEvidence, /独立高度界内 1 个/);
    if (process.env.RELATIVE_HEIGHT_SCREENSHOT)
      await page.screenshot({ path: process.env.RELATIVE_HEIGHT_SCREENSHOT });
    delete locks.height_references;
    await reload("four-unknown-reference.json");
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-fix")
        ?.textContent.includes("没有唯一对应的参考点"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解|参考高程 · 本地尺投影/,
    );
    delete first.height_constraint.relative_height;
    first.height_constraint.bounds_m = [0, 1200000];
    await reload("four-both-heights.json");
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-evidence")
        ?.textContent.includes("独立高度界内 2 个"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解|独立正高范围/,
    );
    assert.doesNotMatch(
      await page.locator("#local-inset").textContent(),
      /相位中心差 6.35/,
    );
    delete first.height_constraint;
    await reload("four-ambiguous.json");
    await page.waitForFunction(() =>
      document.querySelector("#iq-fix")?.textContent.includes("多个"),
    );
    assert.match(await page.locator("#iq-fix").textContent(), /秩 4\/4/);
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /定位点处伪距 1σ 投影不可用/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /正传播距离分支 2 个 · 缺少有效的同刻独立高度界/,
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解/,
    );
    for (const channel of first.channels) delete channel.corrected_range;
    await reload("beam-centers-only.json");
    await page.waitForFunction(
      () =>
        document.querySelector("#iq-fix")?.textContent.includes("秩 0/4") &&
        document
          .querySelector("#sat-labels")
          ?.textContent.includes("H3 波束中心"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解|搜索起点/,
    );
    assert.match(await page.locator("#sat-labels").textContent(), /仅广播星位/);
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /Code 5 星位参与测距0 颗/,
    );
    locks.diagnostic = false;
    const unlabelled = await file("unlabelled.json", locks).text();
    await page.route("**/four-code5-diagnostic.json", (route) =>
      route.fulfill({ contentType: "application/json", body: unlabelled }),
    );
    await page.reload();
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-status")
        ?.textContent.includes("四星算例缺少诊断标记"),
    );
    assert.equal(await page.locator("#iq-fix").textContent(), "");
  } finally {
    await browser.close();
  }
});

test("five independent Code 5 broadcasts give one globe fix directly from a single airborne ADC", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
        viewport: { width: 1440, height: 900 },
        reducedMotion: "reduce",
      }),
      errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    const origin = process.env.VIEWER_URL || "http://127.0.0.1:8769/";
    await page.goto(new URL("?view=receiver&case=code5-port", origin).href);
    await page.waitForFunction(
      () =>
        document
          .querySelector("#sat-labels")
          ?.textContent.includes("单端口 IQ · 机载天线导航解"),
      null,
      { timeout: 120000 },
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /参与测距5 颗/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /定位点处伪距 1σ 投影水平 [\d.]+ × [\d.]+ m · 椭球高 ±[\d.]+ m/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /距仿真天线 · 导航解2\.64 m/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /量化前逐样点叠加同一 ADC 样点最多 [23] 路 · 四路及以上共 0 个样点/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /同一 IQ 忽略自转时的误差5\.91 m/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /仅用四星秩 4\/4 · 伪距支持多个/,
    );
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /ADC 1 \/ 1/,
    );
    assert.match(
      await page.locator("#iq-fix").textContent(),
      /单端口伪距观测秩 4\/4/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /H3 波束中心/,
    );
    assert.equal(await page.locator("#iq-export a").count(), 2);
    await page.locator("#iq-wave").waitFor({ state: "visible" });
    assert.equal(await page.locator("#iq-record option").count(), 5);
    if (process.env.CODE5_PORT_SCREENSHOT)
      await page.screenshot({ path: process.env.CODE5_PORT_SCREENSHOT });
    const canvas = await page.locator("#airspace").elementHandle();
    const lastRecord = page.locator("#iq-record option").last();
    const lastFleet = (await lastRecord.textContent()).match(/fleet (\d+)/)[1];
    const marker = page.getByRole("button", {
      name: "查看 fleet " + lastFleet + " 的同步峰与原始 IQ",
      exact: true,
    });
    await marker.click();
    await page.waitForFunction(
      () => document.querySelector("#iq-record").selectedIndex === 4,
    );
    await page.getByRole("button", {
      name: "查看 fleet " + lastFleet + " 的同步峰与原始 IQ",
      exact: true,
      pressed: true,
    }).waitFor();
    await page.locator("#iq-wave").waitFor({ state: "visible" });
    // Simulate an unreadable file on the next waveform request.
    await page.evaluate(() => {
      const slice = File.prototype.slice;
      File.prototype.slice = () => {
        File.prototype.slice = slice;
        throw new Error("test waveform read failed");
      };
    });
    await page.locator("#iq-record").selectOption("0");
    await page.waitForFunction(() =>
      document
        .querySelector("#iq-status")
        .textContent.includes("test waveform read failed"),
    );
    assert.equal(await page.locator("#iq-wave").isVisible(), false);
    assert.equal(await page.locator("#replay-wave").isVisible(), false);
    await marker.click();
    await page.locator("#iq-wave").waitFor({ state: "visible" });
    assert.doesNotMatch(
      await page.locator("#iq-status").textContent(),
      /波形不可用/,
    );
    assert.equal(
      await canvas.evaluate((c) => c === document.querySelector("#airspace")),
      true,
    );
    await page.goto(
      new URL("?view=joint&camera=mount&frequencyGHz=11.7&epoch=1", origin)
        .href,
    );
    await page.waitForFunction(
      () => document.querySelector("#receive-coded-port")?.hidden === false,
    );
    await page.getByText("选择接收通道", { exact: true }).click();
    await page.locator("#receive-coded-port").click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-fix")
          ?.textContent.includes("单端口伪距观测秩 4/4"),
      null,
      { timeout: 120000 },
    );
    assert.equal(await page.locator("canvas").count(), 1);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("a decoded ray opens its recorded ADC samples on the flying globe without a calibrated range", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&camera=orbital&epoch=1",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(
      () =>
        document.querySelector("#nav-utc")?.textContent.includes("飞行 60 s") &&
        document
          .querySelector("#nav-state")
          ?.textContent.includes("三维导航解"),
      null,
      { timeout: 100000 },
    );
    const iqDigest = async () =>
      (await page.locator("#antenna-reception").getAttribute("title")).match(
        /[a-f0-9]{128}/,
      )?.[0];
    const before = await iqDigest();
    assert.equal(before?.length, 128);
    const calibrated = page
      .locator("#sat-labels button")
      .filter({ hasText: "STARLINK-" })
      .first();
    await calibrated.waitFor({ timeout: 100000 });
    const oldLabel = await calibrated.elementHandle();
    await page.locator("input[name=reportDelaySigma]").uncheck();
    await page.locator("#apply-joint").click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#nav-state")
          ?.textContent.includes("解码 5 星 · 有效测距 0 星"),
      null,
      { timeout: 100000 },
    );
    assert.equal(await page.locator("#nav-coordinate").isVisible(), false);
    assert.equal(await iqDigest(), before);
    assert.match(
      await page.locator("#airborne-reception").textContent(),
      /已飞空中窗 1 · 四星以上解码 1 · 四星以上测距 0 · 唯一定位 0/,
    );
    await oldLabel.evaluate((button) => button.click());
    assert.equal(
      await page.locator('#range-table button[aria-pressed="true"]').count(),
      0,
    );
    assert.equal(
      await page.locator("#range-table button.range-link").count(),
      5,
    );
    await page.locator("#flight-tools").click();
    await page
      .locator("#sat-labels button")
      .filter({ hasText: "接收来向 · 60 s" })
      .click();
    await page.locator("#arrival-fleet").selectOption({ label: "fleet 4" });
    const panel = page.locator("#arrival-inspector");
    assert.equal(await panel.locator("option").count(), 5);
    assert.match(
      await panel.locator("small").textContent(),
      /文件样点 1014941[\s\S]*接收 tick 1014941 · 已解码 · 无独立伪距 · 缺少测距时延不确定度/,
    );
    assert.match(
      await panel.locator("small").getAttribute("title"),
      /SHA-256 [a-f0-9]{64}/,
    );
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("fleet 4 · 所选同步峰 · 已解码未测距"),
    );
    assert.doesNotMatch(await panel.textContent(), /伪距拟合残差|沿射线测距差/);
    if (process.env.DECODED_ONLY_SCREENSHOT)
      await page.screenshot({ path: process.env.DECODED_ONLY_SCREENSHOT });
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&epoch=1&reception=fixed&delayCalibration=missing",
        page.url(),
      ).href,
    );
    const fixed = page
      .locator("#sat-labels button")
      .filter({ hasText: "接收来向 · 60 s" });
    await fixed.waitFor({ timeout: 100000 });
    await fixed.click();
    assert.deepEqual((await panel.locator("option").allTextContents()).sort(), [
      "fleet 0",
      "fleet 1",
      "fleet 2",
      "fleet 4",
    ]);
    assert.match(
      await page.locator("#local-inset").textContent(),
      /解码 4 星 · 有效测距 0 星/,
    );
    assert.equal(await page.locator("#nav-coordinate").isVisible(), false);
  } finally {
    await browser.close();
  }
});

test("the 5 Hz Ku trial opens the position panel and keeps running when dismissed", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 675, height: 873 } });
    const url = new URL(
      "?view=flight&pass=overlap&camera=orbital&render=software&time=62",
      process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    const mode = page.locator("#flight-receive-mode");
    await mode.filter({ hasText: "OCM 历元回放" }).waitFor();
    assert.doesNotMatch(await page.locator("#sat-labels").textContent(), /60 s 接收窗/);
    await page.locator("#rate").selectOption("12");
    const signalTool = page.locator("#deck-signal");
    if (await signalTool.getAttribute("aria-expanded") !== "true") await signalTool.click();
    const launch = page.locator("#start-passive-flight");
    const exit = page.locator("#exit-passive-flight");
    const positionPanel = page.locator("#deck-window-position");
    const positionTool = page.locator('[data-deck-tool="position"]');
    assert.equal(await positionPanel.isVisible(), false);
    await launch.click();
    await positionPanel.waitFor({ timeout: 5000 });
    assert.equal(await positionTool.getAttribute("aria-expanded"), "true");
    assert.equal(await page.locator("#passive-flight-result").isVisible(), true);
    await page.waitForFunction(() =>
      document.querySelector("#flight-receive-mode").textContent.startsWith("5 Hz 仿真"),
    );
    assert.equal(await mode.isVisible(), true);
    const statusBounds = await mode.boundingBox();
    const sceneBounds = await page.locator("#airspace").boundingBox();
    const playBounds = await page.locator("#play").boundingBox();
    assert.ok(statusBounds.y >= sceneBounds.y + sceneBounds.height);
    assert.ok(statusBounds.y + statusBounds.height <= playBounds.y);
    assert.equal(await page.locator("#rate").isVisible(), false);
    assert.equal(await page.locator("#passive-flight-tools").evaluate(node => node.open), true);
    assert.equal(await launch.isVisible(), false);
    await positionTool.click();
    await positionPanel.waitFor({ state: "hidden" });
    assert.match(await mode.textContent(), /^5 Hz 仿真/);
    await exit.click();
    await launch.waitFor();
    assert.equal(await mode.textContent(), "OCM 历元回放");
    assert.equal(await page.locator("#time").getAttribute("min"), "0");
    assert.equal(await page.locator("#rate").inputValue(), "12");
    assert.equal(await page.locator("#rate").isVisible(), true);
  } finally {
    await browser.close();
  }
});

test("the 600-second trial reports a missing OCM endpoint without starting the ADC", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage();
    await page.route("**/overlap-flight.json", async route => {
      const response = await route.fetch();
      const base = await response.json();
      base.epochs.pop();
      await route.fulfill({ response, json: base });
    });
    const url = new URL(
      "?view=flight&pass=overlap&render=software&receive=5hz&duration=600",
      process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    await page.locator("#deck-signal[aria-controls]").click();
    const alert = page.locator("#passive-flight-error");
    await alert.waitFor();
    assert.match(await alert.textContent(), /11 个 OCM 锚点/);
    assert.equal(await page.locator("#deck-window-position").isVisible(), false);
    await page.locator("#passive-flight-duration").selectOption("10");
    assert.equal(await alert.isVisible(), false);
  } finally {
    await browser.close();
  }
});

test("the 600-second receiver crosses its first reselection using versioned assets", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const context = await browser.newContext({ timezoneId: "Asia/Shanghai" });
    const page = await context.newPage();
    let unversionedRequests = 0;
    await context.route(url => url.pathname.endsWith("/dynamic-selection.mjs") && !url.search, route => {
      unversionedRequests++;
      return route.abort();
    });
    const url = new URL(
      "?view=flight&pass=overlap&render=software&receive=5hz&duration=600&antenna=hfss&timing=fractional",
      process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    const windows = page.locator("[data-passive=window]");
    await page.waitForFunction(() => {
      const option = document.querySelector("[data-passive=window]")?.options[51];
      return option && !option.disabled;
    }, null, { timeout: 45000 });
    assert.equal(unversionedRequests, 0);
    await windows.selectOption("50");
    const quality = page.locator("[data-passive=quality]");
    await quality.filter({ hasText: /第 51 窗/ }).waitFor({ state: "attached" });
    assert.match(await quality.textContent(), /报文发射（本地） 2026-11-30 21:08:52\.000 \+08:00/);
  } finally {
    await browser.close();
  }
});

test("a flight time link between windows retains the historical IQ on the inset", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&time=61.5",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    const replay = page.locator("#inspect-last-window");
    await replay.waitFor({ timeout: 100000 });
    assert.match(await page.locator("#clock").textContent(), /^61\.5/);
    assert.match(
      await page.locator("#guidance-state").textContent(),
      /当前惯性推算/,
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /接收来向|所选同步峰/,
    );
    await replay.click();
    await page.locator("#arrival-fleet").selectOption({ label: "fleet 4" });
    const panel = page.locator("#arrival-inspector");
    assert.match(
      await panel.locator("figcaption").textContent(),
      /fleet 4.*观测历元 60 s/,
    );
    assert.match(
      await panel.locator("small").textContent(),
      /文件样点 1014941/,
    );
    assert.match(await page.locator("#clock").textContent(), /^61\.5/);
    if (process.env.RECEPTION_GAP_SCREENSHOT)
      await page.screenshot({ path: process.env.RECEPTION_GAP_SCREENSHOT });
  } finally {
    await browser.close();
  }
});

test("a received ray opens its original packet on the flying canvas without moving the aircraft or opening flight tools", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    await page.addInitScript(() => {
      const gl = WebGLRenderingContext.prototype;
      const clear = gl.clear,
        draw = gl.drawArrays;
      gl.clear = function (mask) {
        if (!this.isEnabled(this.SCISSOR_TEST)) window.epochEllipsoids = [];
        return clear.call(this, mask);
      };
      gl.drawArrays = function (mode, first, count) {
        // Three principal circles of 80 line segments each in the main viewport.
        if (
          window.epochEllipsoids &&
          mode === this.LINES &&
          count === 480 &&
          !this.isEnabled(this.SCISSOR_TEST)
        ) {
          const program = this.getParameter(this.CURRENT_PROGRAM);
          const uniform = (n) =>
            Array.from(
              this.getUniform(program, this.getUniformLocation(program, n)),
            );
          window.epochEllipsoids.push({
            centre: uniform("origin"),
            axes: uniform("stretch"),
          });
        }
        return draw.call(this, mode, first, count);
      };
    });
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&epoch=1",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    const direction = page
      .locator("#sat-labels button")
      .filter({ hasText: "接收来向 · 60 s" });
    await Promise.race([
      direction.waitFor({ timeout: 90000 }),
      page.waitForEvent("pageerror", { timeout: 0 }).then((error) => {
        throw error;
      }),
    ]);
    assert.match(
      await page.locator("#local-inset").textContent(),
      /5 星 · 同样点最多 2 路 · 测距首末峰 5\.618644 ms/,
    );
    assert.match(
      await page.locator("#antenna-reception").textContent(),
      /量化前同样点最多叠加 2 路 · 四路及以上 0 个样点/,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /首段 \[647478, 775938\) · STARLINK-31548、STARLINK-38117/,
    );
    assert.equal(
      await page
        .locator("#sat-labels button")
        .filter({ hasText: "首个重叠峰" })
        .count(),
      2,
    );
    if (process.env.PORT_OVERLAP_SCREENSHOT)
      await page.screenshot({ path: process.env.PORT_OVERLAP_SCREENSHOT });
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /联合导航解至同一模拟相位中心的三维距离 2\.60 m/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /伪距解 1σ 边界/,
    );
    assert.match(
      await page.locator("#nav-metrics").textContent(),
      /模拟天线相对导航 1σ.*归一化距离/,
    );
    assert.match(
      await page.locator("#airborne-reception").textContent(),
      /参考天线在导航 1σ 内或边界 [01] \/ 1 窗/,
    );
    const metrics = await page.locator("#nav-metrics").textContent();
    const triple = (prefix) =>
      metrics
        .split(prefix)[1]
        .match(/[\d.-]+/g)
        .slice(0, 3)
        .map(Number);
    const centre = triple("解算 E / N / U"),
      axes = triple("1σ 主半轴");
    const rendered = (glyph) =>
      glyph.centre.every((x, i) => Math.abs(x - centre[i]) < 0.011) &&
      glyph.axes.every((x, i) => Math.abs(x - axes[i]) < 0.051);
    assert.ok(
      (await page.evaluate(() => window.epochEllipsoids)).some(rendered),
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /同一 IQ 忽略地球自转的三维误差 5\.85 m/,
    );
    const before = await page.locator("#clock").textContent();
    await direction.click();
    assert.equal(await page.locator("#flight-settings").isVisible(), false);
    const panel = page.locator("#arrival-inspector");
    assert.equal(await panel.isVisible(), true);
    assert.equal(await panel.locator("option").count(), 5);
    await page.locator("#arrival-fleet").selectOption({ label: "fleet 4" });
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("fleet 4 · 所选同步峰"),
    );
    assert.match(
      await panel.locator("small").textContent(),
      /文件样点 1014941[\s\S]*接收 tick 1014941 · 伪距 1217086\.63 m/,
    );
    assert.match(
      await panel.locator("small").textContent(),
      /距本窗首峰 2\.284804 ms · 同期模拟天线位移 1\.264 mm/,
    );
    assert.match(
      await panel.locator("small").textContent(),
      /IQ 伪距扣除虚拟钟差 1217056\.628 m[\s\S]*同步峰距离减运动光路 -0\.127 m/,
    );
    assert.match(
      await panel.locator(".dwell-chart").textContent(),
      /固定驻留 · 4 颗[\s\S]*按峰划窗 · 5\/5 包 · 5 颗/,
    );
    assert.equal(await page.locator("#clock").textContent(), before);
    assert.match(
      await panel.locator("small").textContent(),
      /同步峰传播路径 [\d.]+ ms · 地球自转距离项 [-\d.]+ m · 天线运动距离项 [-\d.]+ mm/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /fleet 4 · 所选同步峰 · 同步峰传播路径 · 沿射线测距差 -0\.127 m/,
    );
    assert.match(
      await panel.locator("small").textContent(),
      /运动与固定天线的同步峰排程差 0 样点/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /到达时天线法线/,
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /到达时天线平移 1σ/,
    );
    assert.match(
      await panel.locator("small").textContent(),
      /到达时天线平移 1σ（东 \/ 北 \/ 天） [\d.]+ \/ [\d.]+ \/ [\d.]+ m · 固定姿态/,
    );
    if (process.env.ARRIVAL_POSITION_SCREENSHOT)
      await page.screenshot({ path: process.env.ARRIVAL_POSITION_SCREENSHOT });
    assert.match(
      await panel.locator("small").textContent(),
      /天线入射角 73\.286° · 光路距离变化率 6590\.079 m\/s/,
    );
    const residual = /伪距拟合残差 ([-\d.]+) m/.exec(
      await panel.locator("small").textContent(),
    );
    assert.ok(residual);
    assert.ok(
      (await page.locator("#sat-labels").textContent()).includes(residual[0]),
    );
    assert.match(
      await panel.locator("small").textContent(),
      /加权残差平方和 \/ 自由度 [\d.]+ \/ 1 · 未提供验收限/,
    );
    if (process.env.RANGE_FIT_SCREENSHOT)
      await page.screenshot({ path: process.env.RANGE_FIT_SCREENSHOT });
    const sky = /模拟到达来向 · 当地仰角 ([\d.]+)° · 真北方位 ([\d.]+)°/.exec(
      await panel.locator("small").textContent(),
    );
    assert.ok(sky && Number(sky[1]) > 0 && Number(sky[2]) < 360);
    const drawn = /当地仰角 ([\d.]+)°/.exec(
      await page.locator("#sat-labels").textContent(),
    );
    assert.ok(drawn && Math.abs(Number(drawn[1]) - Number(sky[1])) <= 0.006);
    if (process.env.ARRIVAL_SKY_SCREENSHOT)
      await page.screenshot({ path: process.env.ARRIVAL_SKY_SCREENSHOT });
    const rayTag = await page
      .locator("#sat-labels span")
      .filter({ hasText: "沿射线测距差" })
      .boundingBox();
    const inspector = await panel.boundingBox();
    assert.ok(
      rayTag &&
        inspector &&
        (rayTag.x >= inspector.x + inspector.width ||
          rayTag.x + rayTag.width <= inspector.x ||
          rayTag.y >= inspector.y + inspector.height ||
          rayTag.y + rayTag.height <= inspector.y),
    );
    assert.equal(await page.locator("#airspace").count(), 1);
    if (process.env.PACKET_FLIGHT_SCREENSHOT)
      await page.screenshot({ path: process.env.PACKET_FLIGHT_SCREENSHOT });
    const spectrum = panel.locator(".packet-spectrum");
    assert.equal(await spectrum.isVisible(), true);
    assert.match(
      await spectrum.textContent(),
      /诊断射频功率谱.*11\.575.*11\.700.*11\.825/,
    );
    assert.ok(
      (await spectrum.locator(".spectrum-density").getAttribute("d")).length >
        1000,
    );
    await spectrum.press("End");
    assert.equal(await spectrum.locator(".spectrum-port").count(), 1);
    assert.match(await spectrum.textContent(), /有限元端口 · 相对正面电压/);
    assert.match(await spectrum.textContent(), /11824\.755859 MHz/);
    await spectrum.press("ArrowDown");
    await spectrum.press("Home");
    assert.match(await spectrum.textContent(), /k -512 · 11579\.745447 MHz/);
    assert.match(await spectrum.textContent(), /0\.307137 V\/V/);
    await spectrum.press("End");
    assert.match(await spectrum.textContent(), /k 511 · 11819\.505801 MHz/);
    assert.match(await spectrum.textContent(), /0\.300538 V\/V/);
    await spectrum.press("ArrowUp");
    await spectrum.press("End");
    assert.match(await spectrum.textContent(), /11824\.755859 MHz/);
    assert.equal(
      await spectrum.locator(".spectrum-cursor").getAttribute("visibility"),
      "visible",
    );
    assert.match(
      await panel.locator("small").textContent(),
      /符号周期偏差 · 传播模型 [-\d.]+ ppm · IQ 导频拟合 [-\d.]+ ppm/,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /同窗四星子集.*秩 4\/4.*多个.*五选四，0\/5 组有唯一位置/,
    );
    await page.getByRole("button", { name: "关闭同步峰波形" }).click();
    assert.equal(await panel.isVisible(), false);
    await page.locator("#time").evaluate((e) => {
      e.value = "61.5";
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(() =>
      document.querySelector("#clock").textContent.startsWith("61.5 /"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /接收来向|所选同步峰|首个重叠峰|到达时天线法线|伪距解 1σ 边界/,
    );
    assert.ok(
      !(await page.evaluate(() => window.epochEllipsoids)).some(rendered),
    );
    assert.match(
      await page.locator("#guidance-state").textContent(),
      /当前惯性推算/,
    );
    assert.match(
      await page.locator("#inset-caption").textContent(),
      /最近接收窗.*60 s/,
    );
    await page.locator("#inspect-last-window").click();
    assert.match(
      await panel.locator("figcaption").textContent(),
      /观测历元 60 s/,
    );
    assert.match(await page.locator("#clock").textContent(), /^61\.5/);
    assert.equal(await page.locator("#flight-settings").isVisible(), false);
    if (process.env.RECEPTION_GAP_SCREENSHOT)
      await page.screenshot({ path: process.env.RECEPTION_GAP_SCREENSHOT });
    await page.locator("#time").evaluate((e) => {
      e.value = "0";
      e.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(
      () =>
        document.querySelector("#nav-state").textContent ===
        "等待首个接收窗口结束",
    );
    assert.equal(await panel.isVisible(), false);
    assert.equal(await page.locator("#antenna-wave svg path").count(), 0);
    assert.equal(await page.locator("#range-table tbody tr").count(), 0);
    assert.equal(await page.locator("#nav-coordinate").innerText(), "");
    assert.equal(await page.locator("#vertical-result").innerText(), "");
    assert.equal(await page.locator("#save-port-iq").isDisabled(), true);
  } finally {
    await browser.close();
  }
});

test("changing a transmitter cancels a pending flight capture and preserves a four-star ambiguity on the same globe", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.route("**/broadcast-reference.ci16le", (route) => route.abort());
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&camera=mount&epoch=1&attitudeBoundDeg=5",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    await page.getByText("选择接收通道", { exact: true }).click();
    const initial = await page.locator("#airspace").elementHandle();
    assert.equal(await page.locator("#channels input").count(), 5);
    await page.getByLabel("STARLINK-38128", { exact: true }).uncheck();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#nav-state")
          ?.textContent.includes("单天线 Code 5 4 星"),
      null,
      { timeout: 90000 },
    );
    assert.match(
      await page.locator("#nav-metrics").textContent(),
      /秩 4\/4.*多个/,
    );
    assert.equal(await page.locator("#nav-coordinate").isHidden(), true);
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /飞控未注入本次位置观测/,
    );
    assert.match(await page.locator("#range-table").textContent(), /已关闭/);
    assert.match(
      await page.locator("#antenna-reception").textContent(),
      /启用播发源 4 · 地平线上 4 · 端口正面 4 · 中心频率过门限 4/,
    );
    await page.getByLabel("STARLINK-38128", { exact: true }).check();
    await page.waitForFunction(
      () =>
        document.querySelector("#guidance-state") &&
        document
          .querySelector("#geometry-details")
          .textContent.includes("满秩位置已校正"),
      null,
      { timeout: 90000 },
    );
    assert.match(
      await page.locator("#nav-state").textContent(),
      /单天线 Code 5 5 星/,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /单天线 IQ SHA-512 [0-9a-f]{128}/,
    );
    assert.match(
      await page.locator("#pose-reception").textContent(),
      /逐星到达时 · 姿态转角 ≤ 5° · 模型通过 3–5 星 · 整窗同一 ENU 偏角 4–5 星/,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /整窗同一 ENU 位移及偏角 4–5 星/,
    );
    assert.match(
      await page.locator("#antenna-reception").textContent(),
      /已解码 5 个 fleet · 参与测距 5 颗/,
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /STARLINK-35417/,
    );
    await page
      .getByRole("button", {
        name: "查看 fleet 4 的伪距与原始 IQ",
        exact: true,
      })
      .click();
    await page.waitForFunction(() =>
      document
        .querySelector("#coord-frame")
        .textContent.includes("fleet 4 同步峰到达时 · 模拟光行时 4.059664 ms"),
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /到达时姿态转角界/,
    );
    assert.match(
      await page.locator("#antenna-wave small").textContent(),
      /范围内过门限情况待定/,
    );
    assert.equal(
      await page
        .locator("#sat-labels button")
        .filter({ hasText: "界内通过" })
        .count(),
      3,
    );
    assert.equal(
      await page
        .locator("#sat-labels button")
        .filter({ hasText: "界内待定" })
        .count(),
      2,
    );
    if (process.env.ARRIVAL_BOUNDS_SCREENSHOT)
      await page.screenshot({ path: process.env.ARRIVAL_BOUNDS_SCREENSHOT });
    await page.locator("#orbital").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        .textContent.includes("STARLINK-35417 · 仅 OCM"),
    );
    assert.match(
      await page.locator("#inset-caption").textContent(),
      /距同一模拟天线，H3 起点 [\d.]+ m，5 星联合解 [\d.]+ m/,
    );
    const orbitOnly = page
      .locator("#range-table tbody tr")
      .filter({ hasText: "STARLINK-35417" });
    assert.deepEqual(await orbitOnly.locator("td").allTextContents(), [
      "STARLINK-35417",
      "—",
      "仅 OCM",
      "—",
    ]);
    const links = page.locator("#range-table .range-link");
    assert.equal(await links.count(), 5);
    await page
      .getByRole("button", {
        name: "查看 fleet 4 的伪距与原始 IQ",
        exact: true,
      })
      .click();
    const wave = page.locator("#antenna-wave");
    assert.match(
      await wave.locator("figcaption").textContent(),
      /fleet 4 同步峰/,
    );
    const samples4 = await wave.locator("small").textContent();
    const paths4 = await wave.locator("svg path").first().getAttribute("d");
    assert.match(
      await wave.locator("small").getAttribute("title"),
      /SHA-256 [0-9a-f]{64}/,
    );
    await page
      .locator("#sat-labels button")
      .filter({ hasText: "STARLINK-" })
      .first()
      .waitFor();
    const other = page
      .locator('#sat-labels button:not([aria-label*="fleet 4 "])')
      .first();
    const fleet = (await other.getAttribute("aria-label")).match(
      /fleet (\d+)/,
    )[1];
    await other.click();
    await page.waitForFunction(
      (n) =>
        document
          .querySelector("#antenna-wave figcaption")
          .textContent.includes("fleet " + n + " 同步峰"),
      fleet,
    );
    const samples = await wave.locator("small").textContent();
    assert.notEqual(samples, samples4);
    assert.notEqual(
      await wave.locator("svg path").first().getAttribute("d"),
      paths4,
    );
    const tick = Number(samples.match(/接收 tick (\d+)/)[1]);
    assert.equal(
      Number(samples.match(/伪距 ([\d.]+) m/)[1]),
      Number((tick * (299792458 / 250000000)).toFixed(2)),
    );
    assert.ok(Math.abs(tick - Number(samples.match(/文件样点 (\d+)/)[1])) <= 1);
    assert.match(await page.locator("#sat-labels").textContent(), /已选同步峰/);
    if (process.env.PACKET_SCREENSHOT)
      await page.screenshot({ path: process.env.PACKET_SCREENSHOT });
    if (process.env.COVERAGE_SCREENSHOT) {
      await page.locator("#flight-tools").click();
      assert.equal(await page.locator("#pose-reception").isVisible(), true);
      await page.screenshot({ path: process.env.COVERAGE_SCREENSHOT });
      await page.locator("#flight-tools").click();
    }
    await page
      .getByRole("button", {
        name: "查看 fleet 4 的伪距与原始 IQ",
        exact: true,
      })
      .click();
    await page.locator("#replay-port").click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-fix")
          ?.textContent.includes("单端口伪距观测秩 4/4"),
      null,
      { timeout: 90000 },
    );
    assert.equal(await page.locator("#iq-record option").count(), 5);
    assert.match(
      await page.locator("#iq-record option:checked").textContent(),
      /fleet 4 /,
    );
    const selectedTick = samples4.match(/接收 tick (\d+)/)[1];
    assert.ok(
      (await page.locator("#iq-evidence").textContent()).includes(
        "本星虚拟接收 tick" + selectedTick,
      ),
    );
    await page.locator("#iq-wave").waitFor({ state: "visible" });
    assert.match(await page.locator("#iq-wave figcaption").textContent(), /fleet 4 · 同步峰处 IQ/);
    assert.ok(
      (await page.locator("#iq-wave small").textContent()).includes(
        "起点 " + samples4.match(/文件样点 (\d+)/)[1],
      ),
    );
    if (process.env.PACKET_REPLAY_SCREENSHOT)
      await page.screenshot({ path: process.env.PACKET_REPLAY_SCREENSHOT });
    assert.equal(
      await initial.evaluate((c) => c === document.querySelector("#airspace")),
      true,
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("partial OCM sky shows the modeled links on Earth while the unavailable ADC supplies no fix", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      reducedMotion: "reduce",
      viewport: { width: 1440, height: 900 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.route("**/navigation-case.json", async (route) => {
      const data = await (await route.fetch()).json();
      data.epochs = data.epochs.slice(0, 2);
      delete data.epochs[1].positions_ecef_m["STARLINK-38128"];
      await route.fulfill({ json: data });
    });
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&camera=orbital&epoch=1&attitudeBoundDeg=5",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(
      () => {
        const info = document.querySelector("#antenna-reception")?.textContent;
        return (
          info?.includes("中心频率过门限 4–5") &&
          info.includes("STARLINK-38128")
        );
      },
      null,
      { timeout: 90000 },
    );
    await page.locator("#epochs button").nth(1).click();
    await page.waitForFunction(() =>
      document
        .querySelector("#coord-frame")
        ?.textContent.includes("OCM 星位 / 天线模型"),
    );
    const names = await page
      .locator("#sat-labels span")
      .filter({ hasText: "模型过门限 · 无 IQ 观测" })
      .allTextContents();
    assert.equal(names.length, 4);
    assert.match(
      await page.locator("#pose-reception").textContent(),
      /≤ 5° · 模型通过 3–5 星.*未评估 STARLINK-38128/,
    );
    assert.match(
      await page.locator("#pose-reception").getAttribute("title"),
      /STARLINK-38128 缺少到达时刻光路所需的 OCM 发射星位/,
    );
    assert.doesNotMatch(
      await page.locator("#inset-caption").textContent(),
      /距同一模拟天线/,
    );
    assert.ok(names.every((s) => !s.includes("STARLINK-38128")));
    assert.equal(
      await page.locator("#sat-labels span").evaluateAll((tags) => {
        const controls = document
          .querySelector(".scene .views")
          .getBoundingClientRect();
        return tags.some((tag) => {
          const box = tag.getBoundingClientRect();
          return (
            box.left < controls.right &&
            box.right > controls.left &&
            box.top < controls.bottom &&
            box.bottom > controls.top
          );
        });
      }),
      false,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /STARLINK-38128 · 天线门限待定 · 缺少到达时刻光路所需的 OCM 发射星位/,
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /OCM 原文历元 .*该窗缺少已解码星位/,
    );
    assert.match(await page.locator("#nav-utc").textContent(), /缺少已校验 IQ/);
    assert.equal(await page.locator("#nav-coordinate").isVisible(), false);
    assert.match(
      await page.locator("#nav-state").textContent(),
      /收星数未知 · 无定位解/,
    );
    if (process.env.PARTIAL_SKY_SCREENSHOT)
      await page.screenshot({ path: process.env.PARTIAL_SKY_SCREENSHOT });
    await page.locator("#flight-tools").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#inset-caption")
        ?.textContent.includes("姿态范围内 3–5 星"),
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("unavailable transmitter inventory leaves the sky count unknown on the shared Earth", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({ reducedMotion: "reduce" });
    await page.route("**/four-code5-diagnostic.json", (route) => route.abort());
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&epoch=1&camera=orbital&attitudeBoundDeg=5",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(() =>
      document.querySelector("#nav-state")?.textContent.includes("收星数未知"),
    );
    assert.equal(await page.locator("#channels input").count(), 0);
    assert.match(
      await page.locator("#antenna-reception").textContent(),
      /启用播发源 — · 地平线上 — · 端口正面 — · 中心频率过门限 —/,
    );
    assert.match(
      await page.locator("#pose-reception").textContent(),
      /播发源清单/,
    );
    assert.match(await page.locator("#nav-metrics").textContent(), /秩 —\/4/);
    assert.equal(await page.locator("#nav-coordinate").isVisible(), false);
    await page.locator("#fem-panel > summary").click();
    await page.locator("#use-fem").uncheck();
    await page.locator("#apply-joint").click();
    await page.locator("#fix").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#geometry-details")
        .textContent.includes("相位中心真值 XYZ（m） 不可用"),
    );
    assert.match(
      await page.locator("#pose-reception").textContent(),
      /有限元天线/,
    );
  } finally {
    await browser.close();
  }
});

test("a full-width Code 5 channel rejects edge tuning and accepts an explicit in-band correction", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: [
      "--enable-webgl",
      "--enable-unsafe-swiftshader",
      "--use-angle=swiftshader",
    ],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&frequencyGHz=12.7",
        process.env.VIEWER_URL || "http://127.0.0.1:8769/",
      ).href,
    );
    const field = page.locator("input[name=frequencyGHz]");
    await page.waitForFunction(() =>
      document.querySelector("#error")?.textContent.includes("10.825–12.575"),
    );
    assert.equal(await field.inputValue(), "12.7");
    assert.equal(await page.locator("#nav-state").textContent(), "导航不可用");
    await field.fill("12.575");
    await page.locator("#apply-joint").click();
    await page.locator("#play").click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#antenna-reception")
          .textContent.includes("已解码 5 个 fleet"),
      null,
      { timeout: 120000 },
    );
    assert.equal(await page.locator("#error").textContent(), "");
  } finally {
    await browser.close();
  }
});

test("fixed single-ADC dwells drive the same flight using independently decoded ranges", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      reducedMotion: "reduce",
    });
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&reception=fixed&epoch=1",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(
      () =>
        document
          .querySelector("#local-inset")
          ?.textContent.includes("固定驻留 Code 5 · 飞行 60 s · 4 星"),
      null,
      { timeout: 120000 },
    );
    assert.match(
      await page.locator("#geometry-details").textContent(),
      /飞控未注入本次位置观测/,
    );
    assert.match(
      await page.locator("#nav-metrics").textContent(),
      /秩 4\/4 · 伪距支持多个/,
    );
    const markers = await page
      .locator("#sat-labels button")
      .filter({ hasText: "驻留第" })
      .allTextContents();
    const orderedFleets = markers
      .map((s) => /fleet (\d+) · 驻留第 (\d+) 颗/.exec(s))
      .sort((a, b) => Number(a[2]) - Number(b[2]));
    assert.deepEqual(
      orderedFleets.map((m) => Number(m[2])),
      [1, 2, 3, 4],
    );
    const order = orderedFleets.map((m) => m[1]).join(" → ");
    assert.equal(order, "0 → 4 → 2 → 1");
    const captionBounds = await page.locator("#inset-caption").boundingBox();
    const h3Tag = await page
      .locator("#sat-labels span")
      .filter({ hasText: "H3 波束中心" })
      .first()
      .boundingBox();
    assert.ok(
      h3Tag &&
        captionBounds &&
        (h3Tag.y >= captionBounds.y + captionBounds.height ||
          h3Tag.y + h3Tag.height <= captionBounds.y ||
          h3Tag.x >= captionBounds.x + captionBounds.width ||
          h3Tag.x + h3Tag.width <= captionBounds.x),
    );
    assert.ok(
      (await page.locator("#inset-caption").textContent()).includes(
        "驻留顺序 " + order,
      ),
    );
    if (process.env.FIRST_FOUR_FLIGHT_SCREENSHOT)
      await page.screenshot({ path: process.env.FIRST_FOUR_FLIGHT_SCREENSHOT });
    for (const entry of orderedFleets) {
      await page
        .locator("#sat-labels button")
        .filter({ hasText: "驻留第 " + entry[2] + " 颗" })
        .click();
      assert.equal(
        await page.locator("#arrival-fleet option:checked").textContent(),
        "fleet " + entry[1],
      );
      await page.getByRole("button", { name: "关闭同步峰波形" }).click();
    }
    const ray = page
      .locator("#sat-labels button")
      .filter({ hasText: "接收来向 · 60 s" });
    await ray.click();
    assert.equal(await page.locator("#arrival-fleet option").count(), 4);
    assert.ok(
      !(await page.locator("#arrival-fleet option").allTextContents()).includes(
        "fleet 3",
      ),
    );
    const chart = page.locator("#antenna-wave .dwell-chart");
    assert.match(await chart.textContent(), /固定驻留 · 4 颗/);
    assert.ok(
      (await chart.textContent()).includes("首批四星 · fleet " + order),
    );
    assert.equal(await chart.locator("circle").count(), 4);
    assert.doesNotMatch(await chart.textContent(), /按峰划窗/);
    await page.locator("#arrival-fleet").selectOption({ label: "fleet 1" });
    await page.getByRole("button", { name: "关闭同步峰波形" }).click();
    await page.locator("#flight-tools").click();
    await page.locator("#fix").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#sat-labels")
        ?.textContent.includes("H3 波束中心 · 搜索起点"),
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /四星以上导航解/,
    );
    if (process.env.INDEPENDENT_DWELL_SCREENSHOT)
      await page.screenshot({ path: process.env.INDEPENDENT_DWELL_SCREENSHOT });
    await page.locator("#replay-gate").click();
    await page.waitForFunction(
      () =>
        document
          .querySelector("#iq-fix")
          ?.textContent.includes("固定驻留伪距观测秩 4/4"),
      null,
      { timeout: 120000 },
    );
    assert.equal(await page.locator("#iq-record option").count(), 4);
    assert.match(
      await page.locator("#iq-record option:checked").textContent(),
      /fleet 1 /,
    );
    await page.locator("#iq-wave").waitFor({ state: "visible" });
    assert.match(await page.locator("#iq-wave figcaption").textContent(), /fleet 1 · 同步峰处 IQ/);
    assert.match(await page.locator("#iq-fix").textContent(), /伪距支持多个/);
    assert.ok(
      (await page.locator("#iq-evidence").textContent()).includes(
        "fleet " + order + " · 标称峰间隔",
      ),
    );
    assert.match(
      await page.locator("#sat-labels").textContent(),
      /驻留第 4 颗/,
    );
    assert.doesNotMatch(
      await page.locator("#sat-labels").textContent(),
      /机载天线导航解/,
    );
  } finally {
    await browser.close();
  }
});

test("reference fixed acquisition shows one decoded fleet and no receiver position on Earth", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
    });
    await page.goto(
      new URL(
        "?view=receiver&recording=reference&reception=fixed",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(
      () =>
        document.querySelector("#iq-count")?.textContent.startsWith("10 条"),
      null,
      { timeout: 120000 },
    );
    const chart = page.locator("#iq-wave .dwell-chart");
    await chart.waitFor({ state: "visible" });
    assert.match(await chart.textContent(), /固定驻留 · 1 颗/);
    assert.equal(await chart.locator("circle").count(), 0);
    assert.match(
      await page.locator("#iq-evidence").textContent(),
      /固定驻留仅解出 1 个不同 fleet/,
    );
    assert.doesNotMatch(await chart.textContent(), /按峰划窗/);
    assert.match(await page.locator("#iq-fix").textContent(), /伪距观测秩 0/);
    assert.ok(
      (await page.locator("#iq-record option").allTextContents()).every((s) =>
        s.includes("fleet 31848"),
      ),
    );
    assert.match(
      await page.locator("#iq-wave .packet-spectrum").textContent(),
      /相对基带功率谱/,
    );
  } finally {
    await browser.close();
  }
});

test("a second OCM pass shows the four overlapping port sources, their IQ window and the independent navigation result", async (t) => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      reducedMotion: "reduce",
      viewport: { width: 1440, height: 900 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(
      new URL(
        "?view=flight&selection=pinned&pass=overlap&epoch=2",
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/",
      ).href,
    );
    await page.waitForFunction(
      () =>
        document
          .querySelector("#antenna-reception")
          ?.textContent.includes("首个重叠峰的 4 个源") &&
        document
          .querySelector("#constellation-count")
          ?.textContent.includes("11,181 星有同刻 OCM"),
      null,
      { timeout: 240000 },
    );
    const info = await page.locator("#antenna-reception").innerText();
    const geometry = await page.locator("#geometry-details").textContent();
    const match = geometry.match(
      /首段 \[(\d+), (\d+)\) · (STARLINK-[0-9、STARLINK-]+)/,
    );
    assert.ok(match, geometry);
    const [first, end] = match.slice(1, 3).map(Number);
    assert.deepEqual([first, end], [1822371, 2033419]);
    const names = match[3].split("、");
    assert.deepEqual(names, [
      "STARLINK-31548",
      "STARLINK-35223",
      "STARLINK-36616",
      "STARLINK-38117",
    ]);
    assert.match(info, /模拟单天线已解码 5 个 fleet · 参与测距 5 颗/);
    assert.match(info, /量化前同样点最多叠加 4 路 · 四路及以上 211048 个样点/);
    assert.match(info, /首个重叠峰的 4 个源 · 本窗成功配对解码 4 个/);
    assert.match(info, /仅用重叠四星的伪距 · 伪距支持多个正传播距离的位置分支/);
    assert.match(info, /STARLINK-35223 · 首次校验失败 4\/4 · 抵消已解码波形后通过/);
    assert.match(geometry, /联合导航解至同一模拟相位中心的三维距离 2\.53 m/);
    assert.equal(await page.locator("#nav-coordinate").isVisible(), true);
    t.diagnostic(info);
    t.diagnostic(await page.locator("#nav-metrics").textContent());
    await page.getByRole("button", { name: "展开星座" }).click();
    await page.waitForFunction(
      names => document.querySelector(".scene").classList.contains("orbital") &&
        names.every(name => document.getElementById("sat-labels").textContent.includes(name)),
      names,
      {timeout: 10000},
    );
    await page.waitForFunction(() => {
      const label = document.getElementById("constellation-count").textContent;
      return label.includes("星未配置）") && label.includes("首个重叠峰 4 路");
    }, null, {timeout: 180000});
    const summary = await page.locator("#constellation-count").innerText();
    const coverage = summary.match(/按抵达姿态过相对门限 ([\d,]+) 星（([\d,]+) 星有播发报文，([\d,]+) 星未配置）/);
    assert.ok(coverage, summary);
    const [passing, configured, without] = coverage.slice(1).map(n => Number(n.replaceAll(",", "")));
    assert.equal(configured, names.length + 1);
    assert.ok(without > 0);
    assert.equal(passing, configured + without);
    assert.match(summary, /地平线上方 453 星（抵达时 453 星）/);
    assert.match(summary, /橙点为未配置的候选星/);
    assert.match(summary, /首个重叠峰 4 路（粉色菱形）/);
    t.diagnostic(summary);
    const labels = await page.locator("#sat-labels").textContent();
    for (const name of names) assert.ok(labels.includes(name), labels);
    assert.match(labels, /STARLINK-35223 · 干扰抵消后解码/);
    if (process.env.OVERLAP_GLOBE_SCREENSHOT)
      await page.screenshot({ path: process.env.OVERLAP_GLOBE_SCREENSHOT });
    await page.getByRole("button", { name: "录波瀑布图", exact: true }).click();
    const dialog = page.locator("#waterfall");
    await dialog.locator("#waterfall-peak").waitFor({ state: "visible" });
    const label = await dialog.locator("#waterfall-peak").innerText();
    assert.ok(label.includes("文件样点 [" + first + ", " + end + ")"), label);
    for (const name of names) assert.ok(label.includes(name), label);
    const bracket = dialog.locator(".wf-peak-track i");
    assert.ok(await bracket.isVisible());
    const raster = await dialog.locator("canvas").boundingBox(),
      marker = await bracket.boundingBox();
    assert.ok(
      marker.y > raster.y &&
        marker.y + marker.height <= raster.y + raster.height &&
        marker.height > 1,
    );
    if (process.env.OVERLAP_WATERFALL_SCREENSHOT)
      await dialog.screenshot({
        path: process.env.OVERLAP_WATERFALL_SCREENSHOT,
      });
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("the flight globe updates catalogue pose bounds and keeps the five decoded ranges", async (t) => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      reducedMotion: "reduce",
      viewport: { width: 1440, height: 900 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.addInitScript(() => {
      const gl = WebGLRenderingContext.prototype,
        upload = gl.bufferData,
        draw = gl.drawArrays;
      const buffers = new WeakMap();
      gl.bufferData = function (target, data, ...args) {
        if (
          target === this.ARRAY_BUFFER &&
          data instanceof Float32Array &&
          data.length > 90000
        ) {
          let uncertain = 0,
            certain = 0;
          for (let i = 3; i < data.length; i += 9) {
            if (data[i] === Math.fround(0.93) && data[i + 2] === 1) uncertain++;
            if (data[i] === 1 && data[i + 1] === Math.fround(0.8)) certain++;
          }
          buffers.set(this.getParameter(this.ARRAY_BUFFER_BINDING), {
            uncertain,
            certain,
          });
        }
        return upload.call(this, target, data, ...args);
      };
      gl.drawArrays = function (mode, start, count) {
        if (mode === this.POINTS && count > 10000)
          window.drawnPose = buffers.get(
            this.getParameter(this.ARRAY_BUFFER_BINDING),
          );
        return draw.call(this, mode, start, count);
      };
    });
    const base = process.env.VIEWER_URL ?? "http://127.0.0.1:8769/";
    await page.goto(
      new URL("?view=flight&selection=pinned&epoch=1&attitudeBoundDeg=5", base).href,
    );
    const label = page.locator("#constellation-count");
    await page.waitForFunction(
      () =>
        window.drawnPose?.uncertain > 0 &&
        document
          .getElementById("constellation-count")
          .textContent.includes("模拟接收机解码 5 星"),
      null,
      { timeout: 180000 },
    );
    await page.getByRole("button", { name: "录波瀑布图", exact: true }).click();
    const waterfall = page.locator("#waterfall");
    await waterfall.locator("canvas").waitFor({state:"visible"});
    assert.match(await waterfall.locator(".wf-source").textContent(), /诊断录波.*ADC 1.*模拟发射 UTC 2026-11-29T13:42:42/);
    assert.match(await waterfall.locator("#waterfall-method").getAttribute("title"), /交错采样窗 SHA-256 [0-9a-f]{64}/);
    assert.equal(await waterfall.locator("#subcarriers").isVisible(), false);
    if (process.env.FLIGHT_WATERFALL_SCREENSHOT)
      await waterfall.screenshot({path:process.env.FLIGHT_WATERFALL_SCREENSHOT});
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "展开星座" }).click();
    await page.waitForFunction(() =>
      document.querySelector(".scene").classList.contains("orbital"),
    );
    assert.equal(await page.locator("#flight-settings").isVisible(), false);
    await page.waitForFunction(() => document.getElementById("constellation-count")
      .textContent.includes("各星抵达时位置 1σ、转角 ≤5°"), null, {timeout: 60000});
    const text = await label.innerText();
    const [nominal, arrivalLower, arrivalUpper] = text.match(
      /按抵达姿态过相对门限 ([\d,]+) 星.*?各星抵达时位置 1σ、转角 ≤5° 的门限保守界 ([\d,]+)–([\d,]+) 星/,
    ).slice(1).map(n => Number(n.replaceAll(",", "")));
    assert.ok(arrivalLower <= nominal && nominal <= arrivalUpper);
    const interval = text.match(
      /共同转角 ≤5° 时过门限保守界 ([\d,]+)–([\d,]+) 星/,
    );
    assert.ok(interval, text);
    const [lo, hi] = interval
      .slice(1)
      .map((n) => Number(n.replaceAll(",", "")));
    const colors = await page.evaluate(() => window.drawnPose);
    t.diagnostic(text);
    assert.ok(
      colors.uncertain > hi - lo,
      "a single common attitude tightens the count",
    );
    assert.ok(colors.certain <= lo && hi <= colors.certain + colors.uncertain);
    assert.match(await page.locator("#nav-metrics").innerText(), /秩 4\/4/);
    if (process.env.GLOBAL_POSE_SCREENSHOT)
      await page.screenshot({ path: process.env.GLOBAL_POSE_SCREENSHOT });
    assert.match(text, /本窗定位采用 5 颗同版 OCM 对应星/);
    const candidates = await page.locator("#sat-labels").evaluate((layer) => {
      const rect = layer.getBoundingClientRect();
      return Array.from(layer.querySelectorAll("button")).flatMap((button) => {
        const name = button.textContent.match(/^STARLINK-\d+/)?.[0];
        if (!name) return [];
        const m = new DOMMatrix(
          getComputedStyle(button.previousElementSibling).transform,
        );
        const x = rect.left + m.e,
          y = rect.top + m.f;
        return document.elementFromPoint(x, y)?.id === "airspace"
          ? [{ x, y, name }]
          : [];
      });
    });
    const popup = page.locator("#orbit-inspector");
    let chosen = null;
    for (const point of candidates) {
      await page.mouse.click(point.x, point.y);
      if (!(await popup.isVisible())) continue;
      if ((await popup.locator("#orbit-heading").innerText()) === point.name) {
        chosen = point.name;
        break;
      }
      await popup.getByRole("button", { name: "关闭卫星轨道详情" }).click();
    }
    assert.ok(
      chosen,
      "a visible ranged satellite on the globe opens its own OCM",
    );
    const contents = await popup.innerText();
    assert.match(contents, /该窗唯一三维解采用了这条伪距/);
    assert.ok(contents.includes("整批下载的 OCM 消息\n" + chosen + "_"), contents);
    assert.match(contents, /两版同刻预报星位的三维距离\s+[\d,.]+ m · ITRF2000/);
    assert.match(contents, /模拟天线处的 OCM 来向\s+当地仰角 [\d.]+° · 真北方位 [\d.]+°/);
    assert.match(contents, /同刻几何斜距\s+[\d.]+ km/);
    assert.match(contents, /偏离口面法线 [\d.]+° · 相对轴向功率 -?[\d.]+ dB · 通过相对门限/);
    assert.match(contents, /假设在此历元发射，抵达运动天线时\s+真空传播 [\d.]+ ms · 当地仰角/);
    assert.match(contents, /真空传播 [^\n]+端口相对轴向功率 -?[\d.]+ dB/);
    await page.locator("#sat-labels").getByText("所选 OCM 至抵达天线的光路", {exact: true}).waitFor({state:"attached"});
    t.diagnostic(contents.match(/当地仰角 [\d.]+° · 真北方位 [\d.]+°/)[0] + " · " +
      contents.match(/[\d.]+ km/)[0] + " · " + contents.match(/偏离口面法线 [^\n]+/)[0]);
    const [, fleet, tick] = contents.match(/fleet (\d+) · PSS 接收 tick (\d+)/);
    const hash = contents.match(/Code 5 分配 SHA-256\s+([0-9a-f]{64})/)[1];
    t.diagnostic(
      chosen +
        " · fleet " +
        fleet +
        " · tick " +
        tick +
        " · " +
        contents.match(/独立伪距\s+([^\n]+)/)[1],
    );
    if (process.env.ORBIT_IQ_SCREENSHOT)
      await page.screenshot({ path: process.env.ORBIT_IQ_SCREENSHOT });
    await popup.getByRole("button", { name: /的 IQ$/ }).click();
    await page.locator("#sat-labels").getByText("所选 OCM 至抵达天线的光路", {exact: true}).waitFor({state:"detached"});
    assert.equal(await page.locator("#arrival-inspector").isVisible(), true);
    assert.match(
      await page.locator("#arrival-fleet").inputValue(),
      new RegExp("^" + hash + "@[0-9]+$"),
    );
    assert.match(
      await page.locator("#antenna-wave figcaption").innerText(),
      new RegExp("fleet " + fleet + " "),
    );
    assert.ok(
      (await page.locator("#antenna-wave small").innerText()).includes(
        "接收 tick " + tick,
      ),
    );
    await page.getByRole("button", { name: "关闭同步峰波形" }).click();
    await page.getByRole("button", { name: "返回跟飞" }).click();
    assert.equal(
      await page.getByRole("button", { name: "展开星座" }).isVisible(),
      true,
    );
    await page.locator("input[name=attitudeBoundDeg]").evaluate((input) => {
      input.value = "";
      input.form.requestSubmit();
    });
    await page.waitForFunction(
      () =>
        window.drawnPose?.uncertain === 0 &&
        document
          .getElementById("constellation-count")
          .textContent.includes("未指定姿态转角"),
    );
    assert.match(await label.innerText(), /模拟接收机解码 5 星/);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("the default globe batches the archived OCM constellation and flight keeps moving with IQ decoding held", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1280, height: 800 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.addInitScript(() => {
      const Original = window.Worker;
      window.Worker = class extends Original {
        postMessage(msg, ...args) {
          if (msg.codedPort) {
            window.heldDecoder = true;
            return;
          }
          return super.postMessage(msg, ...args);
        }
      };
      const gl = WebGLRenderingContext.prototype,
        draw = gl.drawArrays;
      gl.drawArrays = function (mode, first, count) {
        if (mode === this.POINTS) window.constellationDraw = count;
        return draw.call(this, mode, first, count);
      };
    });
    await page.goto(process.env.VIEWER_URL || "http://127.0.0.1:8769/");
    await page.waitForFunction(() => window.constellationDraw > 0);
    const archive = await page.evaluate(async () => {
      const data = await (await fetch("/reports/constellation.json")).json();
      const [utc, rows] = Object.entries(data.epochs)[0];
      return { listed: data.objects.length, count: rows.length, utc };
    });
    assert.equal(
      await page.evaluate(() => window.constellationDraw),
      archive.count,
    );
    assert.match(
      await page.locator("#constellation-count").innerText(),
      new RegExp(archive.listed.toLocaleString("en-US")),
    );
    if (process.env.CONSTELLATION_SCREENSHOT)
      await page.screenshot({ path: process.env.CONSTELLATION_SCREENSHOT });
    const pick = await page.evaluate(async () => {
      const { tangentFrame } = await import("/reports/navigation.mjs");
      const [data, flight] = await Promise.all(["constellation", "navigation-case"].map(async name =>
        (await fetch("/reports/" + name + ".json")).json()));
      const canvas = document.querySelector("#airspace"), gl = canvas.getContext("webgl");
      const rect = canvas.getBoundingClientRect(), program = gl.getParameter(gl.CURRENT_PROGRAM);
      const uniform = name => gl.getUniform(program, gl.getUniformLocation(program, name));
      const eye = uniform("eye"), front = uniform("sight"), up = uniform("cameraUp"), right = uniform("cameraRight");
      const frame = tangentFrame(flight.anchor_ecef_m);
      const dot = (a,b) => a.reduce((sum,v,i) => sum+v*b[i],0);
      let nearest;
      for (const [i,...p] of Object.values(data.epochs)[0]) {
        const delta = frame(p).map((v,j)=>v*1e-6-eye[j]), depth = dot(delta,front);
        if (depth <= 0 || (nearest && depth >= nearest.depth)) continue;
        const x = rect.left + rect.width/2 + 1.05*rect.height*dot(delta,right)/depth;
        const y = rect.top + rect.height/2 - 1.05*rect.height*dot(delta,up)/depth;
        if (document.elementFromPoint(x,y) === canvas)
          nearest = {x,y,depth,name:data.objects[i],sha:data.sources[data.objects[i]].sha256};
      }
      return nearest;
    });
    assert.ok(pick);
    await page.mouse.click(pick.x, pick.y);
    assert.equal(await page.locator("#orbit-heading").innerText(), pick.name);
    assert.ok((await page.locator("#orbit-inspector").innerText()).includes(pick.sha));
    await page.getByRole("button", {name:"关闭卫星轨道详情"}).click();
    await page.locator("#start-joint").click();
    await page.waitForFunction(
      () =>
        window.heldDecoder &&
        parseFloat(document.querySelector("#alt").textContent) > 0,
    );
    const before = await page.locator("#clock").textContent();
    await page.waitForFunction(
      (s) =>
        parseFloat(document.querySelector("#clock").textContent) >
        parseFloat(s) + 1,
      before,
    );
    assert.match(
      await page.locator("#guidance-state").innerText(),
      /IQ 正在解码/,
    );
    assert.match(
      await page.locator("#constellation-count").innerText(),
      /地平线上方 \d[\d,]* 星.*过天线相对门限 \d[\d,]* 星/,
    );
    assert.equal(await page.locator("#nav-coordinate").isHidden(), true);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("a verified airborne fix delivered late steers the current flight without rewriting its earlier control state", async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage();
    await page.addInitScript(() => {
      const Original = window.Worker;
      let windows = 0;
      window.Worker = class extends Original {
        postMessage(msg, ...args) {
          if (msg.codedPort) this.hold = ++windows === 2;
          super.postMessage(msg, ...args);
        }
        set onmessage(handler) {
          super.onmessage = (e) => {
            if (this.hold && e.data.kind === "complete") {
              window.releaseAirborneFix = () => handler.call(this, e);
            } else handler.call(this, e);
          };
        }
      };
    });
    const url = new URL(
      "?view=flight&selection=pinned&epoch=1",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/",
    );
    await page.goto(url.href);
    await page.waitForFunction(
      () => typeof window.releaseAirborneFix === "function",
      null,
      { timeout: 240000 },
    );
    await page.locator("#play").click();
    await page.waitForFunction(
      () => parseFloat(document.querySelector("#clock").textContent) > 62,
    );
    await page.locator("#play").click();
    const readMotion = () =>
      page.evaluate(() =>
        ["clock", "alt", "vel", "roll", "pitch", "yaw"].map(
          (id) => document.getElementById(id).textContent,
        ),
      );
    const before = await readMotion();
    await page.evaluate(() => window.releaseAirborneFix());
    await page.waitForFunction(() =>
      document
        .querySelector("#guidance-state")
        .textContent.includes("Starlink 已校正"),
    );
    assert.deepEqual(await readMotion(), before);
    const details = await page.locator("#geometry-details").textContent();
    const applied = +details.match(
      /飞控应用定位时刻（仿真飞行秒） ([\d.]+)/,
    )[1];
    const close = +details.match(/采样窗结束时刻（飞行秒） ([\d.]+)/)[1];
    assert.ok(
      applied > close && Math.abs(applied - parseFloat(before[0])) <= 0.051,
    );
    await page
      .locator("#epochs button")
      .nth(1)
      .evaluate((e) => e.click());
    await page.waitForFunction(() =>
      document
        .querySelector("#guidance-state")
        .textContent.includes("定位结果尚未送达飞控"),
    );
    assert.ok(await page.locator("#flight-trail-key").isHidden());
    assert.match(
      await page.locator("#nav-state").innerText(),
      /5 星 · 三维导航解/,
    );
  } finally {
    await browser.close();
  }
});

test("local recording supplies the Code 5 transmitters on the existing 3D flight globe", async () => {
  const fs = require("node:fs");
  const path = require("node:path");
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
  });
  try {
    const page = await browser.newPage({ reducedMotion: "reduce", viewport: {width:1440,height:900} });
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(new URL("?view=flight&pass=overlap&epoch=2",
      process.env.VIEWER_URL ?? "http://127.0.0.1:8769/").href);
    const ready = () => document.querySelector("#antenna-reception")?.textContent.includes("参与测距 5 颗");
    await page.waitForFunction(ready, null, {timeout:240000});
    const canvas = await page.locator("canvas").first().elementHandle();
    await page.locator("#flight-tools").click();
    await page.getByText("选择接收通道", {exact:true}).click();
    const [download] = await Promise.all([
      page.waitForEvent("download"),
      page.locator("#save-port-iq").click(),
    ]);
    const bytes = fs.readFileSync(await download.path());
    const bare = {global:{"core:version":"1.2.6","core:datatype":"ci16_le","core:sample_rate":250000000},
      captures:[],annotations:[]};
    const files = page.locator("#replay-source-files");
    await files.setInputFiles([
      {name:"local-adc.sigmf-data", mimeType:"application/octet-stream",buffer:bytes},
      {name:"local-adc.sigmf-meta", mimeType:"application/json",buffer:Buffer.from(JSON.stringify(bare))},
    ]);
    await page.waitForFunction(() => document.querySelector("#replay-source-status")?.textContent.includes("已采用 5 颗"),
      null, {timeout:180000});
    await page.waitForFunction(() => {
      const text = document.querySelector("#antenna-reception")?.textContent;
      return text?.includes("本地 IQ local-adc.sigmf-data") && text.includes("参与测距 5 颗");
    }, null, {timeout:300000});
    await page.locator("#replay-source-details summary").click();
    const audit = JSON.parse(await page.locator("#replay-source-details pre").innerText());
    assert.equal(audit.selected.length, 5);
    assert.equal(audit.excluded.length, 0);
    assert.equal(audit.orbit_search.searched_states, 11181);
    assert.equal(audit.dataset_sha512, require("node:crypto").createHash("sha512").update(bytes).digest("hex"));
    assert.equal(await page.locator("#channels input").count(), 5);
    assert.equal(await canvas.evaluate(el => el.isConnected), true);
    assert.match(await page.locator("#ocm-archive-summary").textContent(), /11,187 份 OCM/);
    assert.match(await page.locator("#ocm-index-link").getAttribute("href"), /overlap-constellation/);
    assert.match(await page.locator("#ocm-flight-link").getAttribute("href"), /overlap-flight/);
    await page.locator("#flight-tools").click();
    await page.getByRole("button", {name:"展开星座", exact:true}).click();
    await page.waitForFunction(() => document.querySelector(".scene")?.classList.contains("orbital") &&
      document.querySelector("#constellation-count")?.textContent.includes("本窗定位采用 5"));
    if (process.env.FLIGHT_REPLAY_SCREENSHOT) await page.screenshot({path:process.env.FLIGHT_REPLAY_SCREENSHOT});
    const reference = path.resolve(__dirname, "../../data/Starlink_Downlink_IQ_250MSps");
    await files.setInputFiles([reference + ".sigmf-meta", reference + ".bin"]);
    await page.waitForFunction(() => document.querySelector("#replay-source-status")?.textContent.includes("仍为 local-adc.sigmf-data"),
      null, {timeout:180000});
    const exclusion = JSON.parse(await page.locator("#replay-source-details pre").textContent());
    assert.equal(exclusion.excluded.length, 10);
    assert.ok(exclusion.excluded.every(r => r.fleet === 31848));
    assert.equal(exclusion.selected.length, 0);
    assert.equal(exclusion.orbit_search.status, "unavailable");
    assert.equal(exclusion.orbit_search.searched_states, 0);
    assert.ok(exclusion.orbit_search.packet_epochs_outside_index > 0);
    assert.match(await page.locator("#antenna-reception").textContent(), /本地 IQ local-adc/);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("the receiver globe identifies five exact OCM states in ordinary IQ without a clock or fix", async () => {
  const {catalogueRecording} = await import("./flight-inputs.mjs");
  const {expected, bytes, meta} = await catalogueRecording();
  const browser = await chromium.launch({executablePath: process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader","--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({reducedMotion:"reduce", viewport:{width:1450,height:960}});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(new URL("?view=receiver", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/").href);
    await page.locator("#iq-files").setInputFiles([
      {name:"catalogue-test.sigmf-data",mimeType:"application/octet-stream",buffer:bytes},
      {name:"catalogue-test.sigmf-meta",mimeType:"application/json",buffer:meta},
    ]);
    await page.waitForFunction(() => document.querySelector("#iq-count")?.textContent.includes("核对 5 个 OCM"),
      null, {timeout:180000});
    const labels = page.locator("#sat-labels");
    const options = page.locator("#iq-record option");
    assert.equal(await options.count(), 5);
    for (const source of expected.sources) {
      const label = (await options.allTextContents()).find(s => s.includes(source.object));
      assert.ok(label);
      await labels.getByRole("button").filter({hasText:source.object}).click();
      const field = page.locator("#flight-evidence-details pre");
      await page.waitForFunction(id => JSON.parse(document.querySelector("#flight-evidence-details pre").textContent)
        .ocm_match?.message_id === id, source.message_id);
      const evidence = JSON.parse(await field.textContent());
      assert.equal(evidence.ocm_match.sha256, source.sha256);
      assert.equal(await page.locator("#iq-record option:checked").textContent(), label);
      assert.equal(evidence.archive_search.searched_packet_epochs, 1);
      assert.equal(evidence.localization.position_ecef_m, null);
      assert.equal(evidence.pss_sample.original_stream_index, null);
      await page.waitForFunction(sample => document.querySelector("#iq-wave small").textContent.endsWith("起点 " + sample),
        evidence.pss_sample.storage_index);
      await page.waitForFunction(name => document.querySelector("#sat-labels")?.textContent.includes(name),
        source.object);
    }
    assert.match(await page.locator("#iq-fix").textContent(), /秩 0\/4/);
    assert.match(await page.locator("#iq-evidence").textContent(), /缺同刻硬件锁定记录/);
    assert.doesNotMatch(await labels.textContent(), /参与测距|机载天线导航解/);
    if (process.env.RECEIVER_ORBIT_SCREENSHOT)
      await page.screenshot({path:process.env.RECEIVER_ORBIT_SCREENSHOT});
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test("a bare ADC recording adds five catalogue satellites to the same 3D flight and joint fix", async t => {
  const {catalogueRecording} = await import("./flight-inputs.mjs");
  const {expected, bytes, meta} = await catalogueRecording();
  const browser = await chromium.launch({executablePath: process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader","--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({reducedMotion:"reduce", viewport:{width:1440,height:900}});
    const errors=[];
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(new URL("?view=flight&pass=overlap&epoch=2",
      process.env.VIEWER_URL ?? "http://127.0.0.1:8769/").href);
    await page.waitForFunction(() => document.querySelector("#replay-source-input")?.hidden === false);
    await page.locator("#flight-tools").click();
    await page.getByText("选择接收通道",{exact:true}).click();
    const canvas = await page.locator("canvas").first().elementHandle();
    await page.locator("#replay-source-files").setInputFiles([
      {name:"catalogue-test.sigmf-data",mimeType:"application/octet-stream",buffer:bytes},
      {name:"catalogue-test.sigmf-meta",mimeType:"application/json",buffer:meta},
    ]);
    await page.waitForFunction(() => /已采用|仍为/.test(document.querySelector("#replay-source-status")?.textContent),
      null,{timeout:180000});
    assert.match(await page.locator("#replay-source-status").textContent(), /已采用 5 颗/);
    const report = JSON.parse(await page.locator("#replay-source-details pre").textContent());
    assert.equal(report.orbit_search.searched_states,11181);
    assert.deepEqual(report.selected.map(r => r.object).sort(),expected.sources.map(s => s.object).sort());
    await page.locator("#flight-tools").click();
    await page.getByRole("button",{name:"展开星座",exact:true}).click();
    await page.waitForFunction(() => {
      const count = document.querySelector("#constellation-count")?.textContent;
      return document.querySelector("#antenna-reception")?.textContent.includes("本地 IQ catalogue-test") &&
        count?.includes("按抵达姿态过相对门限") && count.includes("本窗定位采用 5 颗");
    },null,{timeout:300000});
    assert.ok(await canvas.evaluate(c => c.isConnected));
    assert.match(await page.locator("#nav-state").textContent(),/5 星 · 三维导航解/);
    t.diagnostic(await page.locator("#nav-metrics").textContent());
    t.diagnostic(await page.locator("#constellation-count").textContent());
    if(process.env.FLIGHT_CATALOGUE_REPLAY_SCREENSHOT)
      await page.screenshot({path:process.env.FLIGHT_CATALOGUE_REPLAY_SCREENSHOT});
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test("orbit verification links open the correct files for the displayed flight", async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader", "--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({reducedMotion:"reduce"});
    for (const pass of ["", "&pass=overlap"]) {
      await page.goto(new URL("?view=flight&epoch=2" + pass,
        process.env.VIEWER_URL ?? "http://127.0.0.1:8769/").href);
      await page.waitForFunction(() => document.querySelector("#ocm-archive-summary")?.textContent.includes("11,187 份 OCM"));
      const [report, index, flight] = await page.evaluate(async () => {
        return Promise.all(["ocm-archive-report", "ocm-index-link", "ocm-flight-link"].map(async id => {
          const response = await fetch(document.getElementById(id).href);
          return response.json();
        }));
      });
      assert.equal(report.official_manifest_sha256, index.manifest_sha256);
      const expected = pass ? "2026-11-30" : "2026-11-29";
      assert.ok(flight.epochs[2].utc.startsWith(expected));
      assert.ok(index.epochs[flight.epochs[2].utc].length > 10000);
    }
  } finally {
    await browser.close();
  }
});

test("flight globe marks the objects gained and lost to FEM bending at their receive times", async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader","--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({reducedMotion:"reduce",viewport:{width:1440,height:900}});
    const errors=[];
    page.on("pageerror",e=>errors.push(e.message));
    await page.addInitScript(()=>{
      const gl=WebGLRenderingContext.prototype, draw=gl.drawArrays;
      gl.drawArrays=function(mode,start,count) {
        if(mode===this.POINTS) {
          const program=this.getParameter(this.CURRENT_PROGRAM);
          const ring=program && this.getUniformLocation(program,"flexureRing");
          if(ring && this.getUniform(program,ring)) window.lastFlexureDraw=count;
        }
        return draw.call(this,mode,start,count);
      };
    });
    await page.goto(new URL("?view=flight&selection=pinned&pass=overlap&epoch=2",process.env.VIEWER_URL??"http://127.0.0.1:8769/").href);
    await page.getByRole("button",{name:"展开星座",exact:true}).click();
    await page.waitForFunction(()=>{
      const text=document.getElementById("constellation-count")?.textContent;
      return text?.includes("同机体刚性支架过门限 342 星 · 挠曲后新增 1 星、移出 7 星") &&
        text.includes("本窗定位采用 5") && window.lastFlexureDraw===8;
    }, null,{timeout:300000});
    if(process.env.FLIGHT_FLEXURE_SCREENSHOT) await page.screenshot({path:process.env.FLIGHT_FLEXURE_SCREENSHOT});
    await page.locator("#flight-tools").click();
    await page.getByText("解算几何与协方差",{exact:true}).click();
    assert.equal(await page.locator("#flexure-stars button").count(),8);
    await page.getByRole("button",{name:"挠曲后新增 STARLINK-5352",exact:true}).click();
    const dialog = page.locator("#orbit-inspector");
    assert.equal(await dialog.isVisible(),true);
    assert.match(await dialog.innerText(),/刚性 \/ 挠曲相对功率 0\.061509 \/ 0\.063907/);
    assert.match(await dialog.innerText(),/挠曲后进入门限/);
    assert.match(await dialog.innerText(),/光程差 0\.362 mm/);
    await page.keyboard.press("Escape");
    await page.getByRole("button",{name:"挠曲后移出 STARLINK-5888",exact:true}).click();
    assert.match(await dialog.innerText(),/挠曲后移出门限/);
    assert.deepEqual(errors,[]);
  } finally {await browser.close();}
});


test("the GNSS serial preflight distinguishes observation packets from acknowledged configuration", async () => {
  const { readFile } = require("node:fs/promises");
  const browser = await chromium.launch({executablePath: process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader", "--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({acceptDownloads:true});
    const url = new URL("?view=flight&render=software", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, {waitUntil:"domcontentloaded"});
    const prefix = "#usb-hybrid-serial-observation-";
    const file = page.locator(prefix + "file");
    const status = page.locator(prefix + "status");
    const save = page.locator(prefix + "export");
    await page.waitForFunction(selector => typeof document.querySelector(selector)?.onchange === "function", prefix + "file");
    const diagnostics = page.locator("#signal-diagnostics");
    if (!await diagnostics.isVisible()) await page.locator("#deck-signal").click();
    if (await diagnostics.getAttribute("open") === null) await diagnostics.locator(":scope > summary").click();
    const rinex = page.locator("#signal-rinex-tools");
    if (await rinex.getAttribute("open") === null) await rinex.locator(":scope > summary").click();
    await page.getByText("接收机串口预检", {exact:true}).click();

    const record = body => {
      const checksum = Buffer.from(body).reduce((a, b) => a ^ b, 0);
      return Buffer.from("$" + body + "*" + checksum.toString(16).padStart(2, "0") + "\r\n");
    };
    async function inspect(buffer) {
      await file.setInputFiles({name:"synthetic-gnss.bin", mimeType:"application/octet-stream", buffer});
      await save.waitFor({state:"visible"});
      const saved = page.waitForEvent("download");
      await save.click();
      return JSON.parse(await readFile(await (await saved).path(), "utf8"));
    }
    const control = Buffer.from("BACE04000501060100000A010501", "hex");
    const firmware = record("GPTXT,01,01,02,SW=synthetic");
    const rate = Buffer.from("BACE04000604C8000000CC000604", "hex");
    const unavailable = await inspect(Buffer.concat([firmware, control, rate]));
    assert.match(await status.textContent(), /synthetic.*缺少原始测量帧/);
    assert.match(await status.textContent(), /导航周期末次回读 200 ms/);
    assert.equal(unavailable.casic.command_acknowledgments["06/01"].accepted, 1);
    assert.equal(unavailable.casic.distinct_receiver_epochs_with_valid_pseudorange, 0);
    assert.equal(unavailable.rinex_input_preflight.observation_coverage, null);
    assert.deepEqual(unavailable.casic_reported_navigation_periods,
      [{byte_offset:firmware.length+control.length, navigation_period_ms:200, reserved:0}]);

    const casic = (messageClass, messageId, payload) => {
      const header = Buffer.from([0, 0, messageClass, messageId]);
      header.writeUInt16LE(payload.length);
      const bytes = Buffer.concat([header, payload]);
      let sum = 0;
      for (let offset = 0; offset < bytes.length; offset += 4) sum = (sum + bytes.readUInt32LE(offset)) >>> 0;
      const checksum = Buffer.alloc(4);
      checksum.writeUInt32LE(sum);
      return Buffer.concat([Buffer.from([0xba, 0xce]), bytes, checksum]);
    };
    const navTime = Buffer.alloc(24);
    navTime.writeUInt32LE(2000);
    navTime.writeUInt16LE(2026, 14);
    Buffer.from([12, 15, 5, 33, 45, 7, 0, 3]).copy(navTime, 16);
    const nextPulse = Buffer.alloc(24);
    nextPulse.writeUInt32LE(2000);
    nextPulse.writeDoubleLE(192844, 8);
    nextPulse.writeUInt16LE(2449, 16);
    nextPulse[18] = 0x10;
    nextPulse[19] = 3;
    const repeatedPulse = Buffer.from(nextPulse);
    repeatedPulse.writeUInt32LE(3000);
    const timing = await inspect(Buffer.concat([casic(1, 0x10, navTime), casic(2, 0, nextPulse), casic(2, 0, repeatedPulse)]));
    assert.match(await status.textContent(), /有效 UTC 1 条 · 脉冲预报 2 条 · 重复预报 1 条 · PPS 边沿待测/);
    assert.equal(timing.casic_timing.same_receiver_uptime_comparison.pairs[0].reported_next_pulse_minus_nav_epoch_s, 1);
    assert.equal(timing.casic_timing.hardware_pps_edge, null);
    assert.equal(timing.status, "unavailable");

    const navSol = Buffer.alloc(72);
    Buffer.from([7, 7, 0, 1]).copy(navSol, 4);
    navSol.writeUInt16LE(2449, 14);
    navSol.writeDoubleLE(192843.125, 16);
    navSol.writeDoubleLE(6378137, 24);
    const invalidPos = Buffer.from(navSol);
    invalidPos[4] = 3;
    invalidPos.writeUInt32LE(200, 0);
    const navPv = Buffer.alloc(80);
    navPv[4] = 7;
    navPv.writeFloatLE(5, 40);
    navPv.writeFloatLE(9, 44);
    const gst = record("GNGST,053345.125,0.5,,,,1.0,2.0,3.0");
    const pvtOnly = await inspect(Buffer.concat([casic(1, 2, navSol), casic(1, 3, navPv), gst, casic(1, 2, invalidPos)]));
    assert.match(await status.textContent(), /缺少原始测量帧.*NAV-SOL 三维解及 GPS 历元 1／2 条/);
    assert.match(await status.textContent(), /GST 配对 1／1.*NAV-PV 配对 1／1.*融合协方差待标定/);
    assert.equal(pvtOnly.casic_navigation_solutions.records[0].receiver_utc, "2026-12-15T05:33:45.125000000Z");
    assert.equal(pvtOnly.casic_navigation_solutions.records[1].position_ecef_m, null);
    assert.equal(pvtOnly.casic_navigation_solutions.hardware_time_alignment_verified, null);
    assert.deepEqual(pvtOnly.receiver_position_quality.gst[0].reported_sigma_enu_m, [2, 1, 3]);
    assert.equal(pvtOnly.receiver_position_quality.fusion_covariance_ecef_m2, null);

    const payload = Buffer.alloc(48);
    payload.writeDoubleLE(123.2, 0);
    payload.writeUInt16LE(2400, 8);
    payload[11] = 1;
    payload[13] = 1;
    payload.writeDoubleLE(22000000, 16);
    payload.writeDoubleLE(100000000, 24);
    payload.writeFloatLE(-1000, 32);
    payload[46] = 3;
    const body = Buffer.concat([Buffer.from([2, 21, 48, 0]), payload]);
    let a = 0, b = 0;
    for (const byte of body) {
      a = (a + byte) & 255;
      b = (a + b) & 255;
    }
    const available = await inspect(Buffer.concat([Buffer.from([0xb5, 0x62]), body, Buffer.from([a, b])]));
    assert.match(await status.textContent(), /1 条有效伪距.*1 条有效相位/);
    assert.doesNotMatch(await status.textContent(), /缺少原始测量帧/);
    assert.equal(available.status, "available");
    assert.equal(available.ubx.distinct_receiver_epochs_with_valid_pseudorange, 1);
    assert.equal(available.hardware_time_alignment_verified, null);

    const rxm2 = Buffer.alloc(16 + 2 * 32);
    rxm2.writeUInt32LE(1000);
    rxm2.writeInt32LE(-(1 << 29), 4);
    rxm2.writeUInt16LE(2449, 8);
    rxm2[11] = 2;
    rxm2[12] = 0x0b;
    for (const [index, signal, flags] of [[0, 11, 0x17], [1, 13, 0x07]]) {
      const offset = 16 + 32 * index;
      rxm2.writeDoubleLE(22000000, offset);
      rxm2.writeDoubleLE(200, offset + 8);
      rxm2.writeFloatLE(-10, offset + 16);
      Buffer.from([1, 12, signal]).copy(rxm2, offset + 20);
      rxm2[offset + 30] = flags;
    }
    const modern = await inspect(casic(0x13, 0, rxm2));
    assert.match(await status.textContent(), /1 条有效伪距.*2 条有效相位/);
    assert.equal(modern.casic.rxm2_measx_frames, 1);
    assert.equal(modern.casic.distinct_receiver_epochs_with_valid_pseudorange, 1);
    assert.equal(modern.hardware_time_alignment_verified, null);
    assert.match(await status.textContent(), /C2I\/C6I 0／1/);

    rxm2[16 + 32 + 30] = 0x17;
    const complete = await inspect(casic(0x13, 0, rxm2));
    assert.match(await status.textContent(), /C2I\/C6I 1／1/);
    const coverage = complete.rinex_input_preflight.observation_coverage;
    assert.equal(coverage.dual_signal_coverage["C2I/C6I"].epochs_with_complete_satellite, 1);
    assert.equal(coverage.clock_referenced_epochs, 0);

    rxm2[12] = 0x03;
    const unreliable = await inspect(casic(0x13, 0, rxm2));
    assert.equal(unreliable.status, "unavailable");
    assert.equal(unreliable.casic.raw_frames_with_invalid_receiver_time, 1);
    assert.equal(unreliable.casic.distinct_receiver_epochs_with_valid_pseudorange, 0);
  } finally {
    await browser.close();
  }
});

test("the position panel compares three satellite baselines using an independent trajectory", async () => {
  const { readFile } = require("node:fs/promises");
  const browser = await chromium.launch({executablePath: process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader", "--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({acceptDownloads: true});
    const url = new URL("?view=flight&render=software", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, {waitUntil:"domcontentloaded"});
    const field = name => page.locator("#satellite-replay-" + name);
    await page.waitForFunction(() => typeof document.querySelector("#satellite-replay-run")?.onclick === "function");
    const panel = page.locator("#satellite-position-replay");
    if (!await panel.isVisible()) await page.locator('[data-deck-tool="position"]').click();
    await panel.locator("summary").click();

    const origin = (2300n * 604800n + 100n) * 1000000000n;
    const stamp = (ms, fraction_ns = 0) => ({gps_ns: String(origin + BigInt(ms) * 1000000n), fraction_ns});
    const record = (ms, ready, offset, fraction = 0) => ({
      epoch_gps:stamp(ms, fraction), available_gps:stamp(ready), spatial_rank:3,
      position_ecef_m:[6378139, offset, 0], covariance_ecef_m2:[[4,0,0],[0,4,0],[0,0,4]],
    });
    const track = (source, solutions) => ({
      source, solutions, reference_point:"common antenna", relative_clock_bound_ms:0,
      time_sync_source:"synthetic common clock", uncertainty_source:"synthetic covariance",
    });
    const manifest = {satellite_replay:{
      schedule:{source:"synthetic planned windows", first_epoch_gps:stamp(0),
        period_ns:200000000, period_count:2, deadline_after_window_ms:50},
      reference_point:"common antenna", coordinate_alignment_source:"synthetic common WGS84 ECEF",
      max_difference_squared:16,
      gnss:track("synthetic GNSS", [record(100, 110, 4, 0.125), record(300, 310, 9)]),
      ku:track("synthetic Ku", [record(100, 112, -4, 0.125), record(300, 451, 8)]),
      reference:{
        source:"synthetic moving RTK", reference_point:"common antenna",
        alignment_source:"synthetic GPST and antenna", independent_of_solutions:true,
        limits:{max_skew_ms:0,max_speed_m_s:50,reference_position_bound_m:0,relative_clock_bound_ms:0},
        rtk_text:"% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q\n2300 100.100000000125 6378137 0 0 1\n2300 100.3 6378137 8 0 1\n",
      },
    }};
    async function evaluate() {
      await field("manifest").setInputFiles({
        name:"synthetic-satellite-replay.json", mimeType:"application/json", buffer:Buffer.from(JSON.stringify(manifest)),
      });
      await field("run").click();
      await field("export").waitFor({state:"visible"});
      const saved = page.waitForEvent("download");
      await field("export").click();
      return JSON.parse(await readFile(await (await saved).path(), "utf8"));
    }
    const replay = await evaluate();
    assert.equal(replay.schema, "leopnt.satellite-position-replay/v1");
    assert.match(await field("status").textContent(), /离线回放 · 2 个计划窗/);
    assert.deepEqual(await field("branches").locator('[data-satellite-metric="admitted"] td').allTextContents(),
      ["2 / 2", "1 / 2", "1 / 2"]);
    assert.match(await field("paired").textContent(), /共同历元 1.*相对 GNSS 2\.472–2\.472 m.*相对 Ku/);
    assert.deepEqual(replay.rows[0].gnss_ku.observation_epoch, stamp(100, 0.125));
    assert.equal(replay.rows[1].ku.reason, "solution_arrived_after_deadline");
    assert.equal(replay.hardware_publication, null);

    const originalReference = manifest.satellite_replay.reference.rtk_text;
    manifest.satellite_replay.reference.rtk_text += "2300 100.100000000125 0 0 0 2\n";
    const conflicted = await evaluate();
    assert.equal(conflicted.rows[0].gnss_ku.reference_reason, "reference_epoch_explicitly_unusable");
    assert.equal(conflicted.rows[0].gnss_ku.reference_score, null);
    assert.deepEqual(conflicted.rows[0].gnss_ku.observation_epoch, replay.rows[0].gnss_ku.observation_epoch);
    manifest.satellite_replay.reference.rtk_text = originalReference;

    // Integral GPST samples align this diagnostic fixture to actual IMU endpoints.
    const utc = ms => new Date(Date.UTC(2024, 1, 4, 0, 1, 22, ms)).toISOString();
    manifest.satellite_replay.gnss.solutions[0].epoch_gps = stamp(100);
    manifest.satellite_replay.ku.solutions[0].epoch_gps = stamp(100);
    manifest.satellite_replay.reference.rtk_text = manifest.satellite_replay.reference.rtk_text
      .replace("100.100000000125", "100.1");
    manifest.satellite_replay.inertial_comparison = {
      reference_independent_of_inertial_inputs:true,
      segments:[{label:"恢复检查",source:"synthetic restoration test",phase:"recovery",first_period:1,period_count:1}],
    };
    manifest.raw_imu = {
      source:"synthetic IMU", sensor_calibration_source:"synthetic calibration", time_sync_source:"synthetic GPST",
      reference_point:"common antenna", body_frame:"FRD", max_sample_gap_ms:110, relative_clock_bound_ms:0,
      samples:[0,100,200,300].map(ms => ({
        utc:utc(ms),available_utc:utc(ms+1),gyro_rad_s:[0,0,7.292115e-5],specific_force_m_s2:[9.78,0,0],
      })),
    };
    manifest.inertial_replay = {
      initialization_source:"synthetic seed",reference_point:"common antenna",
      max_arc_ms:350,max_output_latency_ms:50,
      initial:{utc:utc(0),available_utc:utc(1),position_ecef_m:[6378137,-4,0],
        velocity_ecef_m_s:[0,40,0],body_to_ecef_wxyz:[1,0,0,0]},
      position_aiding:{max_innovation_squared:25},
      error_state:{
        source:"synthetic initial and sensor covariance",gyro_bias_frd_rad_s:[0,0,0],accelerometer_bias_frd_m_s2:[0,0,0],
        initial_covariance:Array.from({length:15}, (_, i) => Array.from({length:15}, (_, j) => i === j ? 0.1 : 0)),
        gyro_white_psd_frd_rad2_per_s:[1e-5,1e-5,1e-5],accelerometer_white_psd_frd_m2_per_s3:[0.02,0.02,0.02],
        gyro_bias_walk_psd_frd_rad2_per_s3:[1e-7,1e-7,1e-7],accelerometer_bias_walk_psd_frd_m2_per_s5:[1e-5,1e-5,1e-5],
      },
    };
    const dynamic = (await evaluate()).inertial_comparison;
    assert.equal(dynamic.overview.inertial_aided.admitted_fixes, 2);
    assert.equal(dynamic.overview.paired.common_scored_windows, 1);
    assert.match(await field("inertial-rows").textContent(), /全部1／2（共 2）1.*恢复检查0／1（共 1）0/);
    assert.match(await field("inertial-events").textContent(), /恢复检查.*GNSS 100\.0 ms／Ku —/);
    assert.match(await field("inertial-events").textContent(), /缺少原始观测标识的辅助更新.*GNSS 2 次／Ku 1 次/);

    assert.equal(dynamic.delivery_trace, null);
    const comparisonInput = manifest.satellite_replay.inertial_comparison;
    const trace = {
      solver_log_source:"synthetic solver events", consumer_log_source:"synthetic consumer events",
      clock_alignment_source:"synthetic GPST", solver_relative_clock_bound_ms:0,
      consumer_relative_clock_bound_ms:0, consumer_observation:{from:stamp(0), until:stamp(400)},
      aiding_age_limits:{source:"synthetic age limits",gnss_max_age_ms:60,ku_max_age_ms:200},
      rows:dynamic.rows.map(({period, inertial}) => {
        const {estimate_epoch, position_ecef_m, uncertainty, last_applied_satellite_epochs} = inertial;
        const payload_json = JSON.stringify({estimate_epoch, position_ecef_m,
          covariance_ecef_m2:uncertainty.matrix_ecef_m2, last_applied_satellite_epochs});
        return {period, solver:{epoch:stamp(120 + period * 200),payload_json},
          consumer:{epoch:stamp(130 + period * 200),payload_json}};
      }),
    };
    comparisonInput.delivery_trace = trace;
    const delivered = (await evaluate()).inertial_comparison;
    assert.equal(delivered.hardware_publication, null);
    assert.equal(delivered.delivery_trace.on_time_periods, 2);
    assert.equal(delivered.delivery_trace.confirmed_fresh_receipts, 2);
    assert.deepEqual(delivered.delivery_trace.aiding_freshness.on_time_periods_by_aiding_age,
      {within_limit:1,exceeded:1,uncertain:0});
    assert.deepEqual(delivered.delivery_trace.rows[1].aiding_age_assessment,
      {gnss:"within_limit",ku:"exceeded"});
    assert.match(await field("inertial-events").textContent(), /均在年龄门限内 · 1／2 窗 · 按时但超龄 1 窗/);
    assert.match(await field("inertial-events").textContent(), /最近采用的卫星观测到收件 P95.*Ku 230.00–230.00 ms/);
    assert.equal(delivered.delivery_trace.rolling_on_time_consumer_cadence.every_complete_window_has_exactly_one_receipt, true);
    assert.match(await field("inertial-events").textContent(), /融合收件日志核验 · 按时 2／2 窗 · 滚动收件覆盖下界 100\.00%/);
    assert.equal(delivered.delivery_trace.causal_latency.sample_count, 2);
    assert.deepEqual(delivered.delivery_trace.causal_latency.p95_estimate_to_consumer_bounds_ms, [30,30]);
    assert.match(await field("inertial-events").textContent(), /定位历元至收件 30\.00–30\.00 ms.*解算完成至收件 10\.00–10\.00 ms/);
    trace.require_replay_input_binding = true;
    const missingInputBinding = (await evaluate()).inertial_comparison.delivery_trace;
    assert.equal(missingInputBinding.on_time_periods, 0);
    assert.equal(missingInputBinding.recorded_outcomes.solver_payload_replay_input_digest_missing, 2);
    assert.equal(missingInputBinding.replay_input_binding.matching_solver_and_consumer_payloads, 0);
    assert.match(await field("inertial-events").textContent(), /载荷缺少回放输入摘要 · 2 窗/);
    delete trace.require_replay_input_binding;
    trace.consumer_relative_clock_bound_ms = 0.5;
    trace.consumer_observation = {from:stamp(130), until:stamp(400)};
    const boundary = (await evaluate()).inertial_comparison.delivery_trace;
    assert.equal(boundary.on_time_periods, 1);
    assert.equal(boundary.completion_to_consumer_samples, 1);
    assert.equal(boundary.rows[0].outcome, "consumer_event_observation_boundary_uncertain");
    assert.match(await field("inertial-events").textContent(), /收件时标跨越连续观测区间边界 · 1 窗/);
    trace.consumer_relative_clock_bound_ms = 0;
    trace.consumer_observation = {from:stamp(0), until:stamp(400)};
    trace.consumer_observation_gaps = [{from:stamp(110), until:stamp(150)}];
    const gapped = (await evaluate()).inertial_comparison.delivery_trace;
    assert.equal(gapped.on_time_periods, 1);
    assert.equal(gapped.rows[0].outcome, "consumer_event_in_observation_gap");
    assert.equal(gapped.rolling_on_time_consumer_cadence.complete_window_start_count, 50_000_001);
    assert.match(await field("inertial-events").textContent(), /日志有 1 段观测空档 · 已观测 360\.00／400\.00 ms/);
    delete trace.consumer_observation_gaps;
    trace.rows[1].consumer.payload_json += " ";
    const incomplete = (await evaluate()).inertial_comparison;
    assert.equal(incomplete.delivery_trace.on_time_periods, 1);
    assert.equal(incomplete.delivery_trace.rows[1].causal_latency, null);
    assert.equal(incomplete.delivery_trace.recorded_outcomes.consumer_payload_does_not_match_solver_bytes, 1);
    trace.rows[1].consumer.payload_json = trace.rows[1].solver.payload_json;
    manifest.satellite_replay.schedule.deadline_after_window_ms = 150;
    trace.rows[0].consumer.epoch = stamp(340);
    const stale = (await evaluate()).inertial_comparison.delivery_trace;
    assert.equal(stale.on_time_periods, 1);
    assert.equal(stale.recorded_outcomes.repeated_or_out_of_order_observation, 1);
    assert.match(await field("inertial-events").textContent(), /旧解在更新的解之后到达 · 1 窗/);
    trace.consumer_relative_clock_bound_ms = 0.5;
    trace.rows[0].consumer.epoch = stamp(330);
    const uncertain = (await evaluate()).inertial_comparison.delivery_trace;
    assert.equal(uncertain.on_time_periods, 1);
    assert.equal(uncertain.recorded_outcomes.consumer_receipt_order_uncertain, 1);
    assert.match(await field("inertial-events").textContent(), /新旧解收件顺序不确定 · 1 窗/);
    manifest.satellite_replay.schedule.deadline_after_window_ms = 50;
    delete comparisonInput.delivery_trace;

    const gnssFixes = manifest.satellite_replay.gnss.solutions;
    gnssFixes[0].observation_ids = ["synthetic GNSS receiver pick at 100 ms"];
    gnssFixes[1].observation_ids = [...gnssFixes[0].observation_ids, "synthetic current pick"];
    manifest.satellite_replay.ku.solutions[0].observation_ids = ["synthetic Ku receiver pick at 100 ms"];
    const screened = (await evaluate()).inertial_comparison;
    assert.equal(screened.overview.inertial_aided.admitted_fixes, 2);
    assert.deepEqual(screened.inertial_observation_reuse.gnss,
      {applied_with_ids:1, applied_without_ids:0, overlapping_fixes_rejected:1});
    assert.match(await field("inertial-events").textContent(), /重复使用原始观测，已跳过辅助更新.*GNSS 1 次/);
    assert.doesNotMatch(await field("inertial-events").textContent(), /缺少原始观测标识/);

    manifest.satellite_replay.reference.independent_of_solutions = false;
    const unscored = await evaluate();
    assert.match(await field("status").textContent(), /参考独立性未声明/);
    assert.match(await field("paired").textContent(), /共同历元 0/);
    assert.equal(unscored.paired_comparison.p95_gain_vs_ku_bands_m, null);
    assert.equal(unscored.inertial_comparison.overview.inertial_aided.admitted_fixes, 2);
    assert.equal(unscored.inertial_comparison.overview.inertial_aided.scored_fixes, 0);

    manifest.satellite_replay.reference.independent_of_solutions = true;
    manifest.raw_imu.samples = manifest.raw_imu.samples.map(({gyro_rad_s, specific_force_m_s2}, index) => ({
      acquisition_tick:String(1000 + 100000 * index), available_tick:String(2000 + 100000 * index),
      gyro_rad_s, specific_force_m_s2,
    }));
    manifest.raw_imu.clock_transfer = {
      clock_id:"synthetic device ticks", latch_scope:"hardware_common_edge", diagnostic:true,
      pps_evidence_source:"synthetic simultaneous edges", interpolation_bound_source:"synthetic timing budget",
      nominal_tick_rate_hz:1e6, rate_limit_ppm:10, holdout_limit_ns:3000,
      edge_uncertainty_ns:50000, interpolation_error_bound_ns:250000,
      edges:[{tick:"1000", gps_ns:String(origin)},
        {tick:"1001002", gps_ns:String(origin + 1000000000n)},
        {tick:"2001000", gps_ns:String(origin + 2000000000n)}],
    };
    const clocked = await evaluate();
    assert.equal(clocked.imu_clock_transfer.mapped_acquisition_count, 4);
    assert.equal(clocked.imu_clock_transfer.fit.maximum_absolute_holdout_residual_ns, 2000);
    assert.match(await field("status").textContent(), /诊断 IMU 对时 · 4 个样本，时间误差上界约 0\.352 ms/);
    assert.equal(clocked.inertial_comparison.overview.inertial_aided.admitted_fixes, 2);

    manifest.raw_imu.clock_transfer.holdout_limit_ns = 1000;
    const badClock = await evaluate();
    assert.equal(badClock.imu_clock_transfer.reason, "pps_holdout_failed");
    assert.equal(badClock.imu_clock_transfer.transfer_bound_ns, null);
    assert.equal(badClock.branches.gnss.admitted_fixes, 2);
    assert.equal(badClock.inertial_comparison.overview.inertial_aided.admitted_fixes, 0);
    assert.match(await field("status").textContent(), /IMU 对时不可用 · PPS 留出误差超限/);

    const transfer = manifest.raw_imu.clock_transfer;
    transfer.holdout_limit_ns = 3000;
    for (const second of [4, 5, 7, 8, 9]) {
      transfer.edges.push({
        tick:String(1000 + second * 1000000),
        gps_ns:String(origin + BigInt(second) * 1000000000n),
      });
    }
    const segmented = await evaluate();
    assert.equal(segmented.imu_clock_transfer.supported_segments, 2);
    assert.equal(segmented.imu_clock_transfer.segments[1].reason, "requires_two_anchors_and_one_holdout");
    assert.equal(segmented.imu_clock_transfer.mapped_acquisition_count, 4);
    assert.equal(segmented.inertial_comparison.overview.inertial_aided.admitted_fixes, 2);
    assert.match(await field("status").textContent(), /PPS 对时通过 2／3 段/);
  } finally {
    await browser.close();
  }
});

test("the Ku reference panel pairs two replays and keeps their complete coverage", async () => {
  const { readFile } = require("node:fs/promises");
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage({ acceptDownloads: true });
    const url = new URL("?view=flight", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => typeof document.querySelector("#ku-reference-run")?.onclick === "function");
    const field = name => page.locator("#ku-reference-" + name);
    const jsonFile = (name, value) => ({
      name, mimeType: "application/json", buffer: Buffer.from(JSON.stringify(value)),
    });
    const capture = (iq, metadata) => ({dataset_sha512:iq.repeat(128), metadata_sha256:metadata.repeat(64)});
    const row = (period, position) => ({
      period, publication: "published", observation_ms: period * 200 + 100,
      estimated_ecef_m: position,
      used: [{fleet:1, rover_ms:period * 200 + 100, reference_ms:period * 200 + 99.99}],
    });
    const baseline = {
      mode: "wall_replay", observation_source: "qualified_recording_pairs",
      observation_diagnostic: true, origin_gps_ns: String((2300n * 604800n + 100n) * 1000000000n),
      capture_segments: ["0", "0"], period_ms: 200, periods: 2, max_position_age_ms: 300,
      delivery: {rover_delay_ms:0, reference_delay_ms:0, reference_burst_delay_ms:0, burst_every_periods:0, wait_ms:50},
      recording_inputs: {reference:capture("a", "c"), rover:capture("b", "d")},
      rows: [row(0, [6378141, 3, 0]), row(1, [6378187, 0, 0])],
    };
    const candidate = {...baseline, rows:[row(0, [6378139, 1, 0]), {period:1, publication:"skipped"}]};
    await field("replay").setInputFiles(jsonFile("baseline.json", baseline));
    await field("candidate").setInputFiles(jsonFile("candidate.json", candidate));
    await field("pos").setInputFiles({
      name: "diagnostic.pos", mimeType: "text/plain",
      buffer: Buffer.from("% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q\n2300 100.1 6378137 0 0 1\n2300 100.3 6378137 0 0 1\n"),
    });
    for (const name of ["skew", "speed", "position", "clock"]) {
      await field(name).evaluate(input => { input.value = "0"; });
    }
    const compare = async () => {
      await field("run").evaluate(button => button.click());
      await page.waitForFunction(() => !document.querySelector("#ku-reference-export").hidden);
      const downloaded = page.waitForEvent("download");
      await field("export").evaluate(link => link.click());
      return JSON.parse(await readFile(await (await downloaded).path(), "utf8"));
    };
    const report = await compare();
    assert.equal(report.admitted_fixes, 2);
    assert.equal(report.candidate.coverage.admitted_fixes, 1);
    assert.equal(report.candidate.paired_comparison.common_scored_epochs, 1);
    assert.equal(report.candidate.paired_comparison.p95_gain_outcome[2], "improvement_exceeds_reference_bounds");
    assert.match(await field("status").textContent(), /候选有解 1\/2.*共同历元 1.*确认改善/);
    await field("candidate").setInputFiles(jsonFile("same.json", baseline));
    const repeated = await compare();
    assert.equal(repeated.candidate.paired_comparison.p95_gain_outcome[2], "no_improvement");
    assert.match(await field("status").textContent(), /共同历元 2.*无改善/);
    await field("candidate").setInputFiles([]);
    const single = await compare();
    assert.equal(single.candidate, null);
    assert.equal(single.admitted_fixes, 2);
  } finally {
    await browser.close();
  }
});

test("the fixed station panel verifies the independent emission files before scoring closures", async () => {
  const { readFile } = require("node:fs/promises");
  const { createHash } = require("node:crypto");
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage({ acceptDownloads: true });
    const url = new URL("?view=flight", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => typeof document.querySelector("#ku-pair-run")?.onclick === "function");

    // Same station position and controlled nanosecond offsets for this diagnostic fixture.
    const fixtureStation = (digit, offsetNs) => {
      const datasetDigest = digit.repeat(128), metadataDigest = digit.repeat(64);
      return {
        dataset_sha512: datasetDigest, metadata_sha256: metadataDigest,
        ku_fixed_site: {
          schema: "leopnt.ku-station-report/v1", diagnostic: true,
          dataset_sha512: datasetDigest, metadata_sha256: metadataDigest,
          survey_source: "synthetic fixed receiver", survey_ecef_m: [6378137, 0, 0],
          declared_survey_bound_m: 0.1,
          packets: [0, 1, 2].map(frame => {
            const message = 1420000000000000000n + (frame === 2 ? 2200000000n : BigInt(frame) * 200000000n);
            const arrival = message + 2200000n + BigInt(frame * offsetNs);
            return {
              allocation_sha256: "d".repeat(64), fleet_number: 5, frame_counter: frame,
              message_gps_ns: message.toString(), storage_index: String(frame),
              capture_segment_start: "0", channel_index: 0,
              nominal_center_frequency_hz: 11700000000,
              satellite_ecef_m: frame === 2 ? [6430000, 800000, 100000] : [6950000, 250000, 380000],
              elevation_deg: 70,
              absolute: {
                phase_centre_arrival: { gps_ns: arrival.toString(), fraction_ns: 0.125 },
                declared_phase_centre_delay_bound_ns: 20,
              },
            };
          }),
        },
      };
    };
    const reference = fixtureStation("a", 0), second = fixtureStation("b", 12);
    const addHoldouts = (station, frame, rfResidual) => {
      const packet = station.ku_fixed_site.packets[frame];
      packet.absolute.reference_plane = "fixture RF plane";
      const tick = (100 + frame * 10).toString();
      const holdout = value => ({ count: 2, maximum_absolute_residual_ns: value, acceptance_limit_ns: 15 });
      packet.absolute.receiver_timing_calibration = {
        capture_segment_start: packet.capture_segment_start, channel_index: packet.channel_index,
        adc_pick: { original_stream_index: tick, fractional_sample: 0.125 },
        pps: { evidence_sha256: "f".repeat(64), clock_id: "fixture ADC clock", source: "fixture PPS",
          adc_tick_bracket: ["0", "200"], rate_hz: 250000000, declared_latch_bound_ns: 4, holdout: holdout(2) },
        rf: { source: "fixture loopback", reference_plane: "fixture RF plane",
          nominal_center_frequency_hz: packet.nominal_center_frequency_hz, adc_tick_bracket: ["0", "200"],
          fractional_tick_bracket: [0, 0], declared_fixture_bound_ns: 1, holdout: holdout(rfResidual) },
      };
    };
    addHoldouts(reference, 0, 3);
    addHoldouts(second, 0, 4);
    addHoldouts(reference, 2, 8);
    addHoldouts(second, 2, 9);
    // This RF audit belongs to a different centre and must lose RF coverage.
    second.ku_fixed_site.packets[2].absolute.receiver_timing_calibration.rf.nominal_center_frequency_hz += 1000000;
    const witness = Buffer.from([86, 0, 73, 0, 81]);
    const manifest = {
      source: "synthetic witness fixture",
      evidence_sha256: createHash("sha256").update(witness).digest("hex"),
      reference_dataset_sha512: reference.dataset_sha512,
      rover_dataset_sha512: second.dataset_sha512,
      frames: reference.ku_fixed_site.packets.slice(0, 2).map(({
        allocation_sha256, fleet_number, frame_counter, message_gps_ns,
      }) => ({ allocation_sha256, fleet_number, frame_counter, message_gps_ns })),
    };
    const field = name => page.locator("#ku-pair-" + name);
    const jsonFile = (name, value) => ({
      name, mimeType: "application/json", buffer: Buffer.from(JSON.stringify(value)),
    });
    const witnessFile = buffer => ({ name: "witness.bin", mimeType: "application/octet-stream", buffer });
    const check = async () => {
      await field("run").evaluate(button => button.click());
      await page.waitForFunction(() => !document.querySelector("#ku-pair-export").hidden);
      const downloaded = page.waitForEvent("download");
      await field("export").evaluate(link => link.click());
      return JSON.parse(await readFile(await (await downloaded).path(), "utf8"));
    };

    await field("first").setInputFiles(jsonFile("reference.json", reference));
    await field("second").setInputFiles(jsonFile("second.json", second));
    const candidateOnly = await check();
    assert.equal(candidateOnly.matched_count, 3);
    assert.equal(candidateOnly.common_emission.corroborated_closure, null);
    assert.equal(candidateOnly.receiver_timing_calibration.both_stations_pps_and_rf_count, 1);
    assert.equal(candidateOnly.receiver_timing_calibration.reference.maximum_observed_rf_holdout_residual_ns, 8);
    assert.equal(candidateOnly.pairs[2].receiver_timing_calibration.second.rf, null);
    assert.equal(candidateOnly.timing_tracks[0].closure_change_profile, null);
    assert.equal(candidateOnly.pairs[2].vacuum_elevation.band, "0_to_15");
    assert.equal(candidateOnly.elevation_profile.bands[1].candidate_closure.abs_p95_ns, 24);
    assert.equal(candidateOnly.elevation_profile.bands[1].corroborated_closure, null);

    await field("emission").setInputFiles(jsonFile("common-emission.json", manifest));
    await field("emission-artifact").setInputFiles(witnessFile(witness));
    await field("change-interval").evaluate(input => { input.value = "0.5"; });
    await field("change-alert").evaluate(input => { input.value = "10"; });
    const verified = await check();
    assert.equal(verified.common_emission.artifact_verified, true);
    assert.equal(verified.common_emission.artifact_scope, "diagnostic_identity_only");
    assert.equal(verified.common_emission.corroborated_closure.count, 2);
    assert.equal(verified.common_emission.corroborated_closure.abs_p95_ns, 12);
    assert.equal(verified.timing_tracks[0].corroborated_adjacent_change_count, 1);
    assert.equal(verified.common_emission.receiver_timing_calibration.both_stations_pps_and_rf_count, 1);
    assert.equal(verified.common_emission.receiver_timing_calibration.reference.maximum_observed_rf_holdout_residual_ns, 3);
    assert.equal(verified.elevation_profile.bands[3].corroborated_closure.signed_median_ns, 6);
    assert.equal(verified.elevation_profile.bands[3].corroborated_closure.abs_p95_ns, 12);
    const changes = verified.timing_tracks[0].closure_change_profile;
    assert.equal(changes.candidates.assessed_interval_count, 1);
    assert.equal(changes.candidates.intervals_exceeding_limit, 1);
    assert.ok(Math.abs(changes.candidates.median_interval_slope_ns_s - 60) < 1e-9);
    assert.equal(changes.corroborated.alert_count, 1);
    assert.equal(verified.pairs[2].timing_change.interval_assessment.reason, "comparison_interval_exceeds_limit");
    assert.equal(verified.pairs[2].timing_change.interval_assessment.mean_slope_ns_s, null);
    assert.equal(verified.orbit_state_age.age_s, null);
    assert.match(await field("status").textContent(), /有同发证据 2 对/);
    assert.match(await field("timing-calibration").textContent(), /候选 1 \/ 3.*同发 1 \/ 2/);
    assert.match(await field("elevation").textContent(), /0–15°.*24\.000/s);
    assert.match(await field("closure-changes").textContent(), /60\.000/s);
    assert.equal(await page.locator("#ku-pair-tracks tbody td:last-child").textContent(), "3.598");

    const digest = value => createHash("sha256").update(JSON.stringify(value)).digest("hex");
    const orbitTimeEvidence = {
      schema: "leopnt.ku-orbit-state-age/v1",
      reference_report_sha256: digest(reference), second_report_sha256: digest(second),
      orbit_epoch_source: "synthetic orbit-state epoch fixture",
      emission_epoch_source: "synthetic calibrated RF epoch fixture",
      maximum_age_s: 0.5,
      emission_timing_changes: { maximum_interval_s: 0.5, alert_absolute_offset_change_ns: 5 },
      frames: manifest.frames.map((broadcast, index) => {
        const emission = BigInt(broadcast.message_gps_ns) + 1000n;
        const state = emission - [200000000n, 600000000n][index];
        const physicalEpoch = { gps_ns: emission.toString(), fraction_ns: 0.75 };
        const [x, y, z] = reference.ku_fixed_site.packets[index].satellite_ecef_m;
        return {
          broadcast, orbit_product_id: "synthetic product " + index,
          orbit_state_epoch: { gps_ns: state.toString(), fraction_ns: 0.25 },
          physical_emission_epoch: physicalEpoch,
          relative_epoch_error_bound_ns: 10,
          emission_timing: {
            marker_reference: "matched_pss_timing_marker", uncertainty_source: "synthetic independent timing bounds",
            continuity_id: "synthetic fixed timing reference segment",
            physical_minus_message_bound_ns: 5, arrival_minus_emission_bound_ns: [10, 10],
          },
          orbit_position: {
            source: "synthetic independent orbit", coordinate_frame: "WGS84_ECEF",
            broadcast_position_epoch: physicalEpoch, independent_position_epoch: physicalEpoch,
            independent_ecef_m: [x, y + 10000, z], position_error_bound_m: 1,
          },
        };
      }),
    };
    await field("orbit-age").setInputFiles(jsonFile("orbit-times.json", orbitTimeEvidence));
    const withOrbitAge = await check();
    assert.equal(withOrbitAge.orbit_state_age.manifest_sha256, digest(orbitTimeEvidence));
    assert.equal(withOrbitAge.orbit_state_age.summary.scored_pairs, 2);
    assert.ok(Math.abs(withOrbitAge.orbit_state_age.summary.p95_age_s - 0.6000000005) < 1e-12);
    assert.equal(withOrbitAge.orbit_state_age.summary.age_limit_counts.above_limit, 1);
    assert.equal(withOrbitAge.pairs[0].orbit_state_age.limit_outcome, "within_limit");
    assert.equal(withOrbitAge.pairs[1].orbit_state_age.limit_outcome, "above_limit");
    assert.equal(withOrbitAge.pairs[2].orbit_state_age.reason, "orbit_state_age_requires_verified_common_emission");
    assert.deepEqual(withOrbitAge.common_emission, verified.common_emission);
    assert.match(await field("orbit-age-summary").textContent(), /龄期 2 \/ 2.*P95 0\.600 s.*超限 1/);
    assert.match(await field("rows").textContent(), /轨道龄期 0\.600 s/);
    assert.equal(withOrbitAge.orbit_geometry.scored_pairs, 2);
    assert.equal(withOrbitAge.orbit_geometry.paired_closure.outcome, "unresolved_within_declared_orbit_bound");
    assert.equal(withOrbitAge.pairs[0].orbit_geometry.comparison.orbit_position_difference_m, 10000);
    assert.equal(withOrbitAge.pairs[0].orbit_geometry.comparison.broadcast_minus_independent_geometry_difference_m, 0);
    assert.match(await field("orbit-geometry-summary").textContent(), /独立轨道 2 \/ 2.*3\.598 → 3\.598 m.*界限内无法判定改善/);
    assert.equal(withOrbitAge.emission_timing.scored_pairs, 2);
    assert.equal(withOrbitAge.emission_timing.station_vacuum_closure.reference.paired_frames, 2);
    assert.deepEqual(withOrbitAge.pairs[0].emission_timing.physical_minus_message_interval_ns, [995.75, 1005.75]);
    const stationClosure = withOrbitAge.pairs[0].emission_timing.station_vacuum_closure.reference;
    assert.ok(Math.abs(stationClosure.decoded_stamp_vacuum_residual_ns
      - stationClosure.independent_emission_broadcast_geometry_residual_ns - 1000.75) < 1e-8);
    assert.ok(stationClosure.independent_emission_and_orbit_residual_interval_ns);
    assert.match(await field("emission-timing-summary").textContent(), /独立 PSS 发射时标 2 \/ 2.*1000\.750 ns/);
    assert.match(await field("rows").textContent(), /PSS 发射减报文时标 1000\.750 ns/);
    const emissionOffsetSeries = withOrbitAge.emission_timing_changes.summary;
    assert.equal(emissionOffsetSeries.candidate_intervals, 2);
    assert.equal(emissionOffsetSeries.reported_intervals, 1);
    assert.equal(emissionOffsetSeries.bounded_intervals, 1);
    assert.equal(emissionOffsetSeries.rejection_counts.adjacent_emission_timing_missing, 1);
    assert.equal(emissionOffsetSeries.alert_counts.indeterminate, 1);
    assert.deepEqual(withOrbitAge.pairs[1].emission_timing_change.interval_assessment.offset_change_interval_ns, [-10, 10]);
    assert.match(await field("emission-timing-summary").textContent(), /相邻变化 1 \/ 2 · 有界 1.*边界不确定 1/);
    assert.match(await field("rows").textContent(), /时标界限内超限无法判定/);

    orbitTimeEvidence.frames[1].orbit_position.independent_position_epoch = {
      ...orbitTimeEvidence.frames[1].physical_emission_epoch, fraction_ns: 0.751,
    };
    await field("orbit-age").setInputFiles(jsonFile("orbit-times-offset.json", orbitTimeEvidence));
    const epochMismatch = await check();
    assert.equal(epochMismatch.orbit_geometry.status, "partial");
    assert.equal(epochMismatch.orbit_geometry.scored_pairs, 1);
    assert.equal(epochMismatch.pairs[1].orbit_geometry.reason, "orbit_positions_must_share_physical_emission_epoch");
    assert.deepEqual(epochMismatch.orbit_state_age.summary, withOrbitAge.orbit_state_age.summary);
    assert.match(await field("rows").textContent(), /广播和独立星位未与射频发射历元严格对齐/);
    assert.equal(epochMismatch.emission_timing.scored_pairs, 2);
    const timeOnly = epochMismatch.pairs[1].emission_timing.station_vacuum_closure.reference;
    assert.ok(Number.isFinite(timeOnly.independent_emission_broadcast_geometry_residual_ns));
    assert.equal(timeOnly.independent_emission_and_orbit_residual_ns, null);

    await field("emission-artifact").setInputFiles(witnessFile(Buffer.from("different bytes")));
    const mismatch = await check();
    assert.equal(mismatch.matched_count, 3);
    assert.equal(mismatch.common_emission.reason, "common_emission_artifact_digest_mismatch");
    assert.equal(mismatch.common_emission.corroborated_closure, null);
    assert.equal(mismatch.common_emission.receiver_timing_calibration, null);
    assert.equal(mismatch.timing_tracks[0].closure_change_profile.corroborated, null);
    assert.equal(mismatch.orbit_state_age.summary.scored_pairs, 0);
    assert.equal(mismatch.orbit_state_age.summary.p95_age_s, null);
    assert.equal(mismatch.orbit_geometry.paired_closure, null);
    assert.equal(mismatch.emission_timing.scored_pairs, 0);
    assert.match(await field("timing-calibration").textContent(), /候选 1 \/ 3$/);
    assert.match(await field("status").textContent(), /原始佐证文件的摘要与同发清单不符/);

    // Exercise admission when both imported reports declare field provenance.
    await field("orbit-age").setInputFiles([]);
    reference.ku_fixed_site.diagnostic = false;
    second.ku_fixed_site.diagnostic = false;
    second.ku_fixed_site.packets[1].capture_segment_start = "9007199254740992";
    second.ku_fixed_site.packets[1].storage_index = "9007199254740993";
    await field("first").setInputFiles(jsonFile("reference.json", reference));
    await field("second").setInputFiles(jsonFile("second.json", second));
    await field("emission").setInputFiles(jsonFile("common-emission.json", manifest));
    await field("emission-artifact").setInputFiles(witnessFile(witness));
    const identityOnly = await check();
    assert.equal(identityOnly.matched_count, 3);
    assert.equal(identityOnly.common_emission.artifact_verified, true);
    assert.equal(identityOnly.common_emission.corroborated_closure, null);
    assert.equal(identityOnly.common_emission.reason, "common_emission_sample_binding_required");
    assert.match(await field("status").textContent(), /逐帧绑定两站 IQ 样点/);

    const format = "leopnt.ku-emission-sample-binding/v1";
    const { dataset_sha512, metadata_sha256 } = reference;
    const address = ({ capture_segment_start, channel_index, storage_index }) =>
      ({ segment_start: capture_segment_start, channel_index, storage_index });
    const binding = {
      schema: format,
      reference: { dataset_sha512, metadata_sha256 },
      rover: { dataset_sha512: second.dataset_sha512, metadata_sha256: second.metadata_sha256 },
      frames: manifest.frames.map((broadcast, index) => ({
        broadcast, reference: address(reference.ku_fixed_site.packets[index]),
        rover: address(second.ku_fixed_site.packets[index]),
      })),
    };
    const checkBinding = async () => {
      const bytes = Buffer.from(JSON.stringify(binding));
      const withBinding = { ...manifest, artifact_format: format,
        evidence_sha256: createHash("sha256").update(bytes).digest("hex") };
      await field("emission").setInputFiles(jsonFile("common-emission.json", withBinding));
      await field("emission-artifact").setInputFiles(witnessFile(bytes));
      return check();
    };
    const sampleBound = await checkBinding();
    assert.equal(sampleBound.common_emission.artifact_scope, "sample_binding");
    assert.equal(sampleBound.common_emission.corroborated_closure.count, 2);
    assert.equal(sampleBound.common_emission.corroborated_closure.abs_p95_ns, 12);
    assert.match(await field("status").textContent(), /已核对双站样点/);
    binding.frames[1].rover.storage_index = "9007199254740992";
    const badAddress = await checkBinding();
    assert.equal(badAddress.matched_count, 3);
    assert.equal(badAddress.common_emission.corroborated_closure.count, 1);
    assert.equal(badAddress.common_emission.sample_address_mismatch_pairs, 1);
    assert.equal(badAddress.pairs[1].common_emission_reason, "common_emission_sample_address_mismatch");
    assert.match(await field("rows").textContent(), /佐证样点与报告中的采集段、通道或样点索引不符/);
    binding.frames[1].rover = binding.frames[0].rover;
    const duplicatePick = await checkBinding();
    assert.equal(duplicatePick.common_emission.reason, "invalid_common_emission_sample_binding");
    assert.equal(duplicatePick.common_emission.corroborated_closure, null);
  } finally {
    await browser.close();
  }
});

test("the flight deck switches the measured-attitude source at runtime", async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader","--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({reducedMotion:"reduce"});
    const calls = {usb: 0, usb2: 0, fly: 0};
    await page.route("http://127.0.0.1:8772/**", route => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/attitude") calls.usb += 1;
      return route.fulfill({
        headers: {"Access-Control-Allow-Origin": "*"},
        json: path === "/attitude"
          ? {session: "usb-test", sample: [1_000, 1, 0, 0, 0], now_us: 1_000}
          : {status: "unavailable", fix: null, satellites: []},
      });
    });
    await page.route("http://127.0.0.1:8775/**", route => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/attitude") calls.usb2 += 1;
      return route.fulfill({
        headers: {"Access-Control-Allow-Origin": "*"},
        json: path === "/attitude"
          ? {session: "usb2-test", sample: [3_000, 1, 0, 0, 0], now_us: 3_000}
          : {status: "unavailable", fix: null, satellites: []},
      });
    });
    await page.route("http://127.0.0.1:8773/**", route => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/fly/attitude") calls.fly += 1;
      const json = path === "/fly/attitude"
        ? {session: "fly-test", sample: [2_000, 1, 0, 0, 0], now_us: 2_000}
        : path === "/fly/telemetry" ? {status: "available", session:"fly-test", age_ms:6,
          bridge_telemetry_received_us:1740, telemetry_transport:"firmware_http_stream",
          telemetry:{rax:0.125, rgx:0.0625, bridge_session:"firmware-payload-field"}}
        : {status: "unavailable"};
      return route.fulfill({headers: {"Access-Control-Allow-Origin": "*"}, json});
    });
    await page.route("https://tile.openstreetmap.org/**", route => route.abort());
    await page.goto(new URL("?view=flight&pass=overlap&hardware=fly&render=software",
      process.env.VIEWER_URL || "http://127.0.0.1:8769/").href);
    await page.waitForSelector("#usb-attitude-source");
    // ?hardware=fly selects the aircraft source, and the persistent label says so.
    assert.equal(await page.locator("#usb-attitude-source").inputValue(), "fly");
    assert.match(await page.locator("#usb-attitude-source-note").textContent(), /飞行器（WiFi · 8773）/);
    // The route counters are advanced by Node-side handlers, so poll them.
    const poll = async predicate => {
      for (let i = 0; i < 80 && !predicate(); i += 1) await page.waitForTimeout(50);
    };
    await page.locator("#usb-live").selectOption("attitude");
    await poll(() => calls.fly >= 1);
    assert.ok(calls.fly >= 1, "the aircraft source should poll /fly/attitude");
    await page.waitForFunction(() => document.getElementById("usb-attitude-status")?.textContent.includes("收件龄"));
    assert.equal(calls.usb, 0, "the USB attitude endpoint must stay untouched while fly is selected");
    // Switching to the USB module reroutes attitude polling to the 8772 bridge.
    await page.locator("#usb-attitude-source").selectOption("usb");
    await poll(() => calls.usb >= 1);
    assert.ok(calls.usb >= 1, "the USB source should poll the 8772 /attitude endpoint");
    assert.match(await page.locator("#usb-attitude-source-note").textContent(), /姿态模块（串口 · 8772）/);
    // Switching to the aircraft's serial link reroutes polling to the 8775 bridge.
    await page.locator("#usb-attitude-source").selectOption("usb2");
    await poll(() => calls.usb2 >= 1);
    assert.ok(calls.usb2 >= 1, "the aircraft serial source should poll the 8775 /attitude endpoint");
    assert.match(await page.locator("#usb-attitude-source-note").textContent(), /飞行器（串口 · 8775）/);
    const archived = await page.evaluate(async () => {
      const { usbNavigation } = await import("/reports/usb-nav-view.mjs?v=1.0.6&imu-receipts=2");
      const input = usbNavigation(() => {}, () => false, "fly");
      input.setInputs(true, false);
      try {
        for (let attempts = 0; attempts < 40; attempts++) {
          if (input.aircraft()) return input.aircraft();
          await new Promise(resolve => setTimeout(resolve, 25));
        }
        return null;
      } finally {
        input.setInputs(false, false);
      }
    });
    assert.equal(archived.rax, 0.125);
    assert.equal(archived.bridge_session, "fly-test");
    assert.equal(archived.bridge_telemetry_received_us, 1740);
    assert.equal(archived.telemetry_transport, "firmware_http_stream");
    assert.equal(archived.age_ms, 6);
  } finally {await browser.close();}
});
