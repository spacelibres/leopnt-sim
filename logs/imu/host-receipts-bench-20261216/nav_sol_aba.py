"""Run the same-host GNSS receiver/USB attitude timing bench at 5 Hz."""

from contextlib import contextmanager
from datetime import datetime, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import time
from uuid import uuid4

import serial


EXE = Path("target/release/starlink-attitude.exe").resolve()
NAV_SOL = (0x01, 0x02)
NMEA_5HZ = {(0x4E, 0x00): 1, (0x4E, 0x02): 5, (0x4E, 0x04): 1, (0x4E, 0x08): 5}
CFG_MSG = (0x06, 0x01)
CFG_RATE = (0x06, 0x04)
GNSS_PORT, ATTITUDE_PORT = "COM3", "COM5"
DURATION_S = 25


def packet(message, payload=b""):
    body = struct.pack("<HBB", len(payload), *message) + payload
    check = sum(word for (word,) in struct.iter_unpack("<I", body)) & 0xFFFFFFFF
    return b"\xba\xce" + body + struct.pack("<I", check)


def frames(raw):
    cursor = 0
    while (begin := raw.find(b"\xba\xce", cursor)) != -1 and begin + 10 <= len(raw):
        size, family, kind = struct.unpack_from("<HBB", raw, begin + 2)
        end = begin + size + 10
        cursor = begin + 1
        if size % 4 or end > len(raw):
            continue
        message = (family, kind)
        payload = raw[begin + 6 : end - 4]
        if raw[begin:end] == packet(message, payload):
            cursor = end
            yield message, payload


def dump(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def snapshot(messages, rate):
    return {"period_ms": int.from_bytes(rate[:2], "little"), "rate_payload_hex": rate.hex(),
            "messages": {f"{a:02x}/{b:02x}": settings for (a, b), settings in sorted(messages.items())}}


@contextmanager
def receiver_port(baud=9600):
    port = serial.Serial(baudrate=baud, timeout=0.025, write_timeout=0.6)
    port.port = GNSS_PORT
    port.dtr = False
    port.rts = False
    port.open()
    try:
        yield port
    finally:
        port.close()


class Bench:
    def __init__(self, root):
        self.root = root
        self.exchange_count = 0
        self.touched = set()
        self.rate_touched = False
        self.report = {"clock_scope": "coordinated Windows host receipt clock",
                       "gnss_port": GNSS_PORT, "attitude_port": ATTITUDE_PORT,
                       "gnss_baud": 9600, "attitude_baud": 115200, "duration_s": DURATION_S,
                       "exchanges": [], "stages": {}, "hardware_fusion_publication": None}

    def exchange(self, port, tag, message, payload=b"", seconds=1.1):
        # No config-save, port, PPS, navigation-mode, or reset commands are issued.
        if message not in (CFG_MSG, CFG_RATE):
            raise ValueError("unsupported bench command")
        port.reset_input_buffer()
        wire = packet(message, payload)
        if port.write(wire) != len(wire):
            raise IOError(f"incomplete configuration write for {tag}")
        deadline = time.monotonic() + seconds
        raw = bytearray()
        while time.monotonic() < deadline:
            raw.extend(port.read(port.in_waiting or 1))
        name = f"{self.exchange_count:03d}-{tag}.bin"
        self.exchange_count += 1
        (self.root / name).write_bytes(raw)
        self.report["exchanges"].append({"reply_file": name, "sha256": sha256(raw).hexdigest(),
                                          "request_hex": wire.hex(), "bytes": len(raw)})
        return list(frames(bytes(raw)))

    def configuration(self, port, tag):
        for suffix in ("", "-retry"):
            replies = self.exchange(port, tag + "-messages" + suffix, CFG_MSG, seconds=2.1)
            messages = {(p[0], p[1]): int.from_bytes(p[2:], "little")
                        for msg, p in replies if msg == CFG_MSG and len(p) == 4}
            if len(messages) == 38:
                break
        for suffix in ("", "-retry"):
            rates = {p for msg, p in self.exchange(port, tag + "-rate" + suffix, CFG_RATE, seconds=1.6)
                     if msg == CFG_RATE and len(p) == 4}
            if len(rates) == 1:
                break
        if len(messages) != 38 or len(rates) != 1:
            raise RuntimeError(f"incomplete {tag} configuration response: {len(messages)} messages and {len(rates)} distinct rates")
        return messages, next(iter(rates))

    def expect_ack(self, port, tag, command, payload):
        for attempt in (tag, tag + "-retry"):
            replies = self.exchange(port, attempt, command, payload)
            for msg, answer in replies:
                if answer[:2] != bytes(command):
                    continue
                if msg == (0x05, 0x01):
                    return
                if msg == (0x05, 0x00):
                    raise RuntimeError(f"receiver rejected {tag}")
        raise RuntimeError(f"missing ACK for {tag}")

    def configure(self, tag, updates, baseline, baseline_rate):
        if not updates.keys() <= baseline.keys():
            raise ValueError("target protocol is absent from the receiver settings")
        requested = dict.fromkeys(baseline, 0)
        requested.update(updates)
        requested_rate = struct.pack("<H", 200) + baseline_rate[2:]
        with receiver_port() as port:
            active, rate = self.configuration(port, tag + "-before")
            if active.keys() != baseline.keys():
                raise RuntimeError("receiver output descriptor list changed within the bench")
            for key in sorted(requested, key=lambda key: (requested[key] != 0, key)):
                if active[key] == requested[key]:
                    continue
                self.touched.add(key)
                self.expect_ack(port, f"{tag}-set-{key[0]:02x}-{key[1]:02x}", CFG_MSG,
                                struct.pack("<BBH", *key, requested[key]))
            if rate != requested_rate:
                self.rate_touched = True
                self.expect_ack(port, tag + "-set-rate", CFG_RATE, requested_rate)
            active, rate = self.configuration(port, tag + "-verify")
        self.report["stages"][tag] = {"requested": snapshot(requested, requested_rate),
                                      "configuration_readback": snapshot(active, rate)}
        if (active, rate) != (requested, requested_rate):
            raise RuntimeError(f"configuration mismatch in {tag}")

    def restore(self, baseline, rate):
        warnings = []
        restored = None
        for attempt in range(1, 3):
            try:
                with receiver_port() as port:
                    changes = [(CFG_MSG, struct.pack("<BBH", *key, baseline[key]), f"{key[0]:02x}-{key[1]:02x}")
                               for key in sorted(self.touched, key=lambda key: (baseline[key] != 0, key))]
                    if self.rate_touched:
                        # Restore the slower period before restoring the full output list.
                        changes.insert(0, (CFG_RATE, rate, "rate"))
                    for command, payload, tag in changes:
                        try:
                            self.expect_ack(port, f"restore-{attempt}-{tag}", command, payload)
                        except (OSError, RuntimeError) as error:
                            warnings.append(str(error))
                    restored = self.configuration(port, f"restore-{attempt}-readback")
            except (OSError, RuntimeError) as error:
                warnings.append(str(error))
            if restored == (baseline, rate):
                break
        self.report["restoration"] = {"readback": snapshot(*restored) if restored else None,
                                      "configuration_matches_baseline": restored == (baseline, rate),
                                      "warnings": warnings}
        if restored != (baseline, rate):
            raise RuntimeError("could not confirm that COM3 restoration matches its baseline")
        print("COM3 baseline restoration verified", flush=True)

    def record_stage(self, tag, protocol):
        session = str(uuid4())
        env = {**os.environ, "LEOPNT_HOST_CAPTURE_SESSION": session}
        gnss = self.root / f"{tag}-COM3.bin"
        attitude = self.root / f"{tag}-COM5.bin"
        children = []
        try:
            for option, port, baud, path in [("--record-gnss", GNSS_PORT, 9600, gnss),
                                              ("--record-serial", ATTITUDE_PORT, 115200, attitude)]:
                children.append(subprocess.Popen([EXE, option, port, str(baud), str(DURATION_S), path],
                                                 env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                                 creationflags=subprocess.CREATE_NO_WINDOW))
            for child in children:
                _, error = child.communicate(timeout=DURATION_S + 15)
                if child.returncode:
                    raise RuntimeError(error.decode("utf-8", errors="replace"))
        finally:
            for child in children:
                if child.poll() is None:
                    child.kill()
                    child.communicate()
        result = json.loads(subprocess.run([EXE, "--audit-host-frames", protocol, gnss, attitude],
                                           capture_output=True, check=True, timeout=20).stdout)
        if result["gnss_attitude_receipt_clock"]["capture_session"] != session:
            raise RuntimeError("receipt session differs from this launch")
        dump(self.root / f"{tag}-frame-audit.json", result)
        self.report["stages"][tag].update({"capture_session": session, "protocol": protocol,
                                             "qualified_fixes": result["qualified_receiver_fixes"],
                                             "eligible_fixes_with_attitude": result["eligible_fixes_with_preceding_attitude_receipt"]})
        print(tag, self.report["stages"][tag]["qualified_fixes"], "qualified receiver fixes", flush=True)


def main(parent, read_only=False):
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    root = Path(parent) / stamp
    root.mkdir(parents=True)
    bench = Bench(root)
    try:
        with receiver_port() as port:
            baseline, rate = bench.configuration(port, "baseline")
        bench.report["baseline"] = snapshot(baseline, rate)
        dump(root / "baseline-restore.json", bench.report["baseline"])
        print(root, "COM3 baseline", bench.report["baseline"]["period_ms"], "ms", flush=True)
        if read_only:
            return
        try:
            for tag, protocol, outputs in [("a1", "nmea", NMEA_5HZ), ("b", "casic-nav-sol", {NAV_SOL: 1}),
                                           ("a2", "nmea", NMEA_5HZ)]:
                bench.configure(tag, outputs, baseline, rate)
                bench.record_stage(tag, protocol)
        finally:
            if bench.touched or bench.rate_touched:
                bench.restore(baseline, rate)
    finally:
        dump(root / "session.json", bench.report)


if __name__ == "__main__":
    main(sys.argv[1], "--read-only" in sys.argv[2:])
