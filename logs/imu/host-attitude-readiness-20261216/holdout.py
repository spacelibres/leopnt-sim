"""Capture another coordinated COM3 NAV-SOL and COM5 attitude trial."""

from datetime import datetime, timezone
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "host-receipts-bench-20261216"))
import nav_sol_aba as bench


def main():
    bench.EXE = Path("target/debug/starlink-attitude.exe").resolve()
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    root = Path(__file__).resolve().parent / "live" / stamp
    root.mkdir(parents=True)
    trial = bench.Bench(root)
    print(root, flush=True)
    with bench.receiver_port() as port:
        baseline, rate = trial.configuration(port, "baseline")
    trial.report["baseline"] = bench.snapshot(baseline, rate)
    bench.dump(root / "baseline.json", trial.report["baseline"])
    try:
        trial.configure("holdout", {bench.NAV_SOL: 1}, baseline, rate)
        print("COM3 NAV-SOL at 5 Hz verified. Recording COM3 and COM5.", flush=True)
        trial.record_stage("holdout", "casic-nav-sol")
    finally:
        try:
            if trial.touched or trial.rate_touched:
                trial.restore(baseline, rate)
            with bench.receiver_port() as port:
                restored = trial.configuration(port, "independent-restore")
            if restored != (baseline, rate):
                raise RuntimeError("independent configuration readback differs from baseline")
            trial.report["independent_restore_verified"] = True
        finally:
            bench.dump(root / "session.json", trial.report)


if __name__ == "__main__":
    main()
