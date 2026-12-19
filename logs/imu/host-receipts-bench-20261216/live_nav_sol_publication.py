"""Capture original serial bytes and both production GNSS SSE consumers in one bench."""

from datetime import datetime, timezone
from functools import partial
from hashlib import sha256
from http.client import HTTPConnection
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import threading
import time
from uuid import uuid4

from nav_sol_aba import Bench, EXE, NAV_SOL, dump, receiver_port, snapshot


SERIAL_DURATION_S = 65
CONSUMER_DURATION_S = 30
CONSUMER_PERIODS = CONSUMER_DURATION_S * 5


def run_json(args, **kwargs):
    return json.loads(subprocess.run(args, check=True, capture_output=True, **kwargs).stdout)


def stop_owned(child):
    if child is not None and child.poll() is None:
        child.terminate()
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


def await_condition(process, timeout, test, reason):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline and process.poll() is None:
        if test():
            return
        time.sleep(0.075)
    raise RuntimeError(reason)


class ViewerFiles(SimpleHTTPRequestHandler):
    def log_message(self, _format, *_args):
        pass


def collect(root, report):
    session = str(uuid4())
    env = {**os.environ, "LEOPNT_HOST_CAPTURE_SESSION": session}
    env.setdefault("NODE_PATH", "C:/Users/win11/AppData/Local/Temp/leopnt-browser-verification/node_modules")
    env.setdefault("CHROME_BIN", "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe")
    viewer = ThreadingHTTPServer(("127.0.0.1", 8769), partial(ViewerFiles, directory="viewer/web"))
    thread = threading.Thread(target=viewer.serve_forever, daemon=True)
    thread.start()
    origin = f"http://127.0.0.1:{viewer.server_port}"
    base = origin + "/"
    bridge_source = root / "live-COM3.bin"
    consumer_trace = root / "native-consumer.jsonl"
    page_trace = root / "page-consumer.json"
    bridge = browser = native = None
    try:
        with (root / "bridge.log").open("w") as bridge_log, (root / "browser.log").open("w") as browser_log:
            bridge = subprocess.Popen([EXE, "--gnss", "COM3", "--gnss-format", "casic-nav-sol",
                                       "--http", "8772", "--record-gnss-live", str(SERIAL_DURATION_S), bridge_source],
                                      env=env, stdout=bridge_log, stderr=subprocess.STDOUT,
                                      creationflags=subprocess.CREATE_NO_WINDOW)
            await_condition(bridge, 12, lambda: bridge_source.is_file(), "bridge did not start recording COM3")
            connection = HTTPConnection("127.0.0.1", 8772, timeout=3)
            try:
                connection.request("GET", "/gnss", headers={"Origin": origin})
                response = connection.getresponse()
                if response.status != 200 or response.getheader("Access-Control-Allow-Origin") != origin:
                    raise RuntimeError("viewer origin is absent from the native bridge allowlist")
                response.read()
            finally:
                connection.close()
            browser = subprocess.Popen(["node", Path(__file__).with_name("live_nav_sol_page.cjs"), page_trace,
                                        base, "http://127.0.0.1:8772", str(CONSUMER_DURATION_S)],
                                       env=env, stdout=browser_log, stderr=subprocess.STDOUT,
                                       creationflags=subprocess.CREATE_NO_WINDOW)
            await_condition(browser, 28, lambda: Path(str(page_trace) + ".ready").exists(),
                            "production page did not attach to the receiver stream")
            with (root / "native.log").open("w") as native_log, (root / "native-result.json").open("w") as result_file:
                native = subprocess.Popen([EXE, "--measure-gnss-stream", "8772", str(CONSUMER_PERIODS), consumer_trace],
                                          env=env, stdout=result_file, stderr=native_log,
                                          creationflags=subprocess.CREATE_NO_WINDOW)
                if native.wait(timeout=40) or browser.wait(timeout=12):
                    raise RuntimeError("a GNSS consumer failed")
            receipt_path = Path(str(bridge_source) + ".receipts.jsonl")
            def complete_receipts():
                try:
                    tail = receipt_path.read_text(encoding="utf-8").splitlines()[-1]
                    row = json.loads(tail)
                    return row.get("event") == "end" and row.get("status") == "completed"
                except (OSError, IndexError, json.JSONDecodeError):
                    return False
            await_condition(bridge, 40, complete_receipts, "bridge did not finalize the serial recording")
    finally:
        for process in (native, browser, bridge):
            stop_owned(process)
        viewer.shutdown()
        viewer.server_close()
        thread.join(timeout=3)

    audit = run_json([EXE, "--audit-nav-sol-publication", bridge_source, consumer_trace], timeout=15)
    dump(root / "publication-audit.json", audit)
    native_events = {row["event_id"]: json.loads(row["received_event_payload_json"])["fix"]
                     for row in map(json.loads, consumer_trace.read_text(encoding="utf-8").splitlines())
                     if row.get("event") == "fix" and row.get("outcome") == "new_source_epoch"}
    page = json.loads(page_trace.read_text(encoding="utf-8"))
    audited = {row["event_id"]: row for row in audit["matches"]}
    matched = []
    for row in page["rows"]:
        if row["type"] != "fix" or row["lastEventId"] not in audited:
            continue
        fix = json.loads(row["payload_json"])["fix"]
        key = row["lastEventId"]
        if fix != native_events[key]:
            raise RuntimeError(f"page/native receiver payload disagreement at {key}")
        matched.append(key)
    if not matched or audit["wrong_raw_frame_or_payload"] or audit["consumer_order_unconfirmed"]:
        raise RuntimeError("could not verify the live NAV-SOL serial-to-consumer path")
    report["capture"] = {"session": session, "serial_source_sha256": sha256(bridge_source.read_bytes()).hexdigest(),
                         "serial_bytes": bridge_source.stat().st_size, "native_matched_original_frames": audit["matched_fixes"],
                         "browser_worker_callbacks_matched_to_native_and_serial": len(set(matched)),
                         "browser_worker_instances": page["gnss_workers"], "fusion_publication": None}
    print(audit["matched_fixes"], "original frames to native SSE;", len(set(matched)), "also matched in Edge", flush=True)


def main(directory):
    for local_port in (8769, 8772):
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", local_port))
    root = Path(directory) / datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    root.mkdir(parents=True)
    print(root, flush=True)
    bench = Bench(root)
    bench.report["scope"] = "live receiver serial capture and simultaneous native and production Edge consumers"
    for key in ("duration_s", "attitude_port", "attitude_baud"):
        del bench.report[key]
    bench.report["requested_serial_duration_s"] = SERIAL_DURATION_S
    bench.report["requested_consumer_duration_s"] = CONSUMER_DURATION_S
    try:
        with receiver_port() as port:
            baseline, rate = bench.configuration(port, "baseline")
        bench.report["baseline"] = snapshot(baseline, rate)
        dump(root / "baseline-restore.json", bench.report["baseline"])
        try:
            bench.configure("nav-sol-gst", {NAV_SOL: 1, (0x4E, 0x07): 1}, baseline, rate)
            collect(root, bench.report)
        finally:
            if bench.touched or bench.rate_touched:
                bench.restore(baseline, rate)
    finally:
        dump(root / "session.json", bench.report)


if __name__ == "__main__":
    main(sys.argv[1])
