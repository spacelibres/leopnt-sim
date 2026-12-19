"""Compare volatile COM3 baud settings for the same 5 Hz NAV-SOL/GST profile."""

from contextlib import ExitStack
from datetime import datetime, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import time
from uuid import uuid4

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "imu" / "host-receipts-bench-20261216"))
from nav_sol_aba import Bench, NAV_SOL, dump, frames, packet, receiver_port, snapshot
from live_nav_sol_publication import await_condition, run_json, stop_owned

EXE = Path("target/debug/starlink-attitude.exe").resolve()
CFG_PRT = (0x06, 0x00)
BASE_BAUD = 9600
TEST_BAUD = 115200
PERIODS = 300
CAPTURE_SECONDS = 65


def exchange_uart(bench, port, tag, payload=b""):
    wire = packet(CFG_PRT, payload)
    port.reset_input_buffer()
    if port.write(wire) != len(wire):
        raise OSError("incomplete UART request")
    port.flush()
    raw = bytearray()
    deadline = time.monotonic() + (0.35 if payload else 1.55)
    while time.monotonic() < deadline:
        raw.extend(port.read(port.in_waiting or 1))
    name = f"{bench.exchange_count:03d}-{tag}.bin"
    bench.exchange_count += 1
    (bench.root / name).write_bytes(raw)
    bench.report["exchanges"].append({
        "reply_file": name, "host_baud": port.baudrate, "request_hex": wire.hex(),
        "sha256": sha256(raw).hexdigest(), "bytes": len(raw),
    })
    return list(frames(raw))


def uart_readback(bench, port, tag):
    decoded = [payload for msg, payload in exchange_uart(bench, port, tag)
               if msg == CFG_PRT and len(payload) == 8]
    if len(decoded) < 2 or [payload[0] for payload in decoded[-2:]] != [1, 0]:
        raise RuntimeError(f"missing ordered checksum-valid UART1 and UART0 replies at {port.baudrate}")
    return {payload[0]: payload for payload in decoded[-2:]}


def uart_with_baud(baseline, baud):
    return {**baseline, 0: baseline[0][:4] + struct.pack("<I", baud)}


def restore_uart(bench, baseline):
    for attempt in range(3):
        try:
            with receiver_port(BASE_BAUD) as port:
                if uart_readback(bench, port, f"restore-uart-verify-{attempt}") == baseline:
                    return
        except (OSError, RuntimeError) as error:
            bench.report["uart_recovery_notes"].append(str(error))
        try:
            with receiver_port(TEST_BAUD) as port:
                if uart_readback(bench, port, f"restore-uart-locate-{attempt}") == uart_with_baud(baseline, TEST_BAUD):
                    exchange_uart(bench, port, f"restore-uart-send-{attempt}", baseline[0])
        except (OSError, RuntimeError) as error:
            bench.report["uart_recovery_notes"].append(str(error))
    with receiver_port(BASE_BAUD) as port:
        if uart_readback(bench, port, "restore-uart-final-check") != baseline:
            raise RuntimeError("original UART0 and UART1 configurations could not be verified")


def collect(root, baud):
    root.mkdir()
    session = str(uuid4())
    environment = {**os.environ, "LEOPNT_HOST_CAPTURE_SESSION": session}
    capture = root / "live-COM3.bin"
    receipts = root / "live-COM3.bin.receipts.jsonl"
    trace = root / "consumer.jsonl"
    bridge_log = root / "bridge.log"
    consumer_log = root / "native-result.json"
    with ExitStack() as stack:
        def launch(args, output, errors=subprocess.STDOUT):
            log = stack.enter_context(output.open("x", encoding="utf-8"))
            child = subprocess.Popen([EXE, *args], env=environment, stdout=log, stderr=errors,
                                     creationflags=subprocess.CREATE_NO_WINDOW)
            stack.callback(stop_owned, child)
            return child

        bridge = launch(["--gnss", "COM3", "--gnss-baud", str(baud), "--gnss-format", "casic-nav-sol",
                         "--http", "0", "--record-gnss-live", str(CAPTURE_SECONDS), capture], bridge_log)
        endpoint = re.compile(r"USB navigation listening on http://127\.0\.0\.1:(\d+)")
        await_condition(bridge, 10, lambda: endpoint.search(bridge_log.read_text(encoding="utf-8")),
                        "GNSS bridge did not bind to loopback")
        port = endpoint.search(bridge_log.read_text(encoding="utf-8"))[1]
        stderr = stack.enter_context((root / "consumer.log").open("x", encoding="utf-8"))
        consumer = launch(["--measure-gnss-stream", port, str(PERIODS), trace], consumer_log, stderr)
        if consumer.wait(timeout=70) != 0:
            raise RuntimeError("native receiver measurement failed")

        def complete():
            try:
                footer = json.loads(receipts.read_text(encoding="utf-8").splitlines()[-1])
                return footer["event"] == "end" and footer["status"] == "completed"
            except (OSError, IndexError, KeyError, json.JSONDecodeError):
                return False

        await_condition(bridge, 12, complete, "COM3 receipt log did not finish")
    audit = run_json([EXE, "--audit-nav-sol-publication", capture, trace], timeout=15)
    consumer_result = json.loads(consumer_log.read_text(encoding="utf-8"))["summary"]
    dump(root / "publication-audit.json", audit)
    return {
        "capture": audit["serial_capture"], "trace_sha256": audit["consumer_trace_sha256"],
        "raw_dated_frames": audit["decoded_dated_nav_sol_frames"], "matched_fixes": audit["matched_fixes"],
        "serial_read_to_consumer_p95_ms": audit["p95_serial_read_to_native_consumer_ms"],
        "serial_read_to_consumer_deadline": audit["serial_read_to_consumer_deadline"],
        "source_interval_p95_ms": consumer_result["p95_source_epoch_interval_ms"],
        "fixed_windows_with_new_fix": consumer_result["periods_with_new_fix"],
        "planned_windows": consumer_result["planned_consumer_periods"],
        "rolling": audit["rolling_delivery_comparison"],
        "rolling_unavailable_reason": audit["rolling_delivery_unavailable_reason"],
    }


def main():
    root = ROOT / datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    root.mkdir()
    bench = Bench(root)
    bench.report = {"scope": "COM3 NAV-SOL/GST baud switchback", "exchanges": [],
                    "uart_recovery_notes": [], "stages": {}, "arms": {}}
    print(root, flush=True)
    with receiver_port() as port:
        original_uart = uart_readback(bench, port, "original-uart")
        if struct.unpack("<BBHI", original_uart[0]) != (0, 255, 2240, BASE_BAUD):
            raise RuntimeError("unexpected UART0 baseline")
        original_messages, original_rate = bench.configuration(port, "original-profile")
    bench.report["baseline"] = {"uart": {key: val.hex() for key, val in original_uart.items()},
                                **snapshot(original_messages, original_rate)}
    dump(root / "baseline.json", bench.report["baseline"])
    wanted = dict.fromkeys(original_messages, 0)
    wanted.update({NAV_SOL: 1, (0x4E, 0x07): 1})
    rate = struct.pack("<H", 200) + original_rate[2:]
    try:
        bench.configure("nav-sol-gst-5hz", {NAV_SOL: 1, (0x4E, 0x07): 1}, original_messages, original_rate)
        for tag, baud in [("a1", BASE_BAUD), ("b", TEST_BAUD), ("a2", BASE_BAUD)]:
            if tag == "b":
                with receiver_port(BASE_BAUD) as port:
                    if uart_readback(bench, port, "pre-switch-check") != original_uart:
                        raise RuntimeError("UART changed before the baud switch")
                    exchange_uart(bench, port, "switch-to-115200", uart_with_baud(original_uart, baud)[0])
            elif tag == "a2":
                restore_uart(bench, original_uart)
            with receiver_port(baud) as port:
                actual = uart_readback(bench, port, tag + "-uart")
                if actual != uart_with_baud(original_uart, baud):
                    raise RuntimeError(f"wrong UART settings for {tag}")
                if bench.configuration(port, tag + "-profile") != (wanted, rate):
                    raise RuntimeError(f"wrong profile for {tag}")
            print(f"{tag}: verified {baud} bit/s; recording", flush=True)
            bench.report["arms"][tag] = {"baud_bits_per_s": baud, **collect(root / tag, baud)}
            dump(root / "session.json", bench.report)
            print(f"{tag}: {bench.report['arms'][tag]['matched_fixes']} matched fixes", flush=True)
    finally:
        try:
            restore_uart(bench, original_uart)
            if bench.touched or bench.rate_touched:
                bench.restore(original_messages, original_rate)
            with receiver_port() as port:
                final_uart = uart_readback(bench, port, "restored-independent-uart")
                final_profile = bench.configuration(port, "restored-independent-profile")
            if final_uart != original_uart or final_profile != (original_messages, original_rate):
                raise RuntimeError("independent restoration readback differs from baseline")
            bench.report["independent_restore_verified"] = True
            print("UART0, UART1, navigation rate and all 38 output rates verified after reopening", flush=True)
        finally:
            dump(root / "session.json", bench.report)


if __name__ == "__main__":
    main()
