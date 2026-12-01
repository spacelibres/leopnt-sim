"""Exercise the case hand-off with file fixtures. No physical solution is claimed."""
import json
import io
from contextlib import redirect_stdout
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from run_flight_fem import digest, main, run_case


class CaseHandoff(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.src = self.root / "inputs"
        self.src.mkdir()
        self.work = self.root / "work"
        self.work.mkdir()
        for name in ("problem.pro", "mesh.msh"):
            (self.src / name).write_text("file hand-off test")
        self.case = dict(inputs=["problem.pro", "mesh.msh"], problem="problem.pro",
                         mesh="mesh.msh", resolution="UnitTest", post_operation="Export",
                         output="result.json")

    def run_structural(self):
        return run_case("structural", self.case, self.src, self.work, "getdp")

    def test_rejects_stale_output_before_solving(self):
        (self.src / "result.json").write_text("{}")
        self.case["inputs"].append("result.json")
        with patch("subprocess.run") as solver, self.assertRaisesRegex(ValueError, "this run"):
            self.run_structural()
        solver.assert_not_called()

    def test_failed_solver_and_absent_output_do_not_yield_results(self):
        with patch("subprocess.run", side_effect=subprocess.CalledProcessError(1, "getdp")):
            with self.assertRaises(subprocess.CalledProcessError):
                self.run_structural()
        self.work = self.root / "other"
        self.work.mkdir()
        with patch("subprocess.run"), self.assertRaises(FileNotFoundError):
            self.run_structural()

    def test_transferred_mesh_is_the_fresh_structural_product(self):
        self.case["deformed_mesh_output"] = "deformed.msh"

        def postprocess(command, *, cwd, check, stdout):
            self.assertEqual(command[4:], ["-solve", "UnitTest", "-pos", "Export"])
            self.assertTrue(check)
            payload = {"source": "unit test only"}
            if cwd.name == "structural":
                (cwd / "deformed.msh").write_text("unit test mesh product")
                payload.update(schema="leopnt-flight/v1", source_kind="structural_fem",
                               samples=[{"utc": None}])
            else:
                payload.update(schema="leopnt-antenna/v1", source_kind="electromagnetic_fem",
                               cells=[{"gain_bounds_dbi": None}])
            (cwd / "result.json").write_text(json.dumps(payload))

        with patch("subprocess.run", side_effect=postprocess):
            _, structural, mesh = self.run_structural()
            case = dict(self.case, inputs=["problem.pro"])
            del case["deformed_mesh_output"]
            _, em, _ = run_case("electromagnetic", case, self.src, self.work, "getdp", mesh)
        self.assertEqual(structural["deformed_mesh_sha256"], em["input_sha256"]["mesh.msh"])
        self.assertNotEqual(em["input_sha256"]["mesh.msh"], digest(self.src / "mesh.msh"))

    def test_wrong_output_role_is_rejected(self):
        def postprocess(command, *, cwd, **kwargs):
            (cwd / "result.json").write_text('{"schema":"leopnt-flight/v1","source_kind":"telemetry"}')
        with patch("subprocess.run", side_effect=postprocess), self.assertRaisesRegex(ValueError, "structural_fem"):
            self.run_structural()

    def test_driver_passes_only_supplied_observations_to_the_flight_receiver(self):
        manifest = self.root / "manifest.json"
        stage = dict(self.case, directory="inputs")
        manifest.write_text(json.dumps(dict(schema="leopnt-fem/v1", structural=stage,
                                            electromagnetic=stage)))
        supplied = ["--ocm", "orbit.txt", "--sigmf", "A.sigmf-meta", "--sigmf", "B.sigmf-meta",
                    "--reference-telemetry", "flight.json", "--receiver-log", "locks.json"]
        for extra in ([], supplied):
            with self.subTest(extra=extra):
                def assess(command):
                    self.assertEqual(command[1:3], ["flight", "--telemetry"])
                    self.assertEqual(command[4], "--antenna")
                    self.assertEqual(command[6:], extra)
                    return b'{"pose_comparison":{"status":"unavailable"}}'

                out = io.StringIO()
                stages = [(self.root / "model.json", {}, None), (self.root / "antenna.json", {}, None)]
                with patch.object(sys, "argv", ["fem", str(manifest), *extra]), \
                     patch("shutil.which", return_value=sys.executable), \
                     patch("run_flight_fem.run_case", side_effect=stages), \
                     patch("subprocess.check_output", side_effect=assess), redirect_stdout(out):
                    main()
                self.assertEqual(json.loads(out.getvalue())["pose_comparison"]["status"], "unavailable")


if __name__ == "__main__":
    unittest.main()
