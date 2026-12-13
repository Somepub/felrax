#!/usr/bin/env python3
"""Set this checkout's VS Code rust-analyzer target or check targets."""

from __future__ import annotations

import json
import os
import platform
import re
import sys
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
SETTINGS = ROOT / ".vscode" / "settings.json"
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
    """Parse VS Code's JSON-with-comments settings format."""
    output: list[str] = []
    index = 0
    in_string = False
    escaped = False
    while index < len(source):
        char = source[index]
        next_char = source[index + 1] if index + 1 < len(source) else ""
        if in_string:
            output.append(char)
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            index += 1
        elif char == '"':
            in_string = True
            output.append(char)
            index += 1
        elif char == "/" and next_char == "/":
            index += 2
            while index < len(source) and source[index] not in "\r\n":
                index += 1
        elif char == "/" and next_char == "*":
            index += 2
            while index + 1 < len(source) and source[index : index + 2] != "*/":
                if source[index] in "\r\n":
                    output.append(source[index])
                index += 1
            index += 2
        else:
            output.append(char)
            index += 1

    source = "".join(output)
    output = []
    index = 0
    in_string = False
    escaped = False
    while index < len(source):
        char = source[index]
        if in_string:
            output.append(char)
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            index += 1
        elif char == '"':
            in_string = True
            output.append(char)
            index += 1
        elif char == ",":
            next_index = index + 1
            while next_index < len(source) and source[next_index].isspace():
                next_index += 1
            if next_index == len(source) or source[next_index] not in "]}":
                output.append(char)
            index += 1
        else:
            output.append(char)
            index += 1

    value = json.loads("".join(output))
    if not isinstance(value, dict):
        raise ValueError("VS Code workspace settings must be a JSON object")
    return value


def find_android_ndk() -> tuple[Path, Path] | None:
    machine = platform.machine().lower()
    if sys.platform.startswith("linux") and machine in {"x86_64", "amd64"}:
        host_tag = "linux-x86_64"
    elif sys.platform == "darwin" and machine in {"arm64", "aarch64"}:
        host_tag = "darwin-arm64"
    elif sys.platform == "darwin" and machine in {"x86_64", "amd64"}:
        host_tag = "darwin-x86_64"
    else:
        return None

    candidates: list[Path] = []
    for key in ("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"):
        if value := os.environ.get(key):
            candidates.append(Path(value).expanduser())
    for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        if value := os.environ.get(key):
            candidates.extend((Path(value).expanduser() / "ndk").glob("*"))
    candidates.extend((Path.home() / "Android" / "Sdk" / "ndk").glob("*"))

    valid: list[tuple[tuple[int, ...], Path, Path]] = []
    for ndk in candidates:
        toolchain = ndk / "toolchains" / "llvm" / "prebuilt" / host_tag
        bin_dir = toolchain / "bin"
        if (bin_dir / "aarch64-linux-android24-clang").is_file() and (bin_dir / "llvm-ar").is_file():
            version = tuple(int(part) for part in re.findall(r"\d+", ndk.name))
            valid.append((version, ndk, toolchain))
    if not valid:
        return None
    _, ndk, toolchain = max(valid, key=lambda item: item[0])
    return ndk, toolchain


def write_settings(settings: dict) -> None:
    with tempfile.NamedTemporaryFile(
        mode="w",
        encoding="utf-8",
        dir=SETTINGS.parent,
        prefix="settings-",
        suffix=".tmp",
        delete=False,
    ) as temporary:
        json.dump(settings, temporary, indent=2)
        temporary.write("\n")
        temporary_path = Path(temporary.name)
    temporary_path.replace(SETTINGS)


def select(name: str) -> None:
    settings = parse_jsonc(SETTINGS.read_text(encoding="utf-8")) if SETTINGS.exists() else {}
    settings["rust-analyzer.cargo.allTargets"] = False
    settings["rust-analyzer.cargo.buildScripts.enable"] = True
    settings["rust-analyzer.procMacro.enable"] = True
    settings["rust-analyzer.check.workspace"] = False
    settings["rust-analyzer.restartServerOnConfigChange"] = True

    if name == "all":
        settings["rust-analyzer.check.targets"] = list(TARGETS.values())
    else:
        settings["rust-analyzer.cargo.target"] = TARGETS[name]
        settings.pop("rust-analyzer.check.targets", None)

    env_key = "rust-analyzer.cargo.extraEnv"
    extra_env = settings.get(env_key, {})
    extra_env = extra_env.copy() if isinstance(extra_env, dict) else {}
    for key in ANDROID_ENV_KEYS:
        extra_env.pop(key, None)

    needs_android = name in {"android", "all"}
    ndk = find_android_ndk() if needs_android else None
    if ndk:
        ndk_root, toolchain = ndk
        bin_dir = toolchain / "bin"
        linker = bin_dir / "aarch64-linux-android24-clang"
        extra_env.update(
            {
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
        )

    if extra_env:
        settings[env_key] = extra_env
    else:
        settings.pop(env_key, None)

    SETTINGS.parent.mkdir(parents=True, exist_ok=True)
    write_settings(settings)
    if name == "all":
        print("VS Code rust-analyzer will check Linux, Windows, Android ARM64, and WebAssembly.")
        print("The active #[cfg] and completion view stays on the currently selected Cargo target.")
    else:
        print(f"VS Code rust-analyzer target set to {name} ({TARGETS[name]}).")
    if needs_android and not ndk:
        print("Android cfg is selected, but no Android NDK was found; Android Cargo checks need an NDK.")
    if sys.platform.startswith("linux") and (name == "windows" or name == "all"):
        print("Windows Cargo checks on Linux need the Windows SDK prepared through cargo-xwin.")


def main() -> int:
    choices = [*TARGETS, "all"]
    if len(sys.argv) != 2 or sys.argv[1] not in choices:
        print(f"usage: {Path(sys.argv[0]).name} <{', '.join(choices)}>", file=sys.stderr)
        return 2
    select(sys.argv[1])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
