#!/usr/bin/env python3
"""Compare existing, individually captured PNGs. Requires Pillow."""

import argparse
import csv
import html
import json
import re
from pathlib import Path

from PIL import Image, ImageChops, ImageColor, ImageDraw


def load_image(path, background=(255, 255, 255)):
    with Image.open(path) as image:
        rgba = image.convert("RGBA")
        backdrop = Image.new("RGBA", rgba.size, (*background, 255))
        return Image.alpha_composite(backdrop, rgba).convert("RGB")


def compare_images(reference, felrax, threshold, background=(255, 255, 255)):
    if reference.size != felrax.size:
        raise ValueError(f"Image sizes differ: {reference.size} and {felrax.size}")
    difference = ImageChops.difference(reference, felrax)
    def max_channel(image):
        red, green, blue = image.split()
        return ImageChops.lighter(ImageChops.lighter(red, green), blue)

    def mask(image):
        return max_channel(image).point([0 if n <= threshold else 255 for n in range(256)])

    backdrop = Image.new("RGB", reference.size, background)
    reference_mask = mask(ImageChops.difference(reference, backdrop))
    felrax_mask = mask(ImageChops.difference(felrax, backdrop))
    reference_count = reference_mask.histogram()[255]
    felrax_count = felrax_mask.histogram()[255]
    if not reference_count or not felrax_count:
        raise ValueError("One or both captures have no foreground")
    intersection = ImageChops.darker(reference_mask, felrax_mask).histogram()[255]
    union = ImageChops.lighter(reference_mask, felrax_mask).histogram()[255]
    changed = mask(difference).histogram()[255]
    absolute_error = sum(value * count for channel in difference.split()
                         for value, count in enumerate(channel.histogram()))
    return {
        "width": reference.width,
        "height": reference.height,
        "reference_foreground": reference_count,
        "felrax_foreground": felrax_count,
        "foreground_iou": intersection / union,
        "changed_pixels": changed,
        "mean_absolute_channel_error": absolute_error / (reference.width * reference.height * 3),
    }, difference


def side_by_side(reference, felrax):
    width, height = reference.size
    panel = Image.new("RGB", (width * 2, height + 28), "white")
    panel.paste(reference, (0, 28))
    panel.paste(felrax, (width, 28))
    draw = ImageDraw.Draw(panel)
    draw.text((8, 6), "Reference", fill="black")
    draw.text((width + 8, 6), "Felrax", fill="black")
    return panel


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--catalog", type=Path, default=Path(__file__).with_name("catalog.csv"))
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--felrax", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--metadata", type=Path, help="Optional capture provenance JSON")
    parser.add_argument("--threshold", type=int, default=16)
    parser.add_argument("--background", default="white", help="CSS color for transparent pixels and foreground detection")
    args = parser.parse_args()
    if not 0 <= args.threshold < 255:
        parser.error("threshold must be between 0 and 254")
    try:
        background = ImageColor.getrgb(args.background)
        if len(background) != 3:
            raise ValueError("background must be opaque")
    except ValueError as error:
        parser.error(str(error))
    if args.output.resolve() in (args.reference.resolve(), args.felrax.resolve()):
        parser.error("output must be separate from input directories")
    with args.catalog.open(newline="", encoding="utf-8") as file:
        names = [row["name"] for row in csv.DictReader(file)]
    if len(set(names)) != len(names) or any(not re.fullmatch(r"[A-Za-z0-9_-]+", n) for n in names):
        parser.error("catalog names must be unique and safe for filenames")
    args.output.mkdir(parents=True, exist_ok=True)
    metadata = json.loads(args.metadata.read_text(encoding="utf-8")) if args.metadata else {}
    records = []
    cards = []
    for name in names:
        record = {"name": name, "review": "pending"}
        fixture_hash = metadata.get("fixtures", {}).get(name)
        if fixture_hash:
            record["fixture_sha256"] = fixture_hash
        try:
            reference = load_image(args.reference / f"{name}.png", background)
            felrax = load_image(args.felrax / f"{name}.png", background)
            metrics, difference = compare_images(reference, felrax, args.threshold, background)
            directory = args.output / name
            directory.mkdir(exist_ok=True)
            reference.save(directory / "reference.png")
            felrax.save(directory / "felrax.png")
            difference.save(directory / "diff.png")
            side_by_side(reference, felrax).save(directory / "side-by-side.png")
            record.update(metrics, status="captured")
            images = "".join(
                f'<figure><img src="{name}/{kind}.png"><figcaption>{kind}</figcaption></figure>'
                for kind in ("reference", "felrax", "diff")
            )
            cards.append(f"<section><h2>{name}</h2><p>Foreground IoU {metrics['foreground_iou']:.3f}</p><div>{images}</div></section>")
        except (OSError, ValueError) as error:
            record.update(status="error", error=str(error))
            cards.append(f"<section><h2>{name}</h2><p>{html.escape(str(error))}</p></section>")
        records.append(record)
    (args.output / "manifest.json").write_text(
        json.dumps({"threshold": args.threshold, "background": background, "metadata": metadata, "captures": records}, indent=2) + "\n",
        encoding="utf-8",
    )
    (args.output / "index.html").write_text(
        '<!doctype html><meta charset="utf-8"><title>Capture comparison</title>'
        '<style>body{font:16px sans-serif}section{border-bottom:1px solid #ccc}'
        'section div{display:flex;flex-wrap:wrap}figure{margin:8px}img{max-width:320px}</style>'
        + "\n".join(cards),
        encoding="utf-8",
    )
    errors = sum(record["status"] == "error" for record in records)
    print(f"{len(records) - errors} captured, {errors} errors; all reviews pending")
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
