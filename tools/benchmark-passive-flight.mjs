// Replay the diagnostic 5 Hz ADC stream through independent workers.
import { readFile, writeFile } from "node:fs/promises";
import { createHash } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import { Worker, isMainThread, parentPort } from "node:worker_threads";
import { loadOrbitIndex } from "../viewer/web/reports/archived-replay.mjs";
import { code5TransmitterInput } from "../viewer/web/reports/code5-port.mjs";
import { preparePassiveFlight, scorePassiveGroup } from "../viewer/web/reports/passive-flight.mjs";
import { decodePassiveFlight } from "../viewer/web/reports/passive-receive.mjs";
import { passiveQueue } from "../viewer/web/reports/passive-queue.mjs";
import { calculateSimulationCore } from "../viewer/web/reports/navigation-core.mjs";
const wall = () => performance.timeOrigin + performance.now();

if (!isMainThread) {
  parentPort.on("message", ({ id, bytes, firstSample, clock }) => {
    const started = wall();
    try {
      const report = decodePassiveFlight(bytes, firstSample, clock);
      parentPort.postMessage({ id, report, started, solved: wall() });
    } catch (err) {
      parentPort.postMessage({ id, reason: err.message });
    }
  });
  parentPort.postMessage({ ready: true });
} else {
  const total = Number(process.argv[2] ?? 50), parallel = Number(process.argv[3] ?? 4);
  const output = process.argv[4];
  const mode = process.argv[5] ?? "offline";
  const antenna = process.argv[6] ?? "te10";
  const timing = process.argv[7] ?? "integer";
  const frontEnd = process.argv[8] ?? "ideal";
  const paced = mode === "paced";
  if (!Number.isInteger(total) || total < 1 || total > 50 ||
      !Number.isInteger(parallel) || parallel < 1 || parallel > 8 ||
      !["paced", "offline"].includes(mode) || !["te10", "hfss"].includes(antenna) ||
      !["integer", "receive", "fractional"].includes(timing) || !["ideal", "hfss-through"].includes(frontEnd))
    throw Error("Usage: node tools/benchmark-passive-flight.mjs [windows:1-50] [workers:1-8] [output.json] [offline|paced] [te10|hfss] [integer|receive|fractional] [ideal|hfss-through]");
  const reports = new URL("../viewer/web/reports/", import.meta.url);
  const read = path => readFile(new URL(path, reports));
  const [base, log, wasm, catalogue] = await Promise.all([
    read("overlap-flight.json").then(JSON.parse),
    read("four-code5-diagnostic.json").then(JSON.parse),
    read("browser-receiver.wasm"),
    loadOrbitIndex(async name => new Response(await read(name))),
  ]);
  const useHfssThrough = frontEnd === "hfss-through";
  const trial = await preparePassiveFlight(base, catalogue, code5TransmitterInput(log), total, {
    useHfss: antenna === "hfss", timing, useHfssThrough,
  });
  const workers = Array.from({ length: parallel }, () => new Worker(new URL(import.meta.url)));
  const free = [], rows = [], jobs = passiveQueue(paced ? 1000 : null, paced ? 5 : total);
  const pending = new Map();
  let sent = false, accept, reject, ready, replayStart;
  const initialization = new Promise(resolve => { ready = resolve; });
  const complete = new Promise((resolve, refuse) => { accept = resolve; reject = refuse; });
  // Keep worker startup failures observable while preparing virtual ADC input.
  void complete.catch(() => {});
  const preparationStart = wall();
  const buffered = [];
  function recordDrop(job) {
    rows[job.id].reason = "ADC interval expired or exceeded queue capacity";
  }
  function pump() {
    while (free.length) {
      const { job, expired } = jobs.take(wall());
      expired.forEach(recordDrop);
      if (!job) break;
      const worker = free.pop();
      pending.set(worker, job);
      worker.postMessage({ id: job.id, bytes: job.bytes, firstSample: job.first_sample, clock: trial.clock }, [job.bytes.buffer]);
    }
    if (sent && !jobs.size && !pending.size) accept();
  }
  for (const worker of workers) {
    worker.on("error", reject);
    worker.on("message", ({ id, report, started, solved, reason, ready: workerReady }) => {
      try {
        if (workerReady) {
          free.push(worker);
          if (free.length === parallel) ready();
          return;
        }
        const job = pending.get(worker);
        if (job?.id !== id) throw Error("Unexpected passive receiver completion");
        const completed = wall();
        if (paced && report && report.sha512 !== job.sha512) throw Error("ADC digest changed in transit");
        const simulated = new Map(job.timing_links.map(link => [link.allocation_sha256, link.continuous_arrival_sample]));
        rows[id] = {
          ...rows[id], adc_sha512: report?.sha512 ?? rows[id].adc_sha512,
          verified_packets: report?.verified_packets ?? 0, decoder_path: report?.decoder_path ?? null,
          queue_ms: started == null ? null : started - job.arrived,
          receive_ms: report?.receive_ms ?? null, geometry_ms: report?.geometry_ms ?? null,
          decode_ms: solved == null ? null : solved - started, submit_to_result_ms: completed - job.arrived,
          reason: reason ?? null,
          arrival_errors_ns: (report?.groups ?? []).flatMap(g => g.observations.flatMap(o => {
            const expected = simulated.get(o.allocation_sha256);
            if (expected == null) return [];
            const fraction = timing === "integer" ? 0 : o.receive_sample_fraction;
            return [{ fleet_number: o.fleet_number, error_ns:
              (o.receive_sample - expected + fraction) * 1e9 / trial.clock.sample_rate_hz }];
          })),
          groups: (report?.groups ?? []).map(group => {
            const reference = group.reference_sample == null ? null
              : replayStart + group.reference_sample * 1000 / trial.clock.sample_rate_hz;
            let disposition = group.status;
            if (group.position_ecef_m) disposition = paced
              ? jobs.admit(group.reference_sample, reference, completed) : "published";
            return {
              ...group, disposition,
              flight_s: group.reference_sample == null ? null : trial.timeOfSample(group.reference_sample),
              virtual_error: scorePassiveGroup(group, trial.antennaTruth)?.error ?? null,
              observed_wall_utc: paced && reference != null ? new Date(reference).toISOString() : null,
              solved_wall_utc: group.position_ecef_m ? new Date(solved).toISOString() : null,
              published_wall_utc: disposition === "published" ? new Date(completed).toISOString() : null,
              capture_ms: paced && reference != null ? job.readyAt - reference : null,
              observed_to_solve_ms: paced && group.position_ecef_m ? solved - reference : null,
              observed_to_publish_ms: paced && disposition === "published" ? completed - reference : null,
            };
          }),
        };
        pending.delete(worker);
        free.push(worker);
        if ((id + 1) % 5 === 0 || id === 0) process.stderr.write("Decoded scheduled ADC interval " + (id + 1) + "/" + total + "\n");
        pump();
      } catch (e) { reject(e); }
    });
  }
  async function generate(id) {
    const before = wall(), adc = await trial.transmit(id);
    return { ...adc, synthesisMs: wall() - before,
      sha512: paced && adc.bytes ? createHash("sha512").update(adc.bytes).digest("hex") : null };
  }
  try {
    if (paced) {
      for (let id = 0; id < total; id++) buffered.push(await generate(id));
    }
    await Promise.race([initialization, complete]);
    replayStart = wall();
    for (let id = 0; id < total; id++) {
      const adc = paced ? buffered[id] : await generate(id);
      const readyAt = paced ? replayStart + adc.activity_ready_sample * 1000 / trial.clock.sample_rate_hz : wall();
      const wait = readyAt - wall();
      if (wait > 0) await delay(wait);
      const arrived = wall();
      rows[id] = { id, first_sample: adc.first_sample, through_sample: adc.through_sample,
        adc_sha512: adc.sha512, synthesis_ms: adc.synthesisMs, groups: [],
        ...(adc.hfss_links && { hfss_links: adc.hfss_links }),
        reason: adc.bytes ? null : "No nonzero IQ in virtual ADC interval" };
      if (adc.bytes) jobs.add({ ...adc, id, arrived, readyAt }, arrived).dropped.forEach(recordDrop);
      pump();
    }
    sent = true;
    pump();
    await complete;
  } finally {
    await Promise.all(workers.map(w => w.terminate()));
  }
  const wallMs = wall() - replayStart;
  const fixes = rows.flatMap(row => row.groups.filter(group => group.status === "available"));
  const published = fixes.filter(fix => fix.disposition === "published");
  const errors = fixes.map(fix => fix.virtual_error?.spatial_m).filter(Number.isFinite);
  const arrivals = rows.flatMap(row => row.arrival_errors_ns ?? []).map(row => row.error_ns);
  function percentile(values, fraction) {
    const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
    return sorted[Math.ceil(sorted.length * fraction) - 1] ?? null;
  }
  const percentiles = values => ({ p50: percentile(values, 0.5), p95: percentile(values, 0.95), max: percentile(values, 1) });
  const report = {
    diagnostic: true, provenance: "derived", mode, antenna, timing, hfss: trial.hfss, anchor_utc: trial.anchorUtc,
    front_end: useHfssThrough ? calculateSimulationCore("ku_frontend_info", {}) : null,
    adc_rate_hz: trial.clock.sample_rate_hz, replay_start_wall_utc: new Date(replayStart).toISOString(),
    preparation_ms: paced ? replayStart - preparationStart : null,
    transmit_hz: 5, emitted_intervals: total, data_duration_s: total / 5,
    workers: parallel, wasm_sha256: createHash("sha256").update(wasm).digest("hex"),
    configured_emitters: trial.emitters, verified_intervals: rows.filter(row => row.groups.length).length,
    fix_intervals: rows.filter(row => row.groups.some(group => group.status === "available")).length,
    unique_satellite_fixes: fixes.length,
    published_satellite_fixes: published.length,
    capture_ms: percentiles(published.map(g => g.capture_ms)),
    queue_ms: percentiles(rows.map(r => r.queue_ms)),
    receive_ms: percentiles(rows.map(r => r.receive_ms)),
    geometry_ms: percentiles(rows.map(r => r.geometry_ms)),
    observed_to_solve_ms: percentiles(fixes.map(g => g.observed_to_solve_ms)),
    observed_to_publish_ms: percentiles(published.map(g => g.observed_to_publish_ms)),
    antenna_error_rms_m: errors.length ? Math.hypot(...errors) / Math.sqrt(errors.length) : null,
    antenna_error_p95_m: percentile(errors, 0.95),
    matched_simulated_arrivals: arrivals.length,
    arrival_error_rms_ns: arrivals.length ? Math.hypot(...arrivals) / Math.sqrt(arrivals.length) : null,
    arrival_error_abs_p95_ns: percentile(arrivals.map(Math.abs), 0.95),
    decoded_blocks_per_wall_second: 1000 * rows.filter(row => Number.isFinite(row.decode_ms)).length / wallMs,
    wall_ms: wallMs, decode_ms: percentiles(rows.map(r => r.decode_ms)),
    submit_to_result_ms: percentiles(rows.map(r => r.submit_to_result_ms)),
    fixes_by_observed_deadline: Object.fromEntries([1, 3, 5].map(s => [s, paced
      ? fixes.filter(g => g.observed_to_solve_ms <= s * 1000).length
      : rows.filter(r => r.submit_to_result_ms <= s * 1000 && r.groups.some(g => g.status === "available")).length])),
    timing_scope: paced
      ? "Buffered virtual ADC delivered at 5 Hz. Observation-to-publication includes capture span, dispatch, waveform decoding and position solve. Virtual RF synthesis precedes the replay clock."
      : "Unpaced offline input. Submit-to-result includes queue and decode from ADC submission. Deadlines are host processing durations.",
    epochs: rows,
  };
  if (output) await writeFile(output, JSON.stringify(report, null, 2) + "\n");
  else process.stdout.write(JSON.stringify(report, null, 2) + "\n");
}
