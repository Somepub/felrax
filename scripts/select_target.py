#!/usr/bin/env python3
"""Select a Rust Analyzer target for Gram or VS Code."""

from __future__ import annotations

import json
import os
import platform
import re
import sys
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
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
    """Parse JSONC settings with line comments, block comments, and trailing commas."""
    uncommented: list[str] = []
    index = 0
    in_string = False
    escaped = False

    while index < len(source):
        char = source[index]
        next_char = source[index + 1] if index + 1 < len(source) else ""
        if in_string:
            uncommented.append(char)
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            index += 1
        elif char == '"':
            in_string = True
            uncommented.append(char)
            index += 1
        elif char == "/" and next_char == "/":
            index += 2
            while index < len(source) and source[index] not in "\r\n":
                index += 1
        elif char == "/" and next_char == "*":
            index += 2
            while index + 1 < len(source) and source[index : index + 2] != "*/":
                if source[index] in "\r\n":
                    uncommented.append(source[index])
                index += 1
            index += 2
        else:
            uncommented.append(char)
            index += 1

    source = "".join(uncommented)
    without_trailing_commas: list[str] = []
    index = 0
    in_string = False
    escaped = False

    while index < len(source):
        char = source[index]
        if in_string:
            without_trailing_commas.append(char)
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            index += 1
        elif char == '"':
            in_string = True
            without_trailing_commas.append(char)
            index += 1
        elif char == ",":
            next_index = index + 1
            while next_index < len(source) and source[next_index].isspace():
                next_index += 1
            if next_index == len(source) or source[next_index] not in "]}":
                without_trailing_commas.append(char)
            index += 1
        else:
            without_trailing_commas.append(char)
            index += 1

    settings = json.loads("".join(without_trailing_commas))
    if not isinstance(settings, dict):
        raise ValueError("Workspace settings must contain a JSON object")
    return settings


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
        if (bin_dir / "aarch64-linux-android24-clang").is_file() and (
            bin_dir / "llvm-ar"
        ).is_file():
            version = tuple(int(part) for part in re.findall(r"\d+", ndk.name))
            valid.append((version, ndk, toolchain))

    if not valid:
        return None
    _, ndk, toolchain = max(valid, key=lambda item: item[0])
    return ndk, toolchain


def android_environment(ndk: tuple[Path, Path]) -> dict[str, str]:
    ndk_root, toolchain = ndk
    bin_dir = toolchain / "bin"
    linker = bin_dir / "aarch64-linux-android24-clang"
    return {
        "ANDROID_NDK_HOME": str(ndk_root),
        "ANDROID_NDK_ROOT": str(ndk_root),
        "CC_aarch64_linux_android": str(linker),
        "CXX_aarch64_linux_android": str(bin_dir / "aarch64-linux-android24-clang++"),
        "AR_aarch64_linux_android": str(bin_dir / "llvm-ar"),
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER": str(linker),
        "RUST_FONTCONFIG_DLOPEN": "1",
    }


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


def update_android_environment(
    extra_env: dict, target: str, ndk: tuple[Path, Path] | None
) -> None:
    for key in ANDROID_ENV_KEYS:
        extra_env.pop(key, None)
    if target in {"android", "all"} and ndk:
        extra_env.update(android_environment(ndk))


def select_gram(target: str, settings_path: Path) -> None:
    settings = parse_jsonc(settings_path.read_text(encoding="utf-8"))
    rust_analyzer = settings.setdefault("lsp", {}).setdefault("rust-analyzer", {})
    options = rust_analyzer.setdefault("initialization_options", {})
    cargo = options.setdefault("cargo", {})
    cargo["target"] = TARGETS[target]
    cargo["allTargets"] = False
    cargo.setdefault("buildScripts", {})["enable"] = True
    options.setdefault("procMacro", {})["enable"] = True
    options.setdefault("check", {})["workspace"] = False

    extra_env = cargo.setdefault("extraEnv", {})
    ndk = find_android_ndk() if target == "android" else None
    update_android_environment(extra_env, target, ndk)

    write_settings(settings_path, settings)
    print(f"Felrax Gram Rust Analyzer target set to {target} ({TARGETS[target]}).")
    print("Gram will reload Rust Analyzer using this project's .gram/settings.jsonc.")
    if target == "android" and not ndk:
        print("Android NDK not found; Rust Analyzer will use Android cfgs, but Cargo checks need an NDK.")
    if target == "windows" and sys.platform.startswith("linux"):
        print("Windows Cargo checks on Linux need the Windows SDK prepared with cargo-xwin; see README.md.")


def select_vscode(target: str, settings_path: Path) -> None:
    settings = (
        parse_jsonc(settings_path.read_text(encoding="utf-8"))
        if settings_path.exists()
        else {}
    )
    settings["rust-analyzer.cargo.allTargets"] = False
    settings["rust-analyzer.cargo.buildScripts.enable"] = True
    settings["rust-analyzer.procMacro.enable"] = True
    settings["rust-analyzer.check.workspace"] = False
    settings["rust-analyzer.restartServerOnConfigChange"] = True

    if target == "all":
        settings["rust-analyzer.check.targets"] = list(TARGETS.values())
    else:
        settings["rust-analyzer.cargo.target"] = TARGETS[target]
        settings.pop("rust-analyzer.check.targets", None)

    env_key = "rust-analyzer.cargo.extraEnv"
    extra_env = settings.get(env_key, {})
    extra_env = extra_env.copy() if isinstance(extra_env, dict) else {}
    ndk = find_android_ndk() if target in {"android", "all"} else None
    update_android_environment(extra_env, target, ndk)
    if extra_env:
        settings[env_key] = extra_env
    else:
        settings.pop(env_key, None)

    write_settings(settings_path, settings)
    if target == "all":
        print("VS Code rust-analyzer will check Linux, Windows, Android ARM64, and WebAssembly.")
        print("The active #[cfg] and completion view stays on the currently selected Cargo target.")
    else:
        print(f"VS Code rust-analyzer target set to {target} ({TARGETS[target]}).")
    if target in {"android", "all"} and not ndk:
        print("Android cfg is selected, but no Android NDK was found; Android Cargo checks need an NDK.")
    if sys.platform.startswith("linux") and target in {"windows", "all"}:
        print("Windows Cargo checks on Linux need the Windows SDK prepared through cargo-xwin.")


def main() -> int:
    if len(sys.argv) != 3 or sys.argv[1] not in {"gram", "vscode"}:
        print(
            f"usage: {Path(sys.argv[0]).name} <gram|vscode> <linux|windows|android|wasm|all>",
            file=sys.stderr,
        )
        return 2

    editor, target = sys.argv[1:]
    valid_targets = set(TARGETS)
    if editor == "vscode":
        valid_targets.add("all")
    if target not in valid_targets:
        print(f"Unsupported {editor} target: {target}", file=sys.stderr)
        return 2

    if editor == "gram":
        select_gram(target, ROOT / ".gram" / "settings.jsonc")
    else:
        select_vscode(target, ROOT / ".vscode" / "settings.json")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
