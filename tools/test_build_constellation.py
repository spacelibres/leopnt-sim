"""Use original SpaceX text to exercise the epoch and revision rejection paths."""
import json
from pathlib import Path
import tempfile
import unittest
from build_constellation import build, catalog_names

ROOT = Path(__file__).resolve().parents[1]
CASE = ROOT / "viewer/web/reports/navigation-case.json"
SOURCE = ROOT / "data/ephemerides/navigation-case"


class ConstellationTests(unittest.TestCase):
    def test_exact_epochs_and_digest(self):
        case = json.loads(CASE.read_text())
        name = case["sources"][0]["object"]
        if not (SOURCE / (name + ".txt")).exists():
            self.skipTest("local SpaceX OCM file not installed")
        exact = case["epochs"][0]["utc"]
        offset = exact.replace(".000000Z", ".000000001Z")
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            manifest = d / "manifest"
            other = case["sources"][1]["object"]
            manifest.write_text(name + "\n" + other + "\n" + name)
            case["sources"] = case["sources"][:1]
            case["epochs"] = [{"utc": exact}, {"utc": offset}]
            ep = d / "epochs"
            ep.write_text(json.dumps(case))
            output = build(manifest, d, ep, SOURCE)
            self.assertEqual(output["objects"], [name, other])
            self.assertEqual(len(output["epochs"][exact]), 1)
            self.assertEqual(output["epochs"][offset], [])
            self.assertIn(other, output["missing_files"])
            # A comment-only change is a different byte revision of the same
            # observations. Both positions at the exact epoch must coincide.
            raw = (SOURCE / (name + ".txt")).read_bytes()
            (d / (name + ".txt")).write_bytes(raw.replace(b"META_START", b"COMMENT test copy\nMETA_START", 1))
            output = build(manifest, d, ep, SOURCE)
            revision = output["archive_revisions"][name]
            self.assertNotEqual(output["sources"][name]["sha256"], revision["source"]["sha256"])
            self.assertEqual(revision["positions_ecef_m"], {exact: output["epochs"][exact][0][1:]})
            self.assertEqual(revision["exact_epochs"], [exact])
            case["sources"][0]["sha256"] = "0" * 64
            ep.write_text(json.dumps(case))
            rejected = build(manifest, d, ep, SOURCE)
            self.assertEqual(rejected["epochs"][exact], [])
            self.assertIn("hash", rejected["missing_files"][name])

    def test_ambiguous_manifest(self):
        with self.assertRaises(ValueError):
            catalog_names(b"STARLINK-1 STARLINK-2\n")
