// Test instrumentation only. The RF lock ticks, reference Pose and rotation
// exercise the input contracts; the archive does not contain a UAV log.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { code5PortSettings } from "../web/reports/code5-port.mjs";
const ref = JSON.parse(
  readFileSync(new URL("../../docs/250msps_code5_full.json", import.meta.url)),
).frames[0];
const site = JSON.parse(
  readFileSync(new URL("../web/reports/navigation-case.json", import.meta.url)),
).anchor_ecef_m;
export const testUtc = "2026-11-27T22:43:42.000000Z";
export const ocmText = `CCSDS_OCM_VERS = 3.0
META_START
OBJECT_NAME = STARLINK-31848
TIME_SYSTEM = UTC
META_STOP
TRAJ_START
CENTER_NAME = EARTH
TRAJ_REF_FRAME = ITRF2000
TRAJ_TYPE = CARTPV
TRAJ_UNITS = [km,km,km,km/s,km/s,km/s]
2026-11-27T22:43:42.000000Z -1.408238028e+03 -5.905264538e+03 3.189207380e+03 5.233608763e+00 -3.307551216e+00 -3.802848246e+00
TRAJ_STOP`;
export function testInputs() {
  const session = {
      source: "test-only fixture",
      receiver_id: "test-only receiver",
      clock_id: "test-only clock",
    },
    a = {
      first_tick: 1,
      last_tick: 2,
      h1_hex: ref.h1.words.map((w) => w.replace(/^0x/, "")).join(""),
      codewords_hex: ref.code5.map((w) => w.codeword_hex),
    };
  const locks = {
    schema: "leopnt-receiver-locks/v1",
    ...session,
    snapshot_mode: "single_hardware_latch",
    channel_inventory_complete: true,
    channel_ids: ["A", "B"],
    snapshots: [
      {
        tick: "TICK",
        utc: testUtc,
        channels: [
          {
            channel_id: "A",
            tracking: true,
            lock_start_tick: 1,
            allocation: a,
            rf_bounds_hz: [10.7e9, 12.7e9],
            rf_measurement_source: "algebra fixture",
          },
          {
            channel_id: "B",
            tracking: true,
            lock_start_tick: 1,
            allocation: a,
          },
        ],
      },
      {
        tick: "NEXT",
        channels: [
          { channel_id: "A", tracking: false },
          { channel_id: "B", tracking: false },
        ],
      },
    ],
  };
  const telemetry = {
    schema: "leopnt-flight/v1",
    ...session,
    source_kind: "telemetry",
    frame: "ITRF2000",
    samples: [
      {
        utc: testUtc,
        receiver_tick: "TICK",
        antenna_position_ecef_m: site,
        body_from_ecef_wxyz: [1, 0, 0, 0],
        antenna_from_body_wxyz: [0.5, 0.5, 0.5, 0.5],
        position_covariance_ecef_m2: [
          [4, 1, 0],
          [1, 2, 0],
          [0, 0, 1],
        ],
      },
    ],
  };
  return { telemetry, locks };
}
export function file(name, input) {
  const text =
    typeof input === "string"
      ? input
      : JSON.stringify(input)
          .replaceAll('"TICK"', "9007199254740995")
          .replaceAll('"NEXT"', "9007199254740996");
  return new File([text], name);
}

// A bare recording for testing post-decode identification beyond the eleven
// preconfigured flight orbits. Only the laboratory allocation is reused.
// The five target CARTPV rows were independently read from original SpaceX
// files with the Rust parser. No transmit schedule enters the receiver.
export async function catalogueRecording() {
  const load = path => readFileSync(new URL(path, import.meta.url));
  const expected = JSON.parse(load("./fixtures/catalogue-replay-states.json"));
  const flight = JSON.parse(load("../web/reports/overlap-flight.json"));
  const template = flight.code5_template_epoch;
  const channels = JSON.parse(load("../web/reports/four-code5-diagnostic.json")).snapshots[0].channels;
  const module = await WebAssembly.compile(load("../../target/wasm32-unknown-unknown/release/examples/browser_receiver.wasm"));
  let api, event;
  api = (await WebAssembly.instantiate(module, {receiver: {
    read_iq() { throw Error("transmitter read from receiver"); },
    output_line(ptr, count) {
      event = JSON.parse(new TextDecoder().decode(new Uint8Array(api.memory.buffer, ptr, count)));
    },
  }})).exports;
  const buffers = [];
  for (const [i, source] of expected.sources.entries()) {
    const {channel_id, allocation} = channels[i];
    const job = {diagnostic:true, h1_hex: allocation.h1_hex, codewords_hex: allocation.codewords_hex, ocm:{
      source_utc: template.utc, source_position_ecef_m: template.positions_ecef_m[channel_id],
      source_velocity_ecef_m_s: template.velocities_ecef_m_s[channel_id],
      utc: expected.utc, position_ecef_m: source.position_ecef_m, velocity_ecef_m_s: source.velocity_ecef_m_s,
    }};
    const input = new TextEncoder().encode(JSON.stringify(job));
    const ptr = api.reserve_request(input.length);
    new Uint8Array(api.memory.buffer, ptr, input.length).set(input);
    if (api.make_code5_burst() || event.event !== "code5_source") throw Error(event.reason);
    const samples = new Float32Array(api.memory.buffer, event.samples_ptr, 2*event.sample_count);
    const adc = Buffer.alloc(samples.length*2);
    for (let k = 0; k < samples.length; k++) {
      const count = Math.round(samples[k]*code5PortSettings.txScaleCounts);
      adc.writeInt16LE(Math.max(-32768,Math.min(32767,count)), 2*k);
    }
    buffers.push(Buffer.alloc(4*flight.broadcast.source_spans[0].first_complex_sample), adc);
  }
  buffers.push(Buffer.alloc(4*flight.broadcast.source_spans[0].first_complex_sample));
  const meta = Buffer.from(JSON.stringify({global:{"core:version":"1.2.6","core:datatype":"ci16_le",
    "core:sample_rate":flight.broadcast.sample_rate_hz}, captures:[], annotations:[]}));
  return {expected, bytes: Buffer.concat(buffers), meta};
}

// This wire-format fixture reorders four separately recorded frames. The
// counters, identities and waveforms are original. It cannot evidence a lock.
export function fourLaneRecording() {
  const raw = readFileSync(
    new URL("../../data/Starlink_Downlink_IQ_250MSps.bin", import.meta.url),
  );
  const evidence = JSON.parse(
    readFileSync(
      new URL("../web/reports/reference-flight.json", import.meta.url),
    ),
  );
  const records =
    evidence.acquisitions[0].segments[0].verified_code5_records.slice(0, 4);
  const count = 600000,
    channels = records.length;
  const lanes = records.map((r, lane) => {
    const start =
      r.window_sample_start +
      Math.floor(r.pss_sample_offset) -
      125000 -
      1000 * lane;
    return raw.subarray(4 * start, 4 * (start + count));
  });
  const bytes = Buffer.alloc(count * channels * 4);
  for (let lane = 0; lane < channels; lane++) {
    const input = new Uint32Array(
      lanes[lane].buffer,
      lanes[lane].byteOffset,
      count,
    );
    const target = new Uint32Array(
      bytes.buffer,
      bytes.byteOffset,
      bytes.length / 4,
    );
    for (let j = 0; j < count; j++) target[j * channels + lane] = input[j];
  }
  // The high file offset tests exact integer transport. It is a storage index.
  const offset = 9007199254740995n;
  const text = JSON.stringify({
    global: {
      "core:version": "1.2.6",
      "core:datatype": "ci16_le",
      "core:sample_rate": 250000000,
      "core:num_channels": channels,
      "core:offset": "OFFSET",
    },
    captures: [{ "core:sample_start": "OFFSET" }],
    annotations: [],
  }).replaceAll('"OFFSET"', offset.toString());
  return { metadata: Buffer.from(text), bytes, lanes, records, offset, count };
}

// Test-only counter calibration. Feed the same captured voltage to lanes 0 and
// 1 so neither the packet hash nor its arrival sample can identify the ADC lane.
export function adcClockFixture() {
  const { metadata: original, bytes, count } = fourLaneRecording();
  const words = new Uint32Array(
    bytes.buffer,
    bytes.byteOffset,
    bytes.length / 4,
  );
  for (let i = 0; i < words.length; i += 4) words[i + 1] = words[i];
  const first = 9007199254741199n;
  const metadata = Buffer.from(
    original
      .toString()
      .replace(
        '"core:sample_start":',
        '"core:global_index":' + first + ',"core:sample_start":',
      ),
  );
  const { locks } = testInputs();
  locks.diagnostic = true;
  locks.adc_clock = {
    source: "test-only continuous counter on the copied ADC lanes",
    model: "one_receiver_tick_per_complex_sample",
    receiver_tick_bounds: [0, count - 1],
    original_stream_bounds: [first, first + BigInt(count - 1)].map((v) =>
      JSON.rawJSON(String(v)),
    ),
    dataset_sha512: createHash("sha512").update(bytes).digest("hex"),
    metadata_sha256: createHash("sha256").update(metadata).digest("hex"),
  };
  const ch = locks.snapshots[0].channels;
  ch[0].lock_start_tick = 0;
  ch[0].allocation = {
    ...ch[0].allocation,
    first_tick: 126000,
    last_tick: 140000,
    pss_arrival: { adc_channel_index: 1, receiver_tick: 125000 },
  };
  ch[1].allocation = {
    ...ch[0].allocation,
    pss_arrival: { adc_channel_index: 0, receiver_tick: 125001 },
  };
  return { metadata, bytes, locks };
}

// Diagnostic telemetry at the addressed PSS sample, distinct from the latch.
export function adcPoseFixture({ withLatch = false } = {}) {
  const fixture = adcClockFixture();
  const { telemetry } = testInputs();
  const utc = "2026-11-27T22:43:41.999860000Z";
  telemetry.antenna_phase_centre_id = "test ADC 2 antenna";
  telemetry.samples[0].receiver_tick = 125000;
  telemetry.samples[0].utc = utc;
  fixture.locks.snapshots[0].tick = 160000;
  fixture.locks.snapshots[1].tick = 160001;
  for (const ch of fixture.locks.snapshots[0].channels)
    Object.assign(ch.allocation.pss_arrival, {
      phase_centre_id: telemetry.antenna_phase_centre_id,
      phase_centre_source: "synthetic test port readback at the PSS",
      utc,
    });
  if (withLatch) {
    // Two supplied telemetry samples 0.2 s apart on this diagnostic
    // 250 MS/s instrument counter. The latch can follow the end of the IQ file.
    const end = fixture.locks.snapshots[0];
    end.tick = 50125000;
    end.utc = "2026-11-27T22:43:42.199860000Z";
    fixture.locks.snapshots[1].tick = end.tick + 1;
    fixture.locks.antenna_phase_centre_id = telemetry.antenna_phase_centre_id;
    const start = telemetry.samples[0].antenna_position_ecef_m;
    telemetry.samples.push({
      receiver_tick: end.tick,
      utc: end.utc,
      antenna_position_ecef_m: [start[0] + 3, start[1] - 4, start[2]],
      position_covariance_ecef_m2: [
        [0.25, 0, 0],
        [0, 0.25, 0],
        [0, 0, 0.25],
      ],
    });
  }
  return { ...fixture, telemetry };
}

// Explicit test inputs for range provenance. This recording has no measured range.
export function diagnosticRecordedPacketRange(channel, tick) {
  const f = JSON.parse(
    readFileSync(
      new URL("../../docs/250msps_code5_summary.json", import.meta.url),
    ),
  ).frames[0];
  const allocation = Buffer.from(
    [channel.allocation.h1_hex, ...channel.allocation.codewords_hex].join(""),
    "hex",
  );
  return {
    model: "decoded_code5_state_range_plus_receiver_clock",
    tick,
    fleet_number: f.fleet_number,
    code5_allocation_sha256: createHash("sha256")
      .update(allocation)
      .digest("hex"),
    code5_state_gps_ns: String(
      BigInt(f.gps_time.seconds) * 1000000000n + BigInt(f.gps_time.nanoseconds),
    ),
    timing_reference_source: "diagnostic timing contract",
    correction_source: "diagnostic range referred to these state bytes",
    value_m: 550000,
    sigma_m: 2,
    uncertainty_model: "independent_one_sigma",
    uncertainty_source: "test assumption",
  };
}

// Laboratory adapter round trip. Range and clock observations come from the
// virtual receiver's IQ matcher. The separate test Code 5 identities are
// explicitly associated with these OCM objects for this diagnostic log only.
export async function diagnosticRangeInput() {
  const { buildBroadcastReference, sampleBroadcast, receiveBroadcastFrame } =
    await import("../web/reports/broadcast.mjs");
  const { mission, scenario, sample } = await import(
    "../web/reports/flight-model.mjs"
  );
  const { tangentFrame, solveEarthEpoch } = await import(
    "../web/reports/navigation.mjs"
  );
  const { mountedModel, mountTrajectory, apertureAtEpoch } = await import(
    "../web/reports/antenna-fem.mjs"
  );
  const archive = JSON.parse(
    readFileSync(
      new URL("../web/reports/navigation-case.json", import.meta.url),
    ),
  );
  const epoch = archive.epochs[1];
  const tape = await buildBroadcastReference(
    archive.broadcast,
    readFileSync(
      new URL("../web/reports/broadcast-reference.ci16le", import.meta.url),
    ),
  );
  const t = (Date.parse(epoch.utc) - Date.parse(archive.epochs[0].utc)) / 1000;
  const frame = tangentFrame(archive.anchor_ecef_m);
  const flight = mission(scenario);
  const model = mountedModel({
    frequencyHz: 12.7e9,
    spanM: 0.18,
    rigidityNm2: 0.6,
    tipMassKg: 0.045,
    mountHeightM: 0.16,
    widthM: 0.02,
    heightM: 0.01,
    dampingRatio: 0.035,
    thresholdDb: -12,
    mountYawPitchRollDeg: [0, 0, 0],
  });
  const aperture = apertureAtEpoch(
    epoch,
    frame,
    mountTrajectory(flight, model)(t),
    model,
  );
  const packet = sampleBroadcast(
    epoch,
    frame,
    sample(flight, t),
    { bias: 30, sigma: 1.5, seed: 17, aperture },
    tape,
    t * archive.broadcast.sample_rate_hz,
  );
  const ranges = receiveBroadcastFrame(packet, tape, epoch, frame);
  const words = JSON.parse(
    readFileSync(
      new URL("fixtures/diagnostic-fleet-first-words.json", import.meta.url),
    ),
  );
  const orbits = [];
  const locks = testInputs().locks;
  const channel = locks.snapshots[0].channels[0];
  const channels = ranges.map((row, fleet) => {
    const source = archive.sources.find((s) => s.object === row.name);
    const raw = readFileSync(
      new URL(
        "../../data/ephemerides/navigation-case/" + row.name + ".txt",
        import.meta.url,
      ),
    );
    orbits.push(new File([raw], row.name + ".txt"));
    return {
      ...channel,
      channel_id: row.name,
      allocation: {
        ...channel.allocation,
        codewords_hex: [
          words[fleet],
          ...channel.allocation.codewords_hex.slice(1),
        ],
      },
      rf_bounds_hz: [model.params.frequencyHz, model.params.frequencyHz],
      rf_measurement_source: "diagnostic antenna frequency input",
      corrected_range: {
        tick: "TICK",
        value_m: row.pseudorange_m,
        sigma_m: row.sigma_m,
        model: "ocm_reception_epoch_range_plus_receiver_clock",
        fleet_number: fleet,
        object_name: row.name,
        association_source: "explicit diagnostic lab channel assignment",
        correction_source:
          "virtual common-clock reference tape, same-epoch Cartesian propagation model",
        uncertainty_model: "independent_one_sigma",
        uncertainty_source:
          "independent virtual channel noise and ADC quantization",
        ocm_sha256: source.sha256,
      },
    };
  });
  locks.source =
    "diagnostic receiver-format fixture from matched virtual ADC windows";
  locks.diagnostic = true;
  locks.channel_ids = channels.map((c) => c.channel_id);
  locks.snapshots = [{ tick: "TICK", utc: epoch.utc, channels }];
  return {
    locks,
    orbits,
    expected: solveEarthEpoch(epoch.utc, ranges, frame),
    simulatedPhaseCentre: frame.toECEF(aperture.position),
  };
}

export async function diagnosticCode5RangeInput() {
  const { createHash } = await import("node:crypto");
  const { locks, expected, simulatedPhaseCentre } =
    await diagnosticRangeInput();
  const fixture = JSON.parse(
    readFileSync(
      new URL("fixtures/diagnostic-code5-states.json", import.meta.url),
    ),
  );
  const first = locks.snapshots[0];
  if (!fixture.diagnostic || fixture.utc !== first.utc)
    throw Error("Code 5 fixture epoch mismatch");
  for (const channel of first.channels) {
    const r = channel.corrected_range;
    channel.allocation.codewords_hex[0] = fixture.first_words[r.fleet_number];
    const allocation = Buffer.from(
      [channel.allocation.h1_hex, ...channel.allocation.codewords_hex].join(""),
      "hex",
    );
    delete r.ocm_sha256;
    delete r.object_name;
    delete r.association_source;
    Object.assign(r, {
      model: "decoded_code5_state_range_plus_receiver_clock",
      code5_allocation_sha256: createHash("sha256")
        .update(allocation)
        .digest("hex"),
      code5_state_gps_ns: fixture.state_gps_ns,
      timing_reference_source:
        "test transmitter clock and state vector at the diagnostic geometry epoch",
      correction_source:
        "diagnostic same-epoch Cartesian propagation to the encoded coordinates",
    });
  }
  return { locks, expected, simulatedPhaseCentre };
}
