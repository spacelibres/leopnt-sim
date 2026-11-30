// Run against a built viewer with Playwright available to Node.
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { chromium } = require("playwright");

test("OCM playback and exact-epoch UAV geometry in the WebGL scene", async () => {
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
    });
    await page.goto(
      new URL(
        "?view=archive",
        process.env.VIEWER_URL || "http://127.0.0.1:8080/",
      ).href,
      {
        waitUntil: "domcontentloaded",
        timeout: 90000,
      },
    );
    await page.waitForFunction(
      () => document.querySelectorAll("#world-labels span").length === 2,
      null,
      { timeout: 90000 },
    );
    const state = () =>
      page.evaluate(() => JSON.parse(window.leopntSceneStatus));
    const first = await state();
    assert.deepEqual(
      first.orbits.map((orbit) => orbit.name),
      ["STARLINK-31848", "STARLINK-38122"],
    );
    assert.equal(first.aircraft, false);
    assert.equal(first.in_band, null);
    assert.equal(await page.locator("#air-focus").isDisabled(), true);
    await page.locator("#epoch-next").click();
    await page.waitForFunction(
      (previous) => JSON.parse(window.leopntSceneStatus).index === previous + 1,
      first.index,
    );
    await page.locator("#layer-capture").click();
    await page.waitForFunction(() =>
      document
        .querySelector("#world-labels")
        .textContent.includes("Code 5 地面向量"),
    );
    const capture = await state();
    assert.equal(capture.epochs, 10);
    assert.equal(capture.utc, "2025-01-22T02:09:21.258466222Z");
    assert.deepEqual(capture.record, {
      fleet: 31848,
      counter: 6942,
      ground: true,
      satellite: true,
    });
    assert.deepEqual(capture.orbits, []);
    assert.equal(capture.aircraft, false);
    assert.equal(capture.in_band, null);
    assert.match(
      await page.locator("#world-labels").innerText(),
      /fleet 31848/,
    );
    if (process.env.CAPTURE_SCREENSHOT) {
      await page.screenshot({ path: process.env.CAPTURE_SCREENSHOT });
    }
    await page.locator("#epoch-next").click();
    await page.waitForFunction(
      () => JSON.parse(window.leopntSceneStatus).record?.counter === 6947,
    );
    await page.locator("#layer-flight").click();
    await page.waitForFunction(
      () => JSON.parse(window.leopntSceneStatus).capture === false,
    );
    assert.equal((await state()).index, first.index + 1);

    // Coordinate and clock fixtures are local to this test. They are not
    // spacecraft measurements and are never loaded by the reference scene.
    const utc = "2025-01-22T00:00:00Z";
    const fixture = {
      schema: "leopnt-flight-report/v1",
      pose_source_kind: "telemetry",
      epochs: [
        {
          utc,
          antenna_position_ecef_m: [6378137, 0, 0],
          body_from_ecef_wxyz: [1, 0, 0, 0],
          antenna_from_body_wxyz: [1, 0, 0, 0],
          position_covariance_ecef_m2: [
            [4, -2, 0],
            [-2, 5, 0],
            [0, 0, 0],
          ],
          actual_in_band_simultaneously_received_count: 0,
          satellites: [
            {
              object_name: "TEST",
              ocm_utc: utc,
              position_ecef_m: [7000000, 0, 0],
              above_mask: true,
              passes_nominal_link_model: true,
            },
          ],
        },
        { utc: "2025-01-22T00:01:00Z", satellites: [] },
      ],
    };
    await page.locator("#scene-files").setInputFiles({
      name: "scene-test.json",
      mimeType: "application/json",
      buffer: Buffer.from(JSON.stringify(fixture)),
    });
    await page.waitForFunction(
      () => JSON.parse(window.leopntSceneStatus || "{}").aircraft === true,
    );
    await page.locator("#air-focus").click();
    await page.waitForFunction(() =>
      document.querySelector("#world-labels").textContent.includes("相位中心"),
    );
    assert.equal((await state()).body, true);
    assert.equal((await state()).ellipsoid, true);
    assert.equal((await state()).in_band, 0);
    await page.locator("#epoch-next").click();
    await page.waitForFunction(
      () => JSON.parse(window.leopntSceneStatus).aircraft === false,
    );
    assert.equal((await state()).ellipsoid, false);
    assert.equal((await state()).in_band, null);
    assert.equal(await page.locator("#air-focus").isDisabled(), true);
    // Older reports may have a verified ID without spatial fields or UTC.
    await page.locator("#scene-files").setInputFiles({
      name: "without-vectors.json",
      mimeType: "application/json",
      buffer: Buffer.from(
        JSON.stringify({
          schema: "leopnt-flight-report/v1",
          epochs: [],
          acquisitions: [
            {
              segments: [
                {
                  verified_code5_records: [
                    { fleet_number: 31848, counter: 6942 },
                  ],
                },
              ],
            },
          ],
        }),
      ),
    });
    await page.waitForFunction(
      () =>
        JSON.parse(window.leopntSceneStatus || "{}").record?.ground === false,
    );
    const missing = await state();
    assert.equal(missing.record.satellite, false);
    assert.equal(missing.utc, null);
    assert.equal(missing.in_band, null);
    assert.equal(await page.locator("#record-focus").isDisabled(), true);
    await page.waitForFunction(
      () => !document.querySelector("#world-labels").children.length,
    );
  } finally {
    await browser.close();
  }
});
