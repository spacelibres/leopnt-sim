"""Recheck the switchback from saved serial bytes, commands and consumer logs."""

import json
from hashlib import sha256
from pathlib import Path
import struct
import sys

from bench import BASE_BAUD, CFG_PRT, EXE, NAV_SOL, PERIODS, TEST_BAUD, dump, frames, run_json
from nav_sol_aba import CFG_MSG, CFG_RATE


def load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def checked_replies(root, exchanges):
    logs = {}
    for row in exchanges:
        filename = row["reply_file"]
        payload = (root / filename).read_bytes()
        if sha256(payload).hexdigest() != row["sha256"] or len(payload) != row["bytes"]:
            raise RuntimeError(f"damaged command-reply archive {filename}")
        logs[filename.split("-", 1)[1].removesuffix(".bin")] = list(frames(payload))
    return logs


def uart(log):
    return {str(payload[0]): payload.hex() for kind, payload in log if kind == CFG_PRT and len(payload) == 8}


def check_profile(logs, prefix, expected, rate):
    def responses(kind):
        reply = logs.get(prefix + "-" + kind + "-retry", logs[prefix + "-" + kind])
        return reply

    reported = {payload[:2].hex(): int.from_bytes(payload[2:], "little")
                for kind, payload in responses("messages") if kind == CFG_MSG and len(payload) == 4}
    if reported != expected:
        raise RuntimeError(f"wrong output-profile readback for {prefix}")
    if [payload.hex() for kind, payload in responses("rate") if kind == CFG_RATE and len(payload) == 4] != [rate]:
        raise RuntimeError(f"wrong navigation-rate readback for {prefix}")


def score(root, session, tag):
    arm_root = root / tag
    capture = arm_root / "live-COM3.bin"
    trace = arm_root / "consumer.jsonl"
    recorded = session["arms"][tag]
    result = run_json([EXE, "--audit-nav-sol-publication", capture, trace], timeout=15)
    old_result = load(arm_root / "publication-audit.json")
    if (result["matches"] != old_result["matches"]
            or result["consumer_trace_sha256"] != recorded["trace_sha256"]
            or result["serial_capture"]["capture_sha256"] != recorded["capture"]["capture_sha256"]
            or result["serial_capture"]["receipts_sha256"] != recorded["capture"]["receipts_sha256"]):
        raise RuntimeError(f"archived position or timing disagreement for {tag}")
    serial = run_json([EXE, "--probe-gnss", capture], timeout=15)
    nmea = serial["nmea"]["valid_sentences"]
    if not nmea or any(not key.endswith("GST") for key in nmea):
        raise RuntimeError(f"the recorded NMEA stream for {tag} was not GST-only")
    rolling = result["rolling_delivery_comparison"]
    if rolling is None or rolling != recorded["rolling"]:
        raise RuntimeError(f"rolling delivery evidence missing or changed for {tag}")
    total = rolling["complete_window_start_count"]
    both = rolling["both_covered_start_count"]
    classified = sum(rolling[key] for key in rolling if key.endswith("_start_count")
                     and key != "complete_window_start_count")
    if classified != total or recorded["planned_windows"] != PERIODS:
        raise RuntimeError(f"inconsistent coverage denominator for {tag}")
    ticks = [int(row["serial_read_host_tick"]) for row in result["matches"]]
    intervals = sorted(after - before for before, after in zip(ticks, ticks[1:]))
    if not intervals or intervals[0] < 0:
        raise RuntimeError(f"insufficient ordered matched serial receipts for {tag}")
    frequency = int(result["serial_capture"]["ticks_per_second"])
    interval_p95 = intervals[(len(intervals) * 95 + 99) // 100 - 1]
    return {
        **recorded, "raw_checksum_valid_gst": sum(nmea.values()),
        "guaranteed_serial_coverage_percent": 100 * (both + rolling["upstream_only_start_count"]) / total,
        "guaranteed_consumer_coverage_percent": 100 * (both + rolling["downstream_only_start_count"]) / total,
        "indeterminate_window_start_percent": 100 * rolling["indeterminate_start_count"] / total,
        "matched_serial_interval_p95_ms": [1000 * (interval_p95 + bound) / frequency for bound in (-1, 1)],
    }


def main(root, report):
    session = load(root / "session.json")
    baseline = load(root / "baseline.json")
    if not session["independent_restore_verified"] or baseline != session["baseline"]:
        raise RuntimeError("restoration evidence missing")
    logs = checked_replies(root, session["exchanges"])
    if uart(logs["original-uart"]) != baseline["uart"] or uart(logs["restored-independent-uart"]) != baseline["uart"]:
        raise RuntimeError("original and restored UART readbacks are different")
    messages = {key.replace("/", ""): value for key, value in baseline["messages"].items()}
    check_profile(logs, "original-profile", messages, baseline["rate_payload_hex"])
    check_profile(logs, "restored-independent-profile", messages, baseline["rate_payload_hex"])
    trial_messages = dict.fromkeys(messages, 0)
    trial_messages.update({bytes(NAV_SOL).hex(): 1, "4e07": 1})
    trial_rate = struct.pack("<H", 200).hex() + baseline["rate_payload_hex"][4:]
    arms = {}
    for tag, baud in [("a1", BASE_BAUD), ("b", TEST_BAUD), ("a2", BASE_BAUD)]:
        intended = {**baseline["uart"], "0": baseline["uart"]["0"][:8] + struct.pack("<I", baud).hex()}
        if uart(logs[tag + "-uart"]) != intended:
            raise RuntimeError(f"hardware UART readback differs from {tag} trial")
        check_profile(logs, tag + "-profile", trial_messages, trial_rate)
        arms[tag] = score(root, session, tag)
    result = {"scope": "actual_local_com3_switchback", "evidence_directory": str(root), "baseline": baseline,
              "independent_restore_verified": True, "arms": arms, "receiver_internal_completion": None,
              "fused_hardware_publication": None}
    dump(report, result)
    for tag, arm in arms.items():
        print(tag, arm["baud_bits_per_s"], "bit/s,", arm["matched_fixes"], "matched,",
              f"serial {arm['guaranteed_serial_coverage_percent']:.4f}%,",
              f"consumer {arm['guaranteed_consumer_coverage_percent']:.4f}%,",
              "read-to-consumer P95", arm["serial_read_to_consumer_p95_ms"], "ms")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
