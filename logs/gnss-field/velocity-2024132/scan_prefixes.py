"""Audit complete epochs recoverable from archived BKG gzip prefixes."""

from datetime import datetime, timezone
from decimal import Decimal
import hashlib
from io import BytesIO
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import zlib

import hatanaka


DECODER = Path(hatanaka.__file__).parent / "bin" / ("crx2rnx.exe" if sys.platform == "win32" else "crx2rnx")
SOURCE = Path("logs/gnss-field/velocity-2024132/atmosphere-rate-archive-screen.json")
FIRST_CANDIDATE_OBSERVABLES = {"G": ("C1C", "D1C"), "C": ("C2I", "D2I")}


def decode_first_member(compressed):
    tar_prefix = zlib.decompressobj(wbits=31).decompress(compressed)
    with tarfile.open(fileobj=BytesIO(tar_prefix), mode="r:") as archive:
        member = archive.next()
    if not member or not member.isfile():
        raise ValueError("first tar member is unavailable")
    compact_prefix = tar_prefix[member.offset_data : member.offset_data + member.size]
    decoded = subprocess.run([str(DECODER)], input=compact_prefix, capture_output=True, check=False)
    if decoded.returncode and b"truncated in the middle" not in decoded.stderr:
        raise ValueError(decoded.stderr.decode("ascii", errors="replace").strip())
    return Path(member.name).name, decoded.stdout.decode("ascii").splitlines(), decoded.returncode == 0


def header_fields(lines):
    end = next(i for i, line in enumerate(lines) if line[60:].strip() == "END OF HEADER")
    fields = {}
    types = {}
    system = ""
    for line in lines[:end]:
        label = line[60:].strip()
        if label == "SYS / # / OBS TYPES":
            system = line[0].strip() or system
            types.setdefault(system, []).extend(line[7:60].split())
        else:
            fields[label] = line[:60].strip()
    return end, fields, types


def observation_epochs(lines, fields, types):
    selected = {system: [types[system].index(code) for code in codes]
                for system, codes in FIRST_CANDIDATE_OBSERVABLES.items()
                if set(codes).issubset(types.get(system, []))}
    first = 0
    while first < len(lines):
        line = lines[first]
        if not line.startswith(">"):
            raise ValueError("expected a decoded epoch header")
        components = line[1:35].split()
        if len(components) != 8:
            break
        flag, size = map(int, components[6:8])
        block = lines[first + 1:first + 1 + size]
        if len(block) != size:
            break
        first += size + 1
        if flag not in (0, 1):
            continue
        invalid = next((record for record in block if not re.match(r"^[A-Z](?:[0-9]{2}| [1-9])", record)), None)
        if invalid is not None:
            raise ValueError(f"non-satellite line in {line}: {invalid[:80]!r}")
        timestamp = datetime(*map(int, components[:5]), tzinfo=timezone.utc)
        stamp = Decimal(int(timestamp.timestamp())) + Decimal(components[5])
        offset = line[41:56].strip()
        codes = set()
        doppler = set()
        for record in block:
            indices = selected.get(record[0])
            if not indices:
                continue
            code_index, doppler_index = indices
            code_field = record[3 + code_index * 16:17 + code_index * 16].strip()
            doppler_field = record[3 + doppler_index * 16:17 + doppler_index * 16].strip()
            if code_field and Decimal(code_field).is_finite() and Decimal(code_field) > 0:
                satellite = record[0] + record[1:3].replace(" ", "0")
                codes.add(satellite)
                if doppler_field and Decimal(doppler_field).is_finite():
                    doppler.add(satellite)
        clock = fields.get("RCV CLOCK OFFS APPL") == "1" or bool(offset)
        yield stamp, clock, bool(offset), codes, doppler, flag


def audit(path, expected=None):
    compressed = path.read_bytes()
    sha256 = hashlib.sha256(compressed).hexdigest()
    if expected and sha256 != expected["prefix_sha256"]:
        raise ValueError(f"SHA-256 mismatch for {path.name}")
    name, lines, decoded_to_end = decode_first_member(compressed)
    end, fields, types = header_fields(lines)
    epochs = list(observation_epochs(lines[end + 1:], fields, types))
    useful_pairs = clock_pairs = 0
    for prev, curr in zip(epochs, epochs[1:]):
        if curr[0] - prev[0] != 1 or curr[5] != 0 or not (prev[1] and curr[1]):
            continue
        clock_pairs += 1
        common = prev[3] & curr[4]
        gps = sum(satellite.startswith("G") for satellite in common)
        bds = len(common) - gps
        useful_pairs += gps >= 4 or bds >= 4 or (gps + bds >= 5 and gps >= 2 and bds >= 2)
    archive_name = path.name.removesuffix(".prefix")
    stamp = archive_name.split("_")[2]
    origin = f"https://igs.bkg.bund.de/root_ftp/IGS/highrate/{stamp[:4]}/{stamp[4:7]}/{archive_name}"
    return {
        "archive": archive_name, "origin": origin, "member": name, "prefix_bytes": len(compressed),
        "prefix_sha256": sha256, "decoder_completed_input": decoded_to_end,
        "complete_observation_epochs": len(epochs), "header_interval_s": fields.get("INTERVAL"),
        "receiver_clock_applied": fields.get("RCV CLOCK OFFS APPL"),
        "epochs_with_explicit_receiver_offsets": sum(row[2] for row in epochs),
        "epochs_with_code_and_doppler": sum(bool(row[4]) for row in epochs),
        "one_second_clock_referenced_pairs": clock_pairs, "candidate_pairs_before_geometry_check": useful_pairs,
    }


def main(directory, output):
    existing = json.loads(SOURCE.read_text(encoding="utf-8"))
    expected = {row["name"]: row for rows in existing["archives"].values() for row in rows}
    rows = []
    for path in sorted(directory.glob("*.prefix")):
        try:
            rows.append(audit(path, expected.get(path.name.removesuffix(".prefix"))))
        except ValueError as error:
            raise ValueError(path.name) from error
    if not rows:
        raise ValueError("no locally retained archive prefixes")
    candidates = [row["member"] for row in rows if row["candidate_pairs_before_geometry_check"]]
    report = {"provenance": "derived", "hatanaka": hatanaka.__version__,
              "scope": "Complete observation epochs in the first member of each supplied gzip prefix",
              "archive_count": len(rows),
              "complete_epochs": sum(row["complete_observation_epochs"] for row in rows),
              "epochs_with_code_and_doppler": sum(row["epochs_with_code_and_doppler"] for row in rows),
              "one_second_clock_referenced_pairs": sum(row["one_second_clock_referenced_pairs"] for row in rows),
              "candidate_members": candidates, "archives": rows}
    output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(len(rows), "archives", sum(row["complete_observation_epochs"] for row in rows), "epochs", candidates)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
