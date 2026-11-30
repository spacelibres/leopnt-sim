import assert from "node:assert/strict";
import { test } from "node:test";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { decodeRecording } from "../web/reports/iq-receiver.mjs";
import { generateCode5Port, code5PortSettings } from "../web/reports/code5-port.mjs";
import { runEarthFlight } from "../web/reports/earth-flight.mjs";
import { mission, scenario } from "../web/reports/flight-model.mjs";
import { mountedModel } from "../web/reports/antenna-fem.mjs";
import { readReplayOrbits, recordingSources, replayFlightArchive } from "../web/reports/recording-sources.mjs";
import { archivedReplayOrbits, checkRecordingOrbits } from "../web/reports/archived-replay.mjs";
import { catalogueRecording } from "./flight-inputs.mjs";

const read = path => readFileSync(new URL("../../" + path, import.meta.url));
const archive = JSON.parse(read("viewer/web/reports/overlap-flight.json"));
const module = await WebAssembly.compile(read("target/wasm32-unknown-unknown/release/examples/browser_receiver.wasm"));
const decode = (bytes, metadataBytes, filename) => decodeRecording({
  module, size: bytes.length, read: (i, n) => bytes.subarray(i, i + n),
  filename, metadataBytes, metadataFilename: filename.split(".")[0] + ".sigmf-meta",
});
const flight = runEarthFlight(archive, mission(scenario), mountedModel(code5PortSettings.antenna),
  code5PortSettings, new Map()).result;
const generate = (tx, index, data = archive) => generateCode5Port(module, tx, data, code5PortSettings,
  {utc: flight[index].utc, aperture: flight[index].aperture});

const readArchiveFile = async path => new Response(read("viewer/web/reports/" + path));

test("the archived sky identifies five blind allocations beyond the flight's configured orbit list", async t => {
  const {expected, bytes, meta} = await catalogueRecording();
  const raw = await decode(bytes, meta, "laboratory.sigmf-data");
  assert.equal(raw.navigation.rank, 0);
  assert.equal(raw.navigation.position_ecef_m, null);
  assert.deepEqual(raw.end.decoded_fleet_numbers, [0,1,2,3,4]);
  await t.test("raw receiver checks only packet epochs and preserves every ADC occurrence", async () => {
    const packets = raw.windows.flatMap(w => w.verified_code5_records);
    const copy = structuredClone(packets[0]);
    copy.channel_index = 1;
    copy.pss_sample = {storage_index: "9007199254740999", original_stream_index: null};
    const capture = {...raw, end: {...raw.end, channel_count: 2},
      windows: [{verified_code5_records: [...structuredClone(packets), copy]}]};
    const files = [];
    await checkRecordingOrbits(module, capture, [], path => {
      files.push(path);
      return readArchiveFile(path);
    });
    assert.equal(files.filter(s => s.endsWith(".bin")).length, 1);
    assert.equal(capture.orbit_search.searched_states, 11181);
    const rows = capture.windows[0].verified_code5_records;
    assert.deepEqual([...new Set(rows.map(r => r.ocm_match.object))].sort(), expected.sources.map(s => s.object).sort());
    for (const row of rows) {
      const source = expected.sources.find(s => s.object === row.ocm_match.object);
      assert.equal(row.ocm_match.sha256, source.sha256);
      assert.equal(row.ocm_match.message_id, source.message_id);
    }
    assert.deepEqual(copy.ocm_match, rows[0].ocm_match);
    assert.equal(copy.pss_sample.original_stream_index, null);
    assert.equal(copy.pss_sample.storage_index, "9007199254740999");
    assert.equal(capture.end.actual_simultaneously_received_count, null);
    assert.equal(capture.navigation.rank, 0);
    assert.equal(capture.navigation.position_ecef_m, null);
    const corrupt = path => path.endsWith(".bin") ? new Response(new Uint8Array(1)) : readArchiveFile(path);
    await checkRecordingOrbits(module, capture, [], corrupt);
    assert.ok(rows.every(r => r.ocm_match.object === null && r.ocm_match.reason.includes("SHA-256")));
    assert.equal(capture.orbit_search.searched_states, null);
    assert.deepEqual(capture.end.decoded_fleet_numbers, raw.end.decoded_fleet_numbers);
  });
  assert.equal(recordingSources(raw, archive).channels.length, 0);
  const filesRead = [];
  const {orbits, audit} = await archivedReplayOrbits(raw, archive, [], path => {
    filesRead.push(path);
    return readArchiveFile(path);
  });
  assert.equal(audit.searched_packet_epochs, 1);
  assert.equal(audit.packet_epochs_outside_index, 0);
  assert.equal(audit.archived_objects, 11187);
  assert.equal(filesRead.filter(path => path.endsWith(".bin")).length, archive.epochs.length);
  assert.equal(filesRead.length, new Set(filesRead).size);
  const plan = recordingSources(raw, archive, orbits);
  assert.deepEqual(plan.report.excluded, []);
  assert.equal(plan.additions.length, 5);
  for (const source of expected.sources) {
    const input = plan.channels.find(c => c.channel_id === source.object);
    assert.equal(input.origin.sha256, source.sha256);
    assert.equal(input.origin.message_id, source.message_id);
    assert.deepEqual(input.origin.position, source.position_ecef_m);
    assert.deepEqual(input.origin.velocity, source.velocity_ecef_m_s);
  }
  const missingTime = structuredClone(archive);
  missingTime.epochs = [{utc:expected.utc.replace(".000000Z", ".000000001Z"),
    positions_ecef_m:{}, velocities_ecef_m_s:{}}];
  const noTarget = await archivedReplayOrbits(raw, missingTime, [], readArchiveFile);
  const rejected = recordingSources(raw, missingTime, noTarget.orbits);
  assert.equal(rejected.channels.length, 0);
  assert.ok(rejected.report.excluded.every(r => r.reason.includes("缺少本次飞行历元")));
  await t.test("the added OCMs drive the airborne port, followed by a fresh blind decode", async () => {
    const data = replayFlightArchive(archive, plan.additions);
    const model = mountedModel(code5PortSettings.antenna);
    const epoch = runEarthFlight(data, mission(scenario), model, code5PortSettings, new Map()).result[2];
    const tx = {schema:"leopnt-iq-replay/v1", ...plan.report, channels:plan.channels};
    const pair = await generateCode5Port(module, tx, data, code5PortSettings, {utc:epoch.utc, aperture:epoch.aperture});
    const result = await decode(new Uint8Array(await pair.iq.arrayBuffer()), await pair.meta.arrayBuffer(), pair.iq.name);
    assert.equal(result.navigation.status, "available");
    assert.equal(result.navigation.rank, 4);
    assert.deepEqual(result.end.decoded_fleet_numbers, raw.end.decoded_fleet_numbers);
    t.diagnostic("new flight receiver decoded " + result.end.decoded_fleet_numbers.length + " fleets at " + epoch.utc);
  });
  const records = raw.windows.flatMap(w => w.verified_code5_records);
  const one = r => ({windows:[{verified_code5_records:[r]}]});
  const first = records[0];
  for (const r of [{...first, satellite_velocity_ecef_m_s:null},
    {...first, satellite_velocity_ecef_m_s:first.satellite_velocity_ecef_m_s.map(v => -v)},
    {...first, message_utc:expected.utc.replace(".000000Z", ".000000001Z")}]) {
    const lookup = await archivedReplayOrbits(one(r), archive, [], readArchiveFile);
    assert.deepEqual(lookup.orbits, []);
    if (r.message_utc !== first.message_utc) assert.equal(lookup.audit.packet_epochs_outside_index, 1);
  }
  const changed = async path => {
    if (!path.endsWith(".bin")) return readArchiveFile(path);
    const buf = new Uint8Array(await (await readArchiveFile(path)).arrayBuffer());
    buf[4] ^= 1;
    return new Response(buf);
  };
  await assert.rejects(archivedReplayOrbits(raw, archive, [], changed), /SHA-256/);
  await assert.rejects(archivedReplayOrbits(raw, archive, [], async path => path.endsWith("verification.json")
    ? new Response("{}") : readArchiveFile(path)), /下载批次/);
  const absent = await archivedReplayOrbits(raw, archive, [], async () => new Response(null,{status:404}));
  assert.equal(absent.audit.status, "unavailable");
  assert.equal(absent.audit.searched_states, null);
  assert.match(absent.audit.reason, /本架次和所选 OCM/);
  const html = await archivedReplayOrbits(raw, archive, [], async () =>
    new Response("<!doctype html><html></html>", {headers:{"Content-Type":"text/html"}}));
  assert.deepEqual(html.audit, absent.audit);
});

test("verified IQ allocations can drive the moving antenna at the same and a different OCM epoch", async t => {
  const source = JSON.parse(read("viewer/web/reports/four-code5-diagnostic.json"));
  const original = await generate(source, 2);
  const bytes = new Uint8Array(await original.iq.arrayBuffer());
  const meta = Buffer.from(JSON.stringify({global: {"core:version":"1.2.6", "core:datatype":"ci16_le",
    "core:sample_rate": 250000000}, captures: [], annotations: []}));
  const raw = await decode(bytes, meta, "local.sigmf-data");
  assert.equal(raw.navigation.rank, 0);
  assert.equal(raw.navigation.position_ecef_m, null);
  const plan = recordingSources(raw, archive);
  const tx = {schema: "leopnt-iq-replay/v1", ...plan.report, channels: plan.channels};
  assert.equal(plan.channels.length, 5);
  assert.deepEqual(plan.report.excluded, []);
  assert.deepEqual(new Set(plan.channels.map(c => c.channel_id)), new Set(original.modelEmitters));
  assert.equal(tx.dataset_sha512, createHash("sha512").update(bytes).digest("hex"));
  assert.equal(tx.metadata_sha256, createHash("sha256").update(meta).digest("hex"));
  for (const c of plan.channels) {
    const {h1_hex, codewords_hex} = c.allocation;
    const sha = createHash("sha256").update(Buffer.from(h1_hex + codewords_hex.join(""), "hex")).digest("hex");
    assert.equal(sha, c.receipt.allocation_sha256);
    assert.equal(c.receipt.channel_index, 0);
  }
  await t.test("unchanged replay reproduces every ADC sample", async () => {
    const pair = await generate(tx, 2);
    assert.equal(Buffer.compare(bytes, new Uint8Array(await pair.iq.arrayBuffer())), 0);
    assert.deepEqual(new Set(pair.reference.ocm_broadcasts.map(r => r.source_recording.allocation_sha256)),
      new Set(plan.channels.map(c => c.receipt.allocation_sha256)));
    assert.doesNotMatch(await pair.meta.text(), /source_recording|ocm_sha256|storage_index/);
  });
  await t.test("new epoch re-encodes each verified source and relocks through the receiver", async () => {
    const pair = await generate(tx, 3);
    const next = await decode(new Uint8Array(await pair.iq.arrayBuffer()),
      new Uint8Array(await pair.meta.arrayBuffer()), pair.iq.name);
    assert.equal(next.navigation.rank, 4);
    assert.equal(next.navigation.status, "available");
    assert.equal(new Set(next.end.decoded_fleet_numbers).size, 5);
    const nextPlan = recordingSources(next, archive);
    assert.equal(nextPlan.channels.length, 5);
    for (const c of nextPlan.channels) {
      const before = plan.channels.find(p => p.channel_id === c.channel_id);
      assert.notEqual(c.receipt.allocation_sha256, before.receipt.allocation_sha256);
      assert.notEqual(c.origin.utc, before.origin.utc);
      assert.deepEqual(c.origin.position, archive.epochs[3].positions_ecef_m[c.channel_id]);
    }
  });
  await t.test("selected original OCM restores an object omitted from the flight archive", async () => {
    const name = plan.channels[0].channel_id;
    const input = read("data/ephemerides/navigation-case/" + name + ".txt");
    const wanted = archive.epochs.map(e => e.utc);
    const orbitFiles = [new File([input], "arbitrary-filename.txt")];
    const extra = await readReplayOrbits(module, orbitFiles, [...wanted, "2025-01-22T00:00:00Z"]);
    const reduced = structuredClone(archive);
    reduced.sources = reduced.sources.filter(s => s.object !== name);
    for (const e of reduced.epochs) {
      delete e.positions_ecef_m[name];
      delete e.velocities_ecef_m_s[name];
    }
    const without = recordingSources(raw, reduced);
    assert.equal(without.channels.length, 4);
    assert.equal(without.report.excluded.length, 1);
    assert.equal(extra[0].sha256, createHash("sha256").update(input).digest("hex"));
    assert.equal(extra[0].object, name);
    assert.equal(Object.keys(extra[0].states).length, archive.epochs.length);
    const restored = recordingSources(raw, reduced, extra);
    assert.equal(restored.channels.length, 5);
    assert.equal(restored.additions.length, 1);
    const extended = replayFlightArchive(reduced, restored.additions);
    for (const [i, e] of extended.epochs.entries()) {
      assert.deepEqual(e.positions_ecef_m[name], archive.epochs[i].positions_ecef_m[name]);
      assert.deepEqual(e.velocities_ecef_m_s[name], archive.epochs[i].velocities_ecef_m_s[name]);
      assert.equal(reduced.epochs[i].positions_ecef_m[name], undefined);
    }
    const revised = new File([input, "\n"], "other-bytes.txt");
    const both = await readReplayOrbits(module, [...orbitFiles, revised], wanted);
    const ambiguous = recordingSources(raw, reduced, both);
    assert.equal(ambiguous.channels.length, 4);
    assert.match(ambiguous.report.excluded[0].reason, /多个 OCM/);
    const capture = structuredClone(raw);
    const unavailable = async () => new Response(null, {status:404});
    await checkRecordingOrbits(module, capture, orbitFiles, unavailable);
    const packet = capture.windows.flatMap(w => w.verified_code5_records)
      .find(r => r.ocm_match.object === name);
    assert.equal(packet.ocm_match.sha256, extra[0].sha256);
    assert.equal(capture.orbit_search.archived_objects, null);
    await checkRecordingOrbits(module, capture, [...orbitFiles, revised], unavailable);
    assert.equal(packet.ocm_match.object, null);
    assert.match(packet.ocm_match.reason, /多个 OCM/);
  });
  await t.test("missing evidence, a one-bit mismatch, conflicts and receipt substitution are rejected", async () => {
    const records = raw.windows.flatMap(w => w.verified_code5_records);
    const [r] = records;
    const only = rs => recordingSources({...raw, windows:[{verified_code5_records:rs}]}, archive);
    for (const key of ["message_utc", "satellite_velocity_ecef_m_s", "pss_sample", "retained_allocation"]) {
      assert.equal(only([{...r, [key]:null}]).channels.length, 0, key);
    }
    assert.equal(only([{...r, retained_allocation: {h1_hex:r.retained_allocation.h1_hex, codewords_hex:[]}}]).channels.length, 0);
    assert.equal(only([{...r, channel_index:null}]).channels.length, 0);
    assert.equal(only([{...r, fleet_number:32768}]).channels.length, 0);
    const bit = new BigUint64Array(new Float64Array(r.satellite_position_ecef_m).buffer);
    bit[0] ^= 1n;
    assert.equal(only([{...r, satellite_position_ecef_m:Array.from(new Float64Array(bit.buffer))}]).channels.length, 0);
    assert.equal(only([r, {...records[1], fleet_number:r.fleet_number}]).channels.length, 0);
    assert.equal(only([r,r]).channels.length, 1);
    for (const edit of [
      c => { c.receipt.allocation_sha256 = "f".repeat(64); },
      c => { c.origin.velocity[0] += 1; },
      c => { c.receipt.fleet += 100; },
      c => { c.receipt.object = "unpaired"; },
    ]) {
      const altered = structuredClone(tx);
      edit(altered.channels[0]);
      await assert.rejects(generate(altered, 2), /source allocation|OCM/);
    }
  });
});

test("the real 250 MS/s recording has verified allocations but no matching flight OCM", async () => {
  const name = "Starlink_Downlink_IQ_250MSps";
  const raw = await decode(read("data/" + name + ".bin"), read("data/" + name + ".sigmf-meta"), name + ".bin");
  const plan = recordingSources(raw, archive);
  assert.equal(plan.channels.length, 0);
  assert.equal(plan.report.excluded.length, 10);
  assert.deepEqual([...new Set(plan.report.excluded.map(r => r.fleet))], [31848]);
  assert.ok(plan.report.excluded.every(r => r.reason.includes("无同历元")));
  const orbit = new File([read("data/ephemerides/STARLINK-31848.txt")], "STARLINK-31848.txt");
  const times = [...plan.report.excluded.map(r => r.message_utc), ...archive.epochs.map(e => e.utc)];
  const extra = await readReplayOrbits(module, [orbit], times);
  assert.equal(extra[0].object, "STARLINK-31848");
  assert.equal(recordingSources(raw, archive, extra).channels.length, 0);
  assert.equal(raw.navigation.rank, 0);
  assert.equal(raw.navigation.position_ecef_m, null);
  await checkRecordingOrbits(module, raw, [orbit], readArchiveFile);
  const records = raw.windows.flatMap(w => w.verified_code5_records);
  assert.equal(records.length, 10);
  assert.ok(records.every(r => r.ocm_match.object === null && r.ocm_match.reason.includes("无同历元")));
  assert.equal(raw.orbit_search.searched_states, 0);
  assert.ok(raw.orbit_search.packet_epochs_outside_index > 0);
});
