#!/usr/bin/env python3
"""Verify that visual review records match the captured PNG files."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import zipfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--captures", type=Path, required=True, help="Comparison directory or ZIP archive")
    parser.add_argument("--reviews", type=Path, required=True)
    parser.add_argument("--catalog", type=Path, default=Path(__file__).with_name("catalog.csv"))
    args = parser.parse_args()
    with args.catalog.open(newline="", encoding="utf-8") as file:
        names = [row["name"] for row in csv.DictReader(file)]
    with args.reviews.open(newline="", encoding="utf-8") as file:
        rows = list(csv.DictReader(file))
    reviews = {row["name"]: row for row in rows}
    if len(reviews) != len(rows) or len(set(names)) != len(names):
        parser.error("duplicate catalog or review names")
    archive = zipfile.ZipFile(args.captures) if args.captures.is_file() else None

    def read(relative):
        return archive.read(relative) if archive else (args.captures / relative).read_bytes()

    manifest = json.loads(read("manifest.json"))
    captures = {entry["name"]: entry for entry in manifest["captures"]}
    counts = {"pass": 0, "fail": 0, "pending": 0, "stale": 0}
    for name in names:
        review = reviews.get(name)
        capture = captures.get(name, {})
        if not review or capture.get("status") != "captured":
            counts["pending"] += 1
            continue
        try:
            current = all(
                review[f"{renderer}_sha256"] == digest(read(f"{name}/{renderer}.png"))
                for renderer in ("reference", "felrax")
            )
        except (OSError, KeyError, zipfile.BadZipFile):
            current = False
        if not current:
            counts["stale"] += 1
        elif review.get("decision") in ("pass", "fail") and review.get("reviewer") and review.get("notes"):
            counts[review["decision"]] += 1
        else:
            counts["pending"] += 1
    print(", ".join(f"{count} {status}" for status, count in counts.items()))
    if archive:
        archive.close()
    return 0 if counts["pass"] == len(names) else 1


if __name__ == "__main__":
    raise SystemExit(main())
