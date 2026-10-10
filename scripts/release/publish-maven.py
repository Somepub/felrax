#!/usr/bin/env python3
"""Publish a locally assembled Felrax Maven repository to a supplied URL."""

from __future__ import annotations

import argparse
import base64
import mimetypes
import sys
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen


def content_type(path: Path) -> str:
    return {
        ".aar": "application/java-archive",
        ".jar": "application/java-archive",
        ".module": "application/json",
        ".pom": "application/xml",
        ".xml": "application/xml",
        ".zip": "application/zip",
    }.get(path.suffix, mimetypes.guess_type(path.name)[0] or "application/octet-stream")


def headers(args: argparse.Namespace) -> dict[str, str]:
    result = {"Content-Type": content_type(Path(args.current_file))}
    if args.token:
        result["Authorization"] = f"Bearer {args.token}"
    elif args.username is not None and args.password is not None:
        encoded = base64.b64encode(
            f"{args.username}:{args.password}".encode("utf-8")
        ).decode("ascii")
        result["Authorization"] = f"Basic {encoded}"
    return result


def upload(url: str | Path, path: Path, args: argparse.Namespace) -> None:
    args.current_file = str(path)
    relative_url = url.as_posix() if isinstance(url, Path) else url
    target = f"{args.repository_url.rstrip('/')}/{relative_url.lstrip('/')}"
    if args.dry_run:
        print(f"Would upload {path} -> {target}")
        return

    request = Request(
        target,
        data=path.read_bytes(),
        headers=headers(args),
        method="PUT",
    )
    try:
        with urlopen(request) as response:
            if response.status not in range(200, 300):
                raise RuntimeError(f"HTTP {response.status} for {target}")
    except HTTPError as error:
        detail = error.read().decode("utf-8", errors="replace").strip()
        raise RuntimeError(
            f"upload failed for {target}: HTTP {error.code} {error.reason}"
            + (f" ({detail})" if detail else "")
        ) from error
    except URLError as error:
        raise RuntimeError(f"upload failed for {target}: {error.reason}") from error
    print(f"Uploaded {url}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repository-url", required=True)
    parser.add_argument("--maven-repository", type=Path, required=True)
    parser.add_argument("--desktop-zip", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--username")
    parser.add_argument("--password")
    parser.add_argument("--token")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()

    args.maven_repository = args.maven_repository.resolve()
    args.desktop_zip = args.desktop_zip.resolve()
    if not args.maven_repository.is_dir():
        parser.error(f"Maven repository does not exist: {args.maven_repository}")
    if not args.desktop_zip.is_file():
        parser.error(f"Desktop SDK ZIP does not exist: {args.desktop_zip}")
    if args.token and (args.username is not None or args.password is not None):
        parser.error("use either --token or --username/--password")
    if (args.username is None) != (args.password is None):
        parser.error("--username and --password must be provided together")

    try:
        group_root = args.maven_repository / "ee" / "felrax"
        if not group_root.is_dir():
            raise RuntimeError(f"Maven group directory does not exist: {group_root}")

        for module_root in sorted(path for path in group_root.iterdir() if path.is_dir()):
            version_root = module_root / args.version
            if not version_root.is_dir():
                raise RuntimeError(f"Maven module is missing version {args.version}: {module_root}")
            for path in sorted(version_root.rglob("*")):
                if path.is_file():
                    upload(path.relative_to(args.maven_repository), path, args)
            for path in sorted(module_root.glob("maven-metadata.xml*")):
                upload(path.relative_to(args.maven_repository), path, args)

        desktop_path = Path(
            "ee",
            "felrax",
            "felrax-desktop-sdk",
            args.version,
            f"felrax-desktop-sdk-{args.version}-final.zip",
        )
        upload(desktop_path, args.desktop_zip, args)
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    print(f"Published Maven artifacts for Felrax {args.version} to {args.repository_url}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
