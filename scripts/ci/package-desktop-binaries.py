#!/usr/bin/env python3
"""Create target-specific public-release archives from the desktop SDK bundle."""

import argparse
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


PLATFORMS = {
    "linux-x86_64": (
        "x86_64-unknown-linux-gnu",
        ("libfelrax_desktop_sdk.so", "felrax_sdk.h", "VERSION"),
    ),
    "linux-aarch64": (
        "aarch64-unknown-linux-gnu",
        ("libfelrax_desktop_sdk.so", "felrax_sdk.h", "VERSION"),
    ),
    "windows-x86_64": (
        "x86_64-pc-windows-msvc",
        (
            "felrax_desktop_sdk.dll",
            "felrax_desktop_sdk.dll.lib",
            "felrax_sdk.h",
            "VERSION",
        ),
    ),
    "windows-aarch64": (
        "aarch64-pc-windows-msvc",
        (
            "felrax_desktop_sdk.dll",
            "felrax_desktop_sdk.dll.lib",
            "felrax_sdk.h",
            "VERSION",
        ),
    ),
}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--desktop-root", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()

    args.output.mkdir(parents=True, exist_ok=True)
    for platform, (target_triple, filenames) in PLATFORMS.items():
        source_dir = args.desktop_root / target_triple / "full"
        version = (source_dir / "VERSION").read_text(encoding="utf-8").strip()
        if version != args.version:
            raise SystemExit(
                f"{source_dir} contains SDK {version}, expected {args.version}"
            )

        archive = args.output / f"felrax-desktop-sdk-{args.version}-{platform}.zip"
        with ZipFile(archive, "w", compression=ZIP_DEFLATED, compresslevel=6) as output:
            for filename in filenames:
                path = source_dir / filename
                if not path.is_file():
                    raise SystemExit(f"required SDK file is missing: {path}")
                output.write(path, arcname=filename)
        print(f"Created {archive} ({archive.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
