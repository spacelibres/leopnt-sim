"""Diagnostic controls for exact elapsed time in the local OCM case builder."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import build_navigation_case as builder


class ArchiveClockTests(unittest.TestCase):
    def test_overlap_pass_rebuilds_from_pinned_files_and_a_separate_template_epoch(self):
        root = Path(__file__).resolve().parents[1]
        reports = root / "viewer/web/reports"
        saved = json.loads((reports / "overlap-flight.json").read_bytes())
        files = sorted((root / "data/ephemerides/navigation-case").glob("STARLINK-*.txt"))
        original = json.loads((reports / "four-code5-diagnostic.json").read_bytes())["snapshots"][0]
        result = builder.generate(files, reports / "reference-flight.json",
                                  start_utc=saved["epochs"][0]["utc"], code5_template_utc=original["utc"])
        self.assertEqual(saved, result)
        self.assertNotIn(original["utc"], [e["utc"] for e in saved["epochs"]])
        self.assertTrue(all(c["channel_id"] in saved["code5_template_epoch"]["positions_ecef_m"]
                            for c in original["channels"]))
        with self.assertRaisesRegex(ValueError, "Missing exact source OCM"):
            builder.generate(files, reports / "reference-flight.json", start_utc=saved["epochs"][0]["utc"],
                             code5_template_utc=original["utc"].replace(".000000Z", ".000000001Z"))

    def test_utc_labels(self):
        ns = builder.tai_ns
        self.assertEqual(ns("2017-01-01T00:00:00Z") - ns("2016-12-31T23:59:60.999999996Z"), 4)
        self.assertEqual(ns("2017-01-01T00:00:00Z") - ns("2016-12-31T23:59:59Z"), 2_000_000_000)
        self.assertEqual(ns("2026-01-01T00:00:00.10Z"), ns("2026-01-01T00:00:00.1Z"))
        for utc in ["2017-02-30T00:00:00Z", "2017-01-01T23:59:60Z", "2026-01-01T12:00:00.0000000001Z"]:
            with self.subTest(utc=utc), self.assertRaises(ValueError):
                ns(utc)

    def test_off_cadence_and_conflicting_states(self):
        dates = [f"2026-01-01T00:{i:02}:00Z" for i in range(11)]
        state = [7_000_000, 0, 0, 0, 0, 0]
        track = dict.fromkeys(dates, state)
        track[dates[5].replace("Z", ".000000001Z")] = track.pop(dates[5])
        rec = {"ground_vector_ecef_m": [6378137, 0, 0]}
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory, "reference.json")
            report.write_text(json.dumps({"acquisitions": [{"segments": [{"verified_code5_records": [rec]}]}]}))
            files = [Path(f"test-{i}.txt") for i in range(4)]
            with patch.object(builder, "read_track", return_value=(track, {})):
                with self.assertRaisesRegex(ValueError, "No exact common OCM pass"):
                    builder.generate(files, report)
                track[dates[0].replace("Z", ".0Z")] = [state[0] + 1, *state[1:]]
                with self.assertRaisesRegex(ValueError, "conflicting CARTPV state"):
                    builder.generate(files, report)


if __name__ == "__main__":
    unittest.main()
