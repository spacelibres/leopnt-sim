"""Extract two complete original BKG RINEX members and decode their Hatanaka text."""

import hashlib
import json
from pathlib import Path
import sys
import tarfile

import hatanaka


STATIONS = {"brux": "BRUX00BEL_S", "delft": "DLF100NLD_R", "jfng": "JFNG00CHN_R"}
WINDOWS = {"0000": 0, "0015": 900}
ROOT = "https://igs.bkg.bund.de/root_ftp/IGS/highrate/2024/132/"
ARCHIVE = Path("logs/gnss-field/velocity-2024132")
STAGING = Path("target/gnss-velocity-1hz-2024132")


def evidence(path):
    return {"path": str(path.as_posix()), "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


def describe(text, station, start):
    records = text.decode("ascii").splitlines()
    ending = next(i for i, line in enumerate(records) if line[60:].strip() == "END OF HEADER")
    tags = {line[60:].strip(): line[:60].strip() for line in records[:ending]}
    source = json.loads((Path("logs/gnss-field/storm-2024132") / f"{station}-2024132.json").read_text(encoding="utf-8"))
    official = source["observation_header"]
    assert tags["MARKER NAME"].upper() in (official["marker"].upper(), source["station"])
    if tags.get("MARKER NUMBER"):
        assert tags["MARKER NUMBER"] == official["domes"]
    declared_interval = float(tags["INTERVAL"]) if "INTERVAL" in tags else None
    assert declared_interval in (None, 1.0)
    assert tags["TIME OF FIRST OBS"].endswith("GPS")
    epochs = []
    explicit_offset = 0
    for line in records[ending + 1:]:
        if not line.startswith(">"):
            continue
        fields = line[1:35].split()
        assert list(map(int, fields[:3])) == [2024, 5, 11]
        hour, minute = map(int, fields[3:5])
        second = float(fields[5])
        if int(fields[6]) not in (0, 1):
            continue
        elapsed = hour * 3600 + minute * 60 + second
        assert elapsed.is_integer() and start <= elapsed < start + 900
        epochs.append(int(elapsed))
        explicit_offset += bool(line[41:].strip())
    assert epochs == sorted(set(epochs)) and epochs
    observation_types = {system: [] for system in ("G", "C")}
    system = None
    for line in records[:ending]:
        if line[60:].strip() == "SYS / # / OBS TYPES":
            system = line[0].strip() or system
            if system in observation_types:
                observation_types[system].extend(line[7:60].split())
    return {
        "marker_name": tags["MARKER NAME"],
        "domes": tags.get("MARKER NUMBER"),
        "receiver": tags.get("REC # / TYPE / VERS"),
        "antenna": tags.get("ANT # / TYPE"),
        "arp_delta_hen": tags.get("ANTENNA: DELTA H/E/N"),
        "clock_offset_applied_header": tags.get("RCV CLOCK OFFS APPL"),
        "declared_interval_s": declared_interval,
        "epoch_observations": len(epochs),
        "epochs_with_receiver_offset_field": explicit_offset,
        "missing_1s_epochs": 900 - len(epochs),
        "decoded_gps_and_bds_observation_types": observation_types,
    }


def main(station, prefix):
    site = STATIONS[station]
    remote_file = f"{site}_20241320000_01D_01S_MO.crx.tar.gz"
    required = {f"{site}_2024132{name}_15M_01S_MO.crx": name for name in WINDOWS}
    input_dir = ARCHIVE / "input"
    input_dir.mkdir(exist_ok=True)
    windows = []
    with tarfile.open(prefix, "r|gz") as archive:
        for member in archive:
            name = Path(member.name).name
            if name not in required:
                continue
            assert member.isfile()
            raw = archive.extractfile(member).read()
            assert len(raw) == member.size
            compact = input_dir / name
            compact.write_bytes(raw)
            text = hatanaka.decompress(raw)
            normalized = STAGING / f"{name[:-4]}.rnx"
            normalized.write_bytes(text)
            label = required.pop(name)
            windows.append({
                "name": label, "cadence_s": 1, "source_member": evidence(compact),
                "tar_member_header_offset": member.offset, "tar_member_size_bytes": member.size,
                "observation": evidence(normalized), "header_and_cadence": describe(text, station, WINDOWS[label]),
            })
            if not required:
                break
    assert not required, f"Provided archive prefix lacks complete members: {required}"
    manifest = {
        "provenance": "decoded",
        "origin": ROOT + remote_file,
        "origin_acquired_prefix": evidence(prefix),
        "origin_first_byte": 0,
        "origin_captured_size_bytes": prefix.stat().st_size,
        "hatanaka_version": hatanaka.__version__,
        "windows": windows,
    }
    (ARCHIVE / f"{station}-1hz-inputs.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    for row in windows:
        print(station, row["name"], json.dumps(row["header_and_cadence"]))


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]))
