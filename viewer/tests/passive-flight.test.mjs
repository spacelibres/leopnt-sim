import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { loadOrbitIndex } from "../web/reports/archived-replay.mjs";
import { code5TransmitterInput } from "../web/reports/code5-port.mjs";
import { passiveFlightWindows, preparePassiveFlight, scorePassiveGroup } from "../web/reports/passive-flight.mjs";
import { passiveQueue } from "../web/reports/passive-queue.mjs";
import { decodePassiveFlight } from "../web/reports/passive-receive.mjs";
import { passiveRangeFit } from "../web/reports/passive-fit.mjs";
import { passivePlaybackTime, passiveTimelineFrame } from "../web/reports/passive-timeline.mjs";
import { calculateSimulationCore } from "../web/reports/navigation-core.mjs";

test("the 600-second schedule keeps one sample clock across ten OCM arcs", async () => {
  const file = new URL("../web/reports/overlap-flight.json", import.meta.url);
  const base = JSON.parse(await readFile(file));
  const anchors = base.epochs.map(e => e.utc);
  const schedule = anchors_utc => calculateSimulationCore("passive_schedule", { anchors_utc });
  const plan = schedule(anchors);
  assert.equal(plan.windows, 3000);
  assert.equal(plan.arcs.length, 10);
  const first = calculateSimulationCore("passive_cadence", { anchor_utc: anchors[0], windows: 300 });
  const next = calculateSimulationCore("passive_cadence", { anchor_utc: anchors[1], windows: 300 });
  assert.equal(plan.adc_gps_origin_ns, first.adc_gps_origin_ns);
  const join = plan.arcs[1].sample_offset + next.emissions[0].transmit_sample;
  assert.equal(join - first.emissions.at(-1).transmit_sample, plan.period_samples);
  const tickNs = 1_000_000_000n / BigInt(plan.sample_rate_hz);
  assert.equal(BigInt(plan.adc_gps_origin_ns) + BigInt(join) * tickNs,
    BigInt(next.adc_gps_origin_ns) + BigInt(next.emissions[0].transmit_sample) * tickNs);
  assert.equal(plan.end_sample - plan.first_transmit_sample, 600 * plan.sample_rate_hz);
  assert.throws(() => schedule(anchors.slice(0, 10)), /11 个 OCM 锚点/);
  const skipped = anchors.with(5, anchors[6]);
  assert.throws(() => schedule(skipped), /连续相隔 60 秒/);
});

test("the passive playhead follows the ADC clock through the final deadline", () => {
  assert.deepEqual(passivePlaybackTime(60, 70, null, 500, null, 1000), { time: 60, atEnd: false });
  assert.deepEqual(passivePlaybackTime(60, 70, 1000, 3500, null, 1000), { time: 62.5, atEnd: false });
  assert.deepEqual(passivePlaybackTime(60, 70, 1000, 12500, 11400, 1000), { time: 70.4, atEnd: true });
});

test("live replay withholds future fixes and leaves gaps for windows without a publishable result", () => {
  const a = { time: 60.0, position: [0, 0, 0] };
  const b = { time: 60.2, position: [1, 0, 0] };
  const d = { time: 60.6, position: [3, 0, 0] };
  const windows = [
    { id: 0, fix: a, availableAt: 60.4 },
    { id: 1, fix: b, availableAt: 60.7 },
    { id: 2, status: "underdetermined", availableAt: 60.9 },
    { id: 3, fix: d, availableAt: 61.1 },
  ];
  const view = time => passiveTimelineFrame(windows, time, null, 1);
  assert.equal(view(60.3).fix, null);
  assert.equal(view(60.4).fix, a);
  assert.equal(view(60.75).fix, b);
  assert.equal(view(60.95).fix, null);
  assert.equal(view(60.95).current.status, "underdetermined");
  assert.deepEqual(view(61.2).segments, [[a.position, b.position]]);
  const pointOnly = passiveTimelineFrame(windows, 61.2, null, 1, false);
  assert.equal(pointOnly.fix, d);
  assert.deepEqual(pointOnly.segments, []);
  assert.equal(view(61.7).fix, null);
  assert.equal(passiveTimelineFrame(windows, 60, 0, 1).fix, a);
});

test("eight simulated Ku emissions yield distinct ranges from the ADC", async () => {
  const root = new URL("../web/reports/", import.meta.url);
  const read = name => readFile(new URL(name, root));
  const [base, log, orbit] = await Promise.all([
    read("overlap-flight.json").then(JSON.parse),
    read("four-code5-diagnostic.json").then(JSON.parse),
    loadOrbitIndex(async name => new Response(await read(name))),
  ]);
  const source = code5TransmitterInput(log);
  await assert.rejects(preparePassiveFlight(base, orbit, source, 16, { satellites: 9 }), /容量/);
  const trial = await preparePassiveFlight(base, orbit, source, 16, { satellites: 8 });
  assert.equal(trial.emitters.length, 8);
  assert.equal(new Set(trial.emitters.map(emitter => emitter.object)).size, 8);
  const block = await trial.transmit(15);
  assert.equal(block.simulated_emitters, 8);
  const group = decodePassiveFlight(block.bytes, block.first_sample, trial.clock).groups[0];
  assert.equal(group.status, "available");
  assert.equal(group.used.length, 8);
  assert.deepEqual(group.observations.map(row => row.fleet_number).sort((a, b) => a - b), [0, 1, 2, 3, 4, 5, 6, 7]);
});

test("passive acquisition advances with a busy decoder and stale results stay unpublished", () => {
  const queue = passiveQueue(1000, 2);
  for (let i = 0; i < 3; i++) {
    const input = queue.add({ id: i, readyAt: i * 200 }, i * 200);
    assert.equal(input.accepted, true);
    assert.deepEqual(input.dropped.map(job => job.id), i === 2 ? [0] : []);
  }
  const next = queue.take(1250);
  assert.deepEqual(next.expired.map(job => job.id), [1]);
  assert.equal(next.job.id, 2);
  assert.equal(queue.admit(100, 100, 1250), "expired");
  assert.equal(queue.admit(300, 1140, 1250), "published");
  assert.equal(queue.admit(299, 1135, 1250), "older");
});

test("the Ku joint fit uses only decoded epochs at or before its terminal observation", async () => {
  const file = new URL("../../docs/PASSIVE_FLIGHT_V0.0.4.json", import.meta.url);
  const report = JSON.parse(await readFile(file));
  const group = step => report.epochs[step].groups[0];
  const fit = passiveRangeFit(false);
  for (const step of [0, 1, 2]) assert.equal(fit(step, group(step)).solution, undefined);
  fit(5, group(5));
  const older = fit(4, { ...group(4), position_ecef_m: null });
  assert.deepEqual(older.cycles, [2, 3, 5]);
  assert.equal(older.solution.status, "available");
  assert.equal(older.solution.observation_step, 4);
  assert.equal(older.solution.rank, 6);
  assert.ok(Number.isFinite(older.solution.latest_clock_bias_m));
  assert.equal(fit(6, { ...group(6), observations: [] }).solution, undefined);

  const noCausalSeed = passiveRangeFit(false);
  noCausalSeed(5, group(5));
  assert.match(noCausalSeed(4, { ...group(4), position_ecef_m: null }).reason, /更早的卫星定位初值/);
});

test("Ku moving methods apply their distinct window policies to the same decoded ranges", async () => {
  const file = new URL("../../docs/PASSIVE_FLIGHT_V0.0.4.json", import.meta.url);
  const { epochs } = JSON.parse(await readFile(file));
  const steps = epochs.map((_, index) => index);
  const replay = (method, selected = steps) => {
    const fit = passiveRangeFit(false, method);
    return selected.map(step => fit(step, epochs[step].groups[0]));
  };
  for (const method of ["joint", "robust", "quality", "quality-recovery", "screen", "age", "screen-age", "adaptive"]) {
    const results = replay(method);
    assert.ok(results.some(row => row.solution?.status === "available"), method);
    const last = results.at(-1);
    assert.equal(last.solution.observation_step, steps.at(-1), method);
    assert.ok(last.cycles.every(cycle => cycle <= steps.length), method);
  }
  assert.ok(replay("robust").some(row => row.solution?.downweighted_observations > 0));
  assert.equal(replay("quality").at(-1).qualityEstimator, "weighted");
  assert.ok(replay("quality").at(-1).qualityFactors.some(([, factors]) => factors.applied < 1));
  assert.ok(replay("adaptive").some(row => row.solution?.window_s === 3));
  for (const method of ["age", "screen-age"]) {
    const weights = replay(method).at(-1).solution.epoch_weights.map(([, weight]) => weight);
    assert.ok(weights[0] < weights.at(-1));
    assert.equal(weights.at(-1), 1);
  }
  for (const method of ["screen", "screen-age"]) {
    const excluded = replay(method).find(row => row.solution?.screening === "rejected_current");
    assert.ok(excluded, method);
    assert.equal(excluded.solution.position_ecef_m, null);
  }
  const missing = [0, 1, 2, 3, 7];
  assert.equal(replay("quality", missing).at(-1).solution.position_ecef_m, null);
  const recovered = replay("quality-recovery", missing).at(-1);
  assert.equal(recovered.solution.window_s, 1.6);
  assert.equal(recovered.solution.status, "available");
  assert.ok(recovered.recoveryTrigger);
  assert.deepEqual(recovered.cycles, [1, 2, 3, 4, 8]);
});

test("5 Hz pilot detection uses absolute ADC samples and decoded subsecond transmit time", async () => {
  const root = new URL("../web/reports/", import.meta.url);
  const read = name => readFile(new URL(name, root));
  const [base, log, orbit] = await Promise.all([
    read("overlap-flight.json").then(JSON.parse),
    read("four-code5-diagnostic.json").then(JSON.parse),
    loadOrbitIndex(async name => new Response(await read(name))),
  ]);
  const trial = await preparePassiveFlight(base, orbit, code5TransmitterInput(log), passiveFlightWindows);
  const first = await trial.transmit(0);
  const second = await trial.transmit(1);
  assert.equal(second.through_sample - first.through_sample, 50_000_000);
  const result = decodePassiveFlight(second.bytes, second.first_sample, trial.clock);
  assert.equal(result.groups.length, 1);
  const received = result.groups[0];
  assert.equal(received.utc, "2026-11-30T13:09:42.200000000Z");
  assert.equal(received.observations.length, 5);
  assert.equal(received.rank, 4);
  assert.equal(received.status, "available");
  assert.deepEqual(received.used.toSorted(), received.observations.map(o => o.name).toSorted());
  assert.ok(received.observations.every(o => Number.isFinite(o.pss_score) && o.pss_score > 0));
  assert.ok(received.observations.every(o => Number.isFinite(o.single_residual_m)));
  const reference = JSON.parse(await readFile(new URL("../../docs/PASSIVE_FLIGHT_V0.0.4.json", import.meta.url))).epochs[1];
  const receipt = group => group.observations.map(o =>
    [o.fleet_number, o.receive_sample, o.allocation_sha256]).sort((a, b) => a[0] - b[0]);
  assert.equal(result.sha512, reference.adc_sha512);
  assert.deepEqual(receipt(received), receipt(reference.groups[0]));
  assert.ok(scorePassiveGroup(received, trial.antennaTruth)?.error.spatial_m < 10);

  const fullWave = await preparePassiveFlight(base, orbit, code5TransmitterInput(log), passiveFlightWindows, { useHfss: true });
  const withHfss = await fullWave.transmit(1);
  const changed = decodePassiveFlight(withHfss.bytes, withHfss.first_sample, fullWave.clock);
  assert.notEqual(changed.sha512, result.sha512);
  assert.equal(withHfss.hfss_links.length, 5);
  assert.equal(changed.groups[0].status, "available");
  assert.deepEqual(receipt(changed.groups[0]), receipt(received));

  const fractional = await preparePassiveFlight(base, orbit, code5TransmitterInput(log), passiveFlightWindows, {
    useHfss: true, timing: "fractional",
  });
  const subAdc = await fractional.transmit(1);
  const sub = decodePassiveFlight(subAdc.bytes, subAdc.first_sample, fractional.clock);
  assert.notEqual(sub.sha512, changed.sha512);
  assert.equal(sub.groups[0].status, "available");
  const expected = new Map(subAdc.timing_links.map(link => [link.allocation_sha256, link.continuous_arrival_sample]));
  assert.equal(sub.groups[0].observations.length, 5);
  for (const observation of sub.groups[0].observations) {
    const arrivalError = observation.receive_sample - expected.get(observation.allocation_sha256) + observation.receive_sample_fraction;
    assert.ok(Math.abs(arrivalError) < 0.25);
  }
});
