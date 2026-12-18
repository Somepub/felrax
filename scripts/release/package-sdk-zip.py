#!/usr/bin/env python3
"""Assemble the local Felrax SDK distribution ZIP without uploading it."""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile
from pathlib import Path


MODULES = (
    "felrax-android-plugin-api",
    "felrax-android-ime",
    "felrax-android-camera",
    "felrax-android-runtime",
    "felrax-android-native",
    "felrax-android-sdk",
)

DESKTOP_PLATFORMS = {
    "x86_64-unknown-linux-gnu": (
        "VERSION",
        "felrax_sdk.h",
        "libfelrax_desktop_sdk.so",
    ),
    "aarch64-unknown-linux-gnu": (
        "VERSION",
        "felrax_sdk.h",
        "libfelrax_desktop_sdk.so",
    ),
    "x86_64-pc-windows-msvc": (
        "VERSION",
        "felrax_sdk.h",
        "felrax_desktop_sdk.dll",
        "felrax_desktop_sdk.dll.lib",
    ),
    "aarch64-pc-windows-msvc": (
        "VERSION",
        "felrax_sdk.h",
        "felrax_desktop_sdk.dll",
        "felrax_desktop_sdk.dll.lib",
    ),
    "x86_64-pc-windows-gnu": (
        "VERSION",
        "felrax_sdk.h",
        "felrax_desktop_sdk.dll",
        "libfelrax_desktop_sdk.dll.a",
    ),
}


def read_workspace_version(root: Path) -> str:
    manifest = (root / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(
        r'(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"',
        manifest,
    )
    if match is None:
        raise SystemExit("Could not read [workspace.package].version")
    return match.group(1)


def copy_maven_repository(source_root: Path, bundle_root: Path, version: str) -> None:
    source_group = source_root / "ee" / "felrax"
    destination_group = bundle_root / "maven" / "ee" / "felrax"
    required_suffixes = (".aar", ".pom", ".module", "-sources.jar", "-javadoc.jar")

    for module in MODULES:
        source_module = source_group / module
        source_version = source_module / version
        if not source_version.is_dir():
            raise SystemExit(f"Missing Maven module directory: {source_version}")
        for suffix in required_suffixes:
            artifact = source_version / f"{module}-{version}{suffix}"
            if not artifact.is_file():
                raise SystemExit(f"Missing Maven artifact: {artifact}")

        destination_module = destination_group / module
        destination_module.mkdir(parents=True, exist_ok=True)
        shutil.copytree(source_version, destination_module / version)
        for metadata in source_module.glob("maven-metadata.xml*"):
            shutil.copy2(metadata, destination_module / metadata.name)


def copy_desktop_sdk(
    source_root: Path,
    bundle_root: Path,
    version: str,
    requested_platforms: list[str] | None,
) -> None:
    platforms = requested_platforms or [
        platform
        for platform in DESKTOP_PLATFORMS
        if (source_root / platform / "VERSION").is_file()
        and (source_root / platform / "VERSION")
        .read_text(encoding="utf-8")
        .strip()
        == version
    ]
    if not platforms:
        raise SystemExit(
            f"No desktop SDK platforms found under {source_root}. "
            "Run `felrax-cli build desktop` first."
        )

    for platform in platforms:
        required_files = DESKTOP_PLATFORMS[platform]
        source_dir = source_root / platform
        if not source_dir.is_dir():
            raise SystemExit(
                f"Missing desktop SDK directory: {source_dir}\n"
                "Build or stage that platform, or pass --desktop-root."
            )
        actual_version = (source_dir / "VERSION").read_text(encoding="utf-8").strip()
        if actual_version != version:
            raise SystemExit(
                f"Desktop SDK at {source_dir} is {actual_version}, expected {version}"
            )
        for filename in required_files:
            if not (source_dir / filename).is_file():
                raise SystemExit(f"Missing desktop SDK file: {source_dir / filename}")

        destination_dir = bundle_root / "desktop" / platform
        destination_dir.mkdir(parents=True, exist_ok=True)
        for source_file in source_dir.iterdir():
            if source_file.is_file():
                shutil.copy2(source_file, destination_dir / source_file.name)


def extract_crate(crate_path: Path, destination: Path) -> None:
    with tarfile.open(crate_path, mode="r:gz") as archive:
        members = archive.getmembers()
        for member in members:
            member_path = Path(member.name)
            if member_path.is_absolute() or ".." in member_path.parts:
                raise SystemExit(f"Unsafe path in crate archive: {member.name}")
        archive.extractall(destination, filter="data")


def package_tauri_plugin(root: Path, bundle_root: Path, version: str) -> None:
    subprocess.run(
        [
            "cargo",
            "package",
            "-p",
            "felrax-tauri-plugin",
            "--allow-dirty",
            "--no-verify",
            "--offline",
            "--locked",
        ],
        cwd=root,
        check=True,
    )
    crate_path = root / "target" / "package" / f"felrax-tauri-plugin-{version}.crate"
    if not crate_path.is_file():
        raise SystemExit(f"Cargo did not produce {crate_path}")

    cargo_root = bundle_root / "cargo"
    cargo_root.mkdir(parents=True, exist_ok=True)
    shutil.copy2(crate_path, cargo_root / crate_path.name)
    with tempfile.TemporaryDirectory(prefix="felrax-crate-") as extracted:
        extracted_root = Path(extracted)
        extract_crate(crate_path, extracted_root)
        packaged_root = extracted_root / f"felrax-tauri-plugin-{version}"
        if not packaged_root.is_dir():
            raise SystemExit("Unexpected layout inside the packaged Tauri crate")
        shutil.copytree(packaged_root, cargo_root / "felrax-tauri-plugin")


def write_readme(bundle_root: Path, version: str) -> None:
    (bundle_root / "README.md").write_text(
        f"""# Felrax SDK {version}

This bundle contains the Maven repository, desktop native SDK files, and the
Felrax Tauri plugin package.

## Cargo / Tauri plugin

The packaged crate is `cargo/felrax-tauri-plugin-{version}.crate`. The unpacked
crate is in `cargo/felrax-tauri-plugin/`.

For a local build, point the plugin at the native SDK directory:

```sh
export FELRAX_DESKTOP_SDK_DIR="$PWD/desktop/x86_64-unknown-linux-gnu"
cargo build --manifest-path cargo/felrax-tauri-plugin/Cargo.toml
```

You can also point `FELRAX_DESKTOP_SDK_DIR` at `desktop/`; the plugin will
select the matching target directory automatically.

For a consuming workspace, the build script also discovers the standard
`assets/common/felrax/lib/<target>` layout by walking up from the Cargo
working directory.

Use `desktop/x86_64-pc-windows-gnu` for Windows GNU builds or
`desktop/x86_64-pc-windows-msvc` for Windows MSVC builds. ARM64 builds
use `desktop/aarch64-unknown-linux-gnu` on Linux or
`desktop/aarch64-pc-windows-msvc` on Windows.

## Gradle / Maven

Use `maven/` as a local Maven repository, or copy its contents into the
`felrax` Maven hosted repository while preserving the directory layout. The
Maven group is `ee.felrax`.

## Third-party licenses

`THIRD_PARTY_NOTICES.md` and `third_party_licenses/` contain the notices and
license texts for separately licensed contributions and bundled third-party
software. The bundle's `LICENSE` covers Felrax first-party source, subject to
the exceptions listed in `THIRD_PARTY_NOTICES.md`. `THIRD_PARTY_LICENSES.html`
contains the generated Android dependency license report when available.

## Integrity

`SHA256SUMS` contains checksums for every file in this bundle.
""",
        encoding="utf-8",
    )


def copy_notice(root: Path, bundle_root: Path, requested: Path | None, version: str) -> None:
    manual_notice = root / "THIRD_PARTY_NOTICES.md"
    license_dir = root / "third_party_licenses"
    if not manual_notice.is_file() or not license_dir.is_dir():
        raise SystemExit("Felrax third-party notice files are missing")
    shutil.copy2(manual_notice, bundle_root / manual_notice.name)
    shutil.copytree(license_dir, bundle_root / license_dir.name, dirs_exist_ok=True)

    candidates = [requested] if requested else []
    candidates.append(root / "android" / "build" / "android-licenses.html")
    for candidate in candidates:
        if candidate and candidate.is_file():
            shutil.copy2(candidate, bundle_root / "THIRD_PARTY_LICENSES.html")
            return
    print(
        "warning: no generated Android dependency license report found; "
        "use --third-party-notices PATH"
    )


def write_checksums(bundle_root: Path) -> None:
    lines = []
    for path in sorted(bundle_root.rglob("*")):
        if path.is_file() and path.name != "SHA256SUMS":
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            lines.append(f"{digest}  ./{path.relative_to(bundle_root).as_posix()}")
    (bundle_root / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="utf-8")


def create_zip(bundle_root: Path, output: Path) -> None:
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(prefix=f".{output.name}.", dir=output.parent, delete=False) as temp:
        temporary = Path(temp.name)
    try:
        with zipfile.ZipFile(temporary, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
            for path in sorted(bundle_root.parent.rglob("*")):
                if path.is_file():
                    archive.write(path, path.relative_to(bundle_root.parent).as_posix())
        os.replace(temporary, output)
    finally:
        temporary.unlink(missing_ok=True)


def main() -> None:
    root = Path(__file__).resolve().parents[2]
    version = read_workspace_version(root)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", default=version)
    parser.add_argument("--maven-repository", type=Path, default=root / "android/build/repository")
    parser.add_argument(
        "--desktop-root", type=Path, default=root / "target" / "felrax-dist" / "desktop"
    )
    parser.add_argument(
        "--platform",
        action="append",
        choices=sorted(DESKTOP_PLATFORMS),
        help="Include only this desktop target; repeat for multiple targets",
    )
    parser.add_argument("--third-party-notices", type=Path)
    parser.add_argument("--output", type=Path, default=root / "target" / f"felrax-desktop-sdk-{version}.zip")
    args = parser.parse_args()

    maven_repository = args.maven_repository.resolve()
    desktop_root = args.desktop_root.resolve()
    output = args.output.resolve()
    if not maven_repository.is_dir():
        raise SystemExit(f"Maven repository does not exist: {maven_repository}")
    if not desktop_root.is_dir():
        raise SystemExit(f"Desktop SDK root does not exist: {desktop_root}")

    with tempfile.TemporaryDirectory(prefix=f"felrax-desktop-sdk-{args.version}-", dir=root / "target") as temporary:
        staging_parent = Path(temporary)
        bundle_root = staging_parent / f"felrax-desktop-sdk-{args.version}"
        bundle_root.mkdir()
        shutil.copy2(root / "LICENSE", bundle_root / "LICENSE")
        copy_maven_repository(maven_repository, bundle_root, args.version)
        copy_desktop_sdk(desktop_root, bundle_root, args.version, args.platform)
        package_tauri_plugin(root, bundle_root, args.version)
        write_readme(bundle_root, args.version)
        copy_notice(root, bundle_root, args.third_party_notices, args.version)
        write_checksums(bundle_root)
        create_zip(bundle_root, output)

    print(f"Created {output}")
    print(f"SHA-256: {hashlib.sha256(output.read_bytes()).hexdigest()}")


if __name__ == "__main__":
    main()
