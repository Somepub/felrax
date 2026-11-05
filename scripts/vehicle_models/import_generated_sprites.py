import argparse
import subprocess
from pathlib import Path


RENDERS = Path(__file__).resolve().parent / "renders"


def dimensions(path):
    result = subprocess.run(
        ["magick", "identify", "-format", "%w %h", str(path)],
        check=True,
        capture_output=True,
        text=True,
    )
    return tuple(map(int, result.stdout.split()))


def export_sprite(source, model_id, quadrant):
    width, height = dimensions(source)
    command = ["magick", str(source)]
    if quadrant is not None:
        if width < 2 or height < 2:
            raise ValueError("sprite sheet is too small to split into four cells")
        cell_width = width // 2
        cell_height = height // 2
        x = (quadrant % 2) * cell_width
        y = (quadrant // 2) * cell_height
        command.extend(["-crop", f"{cell_width}x{cell_height}+{x}+{y}", "+repage"])
    command.extend(
        [
            "-trim",
            "+repage",
            "-resize",
            "192x192",
            "-gravity",
            "center",
            "-background",
            "none",
            "-extent",
            "256x256",
            "-define",
            "webp:method=6",
            "-quality",
            "65",
            str(RENDERS / f"{model_id}.webp"),
        ]
    )
    subprocess.run(command, check=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path)
    parser.add_argument("model_ids", nargs="+")
    args = parser.parse_args()
    if len(args.model_ids) not in {1, 4}:
        parser.error("provide one model ID for a single sprite or four IDs in sheet order")
    args.source = args.source.resolve()
    RENDERS.mkdir(parents=True, exist_ok=True)
    for quadrant, model_id in enumerate(args.model_ids):
        export_sprite(args.source, model_id, None if len(args.model_ids) == 1 else quadrant)


if __name__ == "__main__":
    main()
