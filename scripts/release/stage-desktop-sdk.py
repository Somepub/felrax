"""Package the host desktop SDK with its matching C API and license files."""

import argparse
import tomllib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

LIBRARIES = {
    "linux": ("libfelrax_desktop_sdk.so",),
    "windows": ("felrax_desktop_sdk.dll", "felrax_desktop_sdk.dll.lib"),
}


def stage(platform: str) -> None:
    version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    output = Path("target/desktop-products")
    output.mkdir(parents=True, exist_ok=True)
    files = [Path("target/release") / name for name in LIBRARIES[platform]]
    files.append(Path("crates/felrax-desktop-sdk/include/felrax_sdk.h"))
    for path in files:
        if not path.is_file() or not path.stat().st_size:
            raise SystemExit(f"Missing or empty SDK file: {path}")

    with ZipFile(output / f"felrax-{version}-{platform}-sdk.zip", "w", ZIP_DEFLATED) as archive:
        archive.writestr("VERSION", version + "\n")
        for path in files:
            archive.write(path, path.name)
        archive.write("LICENSE")
        archive.write("THIRD_PARTY_NOTICES.md")
        for path in sorted(Path("third_party_licenses").rglob("*")):
            if path.is_file():
                archive.write(path)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=LIBRARIES)
    stage(parser.parse_args().platform)
