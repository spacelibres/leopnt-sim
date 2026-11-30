"""Index verified SpaceX CARTPV rows for matching receiver recordings offline."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import struct

from build_constellation import read_samples
from build_navigation_case import tai_ns


def publish_index(index, output):
    payload = json.dumps(index, separators=(",", ":"), allow_nan=False).encode()
    digest = hashlib.sha256(payload).hexdigest()
    tmp = output / (digest + ".json.tmp")
    tmp.write_bytes(payload)
    tmp.replace(output / (digest + ".json"))
    # Readers see the new source table only after every file it references exists.
    tmp = output / "manifest.json.tmp"
    tmp.write_text(json.dumps({"inventory_sha256": index["inventory_sha256"], "index_sha256": digest}))
    tmp.replace(output / "manifest.json")


def build(archive, cases, output):
    receipt = json.loads((archive / "verification.json").read_bytes())
    inventory = (archive / "ocm-inventory.jsonl").read_bytes()
    inventory_hash = hashlib.sha256(inventory).hexdigest()
    if inventory_hash != receipt["downloaded_file_inventory"]["sha256"]:
        raise ValueError("inventory hash differs from the OCM verification receipt")
    sources = [json.loads(line) for line in inventory.splitlines()]
    if len({s["object"] for s in sources}) != len(sources) or len(sources) != receipt["downloaded_objects"]:
        raise ValueError("incomplete or duplicate OCM inventory")
    epochs = {}
    for case in cases:
        data = json.loads(case.read_bytes())
        for e in data["epochs"] + ([data["code5_template_epoch"]] if data.get("code5_template_epoch") else []):
            epochs[tai_ns(e["utc"])] = e["utc"]
    if not epochs:
        raise ValueError("missing flight epochs")
    seconds = sorted({t[:19].encode() for t in epochs.values()})
    pattern = re.compile(rb"^(?:" + b"|".join(seconds) + rb")(?:\.\d{1,9})?Z[ \t][^\n]*", re.M)
    def read(entry):
        name = entry["object"]
        if not re.fullmatch(r"STARLINK-[0-9]+", name):
            raise ValueError("invalid OCM object name")
        source, states = read_samples(archive / "ocm" / (name + ".txt"), epochs, pattern, entry["sha256"])
        if any(entry[k] != v for k, v in source.items()):
            raise ValueError("metadata differs from the archived receipt for " + name)
        return {"object": name, **source}, states

    bodies = {tick: bytearray() for tick in epochs}
    identities = []
    with ThreadPoolExecutor(max_workers=8) as pool:
        for i, (source, states) in enumerate(pool.map(read, sources)):
            identities.append(source)
            for tick, pv in states.items():
                bodies[tick].extend(struct.pack("<I6d", i, *(v * 1000 for v in pv)))
    output.mkdir(parents=True, exist_ok=True)
    files = {}
    for tick, body in bodies.items():
        sha = hashlib.sha256(body).hexdigest()
        path = output / (sha + ".bin")
        tmp = path.with_suffix(".bin.tmp")
        tmp.write_bytes(body)
        tmp.replace(path)
        files[epochs[tick]] = {"sha256": sha, "rows": len(body) // 52}
    index = {"schema": "leopnt-replay-orbits/v1", "inventory_sha256": inventory_hash,
             "frame": "ITRF2000", "time_system": "UTC", "ccsds_ocm_version": "3.0",
             "row_format": "little-endian u32 source index, 3 f64 position (m), 3 f64 velocity (m/s)",
             "sources": identities, "epochs": files,
             "provenance": {"decoded": ["OCM identity and UTC"], "derived": ["row counts, indices, hashes and SI unit conversions"],
                            "unavailable": ["no state outside exact published epochs"], "fitted_nuisance": []}}
    publish_index(index, output)
    return index


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--case", type=Path, action="append", required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    index = build(args.archive, args.case, args.out)
    print(len(index["sources"]), "verified OCM files;", len(index["epochs"]), "exact epochs;",
          sum(e["rows"] for e in index["epochs"].values()), "phase-space states")
