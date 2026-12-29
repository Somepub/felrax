#!/usr/bin/env python3
"""Arrange unscaled foreground crops for individual visual comparison."""

import argparse
import hashlib
import json
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--captures", type=Path, required=True, help="Comparison directory")
    parser.add_argument("--output", type=Path, required=True, help="Empty output directory")
    args = parser.parse_args()
    if args.output.exists() and any(args.output.iterdir()):
        parser.error("output must be empty")
    args.output.mkdir(parents=True, exist_ok=True)
    manifest = json.loads((args.captures / "manifest.json").read_text())
    background = tuple(manifest["background"])
    sheets, entries, rows = 0, [], []
    height, width = 0, 0

    def save_sheet():
        nonlocal sheets, rows, height, width
        if not rows:
            return
        canvas = Image.new("RGB", (width, height), "white")
        y = 0
        for tile in rows:
            canvas.paste(tile, (0, y))
            y += tile.height
        sheets += 1
        canvas.save(args.output / f"sheet-{sheets:03d}.png")
        rows, height, width = [], 0, 0

    for number, record in enumerate(manifest["captures"], 1):
        if record["status"] != "captured":
            continue
        name = record["name"]
        files = [args.captures / name / f"{renderer}.png" for renderer in ("reference", "felrax")]
        images = [Image.open(file).convert("RGB") for file in files]
        backdrop = Image.new("RGB", images[0].size, background)
        bounds = ImageChops.lighter(
            ImageChops.difference(images[0], backdrop), ImageChops.difference(images[1], backdrop)
        ).getbbox()
        if bounds is None:
            continue
        left, top, right, bottom = bounds
        crop = (max(0, left - 12), max(0, top - 12),
                min(images[0].width, right + 12), min(images[0].height, bottom + 12))
        images = [image.crop(crop) for image in images]
        column_width = max(170, images[0].width)
        tile = Image.new("RGB", (column_width * 2 + 8, images[0].height + 24), "white")
        tile.paste(images[0], (0, 24))
        tile.paste(images[1], (column_width + 8, 24))
        draw = ImageDraw.Draw(tile)
        draw.text((4, 5), f"#{number:03d}  Reference", fill="black")
        draw.text((column_width + 12, 5), "Felrax", fill="black")
        if rows and height + tile.height > 1500:
            save_sheet()
        entries.append({"number": number, "name": name, "sheet": sheets + 1,
                        "top": height, "height": tile.height, "crop": crop,
                        **{f"{renderer}_sha256": hashlib.sha256(file.read_bytes()).hexdigest()
                           for renderer, file in zip(("reference", "felrax"), files)}})
        rows.append(tile)
        height += tile.height
        width = max(width, tile.width)
    save_sheet()
    (args.output / "index.json").write_text(json.dumps(entries, indent=2) + "\n")
    print(f"{len(entries)} pairs in {sheets} sheets")


if __name__ == "__main__":
    main()
