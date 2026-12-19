const assert = require("node:assert/strict");
const fs = require("node:fs");
const { chromium } = require("playwright");

async function main() {
  const [output, site, bridge, seconds] = process.argv.slice(2);
  const url = new URL("?view=flight&pass=overlap&hardware=1&render=software", site);
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN,
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"] });
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.route("**/*", route => {
      const origin = new URL(route.request().url()).origin;
      return origin === url.origin || origin === bridge ? route.continue() : route.abort();
    });
    await page.addInitScript(() => {
      const BrowserWorker = window.Worker;
      window.deliveries = [];
      window.gnssWorkers = 0;
      window.Worker = class extends BrowserWorker {
        constructor(url, options) {
          super(url, options);
          this.gnssStream = new URL(url, location.href).pathname.endsWith("/gnss-fix-stream-worker.mjs");
          if (this.gnssStream) window.gnssWorkers++;
        }
        set onmessage(handler) {
          if (!this.gnssStream) {
            super.onmessage = handler;
            return;
          }
          super.onmessage = event => {
            const callback = performance.now();
            const { type, data, lastEventId } = event.data;
            handler.call(this, event);
            if (type === "fix") window.deliveries.push({ type, callback, lastEventId, payload_json: data });
            if (type === "gap") window.deliveries.push({ type, callback, lastEventId });
          };
        }
      };
    });
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    console.log("production page loaded");
    await page.waitForFunction(() => typeof document.querySelector("#deck-use-gnss")?.onchange === "function");
    await page.locator("#usb-live").selectOption("gnss");
    console.log("production GNSS selected");
    await page.waitForFunction(() => window.deliveries.some(row => row.type === "fix"
      && JSON.parse(row.payload_json).fix.source === "casic_nav_sol"));
    const status = await page.locator("#usb-gnss-status").textContent();
    assert.match(status, /NAV-SOL/);
    console.log("production page received NAV-SOL");
    await page.exposeFunction("signalNavAudit", () => fs.writeFileSync(output + ".ready", "ready\n", { flag: "wx" }));
    const capture = await page.evaluate(async seconds => {
      const start = performance.now();
      await window.signalNavAudit();
      await new Promise(resolve => setTimeout(resolve, seconds * 1000));
      const end = start + seconds * 1000;
      return { window_ms: end - start, gnss_workers: window.gnssWorkers,
        rows: window.deliveries.filter(row => row.callback >= start && row.callback < end)
          .map(row => ({ ...row, callback: row.callback - start })) };
    }, Number(seconds));
    assert.deepEqual(errors, []);
    assert.equal(capture.gnss_workers, 1);
    fs.writeFileSync(output, JSON.stringify({ scope: "production page GNSS worker to main-thread callback", status, ...capture }, null, 2) + "\n", { flag: "wx" });
    console.log(capture.rows.filter(row => row.type === "fix").length, "Edge fix callbacks");
  } finally {
    await browser.close();
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
