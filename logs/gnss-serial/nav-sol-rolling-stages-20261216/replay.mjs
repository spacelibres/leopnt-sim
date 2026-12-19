import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const single = "logs/imu/host-receipts-bench-20261216/live-nav-sol-publication/20261215T174512524734Z/";
const fanout = "logs/gnss-serial/live-5hz-fanout-20261216/20261215T193332360670Z/";
const output = "target/nav-sol-rolling-stages-20261216/";
const executable = "target/debug/starlink-attitude.exe";
const windowClasses = [
  "both_covered_start_count",
  "upstream_only_start_count",
  "downstream_only_start_count",
  "both_empty_start_count",
  "indeterminate_start_count",
];
const read = path => JSON.parse(readFileSync(path, "utf8"));
const run = (capture, trace) => JSON.parse(execFileSync(executable, [
  "--audit-nav-sol-publication", capture, trace,
], { windowsHide:true, timeout:30_000, maxBuffer:4 * 1024 * 1024 }));

function measure(directory, name, archive, expectedMatches) {
  const capture = directory + "live-COM3.bin";
  const trace = directory + name + ".jsonl";
  const report = run(capture, trace);
  const previous = read(directory + archive);
  assert.equal(report.matched_fixes, expectedMatches);
  for (const key of ["consumer_trace_sha256", "matched_fixes", "p95_serial_read_to_native_consumer_ms"]) {
    assert.deepEqual(report[key], previous[key], key);
  }
  for (const [index, archivedRow] of previous.matches.entries()) {
    for (const [key, value] of Object.entries(archivedRow)) {
      assert.deepEqual(report.matches[index][key], value, `${name} match ${index} ${key}`);
    }
  }
  const rolling = report.rolling_delivery_comparison;
  assert.equal(report.rolling_delivery_unavailable_reason, null);
  assert.equal(rolling.rolling_window_ns, 200_000_000);
  assert.equal(windowClasses.reduce((sum, key) => sum + rolling[key], 0), rolling.complete_window_start_count);
  const downstreamEmpty = rolling.both_empty_start_count + rolling.upstream_only_start_count;
  return {
    capture, trace, capture_sha256: report.serial_capture.capture_sha256,
    serial_receipts_sha256: report.serial_capture.receipts_sha256,
    consumer_trace_sha256: report.consumer_trace_sha256, matched_fixes: report.matched_fixes,
    rolling, both_empty_share_of_certain_consumer_empty: rolling.both_empty_start_count / downstreamEmpty,
  };
}

const normal = [
  measure(single, "native-consumer", "publication-audit.json", 150),
  ...["native-1", "native-2", "native-3", "native-4"]
    .map(name => measure(fanout, name, name + ".audit.json", 125)),
];
for (const arm of normal) assert.ok(arm.both_empty_share_of_certain_consumer_empty > 0.85);
const perturbation = measure(fanout, "perturbed", "perturbed.audit.json", 100);
assert.ok(perturbation.rolling.upstream_only_start_count > 0.2 * perturbation.rolling.complete_window_start_count);

mkdirSync(output, { recursive:true });
const original = readFileSync(fanout + "native-1.jsonl", "utf8").trim().split(/\r?\n/);
const firstFix = original.findIndex(line => line.includes('"outcome":"new_source_epoch"'));
assert.ok(firstFix > 0);
const one = output + "single-receipt.jsonl";
writeFileSync(one, [original[0], original[firstFix], original.at(-1)].join("\n") + "\n");
const short = run(fanout + "live-COM3.bin", one);
assert.equal(short.matched_fixes, 1);
assert.equal(short.rolling_delivery_comparison, null);
assert.equal(short.rolling_delivery_unavailable_reason, "no_complete_window_within_both_verified_receipt_spans");

const wrong = output + "mismatched-position.jsonl";
const corruptedRow = JSON.parse(original[firstFix]);
const corruptedFix = JSON.parse(corruptedRow.received_event_payload_json);
corruptedFix.fix.position_ecef_m[0] += 1;
corruptedRow.received_event_payload_json = JSON.stringify(corruptedFix);
original[firstFix] = JSON.stringify(corruptedRow);
writeFileSync(wrong, original.join("\n") + "\n");
const rejected = run(fanout + "live-COM3.bin", wrong);
assert.equal(rejected.matched_fixes, 124);
assert.equal(rejected.rolling_delivery_comparison, null);
assert.equal(rejected.rolling_delivery_unavailable_reason, "consumer_fix_binding_failed");

const results = {
  scope: "archived_same_host_serial_read_and_verified_native_consumer_receipts",
  normal, paused_and_reconnected_consumer: perturbation,
  synthetic_negative_controls: {
    single_receipt: short.rolling_delivery_unavailable_reason,
    mismatched_position: rejected.rolling_delivery_unavailable_reason,
  },
  receiver_internal_completion: null, fused_hardware_publication: null,
};
writeFileSync(output + "comparison.json", JSON.stringify(results, null, 2) + "\n");
