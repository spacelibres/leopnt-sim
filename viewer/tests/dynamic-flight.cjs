const assert = require("node:assert/strict");
const {test} = require("node:test");
const {chromium} = require("playwright");

test("the flying receiver hands off catalogue objects and plots only verified joint fixes", async t => {
  const browser = await chromium.launch({executablePath:process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader","--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({viewport:{width:1520,height:980}, reducedMotion:"reduce"});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    const base = process.env.VIEWER_URL ?? "http://127.0.0.1:8769/";
    await page.goto(new URL("?view=flight&pass=overlap&epoch=0",base).href);
    await page.waitForSelector("#epochs button",{state:"attached"});
    const epochs = page.locator("#epochs button");
    const n = await epochs.count(), sources = new Set(), epochsUsed = [];
    let lastFix = -1, handovers = 0;
    for (let i=0; i<n; i++) {
      await page.waitForFunction(i => {
        const b = document.querySelectorAll("#epochs button")[i];
        return b && !b.title.includes("等待本历元");
      }, i, {timeout:180000});
      await epochs.nth(i).evaluate(b => b.click());
      await page.waitForFunction(i => document.querySelectorAll("#epochs button")[i]?.getAttribute("aria-pressed")==="true",i);
      const report = await page.locator("#antenna-reception").textContent();
      assert.match(report, /动态选星/);
      if (process.env.DYNAMIC_FLIGHT_LOG) console.log(i, report.replaceAll("\n", " "));
      const used = /联合定位采用 (\d+) 颗(?:（([^）]+)）)?/.exec(report);
      assert.ok(used);
      const names = used[2]?.split("、") ?? [];
      assert.equal(names.length, Number(used[1]));
      assert.equal(new Set(names).size,names.length);
      if (names.length) {
        assert.ok(names.length >= 4);
        assert.match(await page.locator("#nav-state").textContent(), /三维导航解/);
        assert.match(await page.locator("#nav-metrics").textContent(), /秩 4\/4/);
        for (const name of names) sources.add(name);
        lastFix = i;
      } else assert.doesNotMatch(await page.locator("#nav-state").textContent(), /三维导航解/);
      assert.match(report,new RegExp("本架次累计采用 " + sources.size + " 颗不同卫星"));
      if (i && /转入 STARLINK-/.test(report) && /转出 STARLINK-/.test(report)) handovers++;
      epochsUsed.push(names.length);
      t.diagnostic("window "+i+" "+report.replaceAll("\n"," "));
      if (i >= 2 && names.length && process.env.DYNAMIC_FLIGHT_SCREENSHOT)
        await page.screenshot({path:process.env.DYNAMIC_FLIGHT_SCREENSHOT});
    }
    assert.ok(lastFix>0 && handovers>0 && sources.size>5);
    const fixes = epochsUsed.filter(n => n>=4).length;
    assert.ok(fixes>=2);
    assert.match(await page.locator("#inset-caption").textContent(),new RegExp("已验证定位 " + fixes + " 点"));
    assert.equal(await page.locator("#flight-trail-key").isVisible(),true);
    await page.locator("#time").evaluate(input => {
      input.value = String(input.valueAsNumber + 1);
      input.dispatchEvent(new Event("input"));
    });
    await page.waitForFunction(() => document.querySelector("#sat-labels").textContent.includes(" s 接收窗"));
    assert.equal(await page.locator("canvas").count(),1);
    if (process.env.DYNAMIC_FLIGHT_SCREENSHOT)
      await page.screenshot({path:process.env.DYNAMIC_FLIGHT_SCREENSHOT});
    t.diagnostic("verified objects " + sources.size + ", unique fixes " + fixes + "/" + n);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test("missing orbit, range calibration or a fourth verified source leaves the dynamic globe without a satellite fix", async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader","--use-angle=swiftshader"]});
  try {
    for (const missing of ["orbit","calibration","fourth source"]) {
      const page = await browser.newPage({reducedMotion:"reduce"});
      await page.route("**/overlap-flight.json", async route => {
        const data = await (await route.fetch()).json();
        data.epochs = data.epochs.slice(0,1);
        await route.fulfill({json:data});
      });
      if (missing==="orbit")
        await page.route("**/replay-orbits/manifest.json", route => route.fulfill({status:404,body:""}));
      if (missing==="fourth source")
        await page.route("**/four-code5-diagnostic.json",async route => {
          const data = await (await route.fetch()).json();
          data.snapshots[0].channels = data.snapshots[0].channels.slice(0,3);
          await route.fulfill({json:data});
        });
      const url = new URL("?view=flight&pass=overlap&epoch=0",process.env.VIEWER_URL??"http://127.0.0.1:8769/");
      if (missing==="calibration") url.searchParams.set("delayCalibration","missing");
      await page.goto(url.href);
      await page.waitForFunction(() => {
        const b = document.querySelector("#epochs button");
        return b && !b.title.includes("等待本历元") && document.querySelector("#nav-state").textContent.includes("无定位解");
      },null,{timeout:120000});
      assert.equal(await page.locator("#nav-coordinate").isVisible(),false);
      assert.match(await page.locator("#inset-caption").textContent(),/已验证定位 0 点/);
      const report = await page.locator("#antenna-reception").textContent();
      if (missing==="orbit") assert.match(report,/缺少全星座 OCM 索引/);
      else if (missing==="calibration") assert.match(report,/成功解码 5 · 联合定位采用 0 颗/);
      else assert.match(report,/本窗试收 3 颗 · 成功解码 3 · 联合定位采用 0 颗/);
      if (missing!=="orbit") assert.match(report,/本架次累计采用 0 颗不同卫星/);
      await page.close();
    }
  } finally { await browser.close(); }
});

test("a missing middle orbit epoch coasts on the same globe and the next IQ window reacquires", async () => {
  const {readFileSync} = require("node:fs");
  const path = require("node:path");
  const read = name => JSON.parse(readFileSync(path.join(__dirname,"../web/reports",name)));
  const base = read("overlap-flight.json");
  base.epochs = base.epochs.slice(0,4);
  const index = read("replay-orbits/"+read("replay-orbits/manifest.json").index_sha256+".json");
  const missing = index.epochs[base.epochs[2].utc].sha256;
  const browser = await chromium.launch({executablePath:process.env.CHROME_BIN,
    args:["--enable-unsafe-swiftshader","--use-angle=swiftshader"]});
  try {
    const page = await browser.newPage({reducedMotion:"reduce"});
    await page.route("**/overlap-flight.json", route => route.fulfill({json:base}));
    await page.route("**/"+missing+".bin",route => route.fulfill({status:404,body:""}));
    await page.goto(new URL("?view=flight&pass=overlap&epoch=0",process.env.VIEWER_URL??"http://127.0.0.1:8769/").href);
    await page.waitForFunction(() => document.querySelectorAll("#epochs button")[3]?.classList.contains("has-fix"),
      null,{timeout:240000});
    const canvas = await page.locator("#airspace").elementHandle();
    for (const i of [1,2,3]) {
      await page.locator("#epochs button").nth(i).evaluate(b => b.click());
      await page.waitForFunction(i=>document.querySelectorAll("#epochs button")[i].getAttribute("aria-pressed")==="true",i);
      assert.equal(await page.locator("#nav-coordinate").isVisible(),i!==2);
      assert.match(await page.locator("#inset-caption").textContent(),new RegExp("已验证定位 "+(i===3?3:2)+" 点"));
      assert.ok(await canvas.evaluate(c=>c.isConnected));
      if (i===2) {
        assert.match(await page.locator("#nav-state").textContent(), /无定位解/);
        assert.match(await page.locator("#guidance-state").textContent(), /飞控继续推算/);
        assert.ok(await page.locator("#flight-trail-key").isVisible());
      }
    }
  } finally { await browser.close(); }
});
