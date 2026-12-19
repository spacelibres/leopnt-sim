const assert = require("node:assert/strict");
const { execFile, spawn } = require("node:child_process");
const { createHash, randomUUID } = require("node:crypto");
const { once } = require("node:events");
const { createServer } = require("node:http");
const fs = require("node:fs/promises");
const { promisify } = require("node:util");
const { setTimeout: delay } = require("node:timers/promises");

const attitude = "target/release/starlink-attitude.exe";
const fly = "target/release/starlink-fly.exe";
const duration = "15";
const archive = "logs/imu/imu-live-bench-20261215T064109247Z.aircraft.bin";
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const readLog = async path => (await fs.readFile(path + ".receipts.jsonl", "utf8")).trimEnd().split(/\r?\n/).map(JSON.parse);
const run = async (name, ...args) => JSON.parse((await promisify(execFile)(name, args,
  { windowsHide: true, timeout: 30000, maxBuffer: 16 * 1024 * 1024 })).stdout);
const capturePaths = stem => ({ gnss: `${stem}-COM3.bin`, attitude: `${stem}-COM5.bin`, http: `${stem}-replayed-http.bin` });

async function sourcePackets() {
  const archiveBytes = await fs.readFile(archive);
  const archived = await readLog(archive);
  assert.equal(hash(archiveBytes), archived.at(-1).source_sha256);
  const packets = archived.filter(row => row.event === "read" && row.complete_record && row.transport === "firmware_http_stream")
    .map(row => archiveBytes.subarray(row.byte_offset, row.byte_offset + row.byte_count));
  assert(packets.length > 0);
  return { packets, sha256: hash(archiveBytes) };
}

async function verify(stem, source) {
  const paths = capturePaths(stem);
  const httpLog = await readLog(paths.http);
  const session = httpLog[0].host_monotonic.capture_session;
  const httpBytes = await fs.readFile(paths.http);
  assert.equal(httpLog.at(-1).status, "completed");
  assert.equal(hash(httpBytes), httpLog.at(-1).source_sha256);
  const reads = httpLog.slice(1, -1);
  assert(reads.length > 0);
  assert(reads.every((row, index) => row.complete_record
    && source.packets[index % source.packets.length].equals(httpBytes.subarray(row.byte_offset, row.byte_offset + row.byte_count))));
  const [serialPair, gnssHttp, attitudeHttp, gnssFields, attitudeFields, httpFields] = await Promise.all([
    run(attitude, "--audit-host-receipts", paths.gnss, paths.attitude),
    run(attitude, "--audit-host-receipts", paths.gnss, paths.http),
    run(attitude, "--audit-host-receipts", paths.attitude, paths.http),
    run(attitude, "--probe-gnss", paths.gnss),
    run(attitude, "--inspect-attitude", paths.attitude),
    run(fly, "--inspect-imu-capture", paths.http),
  ]);
  for (const report of [serialPair, gnssHttp, attitudeHttp]) {
    assert.equal(report.capture_session, session);
    assert.equal(report.sensor_clock_alignment, null);
    assert(report.shared_receipt_interval.duration_ms > 12000);
    assert(report.shared_receipt_interval.read_batches_strictly_inside.every(count => count > 0));
  }
  assert(attitudeFields.valid_quaternion_frames > 0);
  assert.equal(httpFields.six_axis_snapshot_rows, reads.length);
  const report = {
    scope: "live serial GNSS and USB attitude with archived aircraft bytes replayed over local HTTP",
    capture_session: session, paths,
    aircraft_http_replay_source: archive, aircraft_http_replay_source_sha256: source.sha256,
    aircraft_http_replay_recorded_bytes_verified: true, aircraft_http_replay_record_count: reads.length,
    serial_pair: serialPair, gnss_to_http_replay: gnssHttp, attitude_to_http_replay: attitudeHttp,
    gnss_fields: gnssFields, attitude_fields: attitudeFields, http_replay_fields: httpFields,
    hardware_sample_alignment: null, hardware_fusion_publication: null,
  };
  await fs.writeFile(`${stem}.json`, JSON.stringify(report, null, 2) + "\n", { flag: "wx" });
  console.log(`${stem}.json`, serialPair.shared_receipt_interval, `${reads.length} HTTP records`);
}

async function main() {
  const [output, existing] = process.argv.slice(2);
  assert(output, "provide an output directory or --verify CAPTURE_STEM");
  const source = await sourcePackets();
  if (output === "--verify") {
    assert(existing, "provide the existing capture stem");
    await verify(existing, source);
    return;
  }
  await fs.mkdir(output, { recursive: true });
  const session = randomUUID();
  const started = new Date().toISOString();
  const stem = `${output}/host-receipts-${started.replace(/[:.]/g, "")}`;
  const paths = capturePaths(stem);
  const server = createServer((request, response) => {
    if (request.method !== "GET" || request.url !== "/telemetry/stream") {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "Content-Type": "application/x-ndjson" });
    let index = 0;
    const timer = setInterval(() => response.write(source.packets[index++ % source.packets.length]), 20);
    response.on("close", () => clearInterval(timer));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const target = `http://127.0.0.1:${server.address().port}`;
  const env = { ...process.env, LEOPNT_HOST_CAPTURE_SESSION: session };
  const options = { env, windowsHide: true, timeout: 30000, maxBuffer: 1024 * 1024 };
  const bridge = spawn(fly, ["--host", target, "--port", "0", "--record-imu", duration, paths.http],
    { env, windowsHide: true, stdio: ["ignore", "ignore", "pipe"] });
  bridge.stderr.resume();
  const closed = once(bridge, "close");
  closed.catch(() => {});
  try {
    await Promise.all([
      promisify(execFile)(attitude, ["--record-gnss", "COM3", "9600", duration, paths.gnss], options),
      promisify(execFile)(attitude, ["--record-serial", "COM5", "115200", duration, paths.attitude], options),
    ]);
    let httpLog;
    for (let check = 0; check < 50; check++) {
      try {
        const rows = await readLog(paths.http);
        if (rows.at(-1)?.event === "end") {
          httpLog = rows;
          break;
        }
      } catch (error) {
        if (error?.code !== "ENOENT" && !(error instanceof SyntaxError)) throw error;
      }
      await delay(100);
    }
    assert(httpLog?.at(-1)?.status === "completed", "HTTP recording did not complete");
    await verify(stem, source);
  } finally {
    if (bridge.exitCode === null) bridge.kill();
    await closed.catch(() => {});
    server.closeAllConnections();
    await new Promise(resolve => server.close(resolve));
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
