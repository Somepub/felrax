#!/usr/bin/env python3
"""Capture the pinned reference and production Felrax vectors for the catalog."""

import argparse
import concurrent.futures
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[2]
TOOLS = Path(__file__).resolve().parent
REFERENCE_REVISION = "5702c455a3b6a9a549cd6d13d4cc5eeeab72861f"
BACKGROUND = "#b8b8b8"


def run(*args, **kwargs):
    return subprocess.run(args, cwd=ROOT, check=True, text=True, capture_output=True, **kwargs)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def build_capture_binary():
    result = run("cargo", "build", "--locked", "-p", "felrax-core", "--features",
                 "milgraphics", "--example", "milgraphics_capture", "--message-format=json")
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if (message.get("reason") == "compiler-artifact"
                and message.get("target", {}).get("name") == "milgraphics_capture"
                and message.get("executable")):
            return message["executable"]
    raise RuntimeError("Cargo did not report the capture executable")


def capture_one(name, output, binary):
    record = {"name": name}
    try:
        fixture = output / "fixtures" / f"{name}.json"
        ref_svg = output / "reference-svg" / f"{name}.svg"
        app_svg = output / "felrax-svg" / f"{name}.svg"
        if not fixture.is_file() or not ref_svg.is_file():
            raise RuntimeError("Reference fixture or SVG is missing")
        # Preserve the reference image even when Felrax has no mapping yet.
        run("rsvg-convert", f"--background-color={BACKGROUND}", str(ref_svg),
            "-o", str(output / "reference" / f"{name}.png"))
        run(binary, str(fixture), str(app_svg))
        run("rsvg-convert", f"--background-color={BACKGROUND}", str(app_svg),
            "-o", str(output / "felrax" / f"{name}.png"))
        record["status"] = "captured"
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        record["status"] = "error"
        record["error"] = (error.stderr.strip() if isinstance(error, subprocess.CalledProcessError)
                           else str(error))
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, required=True, help="Built pinned reference checkout")
    parser.add_argument("--output", type=Path, required=True, help="New or empty output directory")
    parser.add_argument("--jobs", type=int, default=min(4, os.cpu_count() or 1))
    parser.add_argument("--resolution-factor", type=float, default=1.0,
                        help="Scale the reference viewport resolution for zoom testing")
    parser.add_argument("--variant", choices=("deformed",),
                        help="Apply a deterministic change to the input geometry")
    args = parser.parse_args()
    output = args.output.resolve()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if not math.isfinite(args.resolution_factor) or args.resolution_factor <= 0:
        parser.error("--resolution-factor must be finite and positive")
    if output.exists() and any(output.iterdir()):
        parser.error("--output must be empty to protect existing evidence")
    reference = args.reference.resolve()
    revision = None
    if (reference / ".git").exists():
        revision = run("git", "-C", str(reference), "rev-parse", "HEAD").stdout.strip()
        if revision != REFERENCE_REVISION:
            parser.error("Reference checkout is not at the pinned revision")
    # A built git archive has no .git directory. The capture adapter verifies
    # the pinned script hash before running it and records the actual hash.
    binary = build_capture_binary()
    output.mkdir(parents=True, exist_ok=True)
    for directory in ("reference", "felrax", "felrax-svg"):
        (output / directory).mkdir()
    reference_args = ["node", str(TOOLS / "capture-reference-catalog.cjs"),
                      str(args.reference.resolve()), str(output), str(args.resolution_factor)]
    if args.variant:
        reference_args.append(args.variant)
    print(run(*reference_args).stdout.strip(), flush=True)
    reference = json.loads((output / "reference-captures.json").read_text())
    names = [entry["name"] for entry in reference["records"]]
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as executor:
        records = list(executor.map(lambda name: capture_one(name, output, binary), names))
    metadata = {
        "reference_revision_expected": REFERENCE_REVISION,
        "reference_checkout_revision": revision,
        "reference_script_sha256": reference["source_sha256"],
        "background": BACKGROUND,
        "resolution_factor": args.resolution_factor,
        "variant": args.variant or "baseline",
        "felrax_revision": run("git", "rev-parse", "HEAD").stdout.strip(),
        "felrax_worktree_modified": bool(run("git", "status", "--short").stdout.strip()),
        "felrax_capture_binary_sha256": sha256(Path(binary)),
        "rustc": run("rustc", "--version").stdout.strip(),
        "node": run("node", "--version").stdout.strip(),
        "rsvg": run("rsvg-convert", "--version").stdout.strip(),
        "sans_serif_font": run("fc-match", "sans-serif").stdout.splitlines()[0],
        "fixtures": {path.stem: sha256(path) for path in (output / "fixtures").glob("*.json")},
        "capture_results": records,
        "reference_results": reference["records"],
    }
    (output / "metadata.json").write_text(json.dumps(metadata, indent=2) + "\n")
    comparison = subprocess.run([
        sys.executable, str(TOOLS / "compare-captures.py"), "--reference", str(output / "reference"),
        "--felrax", str(output / "felrax"), "--output", str(output / "comparisons"),
        "--metadata", str(output / "metadata.json"), "--background", BACKGROUND,
    ], cwd=ROOT)
    print(f"Evidence: {output / 'comparisons' / 'index.html'}")
    return comparison.returncode


if __name__ == "__main__":
    raise SystemExit(main())
