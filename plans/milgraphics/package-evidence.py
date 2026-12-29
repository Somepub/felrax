#!/usr/bin/env python3
"""Package a capture run for offline review and hash verification."""
import argparse
import json
from pathlib import Path
import re
import zipfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--captures", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    comparisons = args.captures / "comparisons"
    manifest = json.loads((comparisons / "manifest.json").read_text())
    names = [entry["name"] for entry in manifest["captures"]]
    if len(set(names)) != len(names) or any(not re.fullmatch(r"[A-Za-z0-9_-]+", n) for n in names):
        parser.error("Capture names must be unique and safe for filenames")
    if any(entry["status"] != "captured" for entry in manifest["captures"]):
        parser.error("Cannot package a run with failed captures")
    files = [(comparisons / name, name) for name in ("manifest.json", "index.html")]
    for name in names:
        for kind in ("reference", "felrax", "side-by-side", "diff"):
            files.append((comparisons / name / f"{kind}.png", f"{name}/{kind}.png"))
        files.append((args.captures / "fixtures" / f"{name}.json", f"fixtures/{name}.json"))
    if any(not source.is_file() for source, _ in files):
        parser.error("A capture or fixture is missing")
    with zipfile.ZipFile(args.output, "x", compression=zipfile.ZIP_DEFLATED) as archive:
        for source, destination in files:
            info = zipfile.ZipInfo(destination, date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, source.read_bytes())


if __name__ == "__main__":
    main()
