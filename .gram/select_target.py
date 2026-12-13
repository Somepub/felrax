#!/usr/bin/env python3
"""Select the Rust Analyzer target for this Felrax project in Gram."""

from __future__ import annotations

import json
import os
import platform
import re
import sys
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
SETTINGS = ROOT / ".gram" / "settings.jsonc"
TARGETS = {
    "linux": "x86_64-unknown-linux-gnu",
    "windows": "x86_64-pc-windows-msvc",
    "android": "aarch64-linux-android",
    "wasm": "wasm32-unknown-unknown",
}
ANDROID_ENV_KEYS = {
    "ANDROID_NDK_HOME",
    "ANDROID_NDK_ROOT",
    "CC_aarch64_linux_android",
    "CXX_aarch64_linux_android",
    "AR_aarch64_linux_android",
    "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER",
    "RUST_FONTCONFIG_DLOPEN",
}


def parse_jsonc(source: str) -> dict:
    """Parse the JSONC subset Gram uses, including comments and trailing commas."""
    without_comments: list[str] = []
    index = 0
    in_string = False
    escaped = False
    while index < len(source):
        char = source[index]
        next_char = source[index + 1] if index + 1 < len(source) else ""
        if in_string:
            without_comments.append(char)
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            index += 1
        elif char == '"':
            in_string = True
            without_comments.append(char)
            index += 1
        elif char == "/" and next_char == "/":
            index += 2
            while index < len(source) and source[index] not in "\r\n":
                index += 1
        elif char == "/" and next_char == "*":
            index += 2
            while index + 1 < len(source) and source[index : index + 2] != "*/":
                if source[index] in "\r\n":
                    without_comments.append(source[index])
                index += 1
            index += 2
        else:
            without_comments.append(char)
            index += 1

    no_trailing_commas: list[str] = []
    source = "".join(without_comments)
    index = 0
    in_string = False
    escaped = False
    while index < len(source):
        char = source[index]
        if in_string:
            no_trailing_commas.append(char)
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            index += 1
        elif char == '"':
            in_string = True
            no_trailing_commas.append(char)
            index += 1
        elif char == ",":
            lookahead = index + 1
            while lookahead < len(source) and source[lookahead].isspace():
                lookahead += 1
            if lookahead >= len(source) or source[lookahead] not in "]}":
                no_trailing_commas.append(char)
            index += 1
        else:
            no_trailing_commas.append(char)
            index += 1

    value = json.loads("".join(no_trailing_commas))
    if not isinstance(value, dict):
        raise ValueError("Gram project settings must contain a JSON object")
    return value


def host_ndk_tag() -> str | None:
    machine = platform.machine().lower()
    if sys.platform.startswith("linux") and machine in {"x86_64", "amd64"}:
        return "linux-x86_64"
    if sys.platform == "darwin" and machine in {"arm64", "aarch64"}:
        return "darwin-arm64"
    if sys.platform == "darwin" and machine in {"x86_64", "amd64"}:
        return "darwin-x86_64"
    return None


def ndk_candidates() -> list[Path]:
    roots: list[Path] = []
    for key in ("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"):
        value = os.environ.get(key)
        if value:
            roots.append(Path(value).expanduser())
    for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        value = os.environ.get(key)
        if value:
            roots.extend((Path(value).expanduser() / "ndk").glob("*"))
    roots.extend((Path.home() / "Android" / "Sdk" / "ndk").glob("*"))
    return roots


def ndk_for_host() -> tuple[Path, Path] | None:
    tag = host_ndk_tag()
    if tag is None:
        return None
    valid: list[tuple[tuple[int, ...], Path, Path]] = []
    for ndk in ndk_candidates():
        toolchain = ndk / "toolchains" / "llvm" / "prebuilt" / tag
        clang = toolchain / "bin" / "aarch64-linux-android24-clang"
        if clang.is_file() and (toolchain / "bin" / "llvm-ar").is_file():
            version = tuple(int(part) for part in re.findall(r"\d+", ndk.name))
            valid.append((version, ndk, toolchain))
    if not valid:
        return None
    _, ndk, toolchain = max(valid, key=lambda item: item[0])
    return ndk, toolchain


def write_settings(path: Path, settings: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(
        mode="w",
        encoding="utf-8",
        dir=path.parent,
        prefix="settings-",
        suffix=".tmp",
        delete=False,
    ) as temporary:
        json.dump(settings, temporary, indent=2)
        temporary.write("\n")
        temporary_path = Path(temporary.name)
    temporary_path.replace(path)


def select_target(name: str) -> None:
    target = TARGETS[name]
    settings = parse_jsonc(SETTINGS.read_text(encoding="utf-8"))
    rust_analyzer = settings.setdefault("lsp", {}).setdefault("rust-analyzer", {})
    options = rust_analyzer.setdefault("initialization_options", {})
    cargo = options.setdefault("cargo", {})
    cargo["target"] = target
    cargo["allTargets"] = False
    cargo.setdefault("buildScripts", {})["enable"] = True
    options.setdefault("procMacro", {})["enable"] = True
    options.setdefault("check", {})["workspace"] = False
    extra_env = cargo.setdefault("extraEnv", {})
    for key in ANDROID_ENV_KEYS:
        extra_env.pop(key, None)

    note = ""
    if name == "android":
        ndk = ndk_for_host()
        if ndk:
            ndk_root, toolchain = ndk
            bin_dir = toolchain / "bin"
            linker = bin_dir / "aarch64-linux-android24-clang"
            android_env = {
                "ANDROID_NDK_HOME": str(ndk_root),
                "ANDROID_NDK_ROOT": str(ndk_root),
                "CC_aarch64_linux_android": str(linker),
                "CXX_aarch64_linux_android": str(
                    bin_dir / "aarch64-linux-android24-clang++"
                ),
                "AR_aarch64_linux_android": str(bin_dir / "llvm-ar"),
                "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER": str(linker),
                "RUST_FONTCONFIG_DLOPEN": "1",
            }
            extra_env.update(android_env)
        else:
            note = " Android NDK not found; Rust Analyzer will use Android cfgs, but Cargo checks need an NDK."

    if extra_env:
        cargo["extraEnv"] = extra_env
    write_settings(SETTINGS, settings)

    print(f"Felrax Gram Rust Analyzer target set to {name} ({target}).")
    print("Gram will reload Rust Analyzer using this project's .gram/settings.jsonc.")
    if note:
        print(note)
    if name == "windows" and sys.platform.startswith("linux"):
        print("Windows Cargo checks on Linux need the Windows SDK prepared with cargo-xwin; see README.md.")


def main() -> int:
    if len(sys.argv) != 2 or sys.argv[1] not in TARGETS:
        choices = ", ".join(TARGETS)
        print(f"usage: {Path(sys.argv[0]).name} <{choices}>", file=sys.stderr)
        return 2
    select_target(sys.argv[1])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
