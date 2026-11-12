#!/usr/bin/env python3
"""Copy one verified Felrax Maven release into the public Pages repository."""

import argparse
import hashlib
import shutil
import xml.etree.ElementTree as ET
from datetime import datetime, timezone
from pathlib import Path


MODULES = (
    "felrax-android-plugin-api",
    "felrax-android-ime",
    "felrax-android-camera",
    "felrax-android-runtime",
    "felrax-android-native",
    "felrax-android-sdk",
)


def update_metadata(module_dir: Path, version: str) -> None:
    metadata = module_dir / "maven-metadata.xml"
    versions = sorted(path.name for path in module_dir.iterdir() if path.is_dir())
    root = ET.Element("metadata")
    ET.SubElement(root, "groupId").text = "ee.felrax"
    ET.SubElement(root, "artifactId").text = module_dir.name
    versioning = ET.SubElement(root, "versioning")
    ET.SubElement(versioning, "latest").text = version
    ET.SubElement(versioning, "release").text = version
    versions_node = ET.SubElement(versioning, "versions")
    for listed_version in versions:
        ET.SubElement(versions_node, "version").text = listed_version
    ET.SubElement(versioning, "lastUpdated").text = datetime.now(timezone.utc).strftime(
        "%Y%m%d%H%M%S"
    )
    ET.indent(root, space="  ")
    metadata.write_bytes(b'<?xml version="1.0" encoding="UTF-8"?>\n' + ET.tostring(root, encoding="utf-8") + b"\n")
    data = metadata.read_bytes()
    for algorithm in ("md5", "sha1", "sha256", "sha512"):
        (module_dir / f"maven-metadata.xml.{algorithm}").write_text(
            hashlib.new(algorithm, data).hexdigest(), encoding="ascii"
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifact-root", type=Path, required=True)
    parser.add_argument("--repository", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--license", type=Path, required=True)
    args = parser.parse_args()

    source_group = args.artifact_root / "maven/ee/felrax"
    target_group = args.repository / "ee/felrax"
    notice = args.artifact_root / "THIRD_PARTY_LICENSES.html"
    manual_notice = args.artifact_root / "THIRD_PARTY_NOTICES.md"
    license_dir = args.artifact_root / "third_party_licenses"
    if (
        not notice.is_file()
        or not manual_notice.is_file()
        or not license_dir.is_dir()
        or not args.license.is_file()
    ):
        parser.error("license or third-party notice file is missing")
    for module in MODULES:
        source = source_group / module / args.version
        target = target_group / module / args.version
        if not source.is_dir():
            parser.error(f"missing Maven module: {source}")
        if target.exists():
            parser.error(f"refusing to overwrite published release: {target}")
        for suffix in (".aar", ".pom", ".module", "-sources.jar", "-javadoc.jar"):
            if not (source / f"{module}-{args.version}{suffix}").is_file():
                parser.error(f"missing {module} {suffix}")

    for module in MODULES:
        source = source_group / module / args.version
        target = target_group / module / args.version
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(source, target)
        update_metadata(target.parent, args.version)

    shutil.copy2(args.license, args.repository / "LICENSE")
    notices = args.repository / "notices"
    notices.mkdir(exist_ok=True)
    shutil.copy2(notice, notices / f"{args.version}.html")
    version_notices = notices / args.version
    version_notices.mkdir()
    shutil.copy2(manual_notice, version_notices / manual_notice.name)
    shutil.copytree(license_dir, version_notices / license_dir.name)
    shutil.copy2(notice, args.repository / "THIRD_PARTY_LICENSES.html")
    print(f"Staged {args.version} in {args.repository}")


if __name__ == "__main__":
    main()
