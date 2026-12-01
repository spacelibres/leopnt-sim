// Exercise the same whole-window dynamic Code 5 path as the browser.
// Use the bundled OCM and diagnostic allocations. All position errors compare
// to the simulated phase center, and all wall timings describe this Node run.
import { readFile } from "node:fs/promises";
import { createHash } from "node:crypto";
import { cpus, platform } from "node:os";
import { mountedModel } from "../viewer/web/reports/antenna-fem.mjs";
import { dynamicMission } from "../viewer/web/reports/airframe.mjs";
import { loadOrbitIndex } from "../viewer/web/reports/archived-replay.mjs";
import {
  code5PortSettings, code5TransmitterInput, compareCode5Simulation, generateCode5Port,
} from "../viewer/web/reports/code5-port.mjs";
import { scheduleFlightEpoch } from "../viewer/web/reports/dynamic-selection.mjs";
import { code5FlightEvidence, runEarthFlight } from "../viewer/web/reports/earth-flight.mjs";
import { mission, scenario } from "../viewer/web/reports/flight-model.mjs";
import { decodeRecording } from "../viewer/web/reports/iq-receiver.mjs";
import { mountAtDelay } from "../viewer/web/reports/light-time.mjs";
import { solveEarthEpoch, tangentFrame } from "../viewer/web/reports/navigation.mjs";
import { flightSeconds, taiNanoseconds } from "../viewer/web/reports/ocm-clock.mjs";

const reports = new URL("../viewer/web/reports/", import.meta.url);
const bytesAt = name => readFile(new URL(name, reports));
const jsonAt = async name => JSON.parse(await bytesAt(name));

const [base, log, wasm] = await Promise.all([
  jsonAt("overlap-flight.json"),
  jsonAt("four-code5-diagnostic.json"),
  bytesAt("browser-receiver.wasm"),
]);
const count = process.argv[2] === undefined ? base.epochs.length : Number(process.argv[2]);
if (!Number.isInteger(count) || count < 1 || count > base.epochs.length || process.argv.length > 3)
  throw Error("Supply an epoch count between 1 and " + base.epochs.length);
const diagnostics = [1, 2, 3, 4, 5];
const windowsS = [1, 3, 5];
const calibration = code5PortSettings;
const source = code5TransmitterInput(log);
const templates = source.snapshots[0].channels;
const mod = await WebAssembly.compile(wasm);
const catalogue = await loadOrbitIndex(async name => new Response(await bytesAt(name)));
if (!catalogue) throw Error("Missing verified OCM catalogue");

const aircraft = dynamicMission(mission(scenario), {
  hubKg: 1, hubSideM: 0.2, armKg: 0.08, armM: 0.36, motorKg: 0.06, maxThrustN: 9,
  yawMomentM: 0.025, positionRate: 1, attitudeRate: 7,
  gustStartS: 59, gustDurationS: 4, gustPeakN: 3,
});
const antenna = mountedModel(calibration.antenna);
const frame = tangentFrame(base.anchor_ecef_m);
const epochs = base.epochs.slice(0, count);
const flightData = {
  ...base, dynamicSelection: true, code5Emitters: null, sources: [...base.sources],
  epochs: structuredClone(epochs),
};
const captures = new Map();
let { result: flight, trajectory } = runEarthFlight(flightData, aircraft, antenna, calibration, captures);
let previous = [], previousDecoded = null;
const observationsByEpoch = [];
const logRows = [];

for (const [i, raw] of epochs.entries()) {
  const before = flight[i];
  const started = performance.now();
  const selection = await scheduleFlightEpoch({
    catalogue, base, raw, frame, mount: before.mount, model: antenna,
    mountAt: mountAtDelay(trajectory, before.t, aircraft.duration),
    templates, previous, previousDecoded,
  });
  const selectedAt = performance.now();
  if (selection.assignments.length === 0)
    throw Error("No eligible diagnostic transmitters at " + raw.utc);
  for (const {source: orbit, position, velocity} of selection.selected) {
    if (!flightData.sources.some(s => s.object === orbit.object)) flightData.sources.push(orbit);
    flightData.epochs[i].positions_ecef_m[orbit.object] = position;
    flightData.epochs[i].velocities_ecef_m_s[orbit.object] = velocity;
  }
  const synthesized = await generateCode5Port(mod, source, flightData, calibration, {
    utc: raw.utc, aperture: {...before.aperture, links: selection.links},
    templateAssignments: selection.assignments,
  });
  const synthesizedAt = performance.now();
  const rawIq = new Uint8Array(await synthesized.iq.arrayBuffer());
  const decoded = await decodeRecording({
    module: mod, compareDwells: false,
    metadataFilename: synthesized.meta.name, metadataBytes: await synthesized.meta.arrayBuffer(),
    filename: synthesized.iq.name, size: rawIq.length,
    read: (start, size) => rawIq.subarray(start, start + size),
  });
  const decodedAt = performance.now();
  const evidence = code5FlightEvidence(decoded, raw.utc);
  evidence.simulationCheck = compareCode5Simulation(decoded, synthesized.reference);
  evidence.modelEmitters = new Set(synthesized.modelEmitters);
  const observationReadyMs = performance.now() - started;
  captures.set(raw.utc, evidence);

  ({ result: flight, trajectory } = runEarthFlight(
    flightData, aircraft, antenna, calibration, captures,
    { prefix: flight.slice(0, i), trajectory },
  ));
  const finishedAt = performance.now();
  const step = flight[i];
  previous = selection.assignments;
  previousDecoded = step.allDecodedObjectsMatched ? step.decodedObjects : null;
  const receiver = synthesized.reference.phase_center_ecef_m;
  const ranges = evidence.observations.toSorted((a, b) => a.fleet_number - b.fleet_number);
  const flightOffsetS = flightSeconds(taiNanoseconds(raw.utc) - taiNanoseconds(epochs[0].utc));
  const elapsedMs = finishedAt - started;
  observationsByEpoch.push({ utc: raw.utc, flightOffsetS, ranges, receiver, observationReadyMs, evidence });

  logRows.push({
    utc: raw.utc, flight_s: before.t, simulated: true,
    emitted_fleets: selection.assignments.length, independently_ranged_fleets: ranges.length,
    solution_status: step.solution.status, rank: step.solution.rank,
    simulated_window_closed_s: step.availableAt, simulated_flight_controller_update_s: step.appliedAt,
    antenna_position_error_m: errorAt(step.solution, receiver),
    dataset_sha512: evidence.dataset_sha512, metadata_sha256: evidence.metadata_sha256,
    selected_ms: selectedAt - started, synthesized_ms: synthesizedAt - selectedAt,
    decoded_ms: decodedAt - synthesizedAt, validated_and_applied_ms: finishedAt - decodedAt,
    wall_total_ms: elapsedMs,
  });
  process.stderr.write("Validated diagnostic epoch " + (i + 1) + "/" + epochs.length + " " + raw.utc + "\n");
}

function errorAt(solution, receiver) {
  return solution.position_ecef_m && receiver
    ? Math.hypot(...solution.position_ecef_m.map((x, j) => x - receiver[j])) : null;
}

function timing(values) {
  if (!values.length) return { p50: null, p95: null };
  const sorted = values.toSorted((a, b) => a - b);
  return { p50: sorted[Math.ceil(0.50 * sorted.length) - 1], p95: sorted[Math.ceil(0.95 * sorted.length) - 1] };
}

const byFleet = observationsByEpoch.flatMap(e => diagnostics.map(target => {
  const ranges = e.ranges.slice(0, target);
  const enough = e.ranges.length >= target;
  const started = performance.now();
  const result = enough
    ? solveEarthEpoch(e.utc, ranges, frame, true, null, e.evidence.h3Packets)
    : null;
  const solverMs = enough ? performance.now() - started : null;
  return {
    utc: e.utc, target, eligible: enough, diagnostic: true,
    status: result?.status ?? "unavailable",
    rank: result?.rank ?? null,
    condition_number: result?.condition_number ?? null,
    observable_condition_number: result?.observable_condition_number ?? null,
    uncertainty_axes_m: result?.uncertainty.axes ?? [],
    observable_modes: result?.uncertainty.observable_modes_ecef ?? [],
    missing_inputs: result?.missing_inputs ?? ["sufficient_independent_verified_fleets"],
    reason: result?.reason ?? "Fewer independently verified ranges than requested",
    error_m: result ? errorAt(result, e.receiver) : null,
    simulated_capture_s: e.evidence.acquisition_duration_s,
    result_wall_ms: result?.status === "available" ? e.observationReadyMs + solverMs : null,
    solver_ms: solverMs,
  };
}));

const matrix = windowsS.flatMap(seconds => diagnostics.map(target => {
  const entries = byFleet.filter(e => e.target === target && e.simulated_capture_s <= seconds);
  const fixes = entries.filter(e => e.result_wall_ms !== null);
  const errors = fixes.map(e => e.error_m).filter(Number.isFinite);
  return {
    observation_window_s: seconds, target_fleets: target, tests: entries.length,
    eligible: entries.filter(e => e.eligible).length, unique_fixes: fixes.length,
    fixes_within_wall_deadline: fixes.filter(e => e.result_wall_ms <= seconds * 1000).length,
    first_fix_wall_ms: timing(fixes.map(e => e.result_wall_ms)),
    solver_wall_ms: timing(entries.map(e => e.solver_ms).filter(Number.isFinite)),
    error_rms_m: errors.length ? Math.sqrt(errors.reduce((sum, e) => sum + e * e, 0) / errors.length) : null,
  };
}));

const gaps = observationsByEpoch.slice(1).map((e, i) => e.flightOffsetS - observationsByEpoch[i].flightOffsetS);
if (gaps.some(gap => gap <= Math.max(...windowsS)))
  throw Error("The one-epoch-per-window benchmark requires archived epochs spaced beyond the deadlines");

console.log(JSON.stringify({
  diagnostic: true,
  provenance: "derived",
  scenario: "overlap-flight.json with dynamic selection and whole-window Code 5 reception",
  wasm_sha256: createHash("sha256").update(wasm).digest("hex"),
  source_epoch_gap_min_s: gaps.length ? Math.min(...gaps) : null,
  window_policy: "Anchored at each exact supplied OCM epoch. No second OCM epoch in any 1/3/5 s window. Missing fleets are unavailable.",
  subset_policy: "Keep the first N independently verified ranges ordered by decoded fleet ID. RF and IQ stages are shared for a given capture.",
  wall_timing_policy: "Node wall clock, after module compilation and orbit index load. Includes selection, synthesis, decoding, evidence checks and trajectory update. No real receiver, browser drawing or hardware availability inferred.",
  environment: {node: process.version, platform: platform(), cpu: cpus()[0]?.model ?? null},
  stages_p50_p95_ms: Object.fromEntries(
    ["selected_ms","synthesized_ms","decoded_ms","validated_and_applied_ms","wall_total_ms"]
      .map(key => [key, timing(logRows.map(r => r[key]))])),
  epochs: logRows, subsets: byFleet, window_comparison: matrix,
}, null, 2));
