import hashlib
import json
from pathlib import Path
import struct
import tempfile
import unittest

from build_replay_orbits import build


class ReplayOrbitTests(unittest.TestCase):
    def test_packed_si_revision_and_missing_epoch(self):
        root = Path(__file__).resolve().parents[1]
        case = json.loads((root / "viewer/web/reports/navigation-case.json").read_bytes())
        source = case["sources"][0]
        name = source["object"]
        original = root / "data/ephemerides/navigation-case" / (name + ".txt")
        if not original.exists():
            self.skipTest("original SpaceX navigation-case file unavailable")
        utc = case["epochs"][0]["utc"]
        offset = utc.replace(".000000Z", ".000000001Z")
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp)
            (archive / "ocm").mkdir()
            local = archive / "ocm" / original.name
            local.symlink_to(original)
            source_meta = json.loads((root / "viewer/web/reports/constellation.json").read_bytes())["sources"][name]
            inventory = json.dumps({"object": name, **source_meta}).encode() + b"\n"
            sha = hashlib.sha256(inventory).hexdigest()
            (archive / "ocm-inventory.jsonl").write_bytes(inventory)
            (archive / "verification.json").write_text(json.dumps({
                "downloaded_file_inventory": {"sha256": sha}, "downloaded_objects": 1}))
            case_file = archive / "case.json"
            case_file.write_text(json.dumps({"epochs": [{"utc": utc}, {"utc": offset}]}))
            output = archive / "web"
            index = build(archive, [case_file], output)
            manifest = json.loads((output / "manifest.json").read_bytes())
            published = (output / (manifest["index_sha256"] + ".json")).read_bytes()
            self.assertEqual(hashlib.sha256(published).hexdigest(), manifest["index_sha256"])
            self.assertEqual(json.loads(published), index)
            block = index["epochs"][utc]
            raw = (output / (block["sha256"] + ".bin")).read_bytes()
            self.assertEqual(hashlib.sha256(raw).hexdigest(), block["sha256"])
            values = struct.unpack("<I6d", raw)
            self.assertEqual(values[0], 0)
            self.assertEqual(list(values[1:4]), case["epochs"][0]["positions_ecef_m"][name])
            self.assertEqual(list(values[4:]), case["epochs"][0]["velocities_ecef_m_s"][name])
            self.assertEqual(index["epochs"][offset]["rows"], 0)
            self.assertEqual(index["sources"][0]["sha256"], source["sha256"])
            local.unlink()
            local.write_bytes(original.read_bytes() + b"\n")
            with self.assertRaisesRegex(ValueError, "hash"):
                build(archive, [case_file], output)
            (archive / "ocm-inventory.jsonl").write_bytes(inventory + b"\n")
            with self.assertRaisesRegex(ValueError, "inventory hash"):
                build(archive, [case_file], output)
            self.assertEqual(json.loads((output / "manifest.json").read_bytes()), manifest)
