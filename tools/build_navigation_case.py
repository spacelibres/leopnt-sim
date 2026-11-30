"""Extract a diagnostic exact-epoch OCM case. No network or orbit propagation."""
import argparse
import hashlib
import json
import math
import re
import struct
from bisect import bisect_right
from collections import defaultdict
from datetime import date
from functools import lru_cache
from pathlib import Path


# The browser and archive builder consume the same bundled NAIF transition table.
_LSK = json.loads((Path(__file__).resolve().parents[1] /
                   "viewer/web/reports/naif0012-delta-at.json").read_text())["entries"]
_DAYS = [date.fromisoformat(d).toordinal() for d, _ in _LSK]
_EPOCH_DAY = date(1970, 1, 1).toordinal()
_UTC = re.compile(r"([0-9]{4}-[0-9]{2}-[0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})(?:\.([0-9]{1,9}))?Z")


@lru_cache(maxsize=16384)
def tai_ns(utc):
    m = _UTC.fullmatch(utc)
    if not m:
        raise ValueError(f"invalid nanosecond UTC tag: {utc}")
    day = date.fromisoformat(m[1]).toordinal()
    idx = bisect_right(_DAYS, day) - 1
    if idx < 0:
        raise ValueError(f"UTC precedes bundled leap-second table: {utc}")
    offset = _LSK[idx][1]
    h, minute, sec = map(int, m.group(2, 3, 4))
    step = (_LSK[idx+1][1] - offset if (h, minute) == (23, 59)
            and idx + 1 < len(_DAYS) and _DAYS[idx+1] == day + 1 else 0)
    if h > 23 or minute > 59 or sec >= 60 + step:
        raise ValueError(f"invalid UTC clock or leap-second label: {utc}")
    seconds = (day - _EPOCH_DAY) * 86400 + h * 3600 + minute * 60 + sec + offset
    return seconds * 10**9 + int((m[5] or "").ljust(9, "0"))


def read_track(path):
    raw = path.read_bytes()
    text = raw.decode("ascii")
    meta = fields(text.split("META_START", 1)[1].split("META_STOP", 1)[0])
    if meta.get("TIME_SYSTEM") != "UTC" or meta.get("OBJECT_NAME") != path.stem:
        raise ValueError(f"{path}: UTC or object identity mismatch")
    result = {}
    for chunk in text.split("TRAJ_START")[1:]:
        traj = chunk.split("TRAJ_STOP", 1)[0]
        attrs = fields(traj)
        if (attrs.get("CENTER_NAME"), attrs.get("TRAJ_REF_FRAME"), attrs.get("TRAJ_TYPE"),
                attrs.get("TRAJ_UNITS")) != ("EARTH", "ITRF2000", "CARTPV", "[km,km,km,km/s,km/s,km/s]"):
            continue
        for line in traj.splitlines():
            if not line or not line[0].isdigit():
                continue
            utc, *pv = line.split()
            if len(pv) != 6 or not utc.endswith("Z"):
                raise ValueError(f"{path}: invalid CARTPV state")
            state = [float(n) for n in pv]
            if not all(map(math.isfinite, state)):
                raise ValueError(f"{path}: nonfinite state")
            pv_si = [v*1000 for v in state]
            if utc in result and result[utc] != pv_si:
                raise ValueError(f"{path}: conflicting CARTPV state")
            result[utc] = pv_si
    if not result:
        raise ValueError(f"{path}: missing supported trajectory")
    return result, {"object": path.stem, "sha256": hashlib.sha256(raw).hexdigest(),
                    "message_id": fields(text.split("META_START", 1)[0])["MESSAGE_ID"],
                    "url": "https://starlink.com/public-files/ephemerides/"+path.name}


def fields(text):
    return dict(tuple(x.strip() for x in l.split("=", 1)) for l in text.splitlines() if "=" in l)


def broadcast_reference(segments, payload, config, source_digest, output):
    # First through last complete receiver slot, including the PSS slot.
    span_samples = 302 * 1100
    spans, tape = [], bytearray()
    for segment in segments:
        end = segment["sample_start"] + segment["sample_count"]
        for record in segment["verified_code5_records"]:
            first = record["window_sample_start"] + math.floor(record["pss_sample_offset"])
            if first < segment["sample_start"] or first + span_samples > end:
                continue
            chunk = payload[4 * first:4 * (first + span_samples)]
            if len(chunk) != 4 * span_samples:
                raise ValueError("IQ span exceeds verified dataset")
            spans.append({"first_complex_sample": first, "sample_count": span_samples})
            tape.extend(chunk)
    if not tape:
        raise ValueError("No complete reference spans in verified segments")
    if output is not None:
        output.write_bytes(tape)
    return {"datatype": "ci16_le", "sample_rate_hz": config["core:sample_rate"],
            "schedule": "ends_at_epoch_tick", "sample_count": len(tape) // 4,
            "receiver_samples": 96, "source_sha512": source_digest,
            "sha256": hashlib.sha256(tape).hexdigest(), "source_spans": spans}


def generate(files, report_path, start_utc=None, broadcast_iq=None, code5_template_utc=None):
    report = json.loads(report_path.read_bytes())
    rec = report["acquisitions"][0]["segments"][0]["verified_code5_records"][0]
    anchor = rec["ground_vector_ecef_m"]
    if not anchor or len(anchor) != 3:
        raise ValueError("A decoded ground vector is required for this named diagnostic site")
    up = [*anchor[:2], anchor[2] / (1-1/298.257223563)**2]
    tracks, sources, visible, labels = {}, {}, defaultdict(list), {}
    for path in sorted(files):
        name = path.stem
        if name in tracks:
            raise ValueError(f"duplicate object {name}")
        track, sources[name] = read_track(path)
        tracks[name] = {}
        for utc, v in track.items():
            t = tai_ns(utc)
            if t in tracks[name]:
                if tracks[name][t] != v:
                    raise ValueError(f"{path}: conflicting CARTPV state at {utc}")
                continue
            tracks[name][t] = v
            labels.setdefault(t, utc)
            d = [x-y for x, y in zip(v, anchor)]
            if sum(a*b for a,b in zip(up,d)) > 0:
                visible[t].append(name)
    if start_utc is not None:
        start_ns = tai_ns(start_utc)
        times = [start_ns + i * 60 * 10**9 for i in range(11)]
        if not all(t in labels for t in times):
            raise ValueError(f"Missing exact OCM flight epoch for pass starting at {start_utc}")
    else:
        # Automatic selection favours a pass with several four-channel epochs.
        # Explicit start times are allowed to include silent receiver windows.
        epochs = sorted(visible)
        candidates = []
        for i, t in enumerate(epochs):
            if len(visible[t]) < 4:
                continue
            seq = epochs[i:i+11]
            if len(seq) != 11 or any(s - t != j * 60 * 10**9 for j, s in enumerate(seq)):
                continue
            counts = [len(visible[s]) for s in seq[:8]]
            candidates.append(((sum(c >= 4 for c in counts), min(counts), sum(counts)), seq))
        if not candidates:
            raise ValueError("No exact common OCM pass supports this diagnostic")
        _, times = max(candidates, key=lambda candidate: candidate[0])
    # Templates may come from an earlier pass of the same archived objects.
    # Keep all supplied revisions when replaying them, including invisible ones.
    selected = sorted(tracks if code5_template_utc else {n for t in times for n in visible[t]})
    def epoch(t):
        return {"utc": labels[t],
                "positions_ecef_m": {n: tracks[n][t][:3] for n in selected if t in tracks[n]},
                "velocities_ecef_m_s": {n: tracks[n][t][3:] for n in selected if t in tracks[n]}}
    template = {}
    if code5_template_utc is not None:
        template_time = tai_ns(code5_template_utc)
        if template_time not in labels:
            raise ValueError("Missing exact source OCM epoch for the Code 5 template")
        template["code5_template_epoch"] = epoch(template_time)
    dataset = report["acquisitions"][0]["dataset"]
    meta = Path(dataset["metadata_path"])
    if hashlib.sha256(meta.read_bytes()).hexdigest() != dataset["metadata_sha256"]:
        raise ValueError("SigMF metadata digest mismatch")
    config = json.loads(meta.read_bytes())["global"]
    if (config["core:datatype"], config["core:sample_rate"], config.get("core:num_channels", 1)) != ("ci16_le", 250000000, 1):
        raise ValueError("The diagnostic channel requires the published 250 MS/s IQ layout")
    payload = (meta.parent / config["core:dataset"]).read_bytes()
    if hashlib.sha512(payload).hexdigest() != dataset["dataset_sha512"]:
        raise ValueError("IQ source digest mismatch")
    first = rec["window_sample_start"] + math.floor(rec["pss_sample_offset"])
    burst = payload[first*4:(first+96)*4]
    if len(burst) != 96*4:
        raise ValueError("The reference burst is truncated")
    return {"schema":"leopnt-navigation-case/v1","diagnostic":True,
            "broadcast":broadcast_reference(report["acquisitions"][0]["segments"], payload,
                                            config, dataset["dataset_sha512"], broadcast_iq),
            "frame":"ITRF2000","time_system":"UTC","anchor_ecef_m":anchor,
            "pulse":{"datatype":"ci16_le","sample_rate_hz":config["core:sample_rate"],
                     "dataset_sha512":dataset["dataset_sha512"],"first_complex_sample":first,
                     "sha256":hashlib.sha256(burst).hexdigest(),
                     "iq":list(struct.unpack("<192h",burst))},
            "anchor_source":{"field":"ground_vector_ecef_m","counter":rec["counter"],
                             "metadata_sha256":report["acquisitions"][0]["dataset"]["metadata_sha256"],
                             "usage":"virtual launch site only"},
            "sources":[sources[n] for n in selected],
            "epochs":[epoch(t) for t in times], **template}


if __name__ == "__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("ocm_directory",type=Path)
    p.add_argument("--report",type=Path,default=Path("viewer/web/reports/reference-flight.json"))
    p.add_argument("--start-utc",help="start at this printed UTC and require eleven one-minute exact OCM epochs")
    p.add_argument("--code5-template-utc",help="include the original OCM state for checking and retiming a diagnostic Code 5 allocation")
    p.add_argument("--broadcast-iq",type=Path,help="write the independently indexed reference IQ")
    args=p.parse_args()
    print(json.dumps(generate(args.ocm_directory.glob("STARLINK-*.txt"),args.report,args.start_utc,args.broadcast_iq,args.code5_template_utc),indent=2,allow_nan=False))
