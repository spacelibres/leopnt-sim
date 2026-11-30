"""Extract exact flight-epoch ITRF2000 samples from a SpaceX OCM archive."""
from concurrent.futures import ThreadPoolExecutor
import argparse
import hashlib
import json
import math
import re
from pathlib import Path

from build_navigation_case import tai_ns

OCM_URL = "https://starlink.com/public-files/ephemerides/"
ID = re.compile(r"(?<![A-Za-z0-9])STARLINK-[0-9]+(?![A-Za-z0-9])")
TRAJECTORY = {b"CENTER_NAME": b"EARTH", b"TRAJ_REF_FRAME": b"ITRF2000",
              b"TRAJ_TYPE": b"CARTPV", b"TRAJ_UNITS": b"[km,km,km,km/s,km/s,km/s]"}


def metadata(block):
    return {key.strip(): value.strip() for line in block.splitlines() if b"=" in line
            for key, value in [line.split(b"=", 1)]}


def catalog_names(manifest):
    names = {}
    for i, line in enumerate(manifest.decode("ascii").splitlines(), 1):
        if not line.strip():
            continue
        matches = set(ID.findall(line))
        if len(matches) != 1:
            raise ValueError(f"manifest line {i}: ambiguous or missing satellite")
        names[matches.pop()] = None
    if not names:
        raise ValueError("empty manifest")
    return list(names)


def read_samples(path, epochs, row_pattern, expected_digest=None):
    raw = path.read_bytes()
    if not raw.rstrip().endswith(b"_STOP"):
        raise ValueError("incomplete final OCM section")
    digest = hashlib.sha256(raw).hexdigest()
    if expected_digest and digest != expected_digest:
        raise ValueError("OCM hash differs from the navigation case")
    start = raw.index(b"META_START")
    stop = raw.index(b"META_STOP", start)
    h = metadata(raw[:start])
    m = metadata(raw[start:stop])
    if h.get(b"CCSDS_OCM_VERS") != b"3.0" or h.get(b"ORIGINATOR") != b"SPACEX/USA":
        raise ValueError("unsupported OCM version or originator")
    if m.get(b"TIME_SYSTEM") != b"UTC" or m.get(b"OBJECT_NAME") != path.stem.encode():
        raise ValueError("object identity or time system mismatch")
    message = h[b"MESSAGE_ID"].decode()
    if not message.startswith(path.stem + "_"):
        raise ValueError("message identity mismatch")
    creation, first, last = (x.decode() for x in (h[b"CREATION_DATE"], m[b"START_TIME"], m[b"STOP_TIME"]))
    tai_ns(creation)
    lo, hi = tai_ns(first), tai_ns(last)
    if lo > hi:
        raise ValueError("reversed coverage")
    states, supported = {}, False
    while (start := raw.find(b"\nTRAJ_START", stop)) >= 0:
        stop = raw.find(b"\nTRAJ_STOP", start)
        if stop < 0:
            raise ValueError("truncated trajectory")
        first_row = re.compile(rb"\n[0-9]").search(raw, start, stop)
        if not first_row:
            continue
        attrs = metadata(raw[start:first_row.start()])
        if any(attrs.get(k) != v for k, v in TRAJECTORY.items()):
            continue
        supported = True
        for row in row_pattern.finditer(raw, first_row.start(), stop):
            utc, *pv = row[0].split()
            instant = tai_ns(utc.decode())
            if instant not in epochs:
                continue
            if len(pv) != 6 or not (lo <= instant <= hi):
                raise ValueError("invalid CARTPV record or time outside coverage")
            state = [float(v) for v in pv]
            if not all(map(math.isfinite, state)):
                raise ValueError("nonfinite CARTPV sample")
            if instant in states and states[instant] != state:
                raise ValueError("conflicting states at identical UTC")
            states[instant] = state
    if not supported:
        raise ValueError("no supported ITRF2000 CARTPV trajectory")
    return {"message_id": message, "sha256": digest, "creation_utc": creation,
            "start_utc": first, "stop_utc": last}, states


def build(manifest_file, archive, case_file, case_ocm):
    manifest = manifest_file.read_bytes()
    names = catalog_names(manifest)
    case = json.loads(case_file.read_bytes())
    utc = [e["utc"] for e in case["epochs"]]
    epochs = {tai_ns(t): i for i, t in enumerate(utc)}
    if not utc or len(epochs) != len(utc):
        raise ValueError("missing or repeated flight epoch")
    # Match only the requested UTC seconds in each trajectory section, then
    # compare the full tick. Fractional trailing zeros have no physical effect.
    seconds = sorted({t[:19].encode() for t in utc})
    pattern = re.compile(rb"^(?:" + b"|".join(seconds) + rb")(?:\.\d{1,9})?Z[ \t][^\n]*", re.M)
    pinned = {s["object"]: s["sha256"] for s in case["sources"]}
    sources, missing, archive_revisions, rows = {}, {}, {}, [[] for _ in utc]
    def load_object(name):
        digest = pinned.get(name)
        downloaded = archive / (name + ".txt")
        pinned_path = case_ocm / (name + ".txt")
        path = pinned_path if digest and pinned_path.is_file() else downloaded
        if not path.is_file():
            return None, {}, None, "missing OCM file"
        try:
            source, states = read_samples(path, epochs, pattern, digest)
        except (ValueError, KeyError, UnicodeError) as exc:
            return None, {}, None, str(exc)
        revision = None
        if digest and downloaded.is_file() and downloaded != path:
            # Keep a digest-bound navigation case reproducible. The newer
            # prediction of the same satellite is still verified and traceable.
            try:
                other, samples = read_samples(downloaded, epochs, pattern)
                if other["sha256"] != digest:
                    positions = {utc[epochs[t]]: [v * 1000 for v in state[:3]]
                                 for t, state in samples.items()}
                    revision = {"source": other, "exact_epochs": list(positions),
                                "positions_ecef_m": positions}
            except (ValueError, KeyError, UnicodeError) as exc:
                revision = {"source": None, "reason": str(exc)}
        return source, states, revision, None

    # Keep only selected epoch rows after each file. Several concurrent reads
    # allow the OS to coalesce reads of interleaved, multi-gigabyte archives.
    with ThreadPoolExecutor(max_workers=8) as pool:
        for i, (source, states, revision, reason) in enumerate(pool.map(load_object, names)):
            name = names[i]
            if reason:
                missing[name] = reason
                continue
            sources[name] = source
            if revision:
                archive_revisions[name] = revision
            for instant, state in states.items():
                rows[epochs[instant]].append([i, *(x * 1000 for x in state[:3])])
    return {"schema": "leopnt-constellation/v1", "manifest_sha256": hashlib.sha256(manifest).hexdigest(),
            "manifest_url": OCM_URL + "MANIFEST.txt", "ocm_url_prefix": OCM_URL,
            "ccsds_ocm_version": "3.0", "frame": "ITRF2000", "time_system": "UTC", "units": "m", "objects": names,
            "sources": sources, "missing_files": missing, "archive_revisions": archive_revisions,
            "epochs": dict(zip(utc, rows)),
            "provenance": {"objects": "decoded", "ocm_identity_and_utc": "decoded", "sha256": "derived",
                           "object_index": "derived", "positions_ecef_m": "derived",
                           "archive_revisions.positions_ecef_m": "derived"},
            "row_fields": ["object_index", "x_m", "y_m", "z_m"],
            "missing_epoch_reason": "No exact supported OCM sample at the requested UTC."}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--manifest", type=Path, required=True)
    p.add_argument("--archive", type=Path, required=True)
    p.add_argument("--case", type=Path, required=True)
    p.add_argument("--case-ocm", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    data = build(args.manifest, args.archive, args.case, args.case_ocm)
    tmp = args.out.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(data, separators=(",", ":"), allow_nan=False))
    tmp.replace(args.out)
    print(len(data["objects"]), "listed;", len(data["sources"]), "validated;",
          [(t, len(rows)) for t, rows in data["epochs"].items()])


if __name__ == "__main__":
    main()
