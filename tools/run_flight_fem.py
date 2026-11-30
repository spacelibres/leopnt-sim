#!/usr/bin/env python3
"""Run two supplied GetDP cases and evaluate their outputs against local OCMs.

The project supplies no aircraft mesh, loads, feed excitation or gain pattern.
Each case must contain its physical formulation and post-operation. Only fresh
post-operation outputs from this invocation reach the receiver model.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def relative(name):
    path = Path(name)
    if path.is_absolute() or ".." in path.parts or not path.parts:
        raise ValueError(f"expected a relative case path, got {name!r}")
    return path


def run_case(stage, case, case_root, work, getdp, transferred_mesh=None):
    folder = work / stage
    folder.mkdir()
    sources = {}
    for filename in case["inputs"]:
        local = relative(filename)
        path = (case_root / local).resolve(strict=True)
        if not path.is_relative_to(case_root):
            raise ValueError(f"{stage} input is outside its case directory: {filename}")
        target = folder / local
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, target)
        sources[filename] = digest(target)
    problem = relative(case["problem"])
    mesh = relative(case["mesh"])
    if transferred_mesh:
        if (folder / mesh).exists():
            raise ValueError("coupled mesh conflicts with a staged electromagnetic mesh")
        (folder / mesh).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(transferred_mesh, folder / mesh)
        sources[str(mesh)] = digest(folder / mesh)
    if not (folder / problem).is_file() or not (folder / mesh).is_file():
        raise ValueError(f"{stage} requires its input problem and mesh")
    product = folder / relative(case["output"])
    mesh_product = folder / relative(case["deformed_mesh_output"]) if "deformed_mesh_output" in case else None
    if product.exists() or (mesh_product and mesh_product.exists()):
        raise ValueError(f"{stage} outputs must be generated in this run")
    command = [getdp, str(problem), "-msh", str(mesh), "-solve", case["resolution"],
               "-pos", case["post_operation"]]
    subprocess.run(command, cwd=folder, check=True, stdout=sys.stderr)
    payload = json.loads(product.read_text())
    expected = {"structural": ("leopnt-flight/v1", "structural_fem", "samples"),
                "electromagnetic": ("leopnt-antenna/v1", "electromagnetic_fem", "cells")}
    schema, kind, rows = expected[stage]
    if payload.get("schema") != schema or payload.get("source_kind") != kind or not payload.get(rows):
        raise ValueError(f"{stage} post-operation must export {schema} with {rows} and {kind} provenance")
    evidence = {"case": str(case_root), "input_sha256": sources, "problem": str(problem),
                "resolution": case["resolution"], "post_operation": case["post_operation"],
                "output_sha256": digest(product), "source": payload.get("source")}
    if mesh_product:
        evidence["deformed_mesh_sha256"] = digest(mesh_product)
    return product, evidence, mesh_product


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--ocm", action="append", type=Path, default=[])
    parser.add_argument("--reference-telemetry", type=Path, help="measured aircraft poses for comparison")
    parser.add_argument("--sigmf", action="append", type=Path, default=[], help="recorded I/Q dataset metadata")
    parser.add_argument("--receiver-log", type=Path, help="hardware tracking-channel snapshots")
    parser.add_argument("--getdp", default="getdp")
    parser.add_argument("--simulate", default="starlink-simulate")
    parser.add_argument("--mask", type=float)
    args = parser.parse_args()
    manifest = json.loads(args.manifest.read_text())
    if manifest["schema"] != "leopnt-fem/v1":
        raise ValueError("expected leopnt-fem/v1")
    getdp = shutil.which(args.getdp)
    simulate = shutil.which(args.simulate)
    if not getdp or not simulate:
        raise ValueError("both the GetDP solver and starlink-simulate executable are required")
    base = args.manifest.resolve().parent
    with tempfile.TemporaryDirectory(prefix="leopnt-fem-") as name:
        work = Path(name)
        outputs = {}
        evidence = {}
        mesh = None
        for stage in ("structural", "electromagnetic"):
            case = manifest[stage]
            directory = (base / case["directory"]).resolve(strict=True)
            outputs[stage], evidence[stage], mesh = run_case(
                stage, case, directory, work, str(Path(getdp).resolve()), mesh)
        command = [simulate, "flight", "--telemetry", str(outputs["structural"]),
                   "--antenna", str(outputs["electromagnetic"])]
        for ocm in args.ocm:
            command.extend(["--ocm", str(ocm)])
        for capture in args.sigmf:
            command.extend(["--sigmf", str(capture)])
        if args.reference_telemetry is not None:
            command.extend(["--reference-telemetry", str(args.reference_telemetry)])
        if args.receiver_log is not None:
            command.extend(["--receiver-log", str(args.receiver_log)])
        if args.mask is not None:
            command.extend(["--mask", str(args.mask)])
        report = json.loads(subprocess.check_output(command))
        report["fem_cases"] = evidence
        report["solver_binary_sha256"] = digest(Path(getdp))
        json.dump(report, sys.stdout, ensure_ascii=False, allow_nan=False, indent=2)
        print()


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        print(f"FEM run unavailable: {error}", file=sys.stderr)
        sys.exit(1)
