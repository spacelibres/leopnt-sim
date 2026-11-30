import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync, existsSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { fileURLToPath } from "node:url";
import { decodeRecording, readPortTail } from "../web/reports/iq-receiver.mjs";

const root = new URL("../../", import.meta.url);
const wasm = new URL(
  "target/wasm32-unknown-unknown/release/examples/browser_receiver.wasm",
  root,
);
if (!existsSync(wasm))
  execFileSync(
    "cargo",
    [
      "build",
      "--locked",
      "--release",
      "--example",
      "browser-receiver",
      "--target",
      "wasm32-unknown-unknown",
    ],
    { cwd: fileURLToPath(root) },
  );
const module = await WebAssembly.compile(readFileSync(wasm));
const reference = new URL("data/Starlink_Downlink_IQ_250MSps.bin", root);

test("a joint fix attributes each Code 5 range only to its supplying channel at the latch", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const { diagnosticCode5RangeInput, file } = await import(
    "./flight-inputs.mjs"
  );
  const { locks } = await diagnosticCode5RangeInput();
  const channels = locks.snapshots[0].channels;
  locks.antenna_phase_centre_id = "diagnostic common reference";
  for (const [i, channel] of channels.entries()) {
    channel.antenna_input = {
      port_id: i < 3 ? "top" : "side",
      source: "test latch switch record",
    };
    channel.corrected_range.phase_centre_id = locks.antenna_phase_centre_id;
  }
  const monitor = structuredClone(channels[0]);
  monitor.channel_id = "monitor";
  monitor.antenna_input.port_id = "side";
  delete monitor.corrected_range;
  locks.channel_ids.push(monitor.channel_id);
  channels.unshift(monitor);
  const scene = async () =>
    flightTimeline(
      await assessFlightFiles(module, [file("locks.json", locks)]),
    ).select("lock", 0);
  const first = await scene();
  const composition = (row) =>
    row.details.hardware_snapshot.ranging.code5_fix_inputs_at_latch;
  const fleetZero = (row) =>
    row.scene.positions.find((p) => p.name === "Code 5 · fleet 0");
  assert.deepEqual(composition(first).ports, [
    { port_id: "top", fleet_numbers: [0, 1, 2] },
    { port_id: "side", fleet_numbers: [3, 4] },
  ]);
  assert.deepEqual(composition(first).unattributed_fleet_numbers, []);
  const sat = fleetZero(first);
  assert.deepEqual(sat.antennaPorts, ["side", "top"]);
  assert.equal(sat.rangeEvidence.observation.antenna_port_id, "top");
  assert.equal(
    sat.rangeEvidence.antennaRoutingSource,
    "test latch switch record",
  );
  assert.equal(
    sat.residual_m,
    first.details.localization.fit.residuals.find((r) => r.name === "fleet 0")
      .residual_m,
  );
  delete channels[1].antenna_input.source;
  const partial = await scene();
  assert.equal(partial.details.localization.status, "available");
  assert.deepEqual(composition(partial).ports[0].fleet_numbers, [1, 2]);
  assert.deepEqual(composition(partial).unattributed_fleet_numbers, [0]);
  assert.deepEqual(fleetZero(partial).antennaPorts, ["side"]);
  assert.equal(fleetZero(partial).rangeEvidence.antennaRoutingSource, null);
  for (const ch of channels) delete ch.antenna_input;
  const unknown = composition(await scene());
  assert.equal(unknown.status, "unavailable");
  assert.equal(unknown.ports, null);
  assert.deepEqual(unknown.unattributed_fleet_numbers, [0, 1, 2, 3, 4]);
  delete channels.at(-1).corrected_range;
  delete locks.snapshots[0].height_constraint;
  const ambiguous = composition(await scene());
  assert.equal(ambiguous.reason, "no_unique_navigation_fix");
  assert.equal(ambiguous.ports, null);
  assert.equal(ambiguous.unattributed_fleet_numbers, null);
});

test("two different recorded broadcasts of one fleet retain their individual in-band antenna routes", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const { testInputs, file } = await import("./flight-inputs.mjs");
  const { locks } = testInputs();
  locks.diagnostic = true;
  const [a, b] = locks.snapshots[0].channels;
  const next = JSON.parse(
    readFileSync(new URL("docs/250msps_code5_full.json", root)),
  ).frames[1];
  b.allocation = {
    ...a.allocation,
    h1_hex: next.h1.words.map((w) => w.slice(2)).join(""),
    codewords_hex: next.code5.map((w) => w.codeword_hex),
  };
  a.antenna_input = { port_id: "top", source: "test switch A" };
  b.antenna_input = { port_id: "side", source: "test switch B" };
  b.rf_bounds_hz = a.rf_bounds_hz;
  b.rf_measurement_source = a.rf_measurement_source;
  const read = async () =>
    flightTimeline(
      await assessFlightFiles(module, [file("locks.json", locks)]),
    ).select("lock", 0).scene.positions;
  const both = await read();
  assert.equal(both.length, 2);
  assert.equal(both[0].name, both[1].name);
  assert.notDeepEqual(both[0].ecef, both[1].ecef);
  assert.deepEqual(
    both.map((p) => p.antennaPorts),
    [["top"], ["side"]],
  );
  delete b.rf_measurement_source;
  assert.deepEqual(
    (await read()).map((p) => p.antennaPorts),
    [["top"], []],
  );
  locks.snapshot_mode = "sequential_poll";
  assert.deepEqual(
    (await read()).map((p) => p.antennaPorts),
    [[], []],
  );
});

test("only the fleets present for the whole hardware overlap are marked on Earth", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const raw = readFileSync(
    new URL("viewer/web/reports/four-code5-diagnostic.json", root),
  );
  const read = async (bytes) =>
    flightTimeline(
      await assessFlightFiles(module, [new File([bytes], "locks.json")]),
    ).select("lock", 0);
  const original = await read(raw);
  const interval =
    original.details.hardware_snapshot.lock_evidence.four_fleet_overlap;
  assert.equal(String(interval.end_tick), "9007199254740995");
  assert.equal(String(interval.elapsed_ticks), "9007199254740994");
  const log = JSON.parse(raw);
  const row = log.snapshots[0];
  row.tick = 100;
  delete row.height_constraint;
  row.channels.forEach((c, i) => {
    c.lock_start_tick = [10, 20, 33, 70, 80][i];
    c.allocation.first_tick = 90;
    c.allocation.last_tick = 91;
    delete c.corrected_range;
  });
  const checked = await read(JSON.stringify(log));
  assert.deepEqual(
    checked.scene.positions.filter((p) => p.commonLock).map((p) => p.name),
    [0, 1, 2, 3].map((id) => "Code 5 · fleet " + id),
  );
  assert.equal(
    checked.details.hardware_snapshot.lock_evidence.four_fleet_overlap
      .elapsed_ticks,
    30,
  );
  assert.equal(checked.details.localization.position_ecef_m, null);
  log.snapshot_mode = "sequential_poll";
  const unknown = await read(JSON.stringify(log));
  assert.ok(unknown.scene.positions.every((p) => !p.commonLock));
  assert.equal(
    unknown.details.hardware_snapshot.lock_evidence.four_fleet_overlap
      .elapsed_ticks,
    null,
  );
});
test("continuous cochannel flight IQ goes through the native waveform decoder without supplying an emitter identity", async () => {
  const { prepareBroadcast, buildBroadcastReference, receiveBroadcastFrame } =
    await import("../web/reports/broadcast.mjs");
  const { encodeAntennaPort } = await import(
    "../web/reports/gate-recording.mjs"
  );
  const { mission, sample, scenario } = await import(
    "../web/reports/flight-model.mjs"
  );
  const { tangentFrame } = await import("../web/reports/navigation.mjs");
  const data = JSON.parse(
    readFileSync(new URL("viewer/web/reports/navigation-case.json", root)),
  );
  const tape = readFileSync(
    new URL("viewer/web/reports/broadcast-reference.ci16le", root),
  );
  const ref = await buildBroadcastReference(data.broadcast, tape),
    epoch = data.epochs[1];
  const view = tangentFrame(data.anchor_ecef_m);
  const t = (Date.parse(epoch.utc) - Date.parse(data.epochs[0].utc)) / 1000;
  const body = sample(mission(scenario), t),
    tick = t * data.broadcast.sample_rate_hz;
  const names = Object.keys(epoch.positions_ecef_m);
  const send = (disabled, transmitters = names) =>
    prepareBroadcast(
      epoch,
      view,
      body,
      { bias: 30, sigma: 1.5, seed: 17, disabled, transmitters },
      ref,
      tick,
    );
  const original = send(new Set());
  const first = receiveBroadcastFrame(original.frame, ref, epoch, view)[0].name;
  const isolated = send(new Set(names.filter((n) => n !== first)));
  const donor = JSON.parse(
    readFileSync(new URL("docs/250msps_code5_summary.json", root)),
  ).frames;
  for (const [mode, job] of [
    ["single", isolated],
    ["mixed", original],
    ["muted", send(new Set(names))],
  ]) {
    const frame = job.frame,
      pair = await encodeAntennaPort(frame, job.samplePortHistory);
    const bytes = new Uint8Array(await pair.iq.arrayBuffer());
    assert.deepEqual(bytes.slice(-frame.samples * 4), frame.antenna_port.bytes);
    const metadata = await pair.meta.arrayBuffer(),
      global = JSON.parse(new TextDecoder().decode(metadata)).global;
    assert.equal(
      global["leopnt:port_history"].donor_sha512,
      data.broadcast.source_sha512,
    );
    assert.doesNotMatch(
      JSON.stringify(global),
      /fleet_number|positions_ecef_m|pseudorange|lanes|STARLINK-/,
    );
    if (mode === "single") {
      const range = receiveBroadcastFrame(frame, ref, epoch, view)[0];
      const delay =
        frame.start_tick - frame.broadcast.start_tick - range.reference_sample;
      assert.ok(bytes.subarray(0, delay * 4).every((b) => b === 0));
      assert.ok(
        tape
          .subarray(0, bytes.length - delay * 4)
          .equals(bytes.subarray(delay * 4)),
      );
    }
    if (mode === "muted") assert.ok(bytes.every((b) => b === 0));
    const result = await decodeRecording({
      module,
      metadataFilename: pair.meta.name,
      metadataBytes: metadata,
      filename: pair.iq.name,
      size: bytes.length,
      read: (s, n) => bytes.subarray(s, s + n),
    });
    const records = result.windows.flatMap((w) => w.verified_code5_records);
    if (mode === "muted") {
      assert.deepEqual(records, []);
      const tail = await readPortTail(pair.iq, result);
      assert.equal(tail.trace.sample, String(result.end.sample_count - 128));
      assert.equal(tail.trace.iq.length, 256);
      assert.ok(tail.trace.iq.every((value) => value === 0));
      assert.equal(tail.frame, null);
    } else {
      assert.ok(records.length > 0);
      for (const rec of records) {
        const src = donor.find(
          (row) =>
            row.counter.value === rec.counter &&
            row.fleet_number === rec.fleet_number,
        );
        assert.ok(src);
        assert.deepEqual(
          rec.satellite_position_ecef_m,
          ["x", "y", "z"].map((k) => src.ecef_position_m[k]),
        );
      }
    }
    assert.equal(result.end.actual_simultaneously_received_count, null);
    assert.equal(result.navigation.diagnostic, true);
    assert.equal(result.navigation.rank, 0);
    assert.equal(result.navigation.position_ecef_m, null);
  }
  const missing = send(new Set(), [
    ...names,
    "unavailable source in this test",
  ]);
  await assert.rejects(missing.samplePortHistory(), /缺少传播输入/);
  await assert.rejects(
    encodeAntennaPort(missing.frame, missing.samplePortHistory),
    /缺少传播输入/,
  );
});
const hash = (data) => createHash("sha512").update(data).digest("hex");
function decode(metadataBytes, bytes, options = {}) {
  return decodeRecording({
    module,
    metadataFilename: "small.sigmf-meta",
    metadataBytes,
    filename: "small.sigmf-data",
    size: bytes.length,
    read: (i, n) => bytes.subarray(i, i + n),
    ...options,
  });
}
// Independent DFT on the original ci16 voltage checks signed frequency,
// sample address, lane stride, window and two-sided density normalization.
function checkPacketSpectrum(record, end, bytes, storageStart = 0) {
  const psd = record.pss_spectrum;
  assert.equal(psd.provenance, "measured");
  const { fft_bins: bins, window_samples: count } = end.pss_spectrum_analysis;
  assert.equal(psd.density_count2_per_hz.length, bins);
  const sample = Number(
    BigInt(record.pss_sample.storage_index) - BigInt(storageStart),
  );
  const raw = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  for (const k of [-317, 0, 231]) {
    let re = 0,
      im = 0,
      energy = 0;
    for (let n = 0; n < count; n++) {
      const addr =
        4 * ((sample + n) * end.channel_count + record.channel_index);
      const i = raw.getInt16(addr, true),
        q = raw.getInt16(addr + 2, true);
      const w = (1 - Math.cos((2 * Math.PI * n) / count)) / 2,
        angle = (-2 * Math.PI * k * n) / bins;
      re += w * (i * Math.cos(angle) - q * Math.sin(angle));
      im += w * (i * Math.sin(angle) + q * Math.cos(angle));
      energy += w * w;
    }
    const expected = (re * re + im * im) / (end.sample_rate_hz * energy);
    assert.ok(
      Math.abs(psd.density_count2_per_hz[k + bins / 2] - expected) <=
        1e-15 + 1e-6 * expected,
    );
  }
}
const meta = (global = {}, captures = []) =>
  Buffer.from(
    JSON.stringify({
      global: {
        "core:version": "1.2.6",
        "core:datatype": "ci16_le",
        "core:sample_rate": 250000000,
        ...global,
      },
      captures,
      annotations: [],
    }),
  );

test("raw stream respects retunes and gaps and retains unknown acquisition fields", async () => {
  const bytes = Buffer.from([1, 0, 2, 0, 3, 0, 4, 0]);
  // Exercise an integer that cannot pass through a JavaScript Number.
  const metadata = Buffer.from(
    meta({ "core:sha512": hash(bytes) }, [
      { "core:sample_start": 0, "core:global_index": "INDEX" },
      { "core:sample_start": 1, "core:global_index": "NEXT" },
    ])
      .toString()
      .replace('"INDEX"', "9007199254740993")
      .replace('"NEXT"', "9007199254740995"),
  );
  const r = await decode(metadata, bytes);
  assert.equal(r.windows.length, 2);
  assert.equal(
    r.windows[0].metadata_at_segment_start_global_index,
    "9007199254740993",
  );
  assert.equal(r.windows[1].missing_samples_before_segment, 1);
  assert.equal(r.end.reference_hash_status, "verified");
  assert.deepEqual(r.sequential_reception.distinct_decoded_fleets, []);
  assert.deepEqual(
    r.sequential_reception.fixed_schedule.first_four_fleet_scan,
    {
      status: "unavailable",
      arrivals: [],
      span_samples: null,
      missing_samples: null,
      span_basis: null,
      reason: "fewer_than_four_distinct_fleets",
    },
  );
  assert.equal(r.sequential_reception.localization, null);
  assert.equal(r.sequential_reception.verified_arrival_span_samples, null);
  assert.equal(r.end.actual_simultaneously_received_count, null);
  assert.equal(r.navigation.rank, 0);
  assert.equal(r.navigation.diagnostic, false);
  assert.equal(r.navigation.position_ecef_m, null);
  assert.equal(r.navigation.condition_number, null);
  assert.deepEqual(r.navigation.uncertainty.axes, []);
  assert.ok(r.navigation.missing_inputs.includes("common_receive_latch"));
  assert.equal(r.windows[0].metadata_at_segment_start_utc, null);
  assert.equal(r.windows[0].rf_carrier_hz, null);
  assert.deepEqual(r.end.decoded_fleet_numbers, []);
  const bare = await decode(meta(), bytes);
  assert.equal(bare.end.reference_hash_status, "no_reference_digest");
  assert.equal(bare.windows[0].metadata_center_frequency_hz, null);
});
test("invalid pairing, sample layout, short reads and digest mismatch cannot publish a dataset", async () => {
  const bytes = Buffer.alloc(8);
  for (const [metadata, raw, extras] of [
    [meta({ "core:dataset": "other.iq" }), bytes],
    [meta({ "core:sample_rate": 1 }), bytes],
    [meta(), bytes.subarray(0, 7)],
    [meta(), bytes, { read: () => bytes.subarray(0, 4) }],
    [meta({ "core:sha512": hash(Buffer.alloc(8, 10)) }), bytes],
  ])
    await assert.rejects(decode(metadata, raw, extras));
});
test(
  "streamed WASM and native reference agree for every authenticated record",
  { skip: !existsSync(reference) },
  async () => {
    const bytes = readFileSync(reference),
      name = "Starlink_Downlink_IQ_250MSps",
      original = readFileSync(new URL("data/" + name + ".sigmf-meta", root));
    const r = await decode(original, bytes, {
      metadataFilename: name + ".sigmf-meta",
      filename: name + ".bin",
    });
    const ref = JSON.parse(
      readFileSync(new URL("viewer/web/reports/reference-flight.json", root)),
      (k, v, ctx) => (k === "decoded_gps_ns" ? ctx.source : v),
    ).acquisitions[0];
    const records = r.windows.flatMap((w) => w.verified_code5_records),
      expected = ref.segments[0].verified_code5_records;
    const frames = JSON.parse(
      readFileSync(new URL("docs/250msps_code5_full.json", root)),
    ).frames;
    assert.equal(r.end.dataset_sha512, ref.dataset.dataset_sha512);
    assert.deepEqual(
      r.end.decoded_fleet_numbers,
      ref.dataset.decoded_fleet_numbers,
    );
    assert.equal(records.length, expected.length);
    for (const [i, record] of records.entries()) {
      checkPacketSpectrum(record, r.end, bytes);
      const f = frames[i];
      const retained =
        f.h1.words.map((w) => w.slice(2)).join("") +
        f.code5.map((w) => w.codeword_hex).join("");
      assert.equal(
        record.allocation_sha256,
        createHash("sha256").update(Buffer.from(retained, "hex")).digest("hex"),
      );
      assert.deepEqual(
        record.h3_reference.matching_cells.map((c) => c.resolution),
        [6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
      );
      assert.equal(record.h3_reference.encoded_resolution, null);
      assert.equal(
        record.pss_sample.storage_index,
        record.window_sample_start + Math.floor(record.pss_sample_offset),
      );
      assert.equal(record.pss_sample.original_stream_index, null);
      assert.equal(
        record.pss_sample.missing_reason,
        "segment_has_no_explicit_global_index",
      );
      for (const key of [
        "counter",
        "fleet_number",
        "decoded_gps_ns",
        "message_utc",
        "satellite_position_ecef_m",
        "ground_vector_ecef_m",
      ])
        assert.deepEqual(record[key], expected[i][key]);
      assert.ok(
        Math.abs(
          record.window_sample_start +
            record.pss_sample_offset -
            expected[i].pss_sample_offset,
        ) < 0.001,
      );
    }
  },
);

test("a verified Code 5 state and H3 center reach the Earth solver without borrowing an OCM position", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const { testInputs, file, diagnosticRecordedPacketRange } = await import(
    "./flight-inputs.mjs"
  );
  const locks = testInputs().locks;
  const snapshot = locks.snapshots[0];
  const ch = snapshot.channels.find((c) => c.tracking);
  const f = JSON.parse(
    readFileSync(
      new URL("../../docs/250msps_code5_summary.json", import.meta.url),
    ),
  ).frames[0];
  locks.diagnostic = true;
  snapshot.utc = f.naif_time.utc;
  ch.rf_bounds_hz = [10.7e9, 12.7e9];
  ch.rf_measurement_source = "diagnostic input";
  ch.corrected_range = diagnosticRecordedPacketRange(ch, snapshot.tick);
  const report = await assessFlightFiles(module, [
    file("test-lock.json", locks),
  ]);
  const assessed = report.receiver_log.snapshots[0],
    sol = assessed.localization;
  assert.equal(assessed.ranging.observations.length, 1);
  const xyz = ["x", "y", "z"].map((k) => f.ecef_position_m[k]);
  assert.deepEqual(assessed.ranging.observations[0].satellite_ecef_m, xyz);
  assert.equal(sol.rank, 1);
  assert.equal(sol.frame, "ECEF");
  assert.equal(sol.position_ecef_m, null);
  const row = flightTimeline(report).select("lock", 0);
  assert.deepEqual(
    row.scene.beamCenters[0].ecef,
    sol.search_reference.center_ecef_m,
  );
  assert.match(row.scene.beamCenters[0].label, /搜索起点/);
  assert.deepEqual(row.scene.positions[0].ecef, xyz);
  assert.equal(row.scene.actor ?? null, null);

  const readScene = async () => {
    const next = await assessFlightFiles(module, [
      file("test-lock.json", locks),
    ]);
    return flightTimeline(next).select("lock", 0);
  };
  delete ch.corrected_range;
  const preview = await readScene();
  assert.equal(preview.details.localization.rank, 0);
  assert.equal(preview.details.localization.position_ecef_m, null);
  assert.equal(preview.details.localization.search_reference, undefined);
  assert.deepEqual(
    preview.scene.beamCenters[0].ecef,
    row.scene.beamCenters[0].ecef,
  );
  assert.doesNotMatch(preview.scene.beamCenters[0].label, /搜索起点/);
  assert.equal(preview.scene.actor ?? null, null);
  assert.deepEqual(
    preview.scene.positions.map((s) => [s.ecef, s.used]),
    [[xyz, false]],
  );
  delete ch.allocation;
  assert.deepEqual(
    (await readScene()).scene.beamCenters,
    preview.scene.beamCenters,
  );
  for (const channel of snapshot.channels) delete channel.allocation;
  const missingState = (await readScene()).scene;
  assert.deepEqual(missingState.beamCenters, []);
  assert.deepEqual(missingState.positions, []);
});

test("raw receiver and aircraft files share a verified hardware latch, source vectors and calibrated band counts", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline, poseAxes, scenePose } = await import(
    "../web/reports/flight-evidence.mjs"
  );
  const { testInputs, file, ocmText } = await import("./flight-inputs.mjs");
  const { telemetry, locks } = testInputs();
  const onlyTelemetry = await assessFlightFiles(module, [
    file("track.json", telemetry),
  ]);
  const unpaired = flightTimeline(onlyTelemetry).select("pose", 0);
  assert.equal(unpaired.utc, "2026-11-27T22:43:42.000000000Z");
  assert.equal(unpaired.scene.positions.length, 0);
  const inputs = [
    file("lock.json", locks),
    file("track.json", telemetry),
    file("ocm.txt", ocmText),
  ];
  const r = await assessFlightFiles(module, inputs),
    e = r.epochs[0],
    s = r.receiver_log.snapshots;
  assert.equal(e.receiver_clock_join_status, "matched");
  assert.equal(e.receiver_tick, "9007199254740995");
  assert.equal(e.actual_simultaneously_received_count, 1);
  assert.equal(e.actual_in_band_simultaneously_received_count, 1);
  assert.equal(e.geometrically_visible_loaded_count, 1);
  const { tangentFrame } = await import("../web/reports/navigation.mjs");
  const observedRay = tangentFrame(
    telemetry.samples[0].antenna_position_ecef_m,
  )(e.satellites[0].position_ecef_m);
  const bearing =
    ((Math.atan2(observedRay[0], observedRay[1]) * 180) / Math.PI + 360) % 360;
  assert.ok(Math.abs(e.satellites[0].azimuth_deg - bearing) < 1e-10);
  assert.equal(e.satellites[0].azimuth_reason, null);
  for (const antenna_position_ecef_m of [null, [0, 0, 6370000]]) {
    const changed = {
      ...telemetry,
      samples: [{ ...telemetry.samples[0], antenna_position_ecef_m }],
    };
    const report = await assessFlightFiles(module, [
      file("track.json", changed),
      file("ocm.txt", ocmText),
    ]);
    const sats = report.epochs[0].satellites;
    if (antenna_position_ecef_m === null) assert.deepEqual(sats, []);
    else {
      assert.equal(sats[0].azimuth_deg, null);
      assert.match(sats[0].azimuth_reason, /pole/);
      assert.ok(Number.isFinite(sats[0].elevation_deg));
    }
  }
  assert.equal(e.nominal_link_eligible_loaded_count, null);
  assert.equal(s[1].actual_simultaneously_received_count, 0);
  assert.equal(r.localization.position, null);
  assert.equal(
    r.input_files[2].sha256,
    createHash("sha256").update(ocmText).digest("hex"),
  );
  const t = flightTimeline(r),
    scene = t.select("pose", 0).scene;
  assert.deepEqual(scene.actor, telemetry.samples[0].antenna_position_ecef_m);
  assert.deepEqual(scene.positions[0].ecef, e.satellites[0].position_ecef_m);
  assert.deepEqual(t.select("lock", 0).scene, {
    ...scene,
    headline: "接收机锁存快照 · 带内锁定 1 颗",
  });
  assert.equal(t.select("lock", 1).scene.actor, null);
  assert.deepEqual(t.select("lock", 1).scene.positions, []);
  const identity = (x) => x;
  identity.vectorToENU = identity;
  const projected = scenePose(scene, identity);
  assert.deepEqual(projected.antenna, poseAxes([0.5, 0.5, 0.5, 0.5]));
  assert.deepEqual(projected.antenna, [
    [0, 0, 1],
    [1, 0, 0],
    [0, 1, 0],
  ]);
  const b = projected.covariance;
  for (let i = 0; i < 3; i++)
    for (let j = 0; j < 3; j++)
      assert.ok(
        Math.abs(
          b.reduce((v, col) => v + col[i] * col[j], 0) -
            e.position_covariance_ecef_m2[i][j],
        ) < 1e-12,
      );
});
test("evaluated evidence cannot attach a lock by timestamp alone or fill a missing OCM state", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const { testInputs, file, ocmText } = await import("./flight-inputs.mjs");
  const { telemetry, locks } = testInputs(),
    s = telemetry.samples[0];
  telemetry.clock_id = "different clock";
  s.antenna_position_ecef_m = null;
  s.utc = "2026-11-27T22:43:42.000000001Z";
  s.position_covariance_ecef_m2 = null;
  for (const channel of locks.snapshots[0].channels) {
    channel.rf_bounds_hz = null;
    channel.rf_measurement_source = null;
  }
  const r = await assessFlightFiles(module, [
    file("t.json", telemetry),
    file("l.json", locks),
    file("o.txt", ocmText),
  ]);
  const e = r.epochs[0],
    t = flightTimeline(r);
  assert.equal(e.actual_simultaneously_received_count, null);
  assert.equal(e.receiver_clock_join_status, "clock_mismatch");
  assert.equal(e.position_ellipsoid_basis_ecef_m, null);
  assert.deepEqual(t.select("pose", 0).scene.positions, []);
  assert.equal(
    t.select("lock", 0).details.hardware_snapshot
      .actual_in_band_simultaneously_received_count,
    null,
  );
  assert.equal(t.select("lock", 0).scene.actor, null);
  assert.deepEqual(
    t.select("lock", 0).scene.positions.map((p) => !!p.broadcastState),
    [false, true],
  );
  const noCoords = await assessFlightFiles(module, [file("locks.json", locks)]);
  const decoded = flightTimeline(noCoords).select("lock", 0).scene.positions;
  assert.equal(decoded.length, 1);
  assert.equal(decoded[0].broadcastState, true);
  assert.equal(decoded[0].used, false);
  assert.equal(
    flightTimeline(noCoords).select("lock", 0).scene.actor,
    null,
  );
  await assert.rejects(
    assessFlightFiles(module, [file("a", telemetry), file("b", telemetry)]),
    /重复输入/,
  );
  await assert.rejects(
    assessFlightFiles(module, [
      file("report.json", { schema: "leopnt-flight-report/v1" }),
    ]),
    /不支持/,
  );
});

test("recorded OCM source hashes are bound to the selected nanosecond and object", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { file, ocmText, testUtc } = await import("./flight-inputs.mjs");
  const sources = [
    file("first.txt", ocmText),
    file(
      "second.txt",
      ocmText.replace(testUtc, "2026-11-27T22:43:42.000000001Z"),
    ),
  ];
  const r = await assessFlightFiles(module, sources, testUtc);
  assert.deepEqual(r.gate_orbit_sources.objects["STARLINK-31848"], [
    createHash("sha256").update(ocmText).digest("hex"),
  ]);
  assert.equal(Object.keys(r.printed_positions_ecef_m).length, 1);
  assert.notEqual(r.input_files[0].sha256, r.input_files[1].sha256);
});

test("four virtual lanes round trip with independently reparsed original SpaceX OCM files", async (t) => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { transmitEpoch, tangentFrame } = await import(
    "../web/reports/navigation.mjs"
  );
  const { scenario, mission, sample } = await import(
    "../web/reports/flight-model.mjs"
  );
  const { multiplexFrame } = await import("../web/reports/receiver-frame.mjs");
  const { encodeGate, replayGate } = await import(
    "../web/reports/gate-recording.mjs"
  );
  const archive = JSON.parse(
    readFileSync(new URL("viewer/web/reports/navigation-case.json", root)),
  );
  const epoch = archive.epochs[8];
  const frame = multiplexFrame(
    transmitEpoch(
      epoch,
      tangentFrame(archive.anchor_ecef_m),
      sample(mission(scenario), 480),
      { bias: 30, sigma: 1.5, seed: 17 },
      archive.pulse,
      480 * 250000000,
    ),
  );
  const paths = frame.lanes.map(
    (l) => new URL("data/ephemerides/navigation-case/" + l.name + ".txt", root),
  );
  if (!paths.every(existsSync))
    return t.skip("original OCM input files not installed");
  const files = paths.map(
    (path, i) => new File([readFileSync(path)], frame.lanes[i].name + ".txt"),
  );
  const sources = await assessFlightFiles(module, files, epoch.utc);
  const encoded = await encodeGate(frame, archive);
  const meta = JSON.parse(await encoded.meta.text()),
    bytes = new Uint8Array(await encoded.iq.arrayBuffer());
  const r = await replayGate(meta, bytes, archive, sources);
  assert.equal(r.orbitSource, "所选 OCM 原文件");
  assert.equal(r.solution.rank, 4);
  assert.deepEqual(
    r.solution,
    (await replayGate(meta, bytes, archive)).solution,
  );
});

test(
  "four interleaved ADC lanes retain the original Code 5 words, lane waveforms and one distinct verified fleet",
  { skip: !existsSync(reference) },
  async () => {
    const { fourLaneRecording } = await import("./flight-inputs.mjs");
    const { readRecordingExcerpt } = await import(
      "../web/reports/iq-receiver.mjs"
    );
    const { metadata, bytes, lanes, records, offset, count } =
      fourLaneRecording();
    const dataset = await decode(metadata, bytes);
    const file = new File([bytes], "small.sigmf-data"),
      w = dataset.windows[0];
    assert.equal(dataset.end.dataset_sha512, hash(bytes));
    assert.equal(dataset.end.channel_count, 4);
    assert.equal(dataset.end.channel_count_source, "metadata");
    assert.equal(dataset.end.sample_count, count);
    assert.equal(dataset.end.window_count, 1);
    assert.deepEqual(dataset.end.decoded_fleet_numbers, [31848]);
    assert.equal(dataset.end.actual_simultaneously_received_count, null);
    assert.equal(dataset.navigation.rank, 0);
    assert.equal(dataset.navigation.position_ecef_m, null);
    assert.equal(w.verified_code5_records.length, 4);
    assert.equal(w.sample_start, offset.toString());
    const { testInputs, file: inputFile } = await import("./flight-inputs.mjs");
    const { flightTimeline } = await import(
      "../web/reports/flight-evidence.mjs"
    );
    const { assessFlightFiles } = await import(
      "../web/reports/iq-receiver.mjs"
    );
    const { locks } = testInputs();
    const report = await assessFlightFiles(module, [
      inputFile("locks.json", locks),
    ]);
    const snapshot = report.receiver_log.snapshots[0];
    const check = (d) =>
      flightTimeline(report, d).select("lock", 0).details.iq_content_check;
    const hit = check(dataset);
    assert.equal(hit.dataset_sha512, hash(bytes));
    assert.equal(
      hit.metadata_sha256,
      createHash("sha256").update(metadata).digest("hex"),
    );
    assert.deepEqual(hit.allocations[0].channel_ids, ["A", "B"]);
    const occurrence = hit.allocations[0].occurrences;
    assert.equal(occurrence.length, 1);
    const found = w.verified_code5_records[occurrence[0].record_index];
    assert.equal(
      found.allocation_sha256,
      snapshot.channels[0].code5_state.allocation_sha256,
    );
    assert.equal(occurrence[0].channel_index, 0);
    assert.equal(occurrence[0].pss_original_stream_sample, null);
    assert.equal(
      occurrence[0].pss_storage_sample,
      String(offset + BigInt(Math.floor(found.pss_sample_offset))),
    );
    assert.equal(check(null), undefined);
    assert.deepEqual(
      check({ ...dataset, windows: [] }).allocations[0].occurrences,
      [],
    );
    assert.deepEqual(
      check({ ...dataset, end: { ...dataset.end, diagnostic: true } })
        .allocations,
      [],
    );
    assert.equal(
      check({ ...dataset, windows: [w, w] }).allocations[0].occurrences.length,
      2,
    );
    assert.equal(
      flightTimeline(report, dataset).select("lock", 0).details.localization
        .rank,
      0,
    );
    assert.equal(snapshot.localization?.position_ecef_m ?? null, null);
    for (const [lane, expected] of records.entries()) {
      const r = w.verified_code5_records.find((r) => r.channel_index === lane);
      checkPacketSpectrum(r, dataset.end, bytes, offset);
      for (const k of [
        "counter",
        "fleet_number",
        "satellite_position_ecef_m",
        "ground_vector_ecef_m",
      ])
        assert.deepEqual(r[k], expected[k]);
      const start = Math.floor(r.pss_sample_offset);
      const excerpt = await readRecordingExcerpt(file, dataset, w, r);
      assert.equal(
        r.pss_sample.storage_index,
        (offset + BigInt(start)).toString(),
      );
      assert.equal(r.pss_sample.original_stream_index, null);
      assert.equal(excerpt.trace.sample, (offset + BigInt(start)).toString());
      assert.deepEqual(
        excerpt.trace.iq,
        Array.from({ length: 256 }, (_, j) =>
          lanes[lane].readInt16LE(4 * start + 2 * j),
        ),
      );
      assert.deepEqual(
        Buffer.from(excerpt.frame.bytes),
        bytes.subarray(start * 16, (start + 128) * 16),
      );
    }
    const r = w.verified_code5_records[0];
    await assert.rejects(
      readRecordingExcerpt(file, dataset, w, {
        ...r,
        channel_index: undefined,
      }),
    );
    const tail = await readRecordingExcerpt(file, dataset, w, {
      ...r,
      pss_sample_offset: count - 1,
      pss_sample: { storage_index: (offset + BigInt(count - 1)).toString() },
    });
    assert.equal(tail.frame.samples, 1);
    await assert.rejects(
      readRecordingExcerpt(file, dataset, w, {
        ...r,
        pss_sample: { storage_index: 0 },
      }),
      /文件样点/,
    );
    const anchoredMeta = metadata
      .toString()
      .replace(
        '"core:sample_start":',
        '"core:global_index":9007199254741199,"core:sample_start":',
      );
    const anchored = await decode(Buffer.from(anchoredMeta), bytes);
    for (const rec of anchored.windows[0].verified_code5_records) {
      assert.equal(
        rec.pss_sample.original_stream_index,
        (
          9007199254741199n + BigInt(Math.floor(rec.pss_sample_offset))
        ).toString(),
      );
      assert.equal(rec.pss_sample.missing_reason, null);
    }
    assert.equal(anchored.navigation.position_ecef_m, null);
    assert.equal(
      check(anchored).allocations[0].occurrences[0].pss_original_stream_sample,
      anchored.windows[0].verified_code5_records[occurrence[0].record_index]
        .pss_sample.original_stream_index,
    );
    await assert.rejects(decode(metadata, bytes.subarray(0, -4)));
  },
);

test(
  "the hardware clock selects one received sample and ADC lane among identical Code 5 packets",
  { skip: !existsSync(reference) },
  async () => {
    const { adcClockFixture, file } = await import("./flight-inputs.mjs");
    const { assessFlightFiles, checkRecordingClock } = await import(
      "../web/reports/iq-receiver.mjs"
    );
    const { flightTimeline } = await import(
      "../web/reports/flight-evidence.mjs"
    );
    const { metadata, bytes, locks } = adcClockFixture();
    const iq = await decode(metadata, bytes);
    const report = await assessFlightFiles(module, [file("clock.json", locks)]);
    const verify = (log = report, input = iq) =>
      checkRecordingClock(module, log, input);
    const check = await verify();
    assert.equal(check.receiver_log_sha256, report.input_files[0].sha256);
    const s = check.snapshots[0],
      [hit, miss] = s.channels;
    assert.equal(check.diagnostic, true);
    assert.deepEqual(s.matched_fleets, [31848]);
    assert.deepEqual(s.matched_range_fleets, []);
    assert.equal(hit.corrected_range_at_latch, null);
    assert.equal(
      hit.range_reason,
      "no_unique_accepted_code5_range_at_this_latch",
    );
    assert.equal(s.receive_span_ticks, null);
    assert.equal(hit.receiver_tick, 125000);
    assert.equal(hit.adc_channel_index, 1);
    assert.equal(hit.original_stream_index, "9007199254866199");
    assert.equal(
      iq.windows[0].verified_code5_records[hit.record_index].channel_index,
      1,
    );
    assert.equal(miss.status, "unavailable");
    assert.equal(miss.receiver_tick, null);
    assert.equal(miss.reason, "no_matching_iq_event");
    const scene = (log, data) => flightTimeline(log, data).select("lock", 0);
    const linked = { ...iq, iq_clock_check: check };
    assert.deepEqual(
      scene(report, linked).scene.positions.find((p) => p.broadcastState)
        .pssTicks,
      ["125000"],
    );
    assert.equal(
      scene(report, linked).details.localization.position_ecef_m,
      null,
    );
    assert.equal(iq.navigation.position_ecef_m, null);
    assert.equal(
      scene({ ...report, input_files: [] }, linked).details.iq_clock_check,
      undefined,
    );
    for (const [input, reason] of [
      [
        { ...iq, end: { ...iq.end, diagnostic: true } },
        "diagnostic_iq_has_no_hardware_clock",
      ],
      [
        { ...iq, end: { ...iq.end, metadata_sha256: "c".repeat(64) } },
        "recording_or_metadata_digest_mismatch",
      ],
      [
        { ...iq, end: { ...iq.end, dataset_sha512: "d".repeat(128) } },
        "recording_or_metadata_digest_mismatch",
      ],
      [{ ...iq, windows: iq.windows.concat(iq.windows) }, "ambiguous_iq_event"],
    ]) {
      const rejected = (await verify(report, input)).snapshots[0].channels[0];
      assert.equal(rejected.reason, reason);
      assert.equal(rejected.original_stream_index, null);
    }
    const noAnchor = structuredClone(iq);
    for (const w of noAnchor.windows)
      for (const r of w.verified_code5_records)
        r.pss_sample.original_stream_index = null;
    assert.equal(
      (await verify(report, noAnchor)).snapshots[0].channels[0].reason,
      "missing_iq_original_stream_index",
    );
    const current = async () =>
      (
        await verify(
          await assessFlightFiles(module, [file("clock.json", locks)]),
        )
      ).snapshots[0].channels[0];
    const clock = locks.adc_clock;
    locks.adc_clock = { ...clock, receiver_tick_bounds: [0, 3] };
    assert.equal(
      (await current()).reason,
      "inconsistent_counter_and_sample_bounds",
    );
    locks.adc_clock = { ...clock, source: " " };
    assert.equal(
      (await current()).reason,
      "documented_one_to_one_sample_clock",
    );
    delete locks.adc_clock;
    assert.equal((await current()).reason, "missing_adc_clock");
    locks.adc_clock = clock;
    const arrival = locks.snapshots[0].channels[0].allocation.pss_arrival;
    delete arrival.adc_channel_index;
    assert.equal((await current()).reason, "missing_adc_channel_index");
    arrival.adc_channel_index = 1;
    arrival.receiver_tick = 126001;
    assert.equal(
      (await current()).reason,
      "pss_outside_clock_interval_or_current_lock",
    );
    delete arrival.receiver_tick;
    assert.equal((await current()).reason, "missing_recorded_pss_tick");
  },
);

test(
  "corroborated IQ receives only the telemetry of its antenna at the PSS tick",
  { skip: !existsSync(reference) },
  async () => {
    const { adcPoseFixture, file } = await import("./flight-inputs.mjs");
    const { assessFlightFiles, checkRecordingClock } = await import(
      "../web/reports/iq-receiver.mjs"
    );
    const { locks, telemetry, metadata, bytes } = adcPoseFixture();
    const iq = await decode(metadata, bytes);
    const match = async (pose, log = locks) => {
      const inputs = [file("locks.json", log)];
      if (pose) inputs.push(file("flight.json", pose));
      const report = await assessFlightFiles(module, inputs);
      const result = await checkRecordingClock(module, report, iq);
      return result.snapshots[0].channels;
    };
    const [good, bad] = await match(telemetry);
    assert.equal(good.pss_telemetry.latch_displacement, null);
    const paired = adcPoseFixture({ withLatch: true });
    const [twoEnds, unmatched] = await match(paired.telemetry, paired.locks);
    const { latch_position_ellipsoid_basis_ecef_m: latchBasis, ...motion } =
      twoEnds.pss_telemetry.latch_displacement;
    assert.deepEqual(motion, {
      latch_tick: 50125000,
      latch_utc: "2026-11-27T22:43:42.199860000Z",
      elapsed_ticks: 50000000,
      delta_ecef_m: [3, -4, 0],
      distance_m: 5,
      provenance: "derived",
      latch_covariance_reason: null,
    });
    assert.deepEqual(
      latchBasis.map((u) =>
        latchBasis.map((v) => u.reduce((s, x, i) => s + x * v[i], 0)),
      ),
      paired.telemetry.samples[1].position_covariance_ecef_m2,
    );
    assert.equal(unmatched.pss_telemetry.status, "unavailable");
    assert.ok(!unmatched.pss_telemetry.latch_displacement);
    const second = structuredClone(paired.locks.snapshots[0]);
    second.tick += 50000000;
    second.utc = "2026-11-27T22:43:42.399860000Z";
    paired.locks.snapshots[1] = second;
    paired.telemetry.samples.push({
      utc: second.utc,
      receiver_tick: second.tick,
      antenna_position_ecef_m: paired.telemetry.samples[0].antenna_position_ecef_m,
    });
    const repeated = await assessFlightFiles(module, [
      file("locks.json", paired.locks), file("flight.json", paired.telemetry),
    ]);
    const checks = (await checkRecordingClock(module, repeated, iq)).snapshots;
    assert.equal(checks[0].channels[0].record_index, checks[1].channels[0].record_index);
    const motions = checks.map((s) => s.channels[0].pss_telemetry.latch_displacement);
    assert.deepEqual(motions.map((d) => [d.latch_tick, d.distance_m]), [[50125000, 5], [100125000, 0]]);
    assert.equal(motions[1].latch_position_ellipsoid_basis_ecef_m, null);
    assert.equal(good.pss_telemetry.status, "available");
    assert.equal(
      good.pss_telemetry.telemetry_sha256,
      createHash("sha256")
        .update(await file("flight.json", telemetry).text())
        .digest("hex"),
    );
    assert.deepEqual(
      good.pss_telemetry.sample.antenna_position_ecef_m,
      telemetry.samples[0].antenna_position_ecef_m,
    );
    assert.deepEqual(
      good.pss_telemetry.sample.antenna_from_body_wxyz,
      telemetry.samples[0].antenna_from_body_wxyz,
    );
    assert.equal(
      good.pss_telemetry.sample.position_ellipsoid_basis_ecef_m.length,
      3,
    );
    assert.equal(bad.pss_telemetry.sample, null);
    assert.equal(bad.pss_telemetry.reason, "no_corroborated_adc_event");
    for (const [change, reason] of [
      [
        (p) => (p.clock_id += "-other"),
        "different_telemetry_receiver_or_clock",
      ],
      [
        (p) => (p.receiver_id += "-other"),
        "different_telemetry_receiver_or_clock",
      ],
      [(p) => p.samples[0].receiver_tick++, "no_telemetry_at_pss_tick"],
      [
        (p) => (p.samples[0].receiver_tick = 160000),
        "no_telemetry_at_pss_tick",
      ],
      [
        (p) => (p.antenna_phase_centre_id += "-other"),
        "missing_matching_pss_antenna_phase_centre_and_source",
      ],
      [
        (p) => (p.samples[0].utc = "2026-11-27T22:43:41.999860001Z"),
        "pss_utc_disagrees_with_telemetry",
      ],
      [
        (p) => delete p.samples[0].antenna_position_ecef_m,
        "missing_pss_antenna_position",
      ],
      [
        (_, l) =>
          delete l.snapshots[0].channels[0].allocation.pss_arrival
            .phase_centre_source,
        "missing_matching_pss_antenna_phase_centre_and_source",
      ],
      [
        (_, l) => (l.snapshots[0].utc = "2026-11-27T22:43:41Z"),
        "pss_telemetry_conflicts_with_latch_time",
      ],
    ]) {
      const p = structuredClone(telemetry);
      // Preserve JSON.rawJSON used to retain the original 64-bit stream indices.
      const l = { ...locks, snapshots: structuredClone(locks.snapshots) };
      change(p, l);
      const [arrival] = await match(p, l);
      assert.equal(arrival.status, "available");
      assert.equal(arrival.pss_telemetry.reason, reason);
      assert.equal(arrival.pss_telemetry.sample, null);
    }
    assert.equal(
      (await match(null))[0].pss_telemetry.reason,
      "missing_flight_telemetry",
    );
    const bare = structuredClone(telemetry);
    delete bare.samples[0].antenna_from_body_wxyz;
    delete bare.samples[0].position_covariance_ecef_m2;
    const [{ pss_telemetry: positionOnly }] = await match(bare);
    assert.equal(positionOnly.status, "available");
    assert.equal(positionOnly.sample.antenna_from_body_wxyz, null);
    assert.equal(positionOnly.sample.position_ellipsoid_basis_ecef_m, null);
    assert.equal(iq.navigation.position_ecef_m, null);
  },
);

test("hardware range adapter reproduces the virtual airborne IQ fix and preserves rank loss at distinct latches", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const { diagnosticRangeInput, file } = await import("./flight-inputs.mjs");
  const { locks, orbits, expected } = await diagnosticRangeInput();
  const report = await assessFlightFiles(module, [
    file("ranges.json", locks),
    ...orbits,
  ]);
  const snapshot = report.receiver_log.snapshots[0];
  assert.ok(snapshot.ranging.observations.length >= 4);
  assert.deepEqual(snapshot.ranging.excluded, []);
  assert.equal(snapshot.tick, "9007199254740995");
  assert.equal(snapshot.actual_simultaneously_received_count, null);
  assert.equal(snapshot.diagnostic_lock_count, locks.channel_ids.length);
  const sol = snapshot.localization;
  assert.equal(
    snapshot.ranging.code5_fix_inputs_at_latch.reason,
    "no_decoded_code5_range_used",
  );
  assert.equal(snapshot.ranging.code5_fix_inputs_at_latch.ports, null);
  assert.equal(sol.rank, 4);
  assert.equal(sol.diagnostic, true);
  assert.equal(
    sol.fit.degrees_of_freedom,
    snapshot.ranging.observations.length - 4,
  );
  assert.ok(sol.fit.weighted_sum_squares >= 0);
  assert.equal(sol.fit.residuals.length, snapshot.ranging.observations.length);
  assert.ok(
    Math.hypot(
      ...sol.position_ecef_m.map((v, i) => v - expected.position_ecef_m[i]),
    ) < 1e-5,
  );
  assert.ok(Math.abs(sol.clock_bias_m - expected.clock_bias_m) < 1e-5);
  assert.equal(sol.uncertainty.axes.length, 3);
  const row = flightTimeline(report).select("lock", 0);
  assert.deepEqual(row.scene.actor, sol.position_ecef_m);
  assert.equal(
    row.scene.positions.filter((s) => s.used).length,
    locks.channel_ids.length,
  );
  const legacy = structuredClone(report);
  const previousFit = legacy.receiver_log.snapshots[0].localization.fit;
  delete previousFit.limit_status;
  delete previousFit.range_fit_limit;
  previousFit.residuals.forEach((r) => delete r.name);
  const oldView = flightTimeline(legacy).select("lock", 0);
  assert.match(oldView.reason, /未记录验收状态/);
  assert.ok(
    oldView.info.some(
      ([label]) =>
        label === previousFit.residuals[0].channel_id + " 伪距拟合残差",
    ),
  );
  // Keep each snapshot's complete tracked-channel inventory while removing
  // independent range evidence. No cross-time borrowing or repeated fleets.
  const first = locks.snapshots[0];
  const second = structuredClone(first);
  const four = structuredClone(first);
  for (const c of four.channels.slice(4)) delete c.corrected_range;
  first.channels.forEach((c, i) => {
    if (i >= 3) delete c.corrected_range;
  });
  second.tick = "NEXT";
  second.channels.forEach((c) => {
    c.corrected_range.tick = "NEXT";
  });
  second.channels[0].corrected_range.tick = "TICK";
  second.channels[1].corrected_range.ocm_sha256 = "0".repeat(64);
  second.channels[2].corrected_range.association_source = null;
  second.channels[3].corrected_range.sigma_m = null;
  for (const c of second.channels.slice(4)) c.corrected_range.model = null;
  for (const c of four.channels.slice(0, 4)) c.corrected_range.tick = 120;
  four.tick = 120;
  const bounded = structuredClone(four);
  bounded.tick = 121;
  for (const c of bounded.channels.slice(0, 4)) c.corrected_range.tick = 121;
  bounded.height_constraint = {
    tick: 121,
    datum: "WGS84_ellipsoid",
    bounds_m: [-100, 100],
    source: "declared independent diagnostic test airspace",
  };
  const wrongHeight = structuredClone(bounded);
  wrongHeight.tick = 122;
  for (const c of wrongHeight.channels.slice(0, 4))
    c.corrected_range.tick = 122;
  const repeated = structuredClone(second);
  repeated.tick = 123;
  repeated.channels = locks.channel_ids.map((id) => {
    const c = structuredClone(four.channels[0]);
    c.channel_id = id;
    c.corrected_range.tick = 123;
    return c;
  });
  // Every duplicated identity follows a fresh lock after the previous latch.
  for (const c of repeated.channels) {
    c.lock_start_tick = 123;
    c.allocation.first_tick = 123;
    c.allocation.last_tick = 123;
  }
  for (const s of [first, second]) {
    for (const c of s.channels) {
      c.lock_start_tick = 124;
      c.allocation.first_tick = 124;
      c.allocation.last_tick = 124;
    }
  }
  locks.snapshots.push(second, four, bounded, wrongHeight, repeated);
  const bad = await assessFlightFiles(module, [
    file("gaps.json", locks),
    ...orbits,
  ]);
  const [ambiguous, constrained, stale, duplicate, three, none] =
    bad.receiver_log.snapshots;
  assert.equal(stale.localization.position_ecef_m, null);
  assert.match(stale.localization.reason, /独立高度界/);
  assert.equal(duplicate.diagnostic_lock_count, 1);
  assert.equal(duplicate.localization.rank, 0);
  assert.ok(
    duplicate.ranging.excluded.every(
      (r) => r.reason === "non_independent_fleet_or_OCM_object_ranges",
    ),
  );
  assert.equal(ambiguous.localization.rank, 4);
  assert.equal(ambiguous.localization.position_ecef_m, null);
  assert.match(ambiguous.localization.reason, /多个/);
  assert.equal(constrained.localization.rank, 4);
  assert.ok(constrained.localization.position_ecef_m);
  assert.ok(
    Math.hypot(
      ...constrained.localization.position_ecef_m.map(
        (n, i) => n - expected.position_ecef_m[i],
      ),
    ) < 50,
  );
  assert.equal(constrained.ranging.observations.length, 4);
  assert.equal(three.localization.rank, 3);
  assert.equal(three.localization.position_ecef_m, null);
  assert.equal(three.localization.uncertainty.observable_modes_ecef.length, 3);
  assert.ok(three.localization.observable_condition_number > 0);
  assert.equal(none.localization.rank, 0);
  assert.equal(none.localization.position_ecef_m, null);
  assert.equal(none.localization.uncertainty.covariance_ecef_m2, null);
  assert.equal(none.ranging.excluded.length, second.channels.length);
  assert.equal(bad.localization.rank, null);
  assert.ok(!flightTimeline(bad).select("lock", 5).scene.actor);
});

test("decoded multi-fleet ECEF bytes drive a single H3-initialized solve; H3 cannot resolve the ambiguous four-range branch", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { file, diagnosticCode5RangeInput } = await import(
    "./flight-inputs.mjs"
  );
  const { locks, expected } = await diagnosticCode5RangeInput();
  const run = async () =>
    (await assessFlightFiles(module, [file("code5-diagnostic.json", locks)]))
      .receiver_log.snapshots[0];
  const snap = await run();
  assert.equal(snap.ranging.observations.length, 5);
  assert.ok(
    snap.ranging.observations.every(
      (r) =>
        r.geometry_source === "decoded_code5" &&
        !Object.hasOwn(r, "ocm_sha256"),
    ),
  );
  assert.deepEqual(
    snap.localization.search_reference.center_ecef_m,
    snap.channels[0].code5_state.ground_vector_ecef_m,
  );
  assert.ok(
    Math.hypot(
      ...snap.localization.position_ecef_m.map(
        (v, i) => v - expected.position_ecef_m[i],
      ),
    ) < 1e-5,
  );
  assert.equal(snap.actual_simultaneously_received_count, null);
  const first = locks.snapshots[0];
  delete first.channels.at(-1).corrected_range;
  const four = await run();
  assert.equal(four.ranging.observations.length, 4);
  assert.equal(four.localization.rank, 4);
  assert.equal(four.localization.position_ecef_m, null);
  assert.match(four.localization.reason, /多个/);
  assert.equal(
    four.localization.four_range_branches.positive_distance_count,
    2,
  );
  assert.equal(four.localization.four_range_branches.within_height_count, null);
  first.height_constraint = {
    tick: first.tick,
    bounds_m: [-1000, 1000],
    datum: "WGS84_ellipsoid",
    source: "independent diagnostic height interval",
  };
  const bounded = await run();
  assert.equal(bounded.localization.rank, 4);
  assert.ok(bounded.localization.position_ecef_m);
  const example = new File(
    [
      readFileSync(
        new URL("viewer/web/reports/four-code5-diagnostic.json", root),
      ),
    ],
    "four-code5-diagnostic.json",
  );
  const bundled = (await assessFlightFiles(module, [example])).receiver_log;
  assert.equal(bundled.diagnostic, true);
  assert.equal(bundled.snapshots[0].actual_simultaneously_received_count, null);
  assert.deepEqual(bundled.snapshots[0].channels, bounded.channels);
  assert.deepEqual(bundled.snapshots[0].localization, bounded.localization);
  // Exercise the other mathematical root of the exact same four ranges.
  // This interval belongs only to the diagnostic test, not to the flight.
  first.height_constraint.bounds_m = [1000, 100000000];
  const far = await run();
  const { solveEarthEpoch } = await import("../web/reports/navigation.mjs");
  const sameState = far.ranging.observations[0].satellite_ecef_m;
  const degenerate = solveEarthEpoch(
    far.ranging.epoch_utc,
    far.ranging.observations.map((o) => ({
      ...o,
      satellite_ecef_m: sameState,
    })),
    null,
    true,
    far.height_constraint,
  );
  assert.equal(degenerate.position_ecef_m, null);
  assert.equal(degenerate.four_range_branches.positive_distance_count, null);
  assert.equal(degenerate.four_range_branches.within_height_count, null);
  assert.ok(degenerate.four_range_branches.reason);
  const independentlySeeded = solveEarthEpoch(
    far.ranging.epoch_utc,
    far.ranging.observations.map((o) => ({
      ...o,
      h3_search_center_ecef_m: null,
    })),
    null,
    true,
    far.height_constraint,
  );
  assert.equal(independentlySeeded.status, "available");
  assert.equal(far.localization.status, "available");
  assert.equal(far.localization.four_range_branches.within_height_count, 1);
  assert.deepEqual(
    far.localization.search_reference,
    bounded.localization.search_reference,
  );
  assert.deepEqual(
    far.localization.position_ecef_m,
    independentlySeeded.position_ecef_m,
  );
  assert.notDeepEqual(
    far.localization.position_ecef_m,
    bounded.localization.position_ecef_m,
  );
  first.height_constraint.bounds_m = [-1000, 100000000];
  const both = (await run()).localization;
  assert.equal(both.position_ecef_m, null);
  assert.equal(both.four_range_branches.within_height_count, 2);
  first.height_constraint.bounds_m = [1000, 2000];
  const neither = (await run()).localization;
  assert.equal(neither.position_ecef_m, null);
  assert.equal(neither.four_range_branches.within_height_count, 0);
  first.height_constraint.bounds_m = [-1000, 1000];
  delete first.channels[0].corrected_range.timing_reference_source;
  const missing = await run();
  assert.equal(missing.localization.rank, 3);
  assert.equal(missing.localization.position_ecef_m, null);
});

test("a surveyed relative antenna height selects a Code 5 branch only for matching ranges, datum and tick", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const { diagnosticCode5RangeInput, file } = await import(
    "./flight-inputs.mjs"
  );
  const { locks } = await diagnosticCode5RangeInput();
  const row = locks.snapshots[0];
  delete row.channels.at(-1).corrected_range;
  const evaluate = async () =>
    flightTimeline(
      await assessFlightFiles(module, [file("height-test.json", locks)]),
    ).select("lock", 0);
  const initial = await evaluate();
  assert.equal(initial.details.localization.position_ecef_m, null);
  assert.equal(
    initial.details.localization.four_range_branches.positive_distance_count,
    2,
  );
  const id = "diagnostic RF phase centre";
  locks.antenna_phase_centre_id = id;
  for (const c of row.channels)
    if (c.corrected_range) c.corrected_range.phase_centre_id = id;
  locks.height_references = [
    {
      id: "diagnostic base",
      datum: "WGS84_ellipsoid",
      bounds_m: [9, 11],
      source: "test reference height bounds",
    },
  ];
  row.height_constraint = {
    tick: row.tick,
    datum: "WGS84_ellipsoid",
    source: "test calibrated antenna height difference",
    relative_height: {
      reference_id: "diagnostic base",
      phase_centre_id: id,
      bounds_m: [5, 7],
    },
  };
  const relative = await evaluate();
  assert.equal(
    relative.details.localization.four_range_branches.within_height_count,
    1,
  );
  assert.equal(relative.details.localization.rank, 4);
  assert.deepEqual(relative.scene.heightConstraint.bounds_m, [14, 18]);
  assert.deepEqual(relative.scene.heightConstraint.reference_bounds_m, [9, 11]);
  assert.ok(
    relative.info.some(
      ([label, s]) => label === "参考点高程" && s === "9 至 11 m",
    ),
  );
  const measured = row.height_constraint;
  row.height_constraint = {
    tick: row.tick,
    datum: "WGS84_ellipsoid",
    source: "test absolute bounds",
    bounds_m: [14, 18],
  };
  const absolute = await evaluate();
  assert.deepEqual(
    absolute.details.localization.position_ecef_m,
    relative.details.localization.position_ecef_m,
  );
  assert.deepEqual(
    absolute.details.localization.uncertainty,
    relative.details.localization.uncertainty,
  );
  row.height_constraint = measured;
  locks.height_references[0].datum = "EGM2008_orthometric";
  const mismatch = await evaluate();
  assert.equal(mismatch.scene.actor, null);
  assert.equal(
    mismatch.details.localization.four_range_branches.within_height_count,
    null,
  );
  assert.ok(
    mismatch.details.localization.missing_inputs.includes(
      "height_reference_datum_mismatch",
    ),
  );
  locks.height_references[0].datum = measured.datum;
  for (const c of row.channels)
    if (c.corrected_range) delete c.corrected_range.phase_centre_id;
  const unmatched = await evaluate();
  assert.equal(unmatched.details.localization.rank, 4);
  assert.equal(unmatched.scene.actor, null);
  assert.ok(
    unmatched.details.localization.missing_inputs.includes(
      "height_requires_ranges_at_same_phase_centre",
    ),
  );
});

test("a receiver-sourced same-latch limit detects inconsistent Code 5 ranges without manufacturing a fix", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline } = await import("../web/reports/flight-evidence.mjs");
  const { solveEarthEpoch } = await import("../web/reports/navigation.mjs");
  const { file, diagnosticCode5RangeInput } = await import(
    "./flight-inputs.mjs"
  );
  const { locks } = await diagnosticCode5RangeInput();
  const first = locks.snapshots[0];
  async function replay() {
    const report = await assessFlightFiles(module, [
      file("diagnostic.json", locks),
    ]);
    const snapshot = report.receiver_log.snapshots[0];
    return {
      ...snapshot.localization,
      actor: flightTimeline(report).select("lock", 0).scene.actor,
      observations: snapshot.ranging.observations,
    };
  }
  const nominal = await replay();
  assert.equal(nominal.fit.limit_status, "not_supplied");
  assert.equal(nominal.fit.range_fit_limit, null);
  assert.ok(
    nominal.fit.weighted_sum_squares > 0 &&
      nominal.fit.weighted_sum_squares < 1,
  );
  const limit = {
    tick: first.tick,
    degrees_of_freedom: 1,
    max_weighted_sum_squares: nominal.fit.weighted_sum_squares,
    source: "test-only inclusive boundary control",
    provenance: "derived",
  };
  first.range_fit_limit = limit;
  const accepted = await replay();
  assert.equal(accepted.fit.limit_status, "passed");
  assert.equal(accepted.fit.range_fit_limit.tick, "9007199254740995");
  assert.deepEqual(accepted.position_ecef_m, nominal.position_ecef_m);
  // A documented common delay belongs to the receiver clock term.
  first.channels.forEach((c) => {
    c.corrected_range.value_m += 100;
  });
  first.range_fit_limit = { ...limit, max_weighted_sum_squares: 4 };
  const common = await replay();
  assert.ok(
    Math.abs(
      common.fit.weighted_sum_squares - nominal.fit.weighted_sum_squares,
    ) < 1e-7,
  );
  assert.ok(Math.abs(common.clock_bias_m - nominal.clock_bias_m - 100) < 1e-5);
  assert.ok(
    Math.hypot(
      ...common.position_ecef_m.map((v, i) => v - nominal.position_ecef_m[i]),
    ) < 1e-5,
  );
  first.channels.forEach((c) => {
    c.corrected_range.value_m -= 100;
  });
  first.channels[0].corrected_range.value_m += 100;
  const rejected = await replay();
  assert.equal(rejected.fit.limit_status, "exceeded");
  assert.equal(rejected.status, "unavailable");
  assert.equal(rejected.rank, 4);
  assert.equal(rejected.fit.degrees_of_freedom, 1);
  assert.equal(rejected.fit.residuals.length, 5);
  assert.ok(rejected.fit.weighted_sum_squares > 1000);
  assert.equal(rejected.position_ecef_m, null);
  assert.equal(rejected.clock_bias_m, null);
  assert.ok(!rejected.actor);
  assert.equal(rejected.identifiable_2d, false);
  assert.deepEqual(rejected.uncertainty.axes, []);
  assert.equal(rejected.uncertainty.covariance_ecef_m2, null);
  first.channels[0].corrected_range.value_m -= 100;
  for (const invalid of [
    { tick: "NEXT" },
    { source: " " },
    { provenance: null },
    { max_weighted_sum_squares: -1 },
    { degrees_of_freedom: 2 },
  ]) {
    first.range_fit_limit = { ...limit, ...invalid };
    const bad = await replay();
    assert.equal(bad.fit.limit_status, "invalid");
    assert.equal(bad.position_ecef_m, null);
  }
  const same = structuredClone(nominal.observations);
  same[1].fleet_number = same[0].fleet_number;
  const duplicated = solveEarthEpoch(first.utc, same, null);
  assert.equal(duplicated.fit, null);
  assert.equal(duplicated.position_ecef_m, null);
  assert.deepEqual(duplicated.missing_inputs, [
    "distinct_decoded_fleet_identities",
  ]);
  delete first.channels.at(-1).corrected_range;
  first.height_constraint = {
    tick: first.tick,
    datum: "WGS84_ellipsoid",
    bounds_m: [-1000, 1000],
    source: "independent diagnostic interval",
  };
  first.range_fit_limit = limit;
  const four = await replay();
  assert.equal(four.fit.degrees_of_freedom, 0);
  assert.equal(four.fit.limit_status, "not_testable");
  assert.equal(four.position_ecef_m, null);
  delete first.range_fit_limit;
  const fourWithoutLimit = await replay();
  assert.ok(fourWithoutLimit.position_ecef_m);
  assert.equal(fourWithoutLimit.fit.limit_status, "not_testable");
  delete first.height_constraint;
  const ambiguous = await replay();
  assert.equal(ambiguous.fit, null);
  assert.equal(ambiguous.position_ecef_m, null);
});

test("a verified H3 packet can initialize four other ranged fleets only at the same state time and latch", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { solveEarthEpoch } = await import("../web/reports/navigation.mjs");
  const { file, diagnosticCode5RangeInput } = await import(
    "./flight-inputs.mjs"
  );
  const { locks } = await diagnosticCode5RangeInput();
  const first = locks.snapshots[0];
  delete first.channels[0].corrected_range;
  const run = async () =>
    (await assessFlightFiles(module, [file("h3-source.json", locks)]))
      .receiver_log.snapshots[0];
  const snap = await run();
  const rows = snap.ranging.observations;
  const p = snap.h3_search_packets.find((p) => p.fleet_number === 0);
  assert.equal(snap.h3_search_packets.length, 5);
  assert.deepEqual(
    rows.map((o) => o.fleet_number),
    [1, 2, 3, 4],
  );
  assert.equal(
    snap.localization.search_reference.allocation_sha256,
    p.allocation_sha256,
  );
  assert.equal(snap.localization.search_reference.supplied_pseudorange, false);
  assert.equal(snap.localization.rank, 4);
  assert.equal(
    snap.localization.four_range_branches.positive_distance_count,
    2,
  );
  assert.equal(snap.localization.position_ecef_m, null);
  const mixedPropagation = solveEarthEpoch(
    snap.utc,
    rows.map((o, i) =>
      i === 0 ? { ...o, propagation_model: "wgs84_rotating_earth" } : o,
    ),
    null,
    true,
    null,
    snap.h3_search_packets,
  );
  assert.deepEqual(mixedPropagation.used, []);
  assert.ok(!mixedPropagation.search_reference);
  first.height_constraint = {
    tick: first.tick,
    bounds_m: [-1000, 1000],
    datum: "WGS84_ellipsoid",
    source: "independent diagnostic height interval",
  };
  const bounded = await run();
  assert.equal(bounded.localization.status, "available");
  const solve = (packets) =>
    solveEarthEpoch(
      snap.utc,
      rows,
      null,
      true,
      bounded.height_constraint,
      packets,
    );
  const original = solve([]);
  // Receive logs and decoder output may print the same UTC with different precision.
  const alternativeUtc = snap.utc.replace(/\.0+Z$/, "Z");
  assert.notEqual(alternativeUtc, snap.utc);
  const normalized = solveEarthEpoch(
    alternativeUtc,
    rows,
    null,
    true,
    bounded.height_constraint,
    [{ ...p, epoch_utc: snap.utc }],
  );
  assert.deepEqual(normalized.position_ecef_m, original.position_ecef_m);
  assert.equal(normalized.search_reference.fleet_number, 0);
  assert.equal(normalized.search_reference.supplied_pseudorange, false);
  const laterUtc = alternativeUtc.replace(/Z$/, ".000000001Z");
  const shifted = solveEarthEpoch(
    laterUtc,
    rows,
    null,
    true,
    bounded.height_constraint,
    [p],
  );
  assert.equal(shifted.position_ecef_m, null);
  assert.equal(shifted.search_reference, undefined);
  assert.deepEqual(bounded.localization.used, original.used);
  assert.deepEqual(
    bounded.localization.uncertainty.covariance_ecef_m2,
    original.uncertainty.covariance_ecef_m2,
  );
  assert.deepEqual(
    bounded.localization.position_ecef_m,
    original.position_ecef_m,
  );
  for (const changed of [
    { state_gps_ns: String(BigInt(p.state_gps_ns) + 1n) },
    { epoch_utc: laterUtc },
    { epoch_utc: "" },
    { clock_id: "another clock" },
    { latch_tick: String(BigInt(p.latch_tick) + 1n) },
    { allocation_sha256: null },
    { center_ecef_m: [null, null, null] },
  ]) {
    const source = solve([{ ...p, ...changed }]).search_reference;
    assert.equal(source.fleet_number, 1);
    assert.equal(source.supplied_pseudorange, true);
  }
  delete first.channels[0].rf_measurement_source;
  const uncalibrated = await run();
  assert.deepEqual(
    uncalibrated.h3_search_packets.map((p) => p.fleet_number),
    [1, 2, 3, 4],
  );
  assert.equal(uncalibrated.localization.search_reference.fleet_number, 1);
});

test("four-range uncertainty projects at the solved antenna and each range response matches two-sided re-solves", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { solveEarthEpoch, tangentFrame, heightAtLatch } = await import(
    "../web/reports/navigation.mjs"
  );
  const { dot } = await import("../web/reports/flight-model.mjs");
  const contents = readFileSync(
    new URL("viewer/web/reports/four-code5-diagnostic.json", root),
  );
  const report = await assessFlightFiles(module, [
    new File([contents], "receiver.json"),
  ]);
  const s = report.receiver_log.snapshots[0];
  const { observations: obs, epoch_utc: utc } = s.ranging;
  const sol = s.localization,
    covariance = sol.uncertainty.covariance_ecef_m2;
  const p = sol.uncertainty.local_projection;
  const frame = tangentFrame(sol.position_ecef_m),
    [east, north, up] = frame.axes;
  const close = (actual, expected, tol = 1e-9) =>
    assert.ok(Math.abs(actual - expected) < tol, actual + " vs " + expected);
  const cov = (a, b) =>
    dot(
      a,
      covariance.map((r) => dot(r, b)),
    );
  const ee = cov(east, east),
    nn = cov(north, north),
    en = cov(east, north);
  const spread = Math.hypot(ee - nn, 2 * en);
  close(p.horizontal_semiaxes_m[0], Math.sqrt((ee + nn + spread) / 2));
  close(p.horizontal_semiaxes_m[1], Math.sqrt((ee + nn - spread) / 2));
  close(p.ellipsoidal_height_sigma_m, Math.sqrt(cov(up, up)));
  assert.equal(p.provenance, "derived");
  const [major, minor, vertical] = p.basis_vectors_ecef_m;
  close(dot(major, up), 0);
  close(dot(minor, up), 0);
  close(dot(major, minor), 0);
  close(dot(vertical, up), p.ellipsoidal_height_sigma_m);
  for (const a of [east, north])
    for (const b of [east, north])
      close(
        dot(a, major) * dot(b, major) + dot(a, minor) * dot(b, minor),
        cov(a, b),
      );
  // A rotated display frame must leave both the solved point and its projection alone.
  const displayFrame = tangentFrame([6378137, 0, 0]);
  const solve = (rows, height = heightAtLatch(s)) =>
    solveEarthEpoch(utc, rows, displayFrame, true, height, s.h3_search_packets);
  assert.deepEqual(solve(obs).uncertainty.local_projection, p);
  assert.deepEqual(
    p.range_responses.map((r) => r.name),
    obs.map((r) => r.name),
  );
  for (const [i, response] of p.range_responses.entries()) {
    const shifted = (d) =>
      solve(
        obs.map((r, j) =>
          i === j
            ? { ...r, pseudorange_m: r.pseudorange_m + d * r.sigma_m }
            : r,
        ),
      ).position_ecef_m;
    const hi = shifted(0.1),
      lo = shifted(-0.1);
    const [e, n, u] = frame.vectorToENU(hi.map((v, j) => (v - lo[j]) / 0.2));
    response.displacement_ecef_m.forEach((d, j) =>
      close(d, (hi[j] - lo[j]) / 0.2, 1e-6),
    );
    close(Math.hypot(e, n), response.horizontal_m, 1e-6);
    close(u, response.ellipsoidal_height_m, 1e-6);
  }
  for (const unavailable of [
    solve(obs, null),
    solve(obs.slice(1)),
    solve(obs.map((o) => ({ ...o, sigma_m: null }))),
  ]) {
    assert.equal(unavailable.position_ecef_m, null);
    assert.equal(unavailable.uncertainty.local_projection, null);
    assert.ok(unavailable.uncertainty.local_projection_reason);
  }
});

test("four-range H3 and navigation errors have the same independent simulated phase-centre reference", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { compareFourCode5Example } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { diagnosticCode5RangeInput } = await import("./flight-inputs.mjs");
  const { simulatedPhaseCentre } = await diagnosticCode5RangeInput();
  const base = new URL("viewer/web/reports/", root);
  const file = new File(
    [readFileSync(new URL("four-code5-diagnostic.json", base))],
    "renamed.json",
  );
  const archive = readFileSync(new URL("navigation-case.json", base));
  const report = await assessFlightFiles(module, [file]);
  const score = await compareFourCode5Example(report, archive);
  const error = (p) =>
    Math.hypot(...p.map((v, i) => v - simulatedPhaseCentre[i]));
  assert.equal(score.provenance, "derived");
  assert.deepEqual(score.simulated_phase_centre_ecef_m, simulatedPhaseCentre);
  assert.equal(
    score.h3_center_separation_m,
    error(report.localization.search_reference.center_ecef_m),
  );
  assert.equal(
    score.navigation_error_m,
    error(report.localization.position_ecef_m),
  );
  assert.equal(score.h3_center_separation_m.toFixed(2), "20.01");
  assert.equal(score.h3_horizontal_m.toFixed(2), "8.40");
  assert.equal(score.h3_up_m.toFixed(2), "-18.16");
  assert.equal(score.navigation_error_m.toFixed(2), "6.35");
  // Recheck with the covariance matrix itself, independently of the SVD axes.
  const { factorSPD } = await import("../web/reports/matrix.mjs");
  const delta = simulatedPhaseCentre.map(
    (v, i) => v - report.localization.position_ecef_m[i],
  );
  const weighted = factorSPD(
    report.localization.uncertainty.covariance_ecef_m2,
  )(delta);
  const normalized = Math.sqrt(
    delta.reduce((s, v, i) => s + v * weighted[i], 0),
  );
  assert.ok(
    Math.abs(score.navigation_ellipsoid.normalized_distance - normalized) <
      1e-12,
  );
  assert.equal(
    score.navigation_ellipsoid.radial_boundary_m.toFixed(3),
    "5.473",
  );
  assert.equal(score.navigation_ellipsoid.inside_or_on, false);
  assert.equal(score.navigation_horizontal_m.toFixed(2), "5.54");
  assert.equal(score.navigation_up_m.toFixed(2), "-3.09");
  const invalid = [
    await compareFourCode5Example(report, Buffer.from("{}")),
    await compareFourCode5Example(report, null),
    await compareFourCode5Example({ ...report, input_files: [] }, archive),
  ];
  report.receiver_log.snapshots[0].localization.position_ecef_m = null;
  invalid.push(await compareFourCode5Example(report, archive));
  for (const result of invalid) {
    assert.equal(result.provenance, "unavailable");
    assert.equal(result.h3_center_separation_m, null);
    assert.equal(result.h3_horizontal_m, null);
    assert.equal(result.h3_up_m, null);
    assert.equal(result.navigation_error_m, null);
    assert.equal(result.navigation_horizontal_m, null);
    assert.equal(result.navigation_up_m, null);
    assert.equal(result.simulated_phase_centre_ecef_m, null);
    assert.equal(result.navigation_ellipsoid, null);
  }
});

test("a four-Code-5 fix compares only at the same aircraft clock, phase centre and documented terrestrial frame", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { flightTimeline, scenePose } = await import(
    "../web/reports/flight-evidence.mjs"
  );
  const { file, testInputs, diagnosticCode5RangeInput } = await import(
    "./flight-inputs.mjs"
  );
  const { locks, simulatedPhaseCentre } = await diagnosticCode5RangeInput();
  const { telemetry } = testInputs();
  const first = locks.snapshots[0],
    pose = telemetry.samples[0];
  delete first.channels.at(-1).corrected_range;
  first.height_constraint = {
    tick: first.tick,
    datum: "WGS84_ellipsoid",
    bounds_m: [-1000, 1000],
    source: "independent diagnostic height interval",
  };
  locks.code5_itrf2000_source =
    "diagnostic transmitter encodes the original EARTH/ITRF2000 OCM vectors";
  locks.antenna_phase_centre_id = telemetry.antenna_phase_centre_id =
    "diagnostic mounted port";
  telemetry.source =
    "test-only mounted antenna trajectory used when generating the IQ";
  pose.utc = first.utc;
  pose.antenna_position_ecef_m = simulatedPhaseCentre;
  const read = async () =>
    flightTimeline(
      await assessFlightFiles(module, [
        file("lock.json", locks),
        file("pose.json", telemetry),
      ]),
    );
  const both = await read();
  const row = both.select("lock", 0);
  const c = row.details.phase_centre_comparison;
  assert.equal(c.status, "available");
  assert.equal(c.provenance, "derived");
  assert.equal(c.diagnostic, true);
  assert.equal(c.frame_source, locks.code5_itrf2000_source);
  assert.equal(c.separation_m.toFixed(2), "6.35");
  assert.equal(c.navigation_ellipsoid.normalized_distance.toFixed(3), "1.160");
  assert.equal(c.navigation_ellipsoid.inside_or_on, false);
  const seed = row.details.localization.search_reference.center_ecef_m;
  assert.equal(c.h3_center_separation_m.toFixed(2), "20.01");
  assert.equal(c.h3_horizontal_m.toFixed(2), "8.40");
  assert.equal(c.h3_up_m.toFixed(2), "-18.16");
  assert.equal(
    c.h3_center_separation_m,
    Math.hypot(...seed.map((v, i) => v - simulatedPhaseCentre[i])),
  );
  assert.equal(c.h3_comparison_reason, null);
  assert.deepEqual(
    c.delta_ecef_m,
    row.details.localization.position_ecef_m.map(
      (x, i) => x - simulatedPhaseCentre[i],
    ),
  );
  assert.ok(
    Math.abs(Math.hypot(c.horizontal_m, c.up_m) - c.separation_m) < 1e-9,
  );
  // Independently construct the WGS84 surface normal from an ECEF-to-geodetic
  // inverse at this diagnostic site and project the signed difference on it.
  const [x, y, z] = simulatedPhaseCentre;
  const a = 6378137,
    b = a * (1 - 1 / 298.257223563),
    p = Math.hypot(x, y);
  const theta = Math.atan2(z * a, p * b);
  const latitude = Math.atan2(
    z + ((a * a - b * b) / b) * Math.sin(theta) ** 3,
    p - ((a * a - b * b) / a) * Math.cos(theta) ** 3,
  );
  const up =
    ((x * c.delta_ecef_m[0] + y * c.delta_ecef_m[1]) / p) * Math.cos(latitude) +
    c.delta_ecef_m[2] * Math.sin(latitude);
  assert.ok(Math.abs(c.up_m - up) < 1e-8);
  const identity = Object.assign((v) => v.slice(), {
    vectorToENU: (v) => v.slice(),
  });
  for (const kind of ["lock", "pose"]) {
    const scene = both.select(kind, 0).scene;
    const world = scenePose(scene, identity);
    assert.deepEqual(
      world.searchOffset,
      seed.map((x, i) => x - scene.actor[i]),
    );
    assert.equal(world.referenceShortLabel, "飞行记录");
    assert.equal(world.searchSeparationMetres, c.h3_center_separation_m);
    assert.equal(world.referenceCovariance.length, 3);
    assert.deepEqual(
      world.referenceOffset,
      c.delta_ecef_m.map((v) => (kind === "pose" ? v : -v)),
    );
  }
  const pairedScene = both.select("lock", 0).scene;
  const unpaired = {
    ...pairedScene,
    pose: pairedScene.referencePose,
    referencePose: null,
  };
  const unpairedWorld = scenePose(unpaired, identity);
  assert.equal(unpairedWorld.referenceCovariance, null);
  assert.equal(unpairedWorld.primaryNavigation, true);
  assert.equal(
    scenePose({ ...unpaired, referenceActor: null }, identity)
      .primaryNavigation,
    true,
  );
  assert.equal(
    scenePose(
      {
        ...pairedScene,
        referencePose: {
          ...pairedScene.referencePose,
          position_ellipsoid_basis_ecef_m: [[]],
        },
      },
      identity,
    ).referenceCovariance,
    null,
  );
  // Keep the real decoded seed as a test reference to exercise the opposite
  // ordering of distances without changing any of the four pseudoranges.
  pose.antenna_position_ecef_m = seed;
  const atSeed = (await read()).select("lock", 0);
  assert.equal(
    atSeed.details.phase_centre_comparison.h3_center_separation_m,
    0,
  );
  assert.ok(atSeed.details.phase_centre_comparison.separation_m > 0);
  assert.deepEqual(
    atSeed.scene.solution.position_ecef_m,
    row.scene.solution.position_ecef_m,
  );
  pose.antenna_position_ecef_m = simulatedPhaseCentre;
  const noSeedReport = await assessFlightFiles(module, [
    file("lock.json", locks),
    file("pose.json", telemetry),
  ]);
  delete noSeedReport.receiver_log.snapshots[0].localization.search_reference;
  const noSeed = flightTimeline(noSeedReport).select("lock", 0);
  assert.equal(
    noSeed.details.phase_centre_comparison.h3_center_separation_m,
    null,
  );
  assert.ok(noSeed.details.phase_centre_comparison.h3_comparison_reason);
  assert.equal(noSeed.details.phase_centre_comparison.h3_horizontal_m, null);
  assert.equal(noSeed.details.phase_centre_comparison.h3_up_m, null);
  assert.equal(
    noSeed.details.phase_centre_comparison.separation_m,
    c.separation_m,
  );
  assert.equal(noSeed.scene.searchCenter, undefined);
  async function unavailable(key) {
    const row = (await read()).select("lock", 0);
    const score = row.details.phase_centre_comparison;
    assert.deepEqual(score.missing_inputs, [key]);
    assert.equal(score.navigation_ellipsoid, null);
    for (const field of [
      "separation_m",
      "horizontal_m",
      "up_m",
      "delta_ecef_m",
      "h3_center_separation_m",
      "h3_horizontal_m",
      "h3_up_m",
    ])
      assert.equal(score[field], null);
    assert.equal(row.scene.referenceActor, undefined);
  }
  locks.code5_itrf2000_source = " ";
  await unavailable("code5_itrf2000_source");
  telemetry.antenna_phase_centre_id = "different mounted port";
  await unavailable("matching_antenna_phase_centre_id");
  telemetry.clock_id = "other clock";
  await unavailable("matched_receiver_clock_tick_and_epoch");
  telemetry.clock_id = locks.clock_id;
  telemetry.antenna_phase_centre_id = locks.antenna_phase_centre_id;
  delete pose.antenna_position_ecef_m;
  await unavailable("antenna_position_ecef_m");
  delete first.height_constraint;
  await unavailable("unique_full_rank_fix");
});

test("four Code 5 ranges screen each branch in the recorded EGM2008 datum at the exact latch", async () => {
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const { solveEarthEpoch, solveLoggedEarthEpoch } = await import(
    "../web/reports/navigation.mjs"
  );
  const { geoidGrid } = await import("../web/reports/geoid.mjs");
  const { open } = await import("node:fs/promises");
  const reports = new URL("viewer/web/reports/", root);
  const fixture = new File(
    [readFileSync(new URL("four-code5-diagnostic.json", reports))],
    "locks.json",
  );
  const snap = (await assessFlightFiles(module, [fixture])).receiver_log
    .snapshots[0];
  const { epoch_utc, observations } = snap.ranging;
  const height = {
    ...snap.height_constraint,
    datum: "EGM2008_orthometric",
    source: "diagnostic branch test intervals",
  };
  assert.equal(height.tick, "9007199254740995");
  const index = JSON.parse(
    readFileSync(new URL("egm2008/index.json", reports)),
  );
  const tif = await open(new URL("egm2008/us_nga_egm08_25.tif", reports));
  try {
    const grid = geoidGrid(index, async (offset, length) => {
      const bytes = Buffer.alloc(length);
      assert.equal(
        (await tif.read(bytes, 0, length, offset)).bytesRead,
        length,
      );
      return bytes;
    });
    const solve = (bounds_m, changes = {}, getGrid = () => grid) =>
      solveLoggedEarthEpoch(
        epoch_utc,
        observations,
        true,
        { ...height, bounds_m, ...changes },
        getGrid,
      );
    const near = await solve([40, 44]);
    assert.deepEqual(near.position_ecef_m, snap.localization.position_ecef_m);
    assert.deepEqual(near.uncertainty, snap.localization.uncertainty);
    const far = await solve([1190787, 1190788]);
    const farEllipsoid = solveEarthEpoch(epoch_utc, observations, null, true, {
      ...snap.height_constraint,
      bounds_m: [1190762, 1190763],
    });
    assert.ok(far.position_ecef_m);
    assert.deepEqual(far.position_ecef_m, farEllipsoid.position_ecef_m);
    assert.deepEqual(near.search_reference, far.search_reference);
    assert.notDeepEqual(near.position_ecef_m, far.position_ecef_m);
    // Applying the near root's geoid offset at the remote root would fail
    // the far interval. Both disjoint locations use original grid nodes.
    for (const solution of [near, far])
      assert.equal(solution.four_range_branches.within_height_count, 1);
    const both = await solve([0, 1200000]);
    const neither = await solve([40, 44], { datum: "WGS84_ellipsoid" });
    const partial = await solve([40, 44], {}, () => ({
      prefetch: (lat, lon) => grid.prefetch(lat, lon),
      query: (lat, lon) =>
        lat < 30
          ? { value: null, reason: "diagnostic missing tile" }
          : grid.query(lat, lon),
    }));
    const noGrid = await solve([40, 44], {}, () => {
      throw Error("diagnostic grid digest failure");
    });
    const synchronous = solveEarthEpoch(epoch_utc, observations, null, true, {
      ...height,
      bounds_m: [40, 44],
    });
    for (const [solution, count] of [
      [both, 2],
      [neither, 0],
      [partial, null],
      [noGrid, null],
      [synchronous, null],
    ]) {
      assert.equal(solution.rank, 4);
      assert.equal(solution.position_ecef_m, null);
      assert.equal(solution.uncertainty.covariance_ecef_m2, null);
      assert.equal(solution.four_range_branches.positive_distance_count, 2);
      assert.equal(solution.four_range_branches.within_height_count, count);
    }
    assert.match(partial.reason, /missing tile/);
    assert.match(noGrid.reason, /digest/);
    assert.ok(
      partial.missing_inputs.includes("egm2008_undulation_at_candidate"),
    );
    let opened = 0;
    for (const invalid of [
      { tick: "9007199254740996" },
      { source: "" },
      { datum: "AGL" },
    ]) {
      const bad = await solve([40, 44], invalid, () => {
        opened++;
        return grid;
      });
      assert.equal(bad.position_ecef_m, null);
      assert.equal(bad.four_range_branches.within_height_count, null);
    }
    assert.equal(opened, 0);
  } finally {
    await tif.close();
  }
});

test("the complete nominal Code 5 window has an explicit diagnostic centre", async () => {
  const { checkCode5Center, code5PortSettings } = await import(
    "../web/reports/code5-port.mjs"
  );
  for (const center of [undefined, null, NaN, 10.825e9 - 1, 12.575e9 + 1])
    assert.throws(() => checkCode5Center(center), /250 MHz/);
  for (const center of [
    10.825e9,
    12.575e9,
    code5PortSettings.antenna.frequencyHz,
  ])
    assert.doesNotThrow(() => checkCode5Center(center));
  assert.equal(code5PortSettings.antenna.frequencyHz, (10.7e9 + 12.7e9) / 2);
});

test("simulated port concurrency matches individual ADC sample membership, including silence and touching endpoints", async () => {
  const { portOverlap } = await import("../web/reports/code5-port.mjs");
  const runs = new Map([
    [
      "a",
      [
        [0, 4],
        [5, 8],
      ],
    ],
    [
      "b",
      [
        [0, 2],
        [5, 7],
      ],
    ],
    ["c", [[1, 6]]],
    [
      "d",
      [
        [2, 5],
        [6, 8],
      ],
    ],
    ["e", [[5, 7]]],
    ["silent", []],
  ]);
  const at = Array.from({ length: 9 }, (_, t) =>
    [...runs]
      .filter(([, v]) => v.some(([a, b]) => a <= t && t < b))
      .map(([name]) => name),
  );
  const result = portOverlap(at.length, runs);
  assert.equal(result.peak_sources, Math.max(...at.map((x) => x.length)));
  assert.equal(
    result.samples_with_four_or_more,
    at.filter((x) => x.length >= 4).length,
  );
  assert.deepEqual(result.first_peak, {
    start_sample: 5,
    end_sample_exclusive: 6,
    sources: ["a", "b", "c", "e"],
  });
  assert.deepEqual(portOverlap(9, new Map()), {
    sample_count: 9,
    peak_sources: 0,
    samples_with_four_or_more: 0,
    first_peak: null,
  });
  assert.throws(() => portOverlap(9, null));
  assert.throws(() =>
    portOverlap(
      9,
      new Map([
        [
          "x",
          [
            [0, 2],
            [1, 4],
          ],
        ],
      ]),
    ),
  );
});

test("single airborne voltage stream yields independent Code 5 states and H3-initialized ranges without log ranges or lane labels", async () => {
  const { generateCode5Port, code5PortSettings, compareCode5Simulation } =
    await import("../web/reports/code5-port.mjs");
  const archive = JSON.parse(
    readFileSync(new URL("viewer/web/reports/navigation-case.json", root)),
  );
  const log = JSON.parse(
    readFileSync(
      new URL("viewer/web/reports/four-code5-diagnostic.json", root),
    ),
  );
  const snap = log.snapshots[0];
  const { normal } = await import("../web/reports/navigation.mjs");
  delete snap.height_constraint;
  for (const ch of snap.channels) {
    delete ch.corrected_range;
    delete ch.rf_bounds_hz;
  }
  const pair = await generateCode5Port(module, log, archive);
  const bytes = new Uint8Array(await pair.iq.arrayBuffer()),
    m = JSON.parse(await pair.meta.text());
  assert.equal(m.global["core:extensions"][0].version, "12.0.0");
  assert.equal(
    m.global["leopnt:code5_bursts"].model,
    "common_pss_epoch_moving_phase_center",
  );
  assert.equal(m.global["leopnt:code5_bursts"].snapshot_ticks_equivalent, true);
  assert.equal(
    m.global["leopnt:code5_bursts"].port_model,
    "te10_at_pss_arrival",
  );
  assert.doesNotMatch(
    JSON.stringify(m),
    /relative_voltage|portResponses|localDirection/,
  );
  assert.equal(
    m.global["leopnt:code5_bursts"].envelope_model,
    "constant_receive_time_range_rate",
  );
  assert.doesNotMatch(
    JSON.stringify(m),
    /"range_rate_m_s"|"offset_ppm"|"source_time_scale"/,
  );
  assert.equal(m.global["core:num_channels"], 1);
  assert.doesNotMatch(
    JSON.stringify(m),
    /fleet|satellite_ecef|pseudorange|position_ecef|corrected_range|lanes|STARLINK-|height_constraint/,
  );
  const receive = (metadata, raw) =>
    decode(Buffer.from(JSON.stringify(metadata)), raw, {
      metadataFilename: pair.meta.name,
      filename: pair.iq.name,
    });
  const run = await receive(m, bytes);
  assert.deepEqual(run.end.decoded_fleet_numbers, [0, 1, 2, 3, 4]);
  assert.equal(run.end.actual_simultaneously_received_count, null);
  const rows = run.end.ranging.observations;
  assert.equal(rows.length, 5);
  const rxRecords = run.windows.flatMap((w) => w.verified_code5_records);
  for (const r of rxRecords) {
    const shape = pair.portResponses.get(r.allocation_sha256);
    assert.equal(shape.relative_voltage.length, 1024);
    assert.ok(
      shape.lower_rf_hz < shape.center_rf_hz &&
        shape.center_rf_hz < shape.upper_rf_hz,
    );
    assert.ok(shape.relative_voltage[0] > shape.relative_voltage.at(-1));
  }
  assert.deepEqual(run.end.diagnostic_rf_window_hz, [11.575e9, 11.825e9]);
  for (const r of rxRecords) checkPacketSpectrum(r, run.end, bytes);
  assert.ok(
    rxRecords.every(
      (r) =>
        r.pilot_symbol_interval.provenance ===
        (r.pilot_symbol_interval.offset_ppm === null
          ? "unavailable"
          : "fitted_nuisance"),
    ),
  );
  assert.ok(
    rxRecords.some(
      (r) => r.allocation_phase_reference === "nonpilot_bpsk_axis",
    ),
  );
  assert.ok(run.end.provenance.fitted_nuisance.length > 0);
  for (const o of rows) {
    const ch = snap.channels[o.fleet_number],
      rec = rxRecords.find(
        (r) => r.allocation_sha256 === o.code5_allocation_sha256,
      );
    assert.ok(rec);
    assert.equal(rec.channel_index, 0);
    assert.deepEqual(o.satellite_ecef_m, rec.satellite_position_ecef_m);
    assert.equal(
      o.pss_receive_tick,
      rec.window_sample_start + Math.round(rec.pss_sample_offset),
    );
    assert.equal(o.pseudorange_m, o.pss_receive_tick * (299792458 / 250000000));
    assert.equal(o.propagation_model, "wgs84_rotating_earth");
    const tx = o.satellite_ecef_m,
      rx = pair.reference.phase_center_ecef_m;
    let delay = Math.hypot(...rx.map((x, i) => x - tx[i])) / 299792458;
    for (let iter = 0; iter < 4; iter++) {
      const angle = 7.292115e-5 * delay,
        x = Math.cos(angle) * rx[0] - Math.sin(angle) * rx[1],
        y = Math.sin(angle) * rx[0] + Math.cos(angle) * rx[1];
      delay = Math.hypot(x - tx[0], y - tx[1], rx[2] - tx[2]) / 299792458;
    }
    const jitter =
      code5PortSettings.sigma *
      normal(code5PortSettings.seed + "|" + ch.channel_id + "|" + snap.utc);
    assert.equal(
      o.pss_receive_tick,
      Math.round(
        250000000 * (delay + (code5PortSettings.bias + jitter) / 299792458),
      ),
    );
    const allocation = Buffer.from(
      [ch.allocation.h1_hex, ...ch.allocation.codewords_hex].join(""),
      "hex",
    );
    assert.equal(
      createHash("sha256").update(allocation).digest("hex"),
      o.code5_allocation_sha256,
    );
  }
  assert.equal(run.navigation.rank, 4);
  assert.deepEqual(run.four_satellite_check.used, [
    "fleet 0",
    "fleet 1",
    "fleet 2",
    "fleet 3",
  ]);
  assert.equal(run.four_satellite_check.rank, 4);
  const dwell = run.sequential_reception;
  assert.deepEqual(dwell.fixed_schedule.distinct_decoded_fleets, [0, 1, 2, 4]);
  const scan = dwell.fixed_schedule.first_four_fleet_scan;
  const firstFour = new Map();
  for (const w of run.fixed_acquisition.windows) {
    for (const p of w.verified_code5_records) {
      if (!firstFour.has(p.fleet_number))
        firstFour.set(p.fleet_number, {
          fleet: p.fleet_number,
          digest: p.allocation_sha256,
          tick: w.sample_start + Math.round(p.pss_sample_offset),
        });
    }
  }
  const expected = [...firstFour.values()].slice(0, 4);
  assert.equal(scan.status, "available");
  assert.deepEqual(
    scan.arrivals.map((a) => ({
      fleet: a.fleet_number,
      digest: a.allocation_sha256,
      tick: a.pss_nearest_sample.storage_index,
    })),
    expected,
  );
  assert.equal(scan.span_samples, expected[3].tick - expected[0].tick);
  assert.equal(scan.missing_samples, 0);
  assert.equal(scan.span_basis, "within_capture_segment");
  assert.equal(dwell.fixed_schedule.localization.rank, 4);
  assert.equal(dwell.fixed_schedule.localization.position_ecef_m, null);
  assert.deepEqual(
    dwell.distinct_decoded_fleets,
    run.end.decoded_fleet_numbers,
  );
  assert.ok(
    dwell.dwells.every(
      (row, i, all) =>
        row.verified &&
        row.file_start_sample <= row.file_pss_sample &&
        row.file_pss_sample < row.file_stop_sample_exclusive &&
        (i === 0 ||
          all[i - 1].file_stop_sample_exclusive <= row.file_start_sample),
    ),
  );
  assert.equal(dwell.localization.rank, 4);
  assert.ok(
    Math.hypot(
      ...dwell.localization.position_ecef_m.map(
        (v, i) => v - run.navigation.position_ecef_m[i],
      ),
    ) < 1e-6,
  );
  assert.equal(run.four_satellite_check.status, "underdetermined");
  assert.equal(run.four_satellite_check.position_ecef_m, null);
  assert.deepEqual(
    run.four_satellite_check.other_four_satellite_subsets.map((s) => s.used),
    [0, 1, 2, 3].map((omitted) =>
      [0, 1, 2, 3, 4].filter((id) => id !== omitted).map((id) => "fleet " + id),
    ),
  );
  for (const subset of run.four_satellite_check.other_four_satellite_subsets) {
    assert.equal(subset.rank, 4);
    assert.match(subset.reason, /多个/);
    assert.equal(subset.position_ecef_m, null);
    assert.equal(subset.uncertainty.covariance_ecef_m2, null);
  }
  const ambiguousUncertainty = run.four_satellite_check.uncertainty;
  assert.equal(ambiguousUncertainty.covariance_ecef_m2, null);
  assert.equal(ambiguousUncertainty.observable_modes_ecef.length, 4);
  assert.ok(
    ambiguousUncertainty.observable_modes_ecef.every(
      (m) => m.sigma_m > 0 && Number.isFinite(m.sigma_m),
    ),
  );
  assert.equal(
    run.navigation.search_reference.role,
    "numerical_initialization_only",
  );
  assert.ok(run.navigation.position_ecef_m.every(Number.isFinite));
  assert.equal(run.navigation.uncertainty.axes.length, 3);
  const check = compareCode5Simulation(run, pair.reference);
  const overlap = check.port_overlap;
  assert.equal(overlap.status, "available");
  assert.equal(overlap.samples_with_four_or_more, 0);
  assert.ok(
    overlap.peak_sources >= 2 &&
      overlap.peak_sources < run.end.decoded_fleet_numbers.length,
  );
  assert.equal(overlap.first_peak.sources.length, overlap.peak_sources);
  // Re-render each emitter on its own. At an interior peak sample the
  // individual quantized recordings independently corroborate its membership.
  const tick = Math.floor(
    (overlap.first_peak.start_sample +
      overlap.first_peak.end_sample_exclusive) /
      2,
  );
  for (const { channel_id: name } of snap.channels) {
    const only = await generateCode5Port(module, log, archive, {
      ...code5PortSettings,
      disabled: new Set(
        snap.channels.map((c) => c.channel_id).filter((s) => s !== name),
      ),
    });
    const sample = new DataView(
      await only.iq.slice(4 * tick, 4 * tick + 4).arrayBuffer(),
    );
    assert.equal(
      sample.getInt32(0, true) !== 0,
      overlap.first_peak.sources.includes(name),
      name,
    );
  }
  assert.equal(check.provenance, "derived");
  assert.equal(check.h3_center_separation_m.toFixed(2), "20.01");
  assert.equal(check.navigation_error_m.toFixed(2), "2.64");
  const { runEarthFlight, code5FlightEvidence, airborneReceptionSummary } =
    await import("../web/reports/earth-flight.mjs");
  const { mission, scenario } = await import("../web/reports/flight-model.mjs");
  const { mountedModel } = await import("../web/reports/antenna-fem.mjs");
  const model = mountedModel(code5PortSettings.antenna);
  const firstTwo = { ...archive, epochs: archive.epochs.slice(0, 2) };
  const received = code5FlightEvidence(run, snap.utc);
  const flight = (
    reference,
    observations = received.observations,
    h3Packets = received.h3Packets,
  ) =>
    runEarthFlight(
      firstTwo,
      mission(scenario),
      model,
      code5PortSettings,
      new Map([
        [
          snap.utc,
          {
            ...received,
            observations,
            h3Packets,
            simulationCheck: { phase_centre_reference: reference },
          },
        ],
      ]),
    ).result;
  const reference = check.phase_centre_reference;
  assert.deepEqual(reference.ecef_m, pair.reference.phase_center_ecef_m);
  const epochs = flight(reference),
    at = epochs[1].availableAt;
  const score = airborneReceptionSummary(epochs, at);
  assert.equal(score.h3_rms_m, check.h3_center_separation_m);
  assert.equal(score.navigation_rms_m, check.navigation_error_m);
  assert.equal(score.paired_windows, 1);
  assert.equal(score.ellipsoid_checked_windows, 1);
  assert.equal(
    score.reference_inside_ellipsoid_windows,
    Number(check.navigation_ellipsoid.inside_or_on),
  );
  assert.deepEqual(
    epochs[1].referenceDistances.navigation_ellipsoid,
    check.navigation_ellipsoid,
  );
  assert.equal(score.four_or_more_range_windows, 1);
  assert.equal(score.four_or_more_decoded_windows, 1);
  assert.equal(score.decoded_count_reason, null);
  const noRanges = (fleets) =>
    airborneReceptionSummary(
      [
        {
          ...epochs[1],
          capture: { ...epochs[1].capture, observations: [], fleets },
        },
      ],
      at,
    );
  const decodedOnly = noRanges(received.fleets);
  assert.equal(decodedOnly.four_or_more_decoded_windows, 1);
  assert.equal(decodedOnly.four_or_more_range_windows, 0);
  assert.equal(decodedOnly.unique_fix_windows, 0);
  const three = received.fleets.slice(0, 3);
  assert.equal(noRanges([...three, three[0]]).four_or_more_decoded_windows, 0);
  assert.equal(noRanges([]).four_or_more_decoded_windows, 0);
  for (const missing of [undefined, [...three, null]]) {
    const summary = noRanges(missing);
    assert.equal(summary.four_or_more_decoded_windows, null);
    assert.ok(summary.decoded_count_reason);
  }
  const before = airborneReceptionSummary(epochs, epochs[1].t);
  assert.equal(before.verified_windows, 0);
  assert.equal(before.reference_inside_ellipsoid_windows, null);
  assert.ok(before.ellipsoid_reason);
  assert.equal(before.four_or_more_range_windows, null);
  assert.equal(before.four_or_more_decoded_windows, null);
  assert.equal(before.navigation_rms_m, null);
  assert.equal(airborneReceptionSummary(epochs, null), null);
  const fourOnly = flight(reference, received.observations.slice(0, 4));
  assert.equal(fourOnly[1].solution.status, "underdetermined");
  assert.equal(
    fourOnly[1].referenceDistances.h3_m,
    check.h3_center_separation_m,
  );
  assert.equal(fourOnly[1].referenceDistances.navigation_m, null);
  assert.equal(
    fourOnly[1].referenceDistances.navigation_ellipsoid.inside_or_on,
    null,
  );
  assert.equal(airborneReceptionSummary(fourOnly, at).h3_rms_m, null);
  const noRangeCenters = received.observations.map((o) => ({
    ...o,
    h3_search_center_ecef_m: null,
  }));
  assert.equal(
    flight(reference, noRangeCenters)[1].solution.search_reference.fleet_number,
    0,
  );
  const noH3 = flight(reference, noRangeCenters, []);
  assert.equal(noH3[1].solution.status, "available");
  assert.equal(noH3[1].referenceDistances.h3_m, null);
  assert.equal(airborneReceptionSummary(noH3, at).ellipsoid_checked_windows, 1);
  assert.ok(Number.isFinite(noH3[1].referenceDistances.navigation_m));
  assert.equal(airborneReceptionSummary(noH3, at).navigation_rms_m, null);
  const uncalibrated = await generateCode5Port(module, log, archive, {
    ...code5PortSettings,
    reportDelaySigma: false,
  });
  const noSigmaMeta = JSON.parse(await uncalibrated.meta.text());
  assert.equal(noSigmaMeta.global["leopnt:code5_bursts"].delay_sigma_m, null);
  assert.deepEqual(new Uint8Array(await uncalibrated.iq.arrayBuffer()), bytes);
  const unsignedRanges = await receive(noSigmaMeta, bytes);
  assert.equal(unsignedRanges.end.dataset_sha512, run.end.dataset_sha512);
  assert.notEqual(unsignedRanges.end.metadata_sha256, run.end.metadata_sha256);
  assert.deepEqual(unsignedRanges.end.ranging.observations, []);
  assert.equal(unsignedRanges.navigation.rank, 0);
  assert.equal(unsignedRanges.navigation.position_ecef_m, null);
  assert.ok(!unsignedRanges.navigation.search_reference);
  const evidence = code5FlightEvidence(unsignedRanges, snap.utc);
  assert.equal(evidence.missingDelaySigma, true);
  assert.equal(new Set(evidence.decodedPackets.map((p) => p.traceId)).size, 5);
  const repeat = structuredClone(unsignedRanges);
  const window = repeat.windows.find((w) => w.verified_code5_records.length);
  const original = window.verified_code5_records[0];
  const { burstPacketKey, uniqueBurstPacketIndex } = await import(
    "../web/reports/iq-receiver.mjs"
  );
  const originalKey = burstPacketKey(unsignedRanges.end, original);
  assert.ok(originalKey);
  const items = [{ packetKey: originalKey }];
  assert.equal(uniqueBurstPacketIndex(items, originalKey), 0);
  assert.equal(uniqueBurstPacketIndex([...items, ...items], originalKey), -1);
  assert.equal(uniqueBurstPacketIndex(items, null), -1);
  for (const changes of [
    { dataset_sha512: null },
    { metadata_sha256: null },
    { reference_hash_status: "no_reference_digest" },
    { diagnostic: false },
    { channel_count: 2 },
  ])
    assert.equal(
      burstPacketKey({ ...unsignedRanges.end, ...changes }, original),
      null,
    );
  assert.equal(
    burstPacketKey(unsignedRanges.end, { ...original, pss_sample: null }),
    null,
  );
  for (const end of [
    run.end,
    { ...unsignedRanges.end, receiver_policy: "fixed_single_adc_dwells" },
  ])
    assert.equal(
      uniqueBurstPacketIndex(items, burstPacketKey(end, original)),
      -1,
    );
  const second = structuredClone(original);
  window.verified_code5_records.push(second);
  assert.throws(() => code5FlightEvidence(repeat, snap.utc), /唯一的录波样点/);
  second.pss_sample_offset += 8;
  second.pss_sample.storage_index += 8;
  assert.notEqual(burstPacketKey(unsignedRanges.end, second), originalKey);
  assert.equal(
    uniqueBurstPacketIndex(items, burstPacketKey(unsignedRanges.end, second)),
    -1,
  );
  const repeated = code5FlightEvidence(repeat, snap.utc);
  assert.equal(repeated.observations.length, 0);
  assert.equal(repeated.fleets.length, 5);
  assert.equal(new Set(repeated.decodedPackets.map((p) => p.traceId)).size, 6);
  const repeatedEpoch = runEarthFlight(
    firstTwo,
    mission(scenario),
    model,
    code5PortSettings,
    new Map([[snap.utc, repeated]]),
  ).result[1];
  const repeatedPackets = repeatedEpoch.packets.filter(
    (p) => p.fleet_number === original.fleet_number,
  );
  assert.equal(repeatedPackets.length, 2);
  assert.ok(repeatedPackets.every((p) => p.display_object === null));
  assert.equal(repeatedEpoch.decodedObjects.size, 0);
  assert.equal(repeatedEpoch.allDecodedObjectsMatched, false);
  assert.equal(repeatedEpoch.capture.fleets.length, 5);
  assert.deepEqual(
    evidence.h3Packets.map((p) => p.fleet_number).sort(),
    [0, 1, 2, 3, 4],
  );
  const onlyCenters = runEarthFlight(
    firstTwo,
    mission(scenario),
    model,
    code5PortSettings,
    new Map([[snap.utc, evidence]]),
  ).result[1];
  assert.equal(onlyCenters.groundMarkers.length, 1);
  assert.equal(onlyCenters.packets.length, 5);
  assert.equal(onlyCenters.decodedObjects.size, 0);
  assert.equal(onlyCenters.capture.fleets.length, 5);
  assert.equal(onlyCenters.observations.length, 0);
  assert.equal(onlyCenters.groundMarkers[0].role, "broadcast_beam_center");
  assert.equal(onlyCenters.solution.position_ecef_m, null);
  const { iqH3Packets } = await import("../web/reports/code5-h3.mjs");
  for (const changed of [
    { h3_reference: null },
    { message_utc: null },
    { channel_index: 1 },
  ])
    assert.deepEqual(
      iqH3Packets(
        rxRecords.map((r) => ({ ...r, ...changed })),
        run.end.code5_bursts,
      ),
      [],
    );
  for (const ref of [
    null,
    { ...reference, dataset_sha512: null },
    { ...reference, metadata_sha256: "other" },
    { ...reference, epoch_utc: archive.epochs[0].utc },
    { ...reference, ecef_m: run.navigation.position_ecef_m },
  ]) {
    const result = flight(ref);
    const missing = airborneReceptionSummary(result, at);
    assert.equal(missing.unique_fix_windows, 1);
    assert.equal(missing.paired_windows, 0);
    assert.equal(missing.h3_rms_m, null);
    assert.equal(missing.navigation_rms_m, null);
    assert.ok(missing.reason);
    assert.equal(result[1].referenceDistances, null);
    assert.deepEqual(
      result[1].solution.position_ecef_m,
      epochs[1].solution.position_ecef_m,
    );
  }
  const failed = airborneReceptionSummary(
    [{ ...epochs[1], capture: { reason: "capture unavailable" } }],
    at,
  );
  assert.equal(failed.unavailable_windows, 1);
  assert.equal(failed.four_or_more_range_windows, null);
  const pending = airborneReceptionSummary(
    [{ ...epochs[1], capture: { pending: true } }],
    at,
  );
  assert.equal(pending.unavailable_windows, 0);
  assert.equal(pending.unique_fix_windows, null);
  assert.equal(check.same_iq_without_rotation_error_m.toFixed(2), "5.91");
  assert.equal(check.pss_timing_check.status, "available");
  assert.ok(
    check.pss_timing_check.observations.every((o) => o.motion_tick_delta === 0),
  );
  assert.deepEqual(
    check.pss_timing_check.observations.map((o) => o.clock_corrected_pss_m),
    rows.map((o) => o.pseudorange_m - code5PortSettings.bias),
  );
  const missingClock = compareCode5Simulation(run, {
    ...pair.reference,
    virtual_clock_bias_m: null,
  });
  assert.deepEqual(missingClock.pss_timing_check.observations, []);
  assert.equal(missingClock.pss_timing_check.status, "unavailable");
  assert.equal(missingClock.navigation_error_m, check.navigation_error_m);
  const otherMeta = compareCode5Simulation(run, {
    ...pair.reference,
    metadata_sha256: "a".repeat(64),
  });
  assert.equal(otherMeta.navigation_error_m, null);
  assert.equal(otherMeta.navigation_ellipsoid.normalized_distance, null);
  assert.equal(otherMeta.phase_centre_reference, null);
  assert.equal(otherMeta.pss_timing_check.status, "unavailable");
  for (const ref of [
    undefined,
    { ...pair.reference, metadata_sha256: "mismatch" },
    { ...pair.reference, utc: "other" },
    { ...pair.reference, port_overlap: null },
    ...[
      { ...overlap, peak_sources: null },
      { ...overlap, samples_with_four_or_more: 1 },
      {
        ...overlap,
        first_peak: {
          ...overlap.first_peak,
          end_sample_exclusive: bytes.length,
        },
      },
      {
        ...overlap,
        first_peak: {
          ...overlap.first_peak,
          sources: Array(overlap.peak_sources).fill("same source"),
        },
      },
    ].map((summary) => ({
      ...pair.reference,
      port_overlap: { ...summary, sample_count: run.end.sample_count },
    })),
  ]) {
    const unbound = compareCode5Simulation(run, ref).port_overlap;
    assert.equal(unbound.status, "unavailable");
    assert.equal(unbound.peak_sources, null);
    assert.equal(unbound.first_peak, null);
    assert.equal(unbound.samples_with_four_or_more, null);
  }
  assert.ok(otherMeta.pss_timing_check.reason);
  for (const ref of [
    undefined,
    { ...pair.reference, utc: null },
    { ...pair.reference, dataset_sha512: "different" },
    { ...pair.reference, phase_center_ecef_m: null },
  ]) {
    const missing = compareCode5Simulation(run, ref);
    assert.equal(missing.provenance, "unavailable");
    assert.equal(missing.h3_center_separation_m, null);
    assert.equal(missing.navigation_error_m, null);
    assert.equal(missing.phase_centre_reference, null);
    assert.equal(missing.same_iq_without_rotation_error_m, null);
  }
  const noFix = compareCode5Simulation(
    {
      ...run,
      navigation: {
        ...run.navigation,
        status: "underdetermined",
        position_ecef_m: null,
        search_reference: null,
      },
    },
    pair.reference,
  );
  assert.equal(noFix.navigation_error_m, null);
  assert.equal(noFix.same_iq_without_rotation_error_m, null);
  assert.equal(noFix.h3_center_separation_m, null);
  const arrivals = rows.map((o) => o.pss_receive_tick).sort((a, b) => a - b);
  const n = Math.floor((arrivals[2] + arrivals[3]) / 2),
    short = bytes.slice(0, n * 4);
  const partial = structuredClone(m);
  partial.global["core:sha512"] = hash(short);
  partial.global["leopnt:code5_bursts"].end_tick_exclusive = n;
  const few = await receive(partial, short);
  assert.equal(few.navigation.rank, 3);
  assert.equal(few.four_satellite_check, undefined);
  assert.equal(few.navigation.position_ecef_m, null);
  assert.equal(few.end.actual_simultaneously_received_count, null);
  const bad = structuredClone(log);
  bad.snapshots[0].channels[0].allocation.codewords_hex.pop();
  await assert.rejects(generateCode5Port(module, bad, archive), /word count/);
  const wrongState = structuredClone(archive);
  wrongState.epochs.find((e) => e.utc === snap.utc).positions_ecef_m[
    snap.channels[0].channel_id
  ][0] += 1;
  await assert.rejects(generateCode5Port(module, log, wrongState), /OCM/);
  await assert.rejects(
    generateCode5Port(module, log, archive, code5PortSettings, {
      utc: snap.utc,
      aperture: null,
    }),
    /天线模型/,
  );
});

test("blind pilots recover opposite symbol stretches from isolated moving emitters", async () => {
  const { generateCode5Port, code5PortSettings } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { runEarthFlight } = await import("../web/reports/earth-flight.mjs");
  const { mission, scenario } = await import("../web/reports/flight-model.mjs");
  const { mountedModel } = await import("../web/reports/antenna-fem.mjs");
  const load = (name) =>
    JSON.parse(readFileSync(new URL("viewer/web/reports/" + name, root)));
  const archive = load("navigation-case.json"),
    log = load("four-code5-diagnostic.json");
  const snapshot = log.snapshots[0];
  const epoch = runEarthFlight(
    archive,
    mission(scenario),
    mountedModel(code5PortSettings.antenna),
    code5PortSettings,
    new Map(),
  ).result.find((e) => e.utc === snapshot.utc);
  const signs = [];
  for (const channel of snapshot.channels.slice(1, 3)) {
    const single = {
      ...log,
      snapshots: [{ ...snapshot, channels: [channel] }],
    };
    const pair = await generateCode5Port(
      module,
      single,
      archive,
      code5PortSettings,
      epoch,
    );
    const result = await decode(
      await pair.meta.arrayBuffer(),
      new Uint8Array(await pair.iq.arrayBuffer()),
      { metadataFilename: pair.meta.name, filename: pair.iq.name },
    );
    const records = result.windows.flatMap((w) => w.verified_code5_records);
    assert.equal(records.length, 1);
    const rate = epoch.aperture.links.get(channel.channel_id).pssReception
      .rangeRateMps;
    const expected = (1e6 * rate) / (299792458 - rate);
    const fit = records[0].pilot_symbol_interval;
    assert.equal(fit.provenance, "fitted_nuisance");
    assert.ok(
      Math.abs(fit.offset_ppm - expected) < 0.1,
      JSON.stringify({ fit, expected }),
    );
    assert.equal(result.navigation.position_ecef_m, null);
    signs.push(Math.sign(expected));
  }
  assert.deepEqual(signs.sort(), [-1, 1]);
});

test("a Code 5 emission one nanosecond later retains its own GPS time through the single ADC and H3 solve", async () => {
  const { runEarthFlight, code5FlightEvidence } = await import(
    "../web/reports/earth-flight.mjs"
  );
  const { generateCode5Port, code5PortSettings } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { mountedModel } = await import("../web/reports/antenna-fem.mjs");
  const { mission, scenario } = await import("../web/reports/flight-model.mjs");
  const load = (name) =>
    JSON.parse(readFileSync(new URL("viewer/web/reports/" + name, root)));
  const archive = load("navigation-case.json"),
    tx = load("four-code5-diagnostic.json");
  // Hold the transmitter geometry fixed for this clock-only diagnostic.
  const source = archive.epochs[1],
    later = { ...source, utc: source.utc.replace(".000000Z", ".000000001Z") };
  archive.epochs = [archive.epochs[0], source, later];
  const body = mission(scenario),
    model = mountedModel(code5PortSettings.antenna);
  const run = (captures) =>
    runEarthFlight(archive, body, model, code5PortSettings, captures).result.at(
      -1,
    );
  const open = run(new Map());
  assert.equal(open.ocm_elapsed_ns, "60000000001");
  const pair = await generateCode5Port(module, tx, archive, code5PortSettings, {
    utc: later.utc,
    aperture: open.aperture,
  });
  const bytes = new Uint8Array(await pair.iq.arrayBuffer());
  const decoded = await decode(await pair.meta.arrayBuffer(), bytes, {
    filename: pair.iq.name,
    metadataFilename: pair.meta.name,
  });
  const evidence = code5FlightEvidence(decoded, later.utc);
  const expectedGps =
    BigInt(tx.snapshots[0].channels[0].corrected_range.code5_state_gps_ns) + 1n;
  assert.deepEqual(evidence.fleets, [0, 1, 2, 3, 4]);
  assert.equal(evidence.observations.length, 5);
  const ticks = evidence.observations.map((o) => o.pss_receive_tick);
  assert.equal(
    evidence.receive_span_ms,
    (Math.max(...ticks) - Math.min(...ticks)) / 250000,
  );
  const { receive_span_ticks, ...olderRanging } = decoded.end.ranging;
  const withRanging = (ranging) => ({
    ...decoded,
    end: { ...decoded.end, ranging },
  });
  assert.equal(receive_span_ticks, Math.max(...ticks) - Math.min(...ticks));
  assert.equal(
    code5FlightEvidence(withRanging(olderRanging), later.utc).receive_span_ms,
    evidence.receive_span_ms,
  );
  assert.throws(
    () =>
      code5FlightEvidence(
        withRanging({
          ...olderRanging,
          receive_span_ticks: receive_span_ticks + 1,
        }),
        later.utc,
      ),
    /报文到达跨度/,
  );
  assert.ok(
    evidence.observations.every(
      (o) => o.utc === later.utc && o.state_gps_ns === String(expectedGps),
    ),
  );
  const result = run(new Map([[later.utc, evidence]]));
  assert.equal(result.solution.status, "available");
  assert.equal(
    result.solution.search_reference.state_gps_ns,
    String(expectedGps),
  );
  assert.equal(
    result.solution.search_reference.source,
    "decoded_code5_h3_beam_center",
  );
});

test("an OCM pass outside the Code 5 template epoch requires both exact states", async () => {
  const { generateCode5Port, code5PortSettings, compareCode5Simulation } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { runEarthFlight } = await import("../web/reports/earth-flight.mjs");
  const { mountedModel } = await import("../web/reports/antenna-fem.mjs");
  const { mission, scenario } = await import("../web/reports/flight-model.mjs");
  const read = (name) =>
    JSON.parse(readFileSync(new URL("viewer/web/reports/" + name, root)));
  const archive = read("overlap-flight.json"),
    source = read("four-code5-diagnostic.json");
  const requested = archive.epochs[2];
  const epoch = runEarthFlight(
    archive,
    mission(scenario),
    mountedModel(code5PortSettings.antenna),
    code5PortSettings,
    new Map(),
  ).result.find((e) => e.utc === requested.utc);
  const generate = (data, utc = epoch.utc) =>
    generateCode5Port(module, source, data, code5PortSettings, {
      utc,
      aperture: epoch.aperture,
    });
  assert.ok(!archive.epochs.some((e) => e.utc === source.snapshots[0].utc));
  await assert.rejects(
    generate({ ...archive, code5_template_epoch: null }),
    /OCM/,
  );
  await assert.rejects(
    generate(archive, archive.code5_template_epoch.utc),
    /OCM/,
  );
  const altered = structuredClone(archive);
  const object = source.snapshots[0].channels[0].channel_id;
  altered.code5_template_epoch.positions_ecef_m[object][0] += 1;
  await assert.rejects(generate(altered), /source allocation/);
  const pair = await generate(archive);
  assert.equal(pair.reference.utc, requested.utc);
  assert.equal(pair.reference.port_overlap.peak_sources, 4);
  assert.ok(pair.reference.port_overlap.samples_with_four_or_more > 0);
  const peak = pair.reference.port_overlap.first_peak;
  const start = Math.floor((peak.start_sample + peak.end_sample_exclusive) / 2);
  const count = 64;
  const excerpt = async iq => new DataView(await iq.slice(4 * start, 4 * (start + count)).arrayBuffer());
  const mixture = await excerpt(pair.iq);
  const emitters = source.snapshots[0].channels.map(c => c.channel_id);
  const lanes = [];
  const readPort = async input => decode(Buffer.from(await input.meta.arrayBuffer()),
    new Uint8Array(await input.iq.arrayBuffer()), { filename: input.iq.name, metadataFilename: input.meta.name });
  const mixed = await readPort(pair);
  const compare = (rx, ref) => compareCode5Simulation(rx, ref).broadcast_orbits.parity_rejections_at_scheduled_ticks;
  const records = mixed.windows.flatMap(w => w.verified_code5_records);
  const recovered = records.filter(r => r.interference_cancellation);
  assert.equal(recovered.length, 1);
  const [packet] = recovered;
  const adc = new Uint8Array(await pair.iq.arrayBuffer());
  checkPacketSpectrum(packet, mixed.end, adc);
  const receipt = packet.interference_cancellation;
  const target = pair.reference.ocm_broadcasts.find(s => s.allocation_sha256 === packet.allocation_sha256);
  const tick = packet.window_sample_start + Math.round(packet.pss_sample_offset);
  assert.equal(target.object, "STARLINK-35223");
  assert.deepEqual(mixed.end.decoded_fleet_numbers, [0, 1, 2, 3, 4]);
  assert.equal(mixed.navigation.status, "available");
  assert.equal(mixed.navigation.rank, 4);
  assert.ok(receipt.initial_failed_words > 0 && receipt.initial_failed_words <= receipt.checked_words);
  assert.deepEqual(receipt.source_allocation_sha256, [records.find(r => r.fleet_number === 0).allocation_sha256]);
  for (const digest of receipt.source_allocation_sha256) {
    assert.ok(records.some(r => r.allocation_sha256 === digest && !r.interference_cancellation));
  }
  assert.deepEqual(compare(mixed, pair.reference), []);
  // Replay the identical virtual ADC as generic SigMF. The packet decoder
  // sees no transmitter schedule, orbit references or common ranging clock.
  const rawOnly = await decode(meta({ "core:sha512": hash(adc) }), adc);
  const rawRecords = rawOnly.windows.flatMap(w => w.verified_code5_records);
  assert.deepEqual(rawOnly.end.decoded_fleet_numbers, mixed.end.decoded_fleet_numbers);
  assert.deepEqual(
    rawRecords.map(r => [r.allocation_sha256, r.pss_sample.storage_index, r.interference_cancellation]),
    records.map(r => [r.allocation_sha256, r.pss_sample.storage_index, r.interference_cancellation]),
  );
  assert.ok(rawOnly.end.provenance.fitted_nuisance.some(s => s.includes("complex projection coefficient")));
  assert.equal(rawOnly.end.code5_bursts, undefined);
  assert.equal(rawOnly.end.ranging?.observations.length ?? 0, 0);
  assert.equal(rawOnly.end.actual_simultaneously_received_count, null);
  assert.equal(rawOnly.navigation.rank, 0);
  assert.equal(rawOnly.navigation.position_ecef_m, null);
  assert.equal(compare(rawOnly, pair.reference), null);
  // The weak allocation fits, but the later, overlapping interferer's full
  // Code 5 body does not. This gate has only the original ADC prefix.
  const symbols = 2 + Math.ceil((228 + 2048 * receipt.checked_words) / 1004);
  const stop = tick + 1100 * symbols + 32;
  const shortPair = await generate({ ...archive, broadcast: { ...archive.broadcast, sample_count: stop } });
  assert.equal(hash(Buffer.from(await pair.iq.slice(0, stop * 4).arrayBuffer())), shortPair.reference.dataset_sha512);
  const short = await readPort(shortPair);
  assert.ok(!short.end.decoded_fleet_numbers.includes(packet.fleet_number));
  assert.ok(!short.end.ranging.observations.some(o => o.fleet_number === packet.fleet_number));
  assert.equal(short.navigation.position_ecef_m, null);
  const rejected = compare(short, shortPair.reference);
  assert.equal(rejected.length, 1);
  const [hit] = rejected;
  assert.equal(hit.tick, tick);
  assert.equal(hit.object, target.object);
  assert.equal(hit.transmitter_allocation_sha256, packet.allocation_sha256);
  assert.ok(hit.words_failed > 0 && hit.words_checked === receipt.checked_words);
  assert.equal(compare(short, pair.reference), null);
  assert.equal(compare(short, { ...shortPair.reference, metadata_sha256: null }), null);
  assert.equal(compare({ ...short, windows: [] }, shortPair.reference), null);
  assert.equal(compare(short, { ...shortPair.reference, pss_schedule: null }), null);
  const repeated = new Map(shortPair.reference.pss_schedule);
  const different = [...repeated.keys()].find(k => k !== hit.transmitter_allocation_sha256);
  repeated.set(different, { arrival: hit.tick });
  assert.deepEqual(compare(short, { ...shortPair.reference, pss_schedule: repeated }), []);
  const ambiguous = structuredClone(short.windows);
  const window = ambiguous.find(w => w.h1_code5_parity_rejections.length);
  const rejectedPeak = window.h1_code5_parity_rejections[0];
  window.h1_code5_parity_rejections.push(rejectedPeak);
  assert.deepEqual(compare({ ...short, windows: ambiguous }, shortPair.reference), []);
  window.h1_code5_parity_rejections.pop();
  window.verified_code5_records.push({ pss_sample_offset: rejectedPeak.pss_sample_offset });
  assert.deepEqual(compare({ ...short, windows: ambiguous }, shortPair.reference), []);
  for (const name of emitters) {
    const disabled = new Set(emitters.filter(id => id !== name));
    const isolated = await generateCode5Port(module, source, archive, { ...code5PortSettings, disabled },
      {utc: epoch.utc, aperture: epoch.aperture});
    lanes.push(await excerpt(isolated.iq));
    if (name === hit.object) {
      const control = await readPort(isolated);
      assert.notEqual(control.end.dataset_sha512, mixed.end.dataset_sha512);
      const packets = control.windows.flatMap(w => w.verified_code5_records);
      assert.equal(packets.length, 1);
      assert.equal(packets[0].interference_cancellation, undefined);
      assert.equal(packets[0].allocation_sha256, hit.transmitter_allocation_sha256);
      assert.equal(packets[0].window_sample_start + Math.round(packets[0].pss_sample_offset), hit.tick);
      assert.deepEqual(compare(control, isolated.reference), []);
      assert.equal(compare(control, pair.reference), null);
    }
  }
  let fourAtOneSample = false;
  for (let t = 0; t < count; t++) {
    const present = emitters.filter((_, i) => lanes[i].getInt32(4 * t, true) !== 0);
    if (present.length === 4) {
      assert.deepEqual(present.sort(), peak.sources);
      fourAtOneSample = true;
    }
    for (const component of [0, 2]) {
      const offset = 4 * t + component;
      const sum = lanes.reduce((value, lane) => value + lane.getInt16(offset, true), 0);
      // Four individual rounded voltages and one rounded sum differ by at most
      // 2.5 counts before the integer result, with no clipping in this excerpt.
      assert.ok(Math.abs(sum - mixture.getInt16(offset, true)) <= 2);
    }
  }
  assert.ok(fourAtOneSample);
});

test("guidance uses the moving FEM antenna's verified IQ only after acquisition closes", async () => {
  const { runEarthFlight, code5FlightEvidence, orbitPacketEvidence } = await import(
    "../web/reports/earth-flight.mjs"
  );
  const { generateCode5Port, code5PortSettings, compareCode5Simulation } =
    await import("../web/reports/code5-port.mjs");
  const { mountedModel } = await import("../web/reports/antenna-fem.mjs");
  const { dynamicMission } = await import("../web/reports/airframe.mjs");
  const { mission, scenario, sample } = await import(
    "../web/reports/flight-model.mjs"
  );
  const read = (name) =>
    JSON.parse(readFileSync(new URL("viewer/web/reports/" + name, root)));
  const archive = read("navigation-case.json"),
    tx = read("four-code5-diagnostic.json");
  const model = mountedModel(code5PortSettings.antenna);
  const body = dynamicMission(mission(scenario), {
    hubKg: 1,
    hubSideM: 0.2,
    armKg: 0.08,
    armM: 0.36,
    motorKg: 0.06,
    maxThrustN: 9,
    yawMomentM: 0.025,
    positionRate: 1,
    attitudeRate: 7,
    gustStartS: 59,
    gustDurationS: 4,
    gustPeakN: 3,
  });
  const inertial = runEarthFlight(
    archive,
    body,
    model,
    code5PortSettings,
    new Map(),
  ).result;
  assert.ok(
    inertial.every((e) => !e.iq && !e.corrected && !e.solution.position_ecef_m),
  );
  const epoch = inertial.find((e) => e.utc === tx.snapshots[0].utc);
  const badAperture = {
    ...epoch.aperture,
    links: new Map(epoch.aperture.links),
  };
  const emitter = tx.snapshots[0].channels[0].channel_id;
  badAperture.links.set(emitter, {
    ...badAperture.links.get(emitter),
    pssReception: {
      ...badAperture.links.get(emitter).pssReception,
      rangeRateMps: null,
    },
  });
  await assert.rejects(
    generateCode5Port(module, tx, archive, code5PortSettings, {
      utc: epoch.utc,
      aperture: badAperture,
    }),
    /传播距离或速度/,
  );
  const pair = await generateCode5Port(module, tx, archive, code5PortSettings, {
    utc: epoch.utc,
    aperture: epoch.aperture,
  });
  const incompleteArchive = {
    ...archive,
    sources: archive.sources.filter((s) => s.object !== emitter),
  };
  const withoutRevision = await generateCode5Port(
    module,
    tx,
    incompleteArchive,
    code5PortSettings,
    { utc: epoch.utc, aperture: epoch.aperture },
  );
  const unidentified = withoutRevision.reference.ocm_broadcasts.find(
    (r) => r.object === emitter,
  );
  assert.equal(unidentified.ocm_sha256, null);
  assert.equal(unidentified.ocm_position_ecef_m, null);
  assert.ok(unidentified.reason);
  assert.equal(
    withoutRevision.reference.dataset_sha512,
    pair.reference.dataset_sha512,
  );
  assert.equal(
    withoutRevision.reference.metadata_sha256,
    pair.reference.metadata_sha256,
  );
  const dataset = await decode(
    Buffer.from(await pair.meta.arrayBuffer()),
    new Uint8Array(await pair.iq.arrayBuffer()),
    { filename: pair.iq.name, metadataFilename: pair.meta.name },
  );
  assert.deepEqual(dataset.end.decoded_fleet_numbers, [0, 1, 2, 3, 4]);
  const record = code5FlightEvidence(dataset, epoch.utc);
  record.simulationCheck = compareCode5Simulation(dataset, pair.reference);
  const fixed = code5FlightEvidence(dataset, epoch.utc, true);
  assert.deepEqual(fixed.fleets, [0, 1, 2, 4]);
  assert.deepEqual(
    fixed.observations.map((o) => o.fleet_number).sort(),
    fixed.fleets,
  );
  async function readForwardOnly(pair) {
    const bytes = new Uint8Array(await pair.iq.arrayBuffer());
    let consumed = 0;
    const result = await decodeRecording({
      fixedDwells: true,
      module,
      filename: pair.iq.name,
      metadataFilename: pair.meta.name,
      metadataBytes: await pair.meta.arrayBuffer(),
      size: bytes.length,
      read(start, count) {
        assert.equal(start, consumed);
        consumed += count;
        return bytes.subarray(start, consumed);
      },
    });
    assert.equal(consumed, bytes.length);
    return result;
  }
  const direct = await readForwardOnly(pair);
  assert.deepEqual(direct.end.ranging, dataset.fixed_acquisition.end.ranging);
  assert.equal(direct.sequential_reception.dwells, null);
  assert.ok(
    direct.sequential_reception.fixed_schedule.dwells.every(
      (d) => d.crosschecked === null,
    ),
  );
  assert.deepEqual(code5FlightEvidence(direct, epoch.utc), fixed);
  assert.throws(
    () => code5FlightEvidence(direct, epoch.utc, false),
    /整窗采集/,
  );
  const bound = {
    end: {
      dataset_sha512: dataset.end.dataset_sha512,
      metadata_sha256: dataset.end.metadata_sha256,
    },
    fixed_acquisition: dataset.fixed_acquisition,
  };
  assert.deepEqual(code5FlightEvidence(bound, epoch.utc, true), fixed);
  assert.throws(
    () =>
      code5FlightEvidence(
        { ...bound, end: { ...bound.end, metadata_sha256: null } },
        epoch.utc,
        true,
      ),
    /独立固定驻留采集/,
  );
  const fixedFlight = runEarthFlight(
    archive,
    body.fresh(),
    model,
    code5PortSettings,
    new Map([[epoch.utc, fixed]]),
  ).result.find((e) => e.utc === epoch.utc);
  assert.equal(fixedFlight.solution.rank, 4);
  assert.equal(fixedFlight.solution.position_ecef_m, null);
  assert.equal(fixedFlight.corrected, false);
  // Move the virtual sampling origin by a quarter dwell for every emitter.
  // The receiver receives only the new bytes and their public timing model.
  const phaseSettings = {
    ...code5PortSettings,
    bias:
      code5PortSettings.bias +
      (direct.end.dwell_samples / 4) * (299792458 / direct.end.sample_rate_hz),
  };
  const shiftedPair = await generateCode5Port(
    module,
    tx,
    archive,
    phaseSettings,
    { utc: epoch.utc, aperture: epoch.aperture },
  );
  const shifted = await readForwardOnly(shiftedPair);
  // An integer shift of the virtual storage clock delays each burst equally.
  // Its propagation phase at PSS belongs to the physical path, not that clock.
  const shiftedIQ = Buffer.from(await shiftedPair.iq.arrayBuffer());
  const originalIQ = Buffer.from(await pair.iq.arrayBuffer());
  const byteShift = 4 * (direct.end.dwell_samples / 4);
  assert.ok(
    shiftedIQ
      .subarray(byteShift)
      .equals(originalIQ.subarray(0, originalIQ.length - byteShift)),
  );
  const shiftedRecord = code5FlightEvidence(shifted, epoch.utc);
  assert.deepEqual(shiftedRecord.fleets, dataset.end.decoded_fleet_numbers);
  const shiftedFlight = runEarthFlight(
    archive,
    body.fresh(),
    model,
    phaseSettings,
    new Map([[epoch.utc, shiftedRecord]]),
  ).result.find((e) => e.utc === epoch.utc);
  assert.equal(shiftedFlight.corrected, true);
  assert.equal(shiftedFlight.solution.rank, 4);
  assert.equal(
    shiftedFlight.solution.search_reference.role,
    "numerical_initialization_only",
  );
  const err = (v) =>
    Math.hypot(
      ...v.map((x, i) => x - shiftedPair.reference.phase_center_ecef_m[i]),
    );
  assert.ok(
    err(shiftedFlight.solution.position_ecef_m) <
      err(shiftedFlight.solution.search_reference.center_ecef_m),
  );
  const alteredDwell = structuredClone(dataset);
  alteredDwell.fixed_acquisition.windows.find(
    (w) => w.verified_code5_records.length,
  ).verified_code5_records[0].window_sample_start++;
  assert.throws(
    () => code5FlightEvidence(alteredDwell, epoch.utc, true),
    /采样段配对/,
  );
  delete alteredDwell.fixed_acquisition;
  assert.throws(
    () => code5FlightEvidence(alteredDwell, epoch.utc, true),
    /独立固定驻留采集/,
  );
  for (const sigma of [null, 0.5, 2]) {
    const changed = structuredClone(dataset);
    changed.end.code5_bursts.delay_sigma_m = sigma;
    assert.throws(
      () => code5FlightEvidence(changed, epoch.utc),
      /伪距不确定度/,
    );
  }
  const duplicate = structuredClone(dataset);
  duplicate.end.ranging.observations.push(
    duplicate.end.ranging.observations[0],
  );
  assert.throws(
    () => code5FlightEvidence(duplicate, epoch.utc),
    /报文或同步峰/,
  );
  const shiftedStateTime = structuredClone(dataset);
  shiftedStateTime.end.ranging.observations[0].state_gps_ns = "0";
  assert.throws(
    () => code5FlightEvidence(shiftedStateTime, epoch.utc),
    /报文或同步峰/,
  );
  const wrongSeed = structuredClone(dataset);
  wrongSeed.end.ranging.observations[0].h3_search_center_ecef_m[0] += 1;
  assert.throws(() => code5FlightEvidence(wrongSeed, epoch.utc), /H3 搜索起点/);
  const absentSeed = structuredClone(dataset);
  for (const o of absentSeed.end.ranging.observations)
    o.h3_search_center_ecef_m = null;
  assert.ok(
    code5FlightEvidence(absentSeed, epoch.utc).observations.every(
      (o) => o.h3_search_center_ecef_m === null,
    ),
  );
  const inconsistent = structuredClone(dataset);
  inconsistent.end.decoded_fleet_numbers.pop();
  assert.throws(
    () => code5FlightEvidence(inconsistent, epoch.utc),
    /已校验报文/,
  );
  const { solveEarthEpoch } = await import("../web/reports/navigation.mjs");
  const withoutH3 = record.observations.map((o) => ({
    ...o,
    h3_search_center_ecef_m: null,
  }));
  const unseeded = solveEarthEpoch(epoch.utc, withoutH3, null);
  const { stationaryRange } = await import("../web/reports/light-time.mjs");
  const nav = dataset.navigation;
  assert.equal(nav.fit.limit_status, "not_supplied");
  assert.equal(nav.fit.degrees_of_freedom, record.observations.length - 4);
  const q = nav.fit.residuals.reduce((sum, row) => {
    const obs = record.observations.find((o) => o.name === row.name);
    const predicted =
      stationaryRange(obs.satellite_ecef_m, nav.position_ecef_m).range +
      nav.clock_bias_m;
    assert.ok(
      Math.abs(row.residual_m - (obs.pseudorange_m - predicted)) < 1e-8,
    );
    return sum + (row.residual_m / obs.sigma_m) ** 2;
  }, 0);
  assert.ok(Math.abs(q - nav.fit.weighted_sum_squares) < 1e-9);
  const reversed = solveEarthEpoch(epoch.utc, withoutH3.toReversed(), null);
  assert.ok(Math.abs(reversed.fit.weighted_sum_squares - q) < 1e-7);
  const separation = Math.hypot(
    ...dataset.navigation.position_ecef_m.map(
      (v, i) => v - unseeded.position_ecef_m[i],
    ),
  );
  assert.ok(separation < 1e-6);
  assert.equal(
    solveEarthEpoch(epoch.utc, withoutH3.slice(0, 4), null).position_ecef_m,
    null,
  );
  assert.throws(() => code5FlightEvidence(dataset, inertial[0].utc), /时标/);
  const wrong = structuredClone(dataset);
  wrong.end.ranging.observations[0].pss_receive_tick += 1;
  assert.throws(() => code5FlightEvidence(wrong, epoch.utc), /同步峰/);
  const rx = dataset.windows.flatMap((w) => w.verified_code5_records);
  const { assessFlightFiles } = await import("../web/reports/iq-receiver.mjs");
  const originalLog = await assessFlightFiles(module, [new File([JSON.stringify(tx)], "template.json")]);
  const templateChannels = originalLog.receiver_log.snapshots[0].channels;
  const emittedPositions = archive.epochs.find(e => e.utc === epoch.utc).positions_ecef_m;
  for (const obs of record.observations) {
    const ch = tx.snapshots[0].channels[obs.fleet_number],
      digest = createHash("sha256")
        .update(
          Buffer.from(
            [ch.allocation.h1_hex, ...ch.allocation.codewords_hex].join(""),
            "hex",
          ),
        )
        .digest("hex");
    const received = rx.find(r => r.fleet_number === obs.fleet_number);
    const {h1_hex, codewords_hex} = received.retained_allocation;
    assert.equal(obs.code5_allocation_sha256, createHash("sha256")
      .update(Buffer.from(h1_hex + codewords_hex.join(""), "hex")).digest("hex"));
    const position = emittedPositions[ch.channel_id];
    assert.deepEqual(received.satellite_position_ecef_m, position);
    assert.deepEqual(Buffer.from(h1_hex, "hex"), Buffer.from(ch.allocation.h1_hex, "hex"));
    assert.deepEqual(Buffer.from(codewords_hex.slice(1).join(""), "hex"),
      Buffer.from(ch.allocation.codewords_hex.slice(1).join(""), "hex"));
    const original = templateChannels.find(c => c.channel_id === ch.channel_id).code5_state;
    if (original.satellite_ecef_m.every((x,i) => x === position[i])) assert.equal(received.allocation_sha256, digest);
    else assert.notEqual(received.allocation_sha256, digest);
  }
  const guided = body.fresh();
  const withoutMount = runEarthFlight(
    archive,
    body.fresh(),
    null,
    code5PortSettings,
    new Map([[epoch.utc, record]]),
  ).result.find((e) => e.utc === epoch.utc);
  assert.deepEqual(
    withoutMount.solution.position_ecef_m,
    dataset.navigation.position_ecef_m,
  );
  assert.equal(withoutMount.corrected, false);
  assert.equal(withoutMount.receiverECEF, null);
  assert.ok(
    [...withoutMount.arrivalMotion.values()].every(
      (r) =>
        r.displacement_enu_m === null &&
        r.missing_reason &&
        r.vacuum_path.range_m === null &&
        Number.isFinite(r.clock_corrected_pss_m) &&
        r.pss_minus_moving_path_m === null &&
        r.timing_reason &&
        r.vacuum_path.reason,
    ),
  );
  const run = runEarthFlight(
    archive,
    guided,
    model,
    code5PortSettings,
    new Map([[epoch.utc, record]]),
  ).result;
  assert.deepEqual(
    run.filter((e) => e.corrected).map((e) => e.utc),
    [epoch.utc],
  );
  const update = run.find((e) => e.corrected);
  assert.equal(update.navigationOrbits.size, 5);
  assert.equal(update.allDecodedObjectsMatched, true);
  const [orbit] = update.navigationOrbits.values();
  const evidence = orbitPacketEvidence(orbit, update);
  assert.equal(evidence.packets.length, 1);
  const { packet, range, used } = evidence.packets[0];
  assert.equal(used, true);
  assert.equal(range.code5_allocation_sha256, packet.code5_allocation_sha256);
  assert.equal(range.pss_receive_tick, packet.pss_receive_tick);
  const receipt = update.capture.simulationCheck.broadcast_orbits;
  assert.equal(receipt.records.length, 5);
  const broadcast = receipt.records.find((s) => s.object === orbit.name);
  assert.equal(broadcast.allocation_sha256, packet.code5_allocation_sha256);
  assert.equal(broadcast.ocm_sha256, orbit.source.sha256);
  for (const altered of [
    { ...orbit, utc: "2026-11-29T13:42:42.000000001Z" },
    { ...orbit, position: orbit.position.map((x) => x + 1) },
    { ...orbit, source: { ...orbit.source, sha256: "f".repeat(64) } },
  ])
    assert.equal(orbitPacketEvidence(altered, update).packets.length, 0);
  for (const log of [
    null,
    { ...receipt, dataset_sha512: "f".repeat(128) },
    { ...receipt, metadata_sha256: null },
    { ...receipt, records: [{ ...broadcast, ocm_position_ecef_m: null }] },
    {
      ...receipt,
      records: [
        ...receipt.records,
        { ...broadcast, object: "different source" },
      ],
    },
  ]) {
    const changed = {
      ...update,
      capture: {
        ...update.capture,
        simulationCheck: { broadcast_orbits: log },
      },
    };
    const missing = orbitPacketEvidence(orbit, changed);
    assert.equal(missing.packets.length, 0);
    assert.ok(missing.reason);
  }
  const noRange = {
    ...update,
    capture: { ...update.capture, observations: [] },
  };
  assert.equal(orbitPacketEvidence(orbit, noRange).packets[0].range, null);
  assert.equal(orbitPacketEvidence(orbit, noRange).packets[0].used, false);
  const noFix = orbitPacketEvidence(orbit, {
    ...update,
    solution: { status: "underdetermined", rank: 3 },
  });
  assert.ok(noFix.packets[0].range);
  assert.equal(noFix.packets[0].used, false);
  const nextTick = packet.pss_receive_tick + 2;
  const secondPeak = {
    ...packet,
    traceId: packet.code5_allocation_sha256 + "@" + nextTick,
    pss_receive_tick: nextTick,
  };
  const repeatedPeaks = orbitPacketEvidence(orbit, {
    ...update,
    capture: { ...update.capture, decodedPackets: [packet, secondPeak] },
  });
  assert.deepEqual(
    repeatedPeaks.packets.map((e) => e.packet.traceId),
    [packet.traceId, secondPeak.traceId],
  );
  assert.equal(repeatedPeaks.packets[0].used, true);
  assert.equal(repeatedPeaks.packets[1].range, null);
  // Only the display association changes. The same independently decoded IQ
  // still reaches the solver if the transmitter-side archive receipt is lost.
  const unassociated = runEarthFlight(
    archive,
    body.fresh(),
    model,
    code5PortSettings,
    new Map([
      [
        epoch.utc,
        {
          ...record,
          simulationCheck: {
            ...record.simulationCheck,
            broadcast_orbits: null,
          },
        },
      ],
    ]),
  ).result.find((e) => e.utc === epoch.utc);
  assert.equal(unassociated.navigationOrbits.size, 0);
  assert.equal(unassociated.allDecodedObjectsMatched, false);
  assert.deepEqual(update.firstPeakDecodedSources, update.firstPeak.sources);
  assert.deepEqual(unassociated.firstPeak, update.firstPeak);
  assert.equal(unassociated.firstPeakDecodedSources, null);
  assert.ok(unassociated.packets.every((p) => p.display_object === null));
  assert.deepEqual(
    unassociated.solution.position_ecef_m,
    update.solution.position_ecef_m,
  );
  const wrongPeak = structuredClone(record.simulationCheck);
  const changed = wrongPeak.pss_timing_check.observations[0];
  changed.receive_tick += 1;
  const mixed = runEarthFlight(
    archive,
    body.fresh(),
    model,
    code5PortSettings,
    new Map([[epoch.utc, { ...record, simulationCheck: wrongPeak }]]),
  ).result.find((e) => e.utc === epoch.utc);
  const unmatched = mixed.arrivalMotion.get(changed.allocation_sha256);
  assert.equal(unmatched.clock_corrected_pss_m, null);
  assert.equal(unmatched.pss_minus_moving_path_m, null);
  assert.ok(unmatched.timing_reason);
  assert.deepEqual(mixed.solution, update.solution);
  assert.equal(
    update.availableAt,
    epoch.t +
      (dataset.end.sample_count / dataset.end.sample_rate_hz -
        code5PortSettings.bias / 299792458),
  );
  const withoutClock = runEarthFlight(
    archive,
    body.fresh(),
    model,
    { ...code5PortSettings, bias: null },
    new Map([[epoch.utc, record]]),
  ).result.find((e) => e.utc === epoch.utc);
  assert.equal(withoutClock.availableAt, null);
  assert.equal(withoutClock.corrected, false);
  assert.deepEqual(
    withoutClock.solution.position_ecef_m,
    update.solution.position_ecef_m,
  );
  for (const o of record.observations) {
    const {
      vacuum_path: path,
      clock_corrected_pss_m,
      pss_minus_moving_path_m,
    } = update.arrivalMotion.get(o.code5_allocation_sha256);
    assert.equal(path.status, "available");
    assert.equal(path.diagnostic, true);
    const distance = (p, q) => Math.hypot(...p.map((x, i) => x - q[i]));
    assert.equal(
      clock_corrected_pss_m,
      o.pss_receive_tick * (299792458 / dataset.end.sample_rate_hz) -
        code5PortSettings.bias,
    );
    assert.equal(
      pss_minus_moving_path_m,
      clock_corrected_pss_m -
        distance(
          path.receiver_at_arrival_ecef_m,
          path.emission_in_receive_frame_ecef_m,
        ),
    );
    assert.ok(
      Math.abs(
        path.range_m -
          distance(
            path.receiver_at_arrival_ecef_m,
            path.emission_in_receive_frame_ecef_m,
          ),
      ) < 1e-8,
    );
    assert.ok(
      Math.abs(
        path.range_m -
          distance(update.receiverECEF, o.satellite_ecef_m) -
          path.earth_rotation_delta_m -
          path.receiver_motion_delta_m,
      ) < 1e-7,
    );
    // Pure geometric propagation is independent of the receive clock.
    const unclocked = withoutClock.arrivalMotion.get(o.code5_allocation_sha256);
    assert.deepEqual(unclocked.vacuum_path, path);
    assert.equal(unclocked.displacement_enu_m, null);
  }
  assert.equal(update.solution.rank, 4);
  assert.deepEqual(
    update.solution.position_ecef_m,
    dataset.navigation.position_ecef_m,
  );
  assert.deepEqual(
    sample(guided, epoch.t).navPosition,
    sample(body, epoch.t).navPosition,
  );
  assert.deepEqual(
    sample(guided, update.availableAt - 0.000001).navPosition,
    sample(body, update.availableAt - 0.000001).navPosition,
  );
  const appliedChange = Math.hypot(
    ...sample(guided, update.availableAt).navPosition.map(
      (v, i) => v - sample(body, update.availableAt).navPosition[i],
    ),
  );
  assert.ok(Math.abs(appliedChange - update.correctionDistanceM) < 1e-8);
  assert.equal(appliedChange.toFixed(2), "0.50");
  assert.equal(update.guidanceUpdate.method, "position_velocity_update");
  assert.ok(Math.hypot(...update.guidanceUpdate.velocity_change_enu_m_s) > 0);
  assert.deepEqual(
    guided.navigationUncertaintyAt(update.availableAt - 0.000001),
    body.navigationUncertaintyAt(update.availableAt - 0.000001),
  );
  assert.notDeepEqual(
    sample(guided, epoch.t + 5).position,
    sample(body, epoch.t + 5).position,
  );
  const next = run.find((e) => e.t === 120);
  const nextFlight = { utc: next.utc, aperture: next.aperture };
  const firstName = tx.snapshots[0].channels[0].channel_id;
  const withoutVelocity = structuredClone(archive);
  delete withoutVelocity.epochs.find((e) => e.utc === next.utc)
    .velocities_ecef_m_s[firstName];
  await assert.rejects(
    generateCode5Port(
      module,
      tx,
      withoutVelocity,
      code5PortSettings,
      nextFlight,
    ),
    /OCM 原文速度/,
  );
  await assert.rejects(
    generateCode5Port(module, tx, archive, code5PortSettings, {
      ...nextFlight,
      utc: null,
    }),
    /OCM 原文历元/,
  );
  const nextPair = await generateCode5Port(
    module,
    tx,
    archive,
    code5PortSettings,
    nextFlight,
  );
  const nextDataset = await decode(
    Buffer.from(await nextPair.meta.arrayBuffer()),
    new Uint8Array(await nextPair.iq.arrayBuffer()),
    { filename: nextPair.iq.name, metadataFilename: nextPair.meta.name },
  );
  const nextRecord = code5FlightEvidence(nextDataset, next.utc);
  assert.deepEqual(nextRecord.fleets, record.fleets);
  assert.notEqual(nextRecord.dataset_sha512, record.dataset_sha512);
  const afterSecond = runEarthFlight(
    archive,
    body.fresh(),
    model,
    code5PortSettings,
    new Map([
      [epoch.utc, record],
      [next.utc, nextRecord],
    ]),
  ).result;
  assert.deepEqual(
    afterSecond.filter((e) => e.corrected).map((e) => e.t),
    [60, 120],
  );
  const four = { ...record, observations: record.observations.slice(0, 4) };
  const lost = runEarthFlight(
    archive,
    body.fresh(),
    model,
    code5PortSettings,
    new Map([[epoch.utc, four]]),
  ).result;
  assert.ok(lost.every((e) => !e.corrected && !e.solution.position_ecef_m));
  assert.equal(lost.find((e) => e.utc === epoch.utc).solution.rank, 4);
});

test("disjoint single-ADC dwells preserve segment gaps and reject altered bytes, ticks and identities", async () => {
  const { replaySequentialDwells } = await import(
    "../web/reports/sequential-reception.mjs"
  );
  const bytes = Uint8Array.of(1, 0, 0, 0, 2, 0, 0, 0);
  const origin = 9007199254741000n;
  const ids = [0, 1].map((i) =>
    createHash("sha256")
      .update(bytes.subarray(i * 4, (i + 1) * 4))
      .digest("hex"),
  );
  const windows = ids.map((digest, i) => ({
    sample_start: String(origin + BigInt(i)),
    sample_count: 1,
    capture_segment_sample_start: String(origin + BigInt(i)),
    window_sha256: digest,
    verified_code5_records: [
      { pss_sample_offset: 0, fleet_number: i, allocation_sha256: digest },
    ],
  }));
  const end = {
    channel_count: 1,
    sample_rate_hz: 250000000,
    dataset_sha512: hash(bytes),
  };
  const read = (s, n) => bytes.subarray(s, s + n);
  const verify = (data) => [
    {
      fleet_number: data[0] - 1,
      allocation_sha256: ids[data[0] - 1],
      pss_tick_in_gate: 0,
    },
  ];
  const run = (input = read, decoder = verify, metadata = end) =>
    replaySequentialDwells(windows, metadata, input, decoder);
  const valid = await run();
  assert.deepEqual(valid.distinct_decoded_fleets, [0, 1]);
  assert.deepEqual(
    valid.dwells.map((d) => [
      d.file_start_sample,
      d.file_stop_sample_exclusive,
    ]),
    [
      [0, 1],
      [1, 2],
    ],
  );
  assert.equal(valid.verified_arrival_span_samples, null);
  assert.equal(valid.span_unavailable_reason, "multiple_capture_segments");
  windows[0].metadata_at_segment_start_global_index = "0";
  windows[1].metadata_at_segment_start_global_index = String(origin);
  assert.equal((await run()).verified_arrival_span_samples, String(origin));
  assert.equal(valid.localization, null);
  for (const override of [
    { pss_tick_in_gate: 1 },
    { allocation_sha256: null },
    { fleet_number: 9 },
  ]) {
    const miss = await run(read, (data) =>
      verify(data).map((row) => ({ ...row, ...override })),
    );
    assert.deepEqual(miss.distinct_decoded_fleets, []);
    assert.ok(miss.dwells.every((row) => !row.verified));
  }
  const altered = await run((s, n) => new Uint8Array(n));
  assert.equal(altered.status, "unavailable");
  assert.equal(altered.distinct_decoded_fleets, null);
  assert.match(altered.reason, /摘要/);
  assert.equal(
    (await run(read, verify, { ...end, channel_count: 2 })).status,
    "unavailable",
  );
});

test("fixed-dwell labels preserve exact original-stream ticks and match the same packet occurrence", async () => {
  const { firstFourOrder } = await import(
    "../web/reports/sequential-reception.mjs"
  );
  const { firstFourSummary } = await import("../web/reports/dwell-chart.mjs");
  const scan = {
    status: "available",
    arrivals: [0, 4, 1, 3].map((fleet_number, i) => ({
      fleet_number,
      allocation_sha256: "verified-" + i,
      pss_nearest_sample: {
        storage_index: String(9007199254740993n + BigInt(i)),
      },
    })),
    span_samples: "9007199254740993",
    missing_samples: "9007199254740990",
  };
  assert.equal(firstFourOrder(scan, 0, "verified-0", 9007199254740993n), 1);
  assert.equal(firstFourOrder(scan, 0, "verified-0", 9007199254740992n), null);
  assert.equal(firstFourOrder(scan, 0, "other", 9007199254740993n), null);
  assert.equal(
    firstFourOrder(
      { ...scan, status: "unavailable" },
      0,
      "verified-0",
      9007199254740993n,
    ),
    null,
  );
  assert.match(
    firstFourSummary(scan),
    /36028797018\.963972 ms · 其间缺 9007199254740990 个样点/,
  );
  assert.match(
    firstFourSummary({ ...scan, span_samples: null, missing_samples: null }),
    /跨段首末峰间隔未知/,
  );
});

test("moving FEM reception shifts the recorded PSS tick and complex phase across a quantizer boundary", async () => {
  const { generateCode5Port, code5PortSettings: settings } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { mission, scenario } = await import("../web/reports/flight-model.mjs");
  const { mountedModel, mountTrajectory, apertureAtEpoch } = await import(
    "../web/reports/antenna-fem.mjs"
  );
  const { mountAtDelay } = await import("../web/reports/light-time.mjs");
  const { tangentFrame, normal } = await import(
    "../web/reports/navigation.mjs"
  );
  const { code5FlightEvidence } = await import(
    "../web/reports/earth-flight.mjs"
  );
  const read = (name) =>
    JSON.parse(readFileSync(new URL("viewer/web/reports/" + name, root)));
  const archive = read("navigation-case.json"),
    tx = read("four-code5-diagnostic.json");
  const snapshot = tx.snapshots[0],
    epoch = archive.epochs.find((e) => e.utc === snapshot.utc);
  const frame = tangentFrame(archive.anchor_ecef_m),
    body = mission(scenario);
  const t =
    (Date.parse(snapshot.utc) - Date.parse(archive.epochs[0].utc)) / 1000;
  const model = mountedModel(settings.antenna),
    trajectory = mountTrajectory(body, model),
    mount = trajectory(t);
  const aperture = (at) => apertureAtEpoch(epoch, frame, mount, model, at);
  const moving = aperture(mountAtDelay(trajectory, t, body.duration));
  const frozen = aperture(() => ({ ...mount, velocity: [0, 0, 0] }));
  const channel = snapshot.channels[1],
    name = channel.channel_id;
  const movingRange = moving.links.get(name).pssPath.range_m,
    stationaryRange = frozen.links.get(name).pssPath.range_m;
  assert.ok(Math.abs(movingRange - stationaryRange) > 1e-4);
  const c = 299792458,
    sampleMetres = c / archive.broadcast.sample_rate_hz;
  const noise =
    settings.sigma * normal(settings.seed + "|" + name + "|" + epoch.utc);
  // Choose an explicit test clock which puts the midpoint exactly on a
  // rounding boundary, leaving all of the actual flight geometry unchanged.
  const mid = (movingRange + stationaryRange) / 2;
  const bias =
    (Math.floor((mid + noise + settings.bias) / sampleMetres) + 0.5) *
      sampleMetres -
    mid -
    noise;
  const synth = (a, channels) =>
    generateCode5Port(
      module,
      {
        ...tx,
        snapshots: [{ ...snapshot, channels }],
      },
      archive,
      { ...settings, bias },
      { utc: epoch.utc, aperture: a },
    );
  const sample = (range) => Math.round((range + bias + noise) / sampleMetres);
  const m = sample(movingRange),
    f = sample(stationaryRange);
  assert.equal(Math.abs(m - f), 1);
  const pair = await synth(moving, [channel]),
    control = await synth(frozen, [channel]);
  const a = Buffer.from(await pair.iq.arrayBuffer()),
    b = Buffer.from(await control.iq.arrayBuffer());
  // Compare initial phases at the PSS, removing the different carrier slopes
  // of the moving receiver and the physically stationary control.
  const rateDifference =
    moving.links.get(name).pssReception.rangeRateMps -
    frozen.links.get(name).pssReception.rangeRateMps;
  const phaseStep =
    (-2 * Math.PI * (settings.antenna.frequencyHz / c) * rateDifference) /
    archive.broadcast.sample_rate_hz;
  let re = 0,
    im = 0;
  for (let j = 0; j < 1024; j++) {
    const ai = a.readInt16LE(4 * (m + j)),
      aq = a.readInt16LE(4 * (m + j) + 2);
    const bi = b.readInt16LE(4 * (f + j)),
      bq = b.readInt16LE(4 * (f + j) + 2);
    const pr = ai * bi + aq * bq,
      pi = aq * bi - ai * bq;
    const cs = Math.cos(phaseStep * j),
      sn = Math.sin(phaseStep * j);
    re += pr * cs + pi * sn;
    im += pi * cs - pr * sn;
  }
  const phi =
    (-2 *
      Math.PI *
      (movingRange - stationaryRange) *
      settings.antenna.frequencyHz) /
    c;
  const diff = Math.atan2(im, re) - phi;
  assert.ok(Math.abs(Math.atan2(Math.sin(diff), Math.cos(diff))) < 0.001);
  const replay = async (pair) =>
    decode(
      await pair.meta.arrayBuffer(),
      new Uint8Array(await pair.iq.arrayBuffer()),
      {
        metadataFilename: pair.meta.name,
        filename: pair.iq.name,
      },
    );
  const fixedRecord = await replay(control);
  assert.equal(fixedRecord.end.ranging.observations[0].pss_receive_tick, f);
  const movingPair = await synth(moving, snapshot.channels);
  const multi = await replay(movingPair);
  assert.deepEqual(multi.end.decoded_fleet_numbers, [0, 1, 2, 3, 4]);
  const evidence = code5FlightEvidence(multi, epoch.utc);
  assert.equal(evidence.snapshot_ticks_equivalent, false);
  const row = evidence.observations.find((o) =>
    o.satellite_ecef_m.every((v, i) => v === epoch.positions_ecef_m[name][i]),
  );
  assert.equal(row.pss_receive_tick, m);
  const { compareCode5Simulation } = await import(
    "../web/reports/code5-port.mjs"
  );
  const scoring = compareCode5Simulation(multi, movingPair.reference);
  assert.equal(
    scoring.pss_timing_check.observations.find(
      (o) => o.allocation_sha256 === row.code5_allocation_sha256,
    ).motion_tick_delta,
    m - f,
  );
  const noSchedule = compareCode5Simulation(multi, {
    ...movingPair.reference,
    pss_schedule: null,
  });
  assert.ok(
    noSchedule.pss_timing_check.observations.every(
      (o) => o.motion_tick_delta === null && o.schedule_reason,
    ),
  );
  assert.equal(multi.navigation.position_ecef_m, null);
  assert.equal(multi.navigation.rank, null);
  assert.ok(
    multi.navigation.missing_inputs.includes(
      "independent_receiver_motion_between_arrivals",
    ),
  );
  assert.equal(multi.sequential_reception.localization.position_ecef_m, null);
  assert.equal(multi.fixed_acquisition.navigation.position_ecef_m, null);
  const truncated = aperture(mountAtDelay(trajectory, t, t));
  await assert.rejects(synth(truncated, [channel]), /超出已建模的天线轨迹/);
});

test("the moving WGS84 horizon admits an eastern Code 5 packet and blocks a western one although the launch plane says the opposite", async () => {
  const { generateCode5Port, code5PortSettings: settings } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { mountedModel, apertureAtEpoch } = await import(
    "../web/reports/antenna-fem.mjs"
  );
  const { nominalReception, arrivalPoseReception } = await import(
    "../web/reports/pose-reception.mjs"
  );
  const { tangentFrame } = await import("../web/reports/navigation.mjs");
  const { cross } = await import("../web/reports/flight-model.mjs");
  const read = (n) =>
    JSON.parse(readFileSync(new URL("viewer/web/reports/" + n, root)));
  const base = read("navigation-case.json"),
    log = read("four-code5-diagnostic.json");
  const snapshot = log.snapshots[0],
    channel = snapshot.channels[0],
    name = channel.channel_id;
  const tx = { ...log, snapshots: [{ ...snapshot, channels: [channel] }] };
  // Analytic diagnostic sky at the equator. Longitude and elevation are
  // test inputs. Reverse the Earth rotation to prescribe the arrival ray.
  const a = 6378137,
    rad = Math.PI / 180,
    longitude = 0.4 * rad,
    height = 200,
    range = 1800000;
  const frame = tangentFrame([a, 0, 0]),
    model = mountedModel(settings.antenna);
  const up = [Math.cos(longitude), Math.sin(longitude), 0],
    east = [-up[1], up[0], 0];
  const rx = up.map((v) => v * (a + height)),
    position = frame(rx);
  for (const sign of [1, -1]) {
    const elevation = sign * 0.08 * rad;
    const ray = east.map(
      (v, i) => sign * Math.cos(elevation) * v + Math.sin(elevation) * up[i],
    );
    const sat = rx.map((x, i) => x + range * ray[i]);
    const spin = (7.292115e-5 * range) / 299792458;
    const xyz = [
      Math.cos(spin) * sat[0] - Math.sin(spin) * sat[1],
      Math.sin(spin) * sat[0] + Math.cos(spin) * sat[1],
      sat[2],
    ];
    const epoch = {
      utc: base.epochs[2].utc,
      positions_ecef_m: { [name]: xyz },
      velocities_ecef_m_s: { [name]: [0, 0, 0] },
    };
    const archive = {
      diagnostic: true,
      anchor_ecef_m: [a, 0, 0],
      broadcast: base.broadcast,
      epochs: [base.epochs[1], epoch],
    };
    const z = frame.vectorToENU(ray),
      x = [0, 1, 0];
    const mount = {
      position,
      axes: [x, cross(z, x), z],
      leverENU: [0, 0, 0],
      velocity: [0, 0, 0],
      bodyPositionSigmaM: [0, 0, 0],
    };
    const aperture = apertureAtEpoch(epoch, frame, mount, model, () => mount),
      link = aperture.links.get(name);
    const sky = link.pssReception.arrivalSky;
    assert.ok(Math.abs(sky.elevation_rad - elevation) < 1e-12);
    assert.ok(Math.abs(sky.azimuth_rad - (sign > 0 ? 90 : 270) * rad) < 1e-12);
    assert.equal(link.pssReception.direction[2] > 0, sign < 0);
    assert.equal(link.pssReception.aboveHorizon, sign > 0);
    assert.equal(link.pssReception.front, true);
    const states = [{ name }],
      expected = sign > 0 ? 1 : 0;
    assert.equal(nominalReception(states, aperture).threshold_count, expected);
    const bound = arrivalPoseReception(states, aperture, frame, model, 0);
    assert.deepEqual(
      [bound.minimum_count, bound.maximum_count],
      [expected, expected],
    );
    const pair = await generateCode5Port(module, tx, archive, settings, {
      utc: epoch.utc,
      aperture,
    });
    const bytes = new Uint8Array(await pair.iq.arrayBuffer());
    assert.equal(
      bytes.some((v) => v !== 0),
      sign > 0,
    );
    const capture = await decode(await pair.meta.arrayBuffer(), bytes, {
      filename: pair.iq.name,
      metadataFilename: pair.meta.name,
    });
    assert.deepEqual(capture.end.decoded_fleet_numbers, sign > 0 ? [0] : []);
    assert.equal(capture.end.ranging.observations.length, expected);
    const uncertain = { ...mount, bodyPositionSigmaM: [20000, 0, 0] };
    const bounds = arrivalPoseReception(
      states,
      apertureAtEpoch(epoch, frame, uncertain, model, () => uncertain),
      frame,
      model,
      0,
    );
    assert.deepEqual([bounds.minimum_count, bounds.maximum_count], [0, 1]);
    const shifted = [-20000, 20000].map((dx) => {
      const other = {
        ...mount,
        position: position.map((v, i) => (i === 0 ? v + dx : v)),
      };
      return nominalReception(
        states,
        apertureAtEpoch(epoch, frame, other, model, () => other),
      ).threshold_count;
    });
    assert.deepEqual(shifted.sort(), [0, 1]);
    delete sky.upENU;
    assert.equal(
      arrivalPoseReception(states, aperture, frame, model, 0).minimum_count,
      null,
    );
    for (const elevation of [-sky.elevation_rad, null]) {
      link.pssReception.arrivalSky = { ...sky, elevation_rad: elevation };
      assert.equal(
        nominalReception(states, aperture).above_horizon_count,
        null,
      );
      await assert.rejects(
        generateCode5Port(module, tx, archive, settings, {
          utc: epoch.utc,
          aperture,
        }),
        /当地地平面/,
      );
    }
  }
});

test("a turning virtual aperture admits or rejects the same transmitter at arrival, including crossings of its face plane", async () => {
  const { generateCode5Port, code5PortSettings: settings } = await import(
    "../web/reports/code5-port.mjs"
  );
  const { mountedModel, apertureAtEpoch } = await import(
    "../web/reports/antenna-fem.mjs"
  );
  const { arrivalPoseReception } = await import(
    "../web/reports/pose-reception.mjs"
  );
  const { cross } = await import("../web/reports/flight-model.mjs");
  const { tangentFrame } = await import("../web/reports/navigation.mjs");
  const read = (name) =>
    JSON.parse(readFileSync(new URL("viewer/web/reports/" + name, root)));
  const archive = read("navigation-case.json"),
    source = read("four-code5-diagnostic.json");
  const snapshot = source.snapshots[0],
    channel = snapshot.channels[1],
    name = channel.channel_id;
  const tx = { ...source, snapshots: [{ ...snapshot, channels: [channel] }] };
  const epoch = archive.epochs.find((e) => e.utc === snapshot.utc);
  const frame = tangentFrame(archive.anchor_ecef_m),
    model = mountedModel(settings.antenna);
  const unit = (v) => v.map((x) => x / Math.hypot(...v));
  const los = unit(frame(epoch.positions_ecef_m[name]));
  const x = unit(cross(los, [0, 0, 1])),
    side = cross(x, los);
  // A prescribed, smooth angular sweep in a test fixture. The two runs
  // share a stationary phase centre, packet, source state and sample clock.
  function makeMount(sense, delay) {
    const angle = sense * (0.06 * delay - 0.00002);
    const z = side.map(
      (v, i) => v * Math.cos(angle) + los[i] * Math.sin(angle),
    );
    return {
      position: [0, 0, 0],
      leverENU: [0, 0, 0],
      bodyPositionSigmaM: [0, 0, 0],
      velocity: [0, 0, 0],
      axes: [x, cross(z, x), z],
    };
  }
  const port = (sense, at = (delay) => makeMount(sense, delay)) =>
    apertureAtEpoch(epoch, frame, makeMount(sense, 0), model, at);
  const synth = (aperture) =>
    generateCode5Port(module, tx, archive, settings, {
      utc: epoch.utc,
      aperture,
    });
  for (const sense of [1, -1]) {
    const aperture = port(sense),
      link = aperture.links.get(name);
    assert.equal(link.front, sense < 0);
    assert.equal(link.pssReception.front, sense > 0);
    const bounds = arrivalPoseReception([{ name }], aperture, frame, model, 0);
    assert.deepEqual(
      [bounds.minimum_count, bounds.maximum_count],
      sense > 0 ? [1, 1] : [0, 0],
    );
    assert.equal(bounds.attitude_limit_rad, 0);
    const pair = await synth(aperture);
    const bytes = new Uint8Array(await pair.iq.arrayBuffer());
    assert.equal(
      bytes.some((v) => v !== 0),
      sense > 0,
    );
    const capture = await decode(await pair.meta.arrayBuffer(), bytes, {
      metadataFilename: pair.meta.name,
      filename: pair.iq.name,
    });
    assert.deepEqual(capture.end.decoded_fleet_numbers, sense > 0 ? [1] : []);
    assert.equal(capture.navigation.position_ecef_m, null);
  }
  for (const axes of [null, [x, x, x], [x, los, side.map((v) => -v)]]) {
    const missing = port(1, (delay) => ({ ...makeMount(1, delay), axes }));
    assert.equal(missing.links.get(name).pssReception, null);
    const bounds = arrivalPoseReception([{ name }], missing, frame, model, 0);
    assert.equal(bounds.minimum_count, null);
    assert.equal(bounds.shared_enu_bias_bounds, null);
    assert.match(bounds.reason, /姿态/);
    await assert.rejects(synth(missing), /到达姿态/);
  }
});

test("the waterfall reads one verified ADC window, including its quiet lane and incomplete tail", async () => {
  const { captureWaterfall, waterfallWindows } = await import(
    "../web/reports/capture-waterfall.mjs"
  );
  const first = 9007199254741009n,
    prefix = 33,
    count = 2503,
    stride = 8;
  const bytes = Buffer.alloc((prefix + count) * stride);
  bytes.fill(255, 0, prefix * stride);
  for (let i = prefix; i < prefix + count; i++)
    bytes.writeInt16LE(64, i * stride + 4);
  const hash = (b) => createHash("sha256").update(b).digest("hex");
  const window = {
    sample_start: String(first + BigInt(prefix)),
    sample_count: count,
    window_sha256: hash(bytes.subarray(prefix * stride)),
  };
  const job = {
    file: new File([bytes], "diagnostic.sigmf-data"),
    firstSample: String(first),
    window,
    channels: 2,
    lane: 1,
    rate: 250000000,
    spec: {
      window: "periodic_hann",
      window_samples: 1000,
      fft_bins: 1024,
      frequency_order: "ascending_from_negative_nyquist",
      unit: "ADC_count^2/Hz",
    },
  };
  const result = await captureWaterfall(module, job);
  // For a constant complex sample the periodic Hann sum is N/2 and its squared sum is 3N/8.
  const expected = (64 * 500) ** 2 / (375 * job.rate);
  assert.equal(result.power[512], Math.fround(expected));
  assert.equal(result.meta.covered_samples, 2500);
  assert.equal(
    result.meta.storage_sample_start,
    String(first + BigInt(prefix)),
  );
  assert.equal(result.meta.window_sha256, window.window_sha256);
  const cut = 817;
  const parts = [
    [0, cut],
    [cut, count],
  ].map(([a, b]) => ({
    sample_start: String(first + BigInt(prefix + a)),
    sample_count: b - a,
    capture_segment_sample_start: window.sample_start,
    window_sha256: hash(
      bytes.subarray((prefix + a) * stride, (prefix + b) * stride),
    ),
  }));
  const groups = waterfallWindows({ end: {}, windows: parts });
  assert.equal(groups.length, 1);
  const joined = await captureWaterfall(module, { ...job, window: groups[0] });
  assert.deepEqual(joined.power, result.power);
  assert.equal(joined.meta.window_sha256, result.meta.window_sha256);
  const mismatch = structuredClone(groups[0]);
  mismatch.parts[1].window_sha256 = "a".repeat(64);
  await assert.rejects(
    captureWaterfall(module, { ...job, window: mismatch }),
    /SHA-256/,
  );
  assert.equal(
    waterfallWindows({
      end: { receiver_policy: "fixed_single_adc_dwells" },
      windows: parts,
    }).length,
    2,
  );
  assert.equal(
    waterfallWindows({
      end: {},
      windows: [
        parts[0],
        { ...parts[1], capture_segment_sample_start: parts[1].sample_start },
      ],
    }).length,
    2,
  );
  assert.equal(
    waterfallWindows({
      end: {},
      windows: [
        parts[0],
        { ...parts[1], sample_start: String(first + 99999n) },
      ],
    }).length,
    2,
  );
  const quiet = await captureWaterfall(module, { ...job, lane: 0 });
  assert.equal(quiet.minDb, null);
  assert.ok(quiet.power.every((p) => p === 0));
  const tail = bytes.subarray(prefix * stride, (prefix + 999) * stride);
  await assert.rejects(
    captureWaterfall(module, {
      ...job,
      window: { ...window, sample_count: 999, window_sha256: hash(tail) },
    }),
    /999.*1000/,
  );
  // Mutating an unused lane in the excluded tail must still invalidate the plot.
  bytes[bytes.length - 8] ^= 1;
  await assert.rejects(
    captureWaterfall(module, {
      ...job,
      file: new File([bytes], job.file.name),
    }),
    /SHA-256/,
  );
  await assert.rejects(
    captureWaterfall(module, { ...job, firstSample: Number(first) }),
    /无损/,
  );
  await assert.rejects(captureWaterfall(module, { ...job, lane: 2 }), /通道/);
});

test(
  "the imported 250 MSps reference reproduces the archived waterfall from its own file bytes",
  {
    skip:
      !existsSync(reference) ||
      !existsSync(
        new URL("viewer/web/dist/reports/reference-waterfall.bin", root),
      ),
  },
  async () => {
    const { captureWaterfall } = await import(
      "../web/reports/capture-waterfall.mjs"
    );
    const { readWaterfall } = await import("../web/reports/waterfall.mjs");
    const packed = readFileSync(
      new URL("viewer/web/dist/reports/reference-waterfall.bin", root),
    );
    const raster = readWaterfall(
      packed.buffer.slice(packed.byteOffset, packed.byteOffset + packed.length),
    );
    const raw = readFileSync(reference),
      meta = raster.meta;
    const result = await captureWaterfall(module, {
      file: new File([raw], meta.source),
      firstSample: 0,
      window: {
        sample_start: 0,
        sample_count: raw.length / 4,
        window_sha256: createHash("sha256").update(raw).digest("hex"),
      },
      channels: 1,
      lane: 0,
      rate: meta.sample_rate_hz,
      spec: {
        window: "periodic_hann",
        window_samples: meta.window_samples,
        fft_bins: meta.fft_bins,
        frequency_order: "ascending_from_negative_nyquist",
        unit: meta.density_unit,
      },
    });
    assert.equal(result.meta.window_sha256, meta.source_sha256);
    assert.equal(result.rows, 500);
    assert.equal(result.meta.covered_samples, 12500000);
    assert.deepEqual(result.power, raster.power);
  },
);

test("FEM bending changes the stored 250 MS/s voltage for a decoded near-threshold flight transmitter", async () => {
  const {generateCode5Port,code5PortSettings: settings}=await import("../web/reports/code5-port.mjs");
  const {mountedModel,mountTrajectory,rigidSupport,apertureAtEpoch}=await import("../web/reports/antenna-fem.mjs");
  const {dynamicMission}=await import("../web/reports/airframe.mjs");
  const {mission,scenario,sample,leverAxisMotion}=await import("../web/reports/flight-model.mjs");
  const {tangentFrame}=await import("../web/reports/navigation.mjs");
  const read=n=>JSON.parse(readFileSync(new URL("viewer/web/reports/"+n+".json",root)));
  const archive=read("overlap-flight"), tx=read("four-code5-diagnostic");
  // Explicit diagnostic airframe and eastward gust of the overlap flight.
  const body=dynamicMission(mission(scenario), {hubKg:1,hubSideM:0.2,armKg:0.08,armM:0.36,motorKg:0.06,
    maxThrustN:9,yawMomentM:0.025,positionRate:1,attitudeRate:7,gustStartS:59,gustDurationS:4,gustPeakN:3});
  const model=mountedModel(settings.antenna), flex=mountTrajectory(body,model);
  const epoch=archive.epochs[1], t=60, name="STARLINK-38128";
  const disabled=new Set(tx.snapshots[0].channels.map(c=>c.channel_id).filter(n=>n!==name));
  const rigid = time => {
    const state=sample(body,time), angular=leverAxisMotion(body,state);
    return {...rigidSupport(state,model),velocity:state.velocity.map((v,i)=>v +
      model.params.spanM*angular.forwardRate[i] - model.params.mountHeightM*angular.downRate[i])};
  };
  const receive = async trajectory => {
    const aperture=apertureAtEpoch(epoch,tangentFrame(archive.anchor_ecef_m),trajectory(t),model,dt=>trajectory(t+dt));
    const src=aperture.links.get(name);
    const pair=await generateCode5Port(module,tx,archive,{...settings,disabled},{utc:epoch.utc,aperture});
    const bytes=new Uint8Array(await pair.iq.arrayBuffer());
    const blind=await decode(new Uint8Array(await pair.meta.arrayBuffer()),bytes,
      {metadataFilename:pair.meta.name,filename:pair.iq.name});
    const records=blind.windows.flatMap(w=>w.verified_code5_records);
    assert.equal(records.length,1);
    assert.equal(blind.navigation.position_ecef_m,null);
    const adc=new DataView(bytes.buffer); let total=0;
    for(let i=0;i<bytes.length;i+=2) total+=adc.getInt16(i,true)**2;
    return {energy:total, digest:hash(bytes), portPower:src.pssReception.power,
      record:records[0].allocation_sha256, fleet:records[0].fleet_number, tick:records[0].pss_sample.storage_index};
  };
  const bent=await receive(flex), straight=await receive(rigid);
  assert.equal(bent.record,straight.record);
  assert.equal(bent.fleet,4);
  assert.equal(bent.tick,straight.tick);
  assert.notEqual(bent.digest,straight.digest);
  const limit=10**(model.params.thresholdDb/10);
  assert.ok(bent.portPower>limit && straight.portPower<limit);
  assert.ok(bent.energy>straight.energy && straight.energy>0);
});
