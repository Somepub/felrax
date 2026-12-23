"""Generate the download section from the assets staged for a GitHub release."""

import os
import sys
from pathlib import Path

assets = Path("release-assets")
tag = os.environ["GITHUB_REF_NAME"]
repo = os.environ["GITHUB_REPOSITORY"]
base = f"https://github.com/{repo}/releases/download/{tag}"
prefix = f"felrax-{tag}"
marker = "<!-- end felrax downloads -->"

if any(assets.glob("*.aab")) or any(assets.glob("felrax-debug-*.pkg.tar.zst")):
    sys.exit("Unexpected private build artifact or debug package in release-assets")


def link(label, suffix):
    name = f"{prefix}-{suffix}"
    if not (assets / name).is_file():
        sys.exit(f"Missing release asset: {name}")
    return f"[{label}]({base}/{name})"


def row(platform, links):
    print(f"| {platform} | {' · '.join(links)} |")


print("## Downloads\n\n| Platform | Download |\n| --- | --- |")
apks = [("Universal APK", "universal"), ("ARM64", "arm64-v8a"),
        ("ARMv7", "armeabi-v7a"), ("x86_64", "x86_64"), ("x86", "x86")]
row("Android", [link(label, f"android-{abi}.apk") for label, abi in apks])
installer = "windows-x86_64-installer"
unsigned = (assets / f"{prefix}-{installer}-unsigned.exe").is_file()
exe = link("EXE (unsigned)", f"{installer}-unsigned.exe") if unsigned else link("EXE", f"{installer}.exe")
windows = [exe]
if unsigned:
    windows.insert(0, "[Microsoft Store (signed)](https://apps.microsoft.com/detail/9mv5k54vkxc3)")
row("Windows", windows)
linux = [("DEB", "deb"), ("RPM", "rpm"), ("Arch / CachyOS", "pkg.tar.zst")]
if (assets / f"{prefix}-linux-x86_64.flatpak").is_file():
    linux.append(("Flatpak", "flatpak"))
linux.append(("TAR.GZ", "tar.gz"))
row("Linux", [link(label, f"linux-x86_64.{ext}") for label, ext in linux])
row("Web", [link("WASM SDK ZIP", "wasm-sdk.zip")])

print("\n## Developer SDKs\n\n| Platform | Download |\n| --- | --- |")
for platform in ("Android", "Windows", "Linux"):
    row(platform, [link("SDK ZIP", f"{platform.lower()}-sdk.zip")])
row("WebAssembly", [link("SDK ZIP", "wasm-sdk.zip"),
                    f"[npm](https://www.npmjs.com/package/@felrax/wasm-sdk-web/v/{tag})"])
print(f"\n{marker}\n")
if len(sys.argv) > 1:
    # On a rerun keep the original changelog and any manual edits below the tables.
    body = Path(sys.argv[1]).read_text(encoding="utf-8")
    print(body.split(marker, 1)[-1].lstrip("\n"), end="")
else:
    notes = Path(__file__).parent / "notes" / f"{tag}.md"
    if notes.is_file():
        print(notes.read_text(encoding="utf-8"))
