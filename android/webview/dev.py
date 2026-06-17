#!/usr/bin/env python3
"""Dev: build WASM + vite dev"""

import base64
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
TARGET = "wasm32-unknown-unknown"
REACT = ROOT / "android" / "webview" / "react"
ASSETS = ROOT / "android" / "webview" / "src" / "main" / "assets" / "webview"


def run(cmd, cwd=None):
    print(f"  {' '.join(cmd)}")
    subprocess.run(cmd, cwd=cwd, check=True)


def find_exe(name):
    for ext in [".exe", ".cmd", ""] if sys.platform == "win32" else [""]:
        p = shutil.which(f"{name}{ext}")
        if p:
            return p
    return None


def main():
    wb = find_exe("wasm-bindgen")
    if not wb:
        sys.exit("cargo install wasm-bindgen-cli")
    npm = find_exe("npm")
    if not npm:
        sys.exit("npm not found")

    run([npm, "install"], cwd=REACT)
    shutil.copy(ASSETS / "index.html", REACT / "index.html")

    print("Building...")
    run(
        [
            "cargo",
            "build",
            "-p",
            "felrax_core",
            "--target",
            TARGET,
            "--no-default-features",
            "--features",
            "wasm",
        ],
        cwd=ROOT,
    )
    wasm = ROOT / "target" / TARGET / "debug" / "felrax_core.wasm"
    src = REACT / "src"
    src.mkdir(parents=True, exist_ok=True)

    # Step 1: generate bindings to temp
    tmp = REACT / "_tmp"
    tmp.mkdir(exist_ok=True)
    run([wb, "--target", "web", "--out-dir", str(tmp), str(wasm)])

    # Step 2: inline WASM as base64
    js = tmp / "felrax_core.js"
    bg = tmp / "felrax_core_bg.wasm"
    b64 = base64.b64encode(bg.read_bytes()).decode()
    content = js.read_text("utf-8")
    content = content.replace(
        "new URL('felrax_core_bg.wasm', import.meta.url)",
        f"Uint8Array.from(atob('{b64}'),c=>c.charCodeAt(0)).buffer",
    )
    (src / "felrax_core.js").write_text(content, encoding="utf-8")
    shutil.rmtree(tmp)

    print("\nhttp://localhost:5173")
    run([npm, "run", "dev"], cwd=REACT)


if __name__ == "__main__":
    main()
