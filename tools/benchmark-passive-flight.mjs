// Offline replay of the diagnostic 5 Hz ADC stream through independent workers.
import { readFile, writeFile } from "node:fs/promises";
import { createHash } from "node:crypto";
import { Worker, isMainThread, parentPort } from "node:worker_threads";
import { loadOrbitIndex } from "../viewer/web/reports/archived-replay.mjs";
import { code5TransmitterInput } from "../viewer/web/reports/code5-port.mjs";
import { preparePassiveFlight, scorePassiveGroup } from "../viewer/web/reports/passive-flight.mjs";
import { decodePassiveFlight } from "../viewer/web/reports/passive-receive.mjs";

if (!isMainThread) {
  parentPort.on("message", ({ id, bytes, firstSample, clock }) => {
    const start = performance.now();
    try {
      const report = decodePassiveFlight(bytes, firstSample, clock);
      parentPort.postMessage({ id, report, decode_ms: performance.now() - start });
    } catch (err) {
      parentPort.postMessage({ id, reason: err.message });
    }
  });
} else {
  const total = Number(process.argv[2] ?? 50), parallel = Number(process.argv[3] ?? 4);
  const output = process.argv[4];
  if (!Number.isInteger(total) || total < 1 || total > 50 ||
      !Number.isInteger(parallel) || parallel < 1 || parallel > 8)
    throw Error("Usage: node tools/benchmark-passive-flight.mjs [windows:1-50] [workers:1-8] [output.json]");
  const reports = new URL("../viewer/web/reports/", import.meta.url);
  const read = path => readFile(new URL(path, reports));
  const [base, log, wasm, catalogue] = await Promise.all([
    read("overlap-flight.json").then(JSON.parse),
    read("four-code5-diagnostic.json").then(JSON.parse),
    read("browser-receiver.wasm"),
    loadOrbitIndex(async name => new Response(await read(name))),
  ]);
  const trial = await preparePassiveFlight(base, catalogue, code5TransmitterInput(log), total);
  const workers = Array.from({ length: parallel }, () => new Worker(new URL(import.meta.url)));
  const free = [...workers], jobs = [], rows = [];
  const pending = new Map();
  let sent = false, accept, reject;
  const complete = new Promise((resolve, refuse) => { accept = resolve; reject = refuse; });
  const start = performance.now();
  function pump() {
    while (free.length && jobs.length) {
      const worker = free.pop(), job = jobs.shift();
      job.decodeStarted = performance.now();
      pending.set(worker, job);
      worker.postMessage({ id: job.id, bytes: job.bytes, firstSample: job.first_sample, clock: trial.clock }, [job.bytes.buffer]);
    }
    if (sent && !jobs.length && !pending.size) accept();
  }
  for (const worker of workers) {
    worker.on("error", reject);
    worker.on("message", ({ id, report, decode_ms, reason }) => {
      try {
        const job = pending.get(worker);
        if (job?.id !== id) throw Error("Unexpected passive receiver completion");
        const completed = performance.now();
        rows[id] = {
          id, first_sample: job.first_sample, through_sample: job.through_sample,
          adc_sha512: report?.sha512 ?? null, verified_packets: report?.verified_packets ?? 0,
          synthesis_ms: job.synthesisMs, queue_ms: job.decodeStarted - job.arrived,
          decode_ms: decode_ms ?? null, submit_to_result_ms: completed - job.arrived,
          reason: reason ?? null,
          groups: (report?.groups ?? []).map(group => ({
            ...group, flight_s: group.reference_sample == null ? null : trial.timeOfSample(group.reference_sample),
            virtual_error: scorePassiveGroup(group, trial.antennaTruth)?.error ?? null,
          })),
        };
        pending.delete(worker);
        free.push(worker);
        if ((id + 1) % 5 === 0 || id === 0) process.stderr.write("Decoded scheduled ADC interval " + (id + 1) + "/" + total + "\n");
        pump();
      } catch (e) { reject(e); }
    });
  }
  try {
    for (let id = 0; id < total; id++) {
      const before = performance.now(), adc = await trial.transmit(id);
      const arrived = performance.now(), synthesisMs = arrived - before;
      if (adc.bytes) jobs.push({ ...adc, id, arrived, synthesisMs });
      else rows[id] = { id, through_sample: adc.through_sample, synthesis_ms: synthesisMs,
        reason: "No nonzero IQ in virtual ADC interval", groups: [] };
      pump();
    }
    sent = true;
    pump();
    await complete;
  } finally {
    await Promise.all(workers.map(w => w.terminate()));
  }
  const wallMs = performance.now() - start;
  const fixes = rows.flatMap(row => row.groups.filter(group => group.status === "available"));
  const errors = fixes.map(fix => fix.virtual_error?.spatial_m).filter(Number.isFinite);
  function percentile(values, fraction) {
    const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
    return sorted[Math.ceil(sorted.length * fraction) - 1] ?? null;
  }
  const percentiles = values => ({ p50: percentile(values, 0.5), p95: percentile(values, 0.95) });
  const report = {
    diagnostic: true, provenance: "derived", anchor_utc: trial.anchorUtc,
    transmit_hz: 5, emitted_intervals: total, data_duration_s: total / 5,
    workers: parallel, wasm_sha256: createHash("sha256").update(wasm).digest("hex"),
    configured_emitters: trial.emitters, verified_intervals: rows.filter(row => row.groups.length).length,
    fix_intervals: rows.filter(row => row.groups.some(group => group.status === "available")).length,
    unique_satellite_fixes: fixes.length,
    antenna_error_rms_m: errors.length ? Math.hypot(...errors) / Math.sqrt(errors.length) : null,
    antenna_error_p95_m: percentile(errors, 0.95),
    decoded_blocks_per_wall_second: 1000 * rows.filter(row => Number.isFinite(row.decode_ms)).length / wallMs,
    wall_ms: wallMs, decode_ms: percentiles(rows.map(r => r.decode_ms)),
    submit_to_result_ms: percentiles(rows.map(r => r.submit_to_result_ms)),
    fixes_by_observed_deadline: Object.fromEntries([1, 3, 5].map(s => [s, rows.filter(r =>
      r.submit_to_result_ms <= s * 1000 && r.groups.some(g => g.status === "available")).length])),
    timing_scope: "Unpaced offline input. Submit-to-result starts when generated ADC bytes enter the work queue. Includes queue and decode. The deadlines are host processing times, not virtual flight time or paced receiver latency.",
    epochs: rows,
  };
  if (output) await writeFile(output, JSON.stringify(report, null, 2) + "\n");
  else process.stdout.write(JSON.stringify(report, null, 2) + "\n");
}
