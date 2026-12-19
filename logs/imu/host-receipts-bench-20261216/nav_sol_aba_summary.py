"""Score upper/lower stages from the actual same-host GNSS bench receipts."""

import calendar
from fractions import Fraction
from hashlib import sha256
import json
from pathlib import Path
import re
import sys

from nav_sol_aba import frames, NAV_SOL


def percentile(values, percent):
    ordered = sorted(values)
    return ordered[(percent * len(ordered) + 99) // 100 - 1] if ordered else None


def utc_nanoseconds(value):
    match = re.fullmatch(r"(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,9}))?Z", value)
    if not match:
        raise ValueError(f"unsupported receiver epoch {value!r}")
    year, month, day, hour, minute, second = map(int, match.groups()[:6])
    if second >= 60:
        raise ValueError("the trial could not score a UTC leap-second crossing")
    whole = calendar.timegm((year, month, day, hour, minute, second))
    return whole * 10**9 + int((match[7] or "").ljust(9, "0"))


def covered_ticks(ticks, start, end, period):
    merged_end = start
    covered = 0
    for tick in sorted(ticks):
        left = max(start, tick, merged_end)
        right = min(end, tick + period)
        if left < right:
            covered += right - left
            merged_end = right
    return covered


def verify_gnss_frame_ticks(root, tag, audit):
    source = root / f"{tag}-COM3.bin"
    data = source.read_bytes()
    receipts = source.with_suffix(".bin.receipts.jsonl").read_text(encoding="utf-8").splitlines()
    reads = [row for row in map(json.loads, receipts) if row["event"] == "read"]
    expected = audit["gnss_attitude_receipt_clock"]["inputs"][0]
    assert sha256(data).hexdigest() == expected["capture_sha256"]
    for fix in audit["fixes"]:
        frame = fix["position_frame"]
        end = frame["source_byte_end"]
        batch = next(row for row in reads if int(row["byte_offset"]) < end <= int(row["byte_offset"]) + row["length"])
        assert batch["host_monotonic_tick"] == frame["host_receipt_tick"]
        if audit["receiver_format"] == "casic-nav-sol":
            assert end >= 82
            decoded = list(frames(data[end - 82:end]))
            assert len(decoded) == 1 and decoded[0][0] == NAV_SOL
            assert frame["host_receipt_tick"] == fix["evidence_ready_host_tick"]
        else:
            start = data.rfind(b"$", 0, end)
            assert start >= 0 and data[start + 3:start + 6] == b"GGA" and data[end - 1:end] == b"\n"
            command, checksum = data[start + 1:end].strip().rsplit(b"*", 1)
            parity = 0
            for byte in command:
                parity ^= byte
            assert parity == int(checksum, 16)


def score(root, tag):
    audit_path = root / f"{tag}-frame-audit.json"
    audit_bytes = audit_path.read_bytes()
    audit = json.loads(audit_bytes)
    verify_gnss_frame_ticks(root, tag, audit)
    clock = audit["gnss_attitude_receipt_clock"]
    overlap = clock["shared_receipt_interval"]
    start, end = int(overlap["start_tick"]), int(overlap["end_tick"])
    hz = int(clock["ticks_per_second"])
    receiver = clock["inputs"][0]
    receiver_capture_ticks = int(receiver["end_tick"]) - int(receiver["start_tick"])
    period = Fraction(hz, 5)
    ready = [int(fix["evidence_ready_host_tick"]) for fix in audit["fixes"]]
    fix_frame = [int(fix["position_frame"]["host_receipt_tick"]) for fix in audit["fixes"]]
    assert ready == sorted(ready) and all(frame <= commit for frame, commit in zip(fix_frame, ready))
    valid = [(fix, frame, commit) for fix, frame, commit in zip(audit["fixes"], fix_frame, ready)
             if start < frame <= commit < end]
    window_count = (end - start) // period
    bins = {(commit - start) // period for _, _, commit in valid if commit < start + window_count * period}
    start_end_pairs = [(fix, int(fix["evidence_ready_host_tick"])) for fix in audit["fixes"]
                       if start < int(fix["evidence_ready_host_tick"]) < end]
    epoch_ns = [utc_nanoseconds(fix["receiver_epoch_utc"]) for fix, _ in start_end_pairs]
    intervals = [b - a for a, b in zip(epoch_ns, epoch_ns[1:])]
    ready_gaps = [(b[1] - a[1]) * 1000 / hz for a, b in zip(start_end_pairs, start_end_pairs[1:])]
    waits = [(commit - frame) * 1000 / hz for _, frame, commit in valid]
    assert all(delta > 0 for delta in intervals)
    receipt_ages = [fix["preceding_attitude_receipt"]["receipt_age_ms_bounds"][1]
                    for fix, _ in start_end_pairs if fix["preceding_attitude_receipt"]]
    return {"stage": tag, "receiver_format": audit["receiver_format"],
            "frame_audit": audit_path.as_posix(), "frame_audit_sha256": sha256(audit_bytes).hexdigest(),
            "common_host_receipt_duration_ms": overlap["duration_ms"],
            "receiver_capture_byte_rate_Bps": receiver["capture_bytes"] * hz / receiver_capture_ticks,
            "decoded_receiver_position_frames_total": audit["decoded_receiver_position_frames"],
            "qualified_fixes_total": audit["qualified_receiver_fixes"],
            "qualified_fixes_with_position_and_eligibility_inside_common_interval": len(valid),
            "complete_200ms_windows": window_count, "windows_with_qualifying_fix": len(bins),
            "eligible_fix_rolling_200ms_coverage": float(covered_ticks(ready, start, end, period)/(end-start)),
            "position_receipt_rolling_200ms_coverage_for_same_fixes": float(covered_ticks(fix_frame, start, end, period)/(end-start)),
            "receiver_epoch_intervals": len(intervals),
            "receiver_epoch_interval_ms_range": [min(intervals) / 1e6, max(intervals) / 1e6] if intervals else None,
            "adjacent_host_evidence_ready_interval_p95_ms": percentile(ready_gaps, 95),
            "position_to_evidence_wait_p95_ms": percentile(waits, 95),
            "eligible_fixes_with_preceding_attitude": len(receipt_ages),
            "preceding_attitude_receipt_age_upper_p95_ms": percentile(receipt_ages, 95)}


def main(root):
    session_path = root / "session.json"
    session_bytes = session_path.read_bytes()
    session = json.loads(session_bytes)
    assert session["restoration"]["configuration_matches_baseline"]
    assert session["restoration"]["readback"] == session["baseline"]
    reopened_path = root / "restore-recheck" / "baseline-restore.json"
    independent_readback = None
    if reopened_path.exists():
        reopened = reopened_path.read_bytes()
        assert json.loads(reopened) == session["baseline"]
        independent_readback = {"settings_equal": True, "readback_sha256": sha256(reopened).hexdigest()}
    results = []
    for tag in ("a1", "b", "a2"):
        stage = session["stages"][tag]
        assert stage["configuration_readback"] == stage["requested"]
        assert stage["requested"]["period_ms"] == 200
        audit = score(root, tag)
        assert audit["qualified_fixes_total"] == stage["qualified_fixes"]
        results.append(audit)
    evidence = {"provenance": "derived", "session_sha256": sha256(session_bytes).hexdigest(),
                "scope": "actual receiver qualification and USB attitude receipts, before any fusion",
                "rolling_definition": "Union of the 200 ms periods following each receipt, clipped to the conservative common host interval",
                "fixed_epoch_definition": "Complete 200 ms windows starting at the conservative common host interval boundary",
                "results": results, "independent_restoration_readback": independent_readback,
                "hardware_sample_alignment": None, "fusion_publication": None}
    (root / "comparison.json").write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
    for row in results:
        print(row["stage"], row["qualified_fixes_total"],
              f'{row["windows_with_qualifying_fix"]}/{row["complete_200ms_windows"]}',
              row["eligible_fix_rolling_200ms_coverage"], row["position_to_evidence_wait_p95_ms"], flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
