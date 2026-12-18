<p align="center">
  <img src="crates/felrax-core/assets/imgs/felrax-logo.png" alt="FELRAX compass logo" width="112">
</p>

<h1 align="center">FELRAX</h1>

<p align="center">
  Field mapping and team coordination software.
</p>

<p align="center">
  <a href="https://github.com/Somepub/felrax/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/Somepub/felrax?include_prereleases&amp;label=release"></a>
  <a href="LICENSE"><img alt="GNU Affero General Public License v3.0 only" src="https://img.shields.io/badge/license-AGPL--3.0--only-315f52"></a>
</p>

<p align="center">
  <a href="#android"><img alt="Android" src="https://img.shields.io/badge/Android-333333?logo=android&amp;logoColor=3DDC84"></a>
  <a href="https://apps.microsoft.com/detail/9mv5k54vkxc3"><img alt="Windows" src="https://img.shields.io/badge/Windows-0078D6?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0ibm9uZSIgc3Ryb2tlPSJ3aGl0ZSIgc3Ryb2tlLXdpZHRoPSIyIj48cmVjdCB4PSIyIiB5PSIzIiB3aWR0aD0iMjAiIGhlaWdodD0iMTQiIHJ4PSIyIi8%2BPHBhdGggZD0iTTEyIDE3djRNNyAyMWgxMCIvPjwvc3ZnPg%3D%3D"></a>
  <a href="#linux"><img alt="Linux" src="https://img.shields.io/badge/Linux-333333?logo=linux&amp;logoColor=FCC624"></a>
  <a href="https://felrax.app/webapp"><img alt="Web" src="https://img.shields.io/badge/Web-333333?logo=webassembly&amp;logoColor=A89AFF"></a>
</p>

<p align="center">
  <a href="https://felrax.app">Website</a> ·
  <a href="https://felrax.app/webapp">Web app</a> ·
  <a href="https://felrax.app/#downloads">Downloads</a> ·
  <a href="https://github.com/Somepub/felrax/tree/develop/docs">Documentation</a>
</p>

FELRAX is a field mapping and team coordination app for mobile, desktop, and web.
Teams can share live positions, map objects, and messages. They can use online or offline maps, connect to Felrax or TAK servers, and add network integrations through plugins.

<table>
  <tr><th align="center">Desktop</th></tr>
  <tr><td align="center"><img src="docs/images/felrax-desktop.png" alt="Felrax running on desktop" width="100%"></td></tr>
</table>

<table>
  <tr><th align="center">Mobile</th></tr>
  <tr><td align="center"><img src="docs/images/felrax-android.jpg" alt="Felrax running on Android" width="40%"></td></tr>
</table>

## Downloads

| Platform | Store | Package |
| --- | --- | --- |
| <a name="android"></a>Android | <a><img src="https://img.shields.io/badge/Google_Play-555555?logo=googleplay&amp;logoColor=aaaaaa&amp;style=for-the-badge" alt="Google Play (unavailable)" height="40"></a> | [GitHub Releases](https://github.com/Somepub/felrax/releases) - Download the **universal APK**. If you prefer a smaller download, choose the APK for your device’s architecture (`arm64-v8a`, `armeabi-v7a`, `x86_64` or `x86`). |
| Windows | <a href="https://apps.microsoft.com/detail/9mv5k54vkxc3"><img src="https://get.microsoft.com/images/en-us%20dark.svg" alt="View Felrax in the Microsoft Store" height="40"></a> | [Download signed EXE](https://get.microsoft.com/installer/download/9MV5K54VKXC3) · [GitHub Releases](https://github.com/Somepub/felrax/releases) (unsigned) |
| <a name="linux"></a>Linux | <a><img src="https://img.shields.io/badge/Flathub-555555?logo=flathub&amp;logoColor=aaaaaa&amp;style=for-the-badge" alt="Flathub (unavailable)" height="40"></a> | [GitHub Releases](https://github.com/Somepub/felrax/releases) - `.deb`, `.rpm`, `.pkg.tar.zst`. Otherwise, extract the `.tar.gz` archive. |

## Supported

- **Clients:** Android, Windows, Linux, and browser/WASM.
- **Map objects:** Milsymbol-based military symbols, icons, markers, drawings, and pictures.
- **Groups:** create and manage groups, membership, invitations, and shared team activity.
- **Felrax Server:** public or self-hosted server for relaying team messages and position updates, with live delivery and history retrieval. See [server behavior](docs/server-relay.md).
- **TAK Server:** native apps connect to TAK servers, send and receive Cursor-on-Target (CoT) data, and access Marti APIs.
- **Maps:** online map sources and offline MBTiles/PMTiles archives.
- **Video streams:** native apps can stream and view video over Iroh or local-network RTP/SRTP.Windows
- **Notifications:** chat, group invites and changes, map objects, and video-stream events.
- **Tracking:** live position reports, member tracks, and route history.
- **Plugins:** connect to external networks and devices and handle incoming messages (not yet fully supported).

## Roadmap

### Misc

- [ ] Dark & light theme
- [ ] A mesh networking solution similar to ATAK’s GeoChat, with additional features such as configurable multicast groups and network adapter selection.
- [ ] Add full MIL-STD-2525 tactical graphics support
- [ ] Battery optimizations
- [ ] Security audit

### Benchmarks

- [ ] (Android, Windows, Linux(?)) Felrax vs ATAK, Felrax vs other alternatives
- [ ] (Android, Laptop) Battery
- [ ] (Android, Desktop, Laptop) Performance (Map, UI, app start)

### TAK & ATAK compatibility

- [ ] TAK server full support
- [ ] ATAK GeoChat/Mesh support (?)

### iOS & macOS

- [ ] iOS build & testing
- [ ] macOS build & testing
- [ ] iOS release
- [ ] macOS release

### Plugins

- [ ] Felrax API - An endpoint to develop systems without needing an plugin (video feed, relay, etc)
- [ ] Finish overall plugin and embed support
- [ ] Add UI plugin feature (?)
- [ ] Plugin signing

### Felrax server

- [ ] Felrax relay server vs federation server (?)
- [ ] Add a web interface for server administration

### UI

- [ ] Redesign overall UI
- [ ] Better UX flow (adding markers, drawings, etc)

## Development

The [implementation guide](docs/README.md) covers the runtime, wire protocol, groups, encryption, message replay, platform services, and profile storage. Build the searchable engineering guide with [mdBook](docs/book.toml).

### Prerequisites

Install [rustup](https://rustup.rs/) and use Rust 1.96.0 or newer for local builds. Check the active toolchain from the repository root.

```sh
rustc --version
```

Clone Felrax with its required submodules:

```sh
git clone --recurse-submodules https://github.com/Somepub/felrax.git
cd felrax
```

If you already cloned Felrax, initialize or update its submodules from the repository root.

```sh
git submodule update --init --recursive
```

- **Windows:** install Visual Studio Build Tools with the **Desktop development with C++** workload and Windows SDK. Install [LLVM](https://github.com/llvm/llvm-project/releases) and [Protocol Buffers](https://github.com/protocolbuffers/protobuf/releases), then add their `bin` directories to `PATH`.
- **Debian 12 / Ubuntu 22.04 or newer:** install the native build dependencies:

  ```sh
  sudo apt update
  sudo apt install build-essential pkg-config clang libclang-dev cmake curl \
    libfontconfig1-dev libsystemd-dev libdbus-1-dev libssl-dev libudev-dev \
    libprotobuf-dev protobuf-compiler libwebkit2gtk-4.1-dev libxdo-dev \
    libayatana-appindicator3-dev librsvg2-dev
  ```

  GPSD and its client tools are optional: `sudo apt install gpsd gpsd-clients`.

- **Arch Linux / CachyOS**

  ```sh
  sudo pacman -Syu --needed base-devel clang cmake curl wget file fontconfig \
    systemd-libs dbus openssl protobuf webkit2gtk-4.1 appmenu-gtk-module \
    libappindicator-gtk3 librsvg xdotool
  ```

  `base-devel` includes `pkgconf` (which provides `pkg-config`), `protobuf` includes `protoc`, and `clang` pulls in `clang-libs` for `libclang.so`.

  To install the optional GPSD daemon and client tools, run `sudo pacman -Syu --needed gpsd`.

- **Fedora**

  ```sh
  sudo dnf install pkgconf-pkg-config gcc gcc-c++ make cmake curl wget file \
    fontconfig-devel systemd-devel protobuf-compiler protobuf-devel clang \
    clang-devel webkit2gtk4.1-devel openssl-devel libxdo-devel \
    libappindicator-gtk3-devel librsvg2-devel
  ```

  To install the optional GPSD daemon and client tools, run `sudo dnf install gpsd`.

- **Android:** see [Run Felrax on Android](#run-felrax-on-android) for host and SDK setup.
- **Web:** see [Run Felrax on Web](#run-felrax-on-web) for the Rust target, Node.js/npm, and pnpm setup.

### Install the development CLI

Install the CLI from the repository root. Re-run this command after changing the CLI to update the installed copy:

```sh
cargo install --path crates/felrax-cli --locked --force
```

### Run Felrax

Run these commands from the repository root. `felrax-cli start` launches the native desktop app by default. Add a target to start Android or Web:

```sh
felrax-cli start          # Desktop (default)
felrax-cli start android
felrax-cli start web
```

See [Run Felrax on Android](#run-felrax-on-android) and [Run Felrax on Web](#run-felrax-on-web) for the corresponding toolchain setup.

Start the local Felrax server separately (optional):

```sh
felrax-cli server
```

To run the desktop app directly from source without installing the CLI:

```sh
cargo run --manifest-path desktop/Cargo.toml
```

### Run Felrax on Android

The Android build uses JDK 21, the Android SDK and NDK, and your active Rust toolchain (1.96.0 or newer). Run the setup commands for your host, then [install the development CLI](#install-the-development-cli) from the repository root.

#### Linux host packages

**Debian 13 / Ubuntu 24.04 or newer**

```sh
sudo apt update
sudo apt install build-essential clang cmake libdbus-1-dev libfontconfig1-dev \
  libssl-dev libsystemd-dev libudev-dev libxkbcommon-dev pkg-config \
  protobuf-compiler libprotobuf-dev openjdk-21-jdk android-sdk-platform-tools-common
```

On an older Debian or Ubuntu release without `openjdk-21-jdk`, install [Temurin 21](https://adoptium.net/temurin/releases/?version=21) and omit that package from the apt command.

**Arch Linux / CachyOS**

```sh
sudo pacman -Syu --needed base-devel clang cmake dbus fontconfig openssl \
  systemd-libs libxkbcommon protobuf jdk21-openjdk android-udev
```

**Fedora**

```sh
sudo dnf install gcc gcc-c++ make clang cmake dbus-devel fontconfig-devel \
  openssl-devel systemd-devel libxkbcommon-devel pkgconf-pkg-config \
  protobuf-compiler protobuf-devel clang-devel java-21-openjdk-devel android-tools
```

#### Windows host packages

Install Visual Studio Build Tools with **Desktop development with C++** (MSVC and the Windows SDK). Install [LLVM](https://github.com/llvm/llvm-project/releases) and [protoc](https://github.com/protocolbuffers/protobuf/releases) and add their `bin` directories to `PATH`. Install JDK 21 from PowerShell.

```powershell
winget install --exact --id Microsoft.OpenJDK.21
```

Open a new PowerShell after installation. On any host with multiple JDKs, set `JAVA_HOME` to the JDK 21 directory and ensure `java -version` reports version 21.

#### Android SDK and Rust targets

Install **Android SDK Command-line Tools (latest)** first. This provides `sdkmanager`. If you use Android Studio, find it under **SDK Manager → SDK Tools** and copy the **Android SDK Location** into `ANDROID_HOME` if it differs from the default below.

On Linux, run this whole block in Bash or Zsh. It installs [Google's standalone command-line tools](https://developer.android.com/studio#command-line-tools-only) with `curl` and `unzip` if `sdkmanager` is missing, then installs the SDK packages and Rust targets.

```sh
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/30.0.14904198"
export PATH="$ANDROID_HOME/platform-tools:$PATH"
(
  set -e
  sdkmanager="$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
  if [ ! -x "$sdkmanager" ]
  then
    work_dir=$(mktemp -d)
    curl -fL "https://dl.google.com/android/repository/commandlinetools-linux-15859902_latest.zip" \
      -o "$work_dir/command-line-tools.zip"
    unzip -q "$work_dir/command-line-tools.zip" -d "$work_dir"
    mkdir -p "$ANDROID_HOME/cmdline-tools"
    mv -T "$work_dir/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"
    rm "$work_dir/command-line-tools.zip"
    rmdir "$work_dir"
  fi
  "$sdkmanager" --version
  "$sdkmanager" --licenses
  "$sdkmanager" --channel=3 \
    "platform-tools" "platforms;android-37.0" "build-tools;37.0.0" "ndk;30.0.14904198"
  rustup target add aarch64-linux-android x86_64-linux-android
)
```

On Windows without Android Studio, download the [Windows command-line tools ZIP](https://developer.android.com/studio#command-line-tools-only). Create `%LOCALAPPDATA%\Android\Sdk\cmdline-tools`, extract the ZIP, then move the extracted inner `cmdline-tools` folder into it and rename it `latest`. The resulting path must be `%LOCALAPPDATA%\Android\Sdk\cmdline-tools\latest\bin\sdkmanager.bat`.

```powershell
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\30.0.14904198"
$env:Path = "$env:ANDROID_HOME\platform-tools;$env:Path"

$sdkmanager = "$env:ANDROID_HOME\cmdline-tools\latest\bin\sdkmanager.bat"
if (-not (Test-Path $sdkmanager)) { throw "sdkmanager.bat not found: $sdkmanager" }
& $sdkmanager --licenses
& $sdkmanager --channel=3 `
  "platform-tools" "platforms;android-37.0" "build-tools;37.0.0" "ndk;30.0.14904198"
rustup target add aarch64-linux-android x86_64-linux-android
```

#### Install and launch the debug app

Start an emulator in Android Studio's Device Manager or connect a phone with USB debugging enabled. Unlock the phone and accept its USB debugging prompt. On Windows, install the device manufacturer's USB driver if needed. Run from the repository root with one device or emulator connected.

```sh
adb devices
felrax-cli start android
```

The default build targets `arm64-v8a`. For an `x86_64` emulator, select its ABI before launching.

```sh
FELRAX_ANDROID_ABI=x86_64 felrax-cli start android
```

```powershell
$env:FELRAX_ANDROID_ABI = "x86_64"
felrax-cli start android
```

To install and launch without the CLI, run these commands from the repository root.

```sh
./android/gradlew -p android :app:installDebug
adb shell am start -n app.felrax/.FelraxLauncherActivity
```

```powershell
.\android\gradlew.bat -p android :app:installDebug
adb shell am start -n app.felrax/.FelraxLauncherActivity
```

### Run Felrax on Web

The browser app compiles Felrax to WebAssembly and serves it locally with Vite. Run these setup commands from the repository root after initializing the required submodules and [installing the development CLI](#install-the-development-cli).

#### Rust WebAssembly target

Add the target to the active Rust toolchain:

```sh
rustup target add wasm32-unknown-unknown
rustup target list --installed
```

The build script installs the `wasm-bindgen-cli` version pinned by `Cargo.lock` when needed. No Android SDK or NDK is used for the Web target.

#### Node.js 24 and npm

CI uses Node.js 24. Install Node.js 24 with npm for the JavaScript tests and browser tooling.

**Debian / Ubuntu:** install [nvm](https://github.com/nvm-sh/nvm#installing-and-updating), then install and select Node.js 24. This works in Bash and Zsh:

```sh
curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.41.0/install.sh | bash
export NVM_DIR="${NVM_DIR:-$HOME/.nvm}"
. "$NVM_DIR/nvm.sh"
nvm install 24
nvm use 24
```

On Fedora, you can install the distro's Node.js 24 package:

```sh
sudo dnf install nodejs24
```

On Arch Linux or CachyOS, install Node.js 24 and npm:

```sh
sudo pacman -S --needed nodejs-lts-krypton npm
```

On Windows, select Node.js 24 and its Windows Installer (`.msi`) from the [official downloads page](https://nodejs.org/en/download/), then reopen PowerShell. The installer includes npm. Check the active versions:

```sh
node --version
npm --version
```

`node --version` should report `v24.x`. Other Linux distributions can use nvm as shown above if their package repositories do not provide Node.js 24.

`npm` runs the WebAssembly JavaScript tests and installs the browser package in CI and release builds from `package-lock.json`. For local browser development, use pnpm 11.25.0 or newer. The project does not pin an exact pnpm version. Install pnpm on Linux or macOS with:

```sh
curl -fsSL https://get.pnpm.io/install.sh | sh -
```

On Windows, install the same version from PowerShell:

```powershell
npm install --global pnpm@latest
```

From the repository root, verify pnpm is at least version 11.25.0:

```sh
pnpm --version
```

On Windows, install [Git for Windows](https://gitforwindows.org/) as well. Its Git Bash is required to run the WASM build script.

#### Start the Web app

From the repository root, run:

```sh
felrax-cli start web
```

This builds the standalone WebAssembly package, installs the browser dependencies on first start, and starts the Vite development server at [http://localhost:7090](http://localhost:7090). Press `Ctrl+C` to stop it.

To run the steps manually instead:

```sh
felrax-cli build wasm --fast --standalone
cd web/felrax-web
pnpm install --frozen-lockfile
pnpm dev --host 0.0.0.0 --port 7090
```

The WASM quality checks need the Rust target and Node.js/npm. Run these from the repository root:

```sh
felrax-cli lint --platform wasm
felrax-cli clippy --platform wasm
felrax-cli test --platform wasm
```

The WebAssembly test command runs the Rust tests, checks WebAssembly compilation, and runs the JavaScript tests with Node's built-in test runner. For browser deployment and browser-specific behavior, see the [browser guide](docs/browser.md).

### Cross-target Rust analysis in IDEs

Choose a target below to make Rust Analyzer analyze the code for that platform. Its `#[cfg]` branches, completions, and diagnostics will match that target. You can view one target at a time.

#### Gram

In the Command Palette, run `task: spawn` and choose **Felrax: IDE Target - Linux**, **Windows**, **Android (ARM64)**, or **WebAssembly**. The project task updates `.gram/settings.jsonc`, which is project-level and appears as a Git change when the selected target changes.

#### VS Code

Install the [official rust-analyzer extension](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer). From the Command Palette (`Ctrl+Shift+P`), run **Tasks: Run Task** and choose the matching **Felrax: IDE Target - ...** task. These VS Code tasks use `.vscode/select_target.py` and VS Code's workspace settings. The generated `.vscode/settings.json` is ignored by Git, so the selection stays local to your checkout.

Rust Analyzer can also check several targets for compiler diagnostics. In VS Code, run **Felrax: IDE Diagnostics - All Platforms** to check the current package for Linux, Windows, Android ARM64, and WebAssembly. This does not change the active code view. Use an **IDE Target** task to change that view.

Install the corresponding Rust targets before expecting Cargo diagnostics. Android checks need the NDK, which the target task locates in standard Android SDK locations. Windows cross-checks from Linux need the Windows SDK and prepared Felrax Desktop SDK. See [Linux cross-check prerequisites](#linux-debian-ubuntu-fedora-arch-and-cachyos).

### Build applications

Build the native desktop app:

```sh
cargo build --locked --release -p felrax-desktop
```

Build the Android debug APK from the repository root:

```sh
./android/gradlew -p android :app:assembleDebug
```

```powershell
.\android\gradlew.bat -p android :app:assembleDebug
```

If you need a standalone Felrax server binary, build it separately.

```sh
cargo build --locked --release -p felrax-server
```

Build desktop installers on their target operating system:

```sh
felrax-cli build desktop-products
felrax-cli build desktop-products --windows
felrax-cli build desktop-products --linux
```

For GitHub Actions submissions of Windows release builds to Microsoft Store, see the [Microsoft Store MSIX workflow setup](desktop/packaging/windows/msix/README.md).

### Build SDK artifacts

These commands build SDK packages. They do not launch or package the Felrax app:

```sh
felrax-cli build wasm --fast
felrax-cli build npm --fast
felrax-cli build android --debug --full
felrax-cli build android --debug --plugin
felrax-cli build android --debug --all
felrax-cli build desktop --debug
felrax-cli build desktop --release
```

### Version and release helpers

```sh
felrax-cli version show
felrax-cli version check
felrax-cli version set 1.0.0 --dry-run
felrax-cli release prepare 1.0.0 --dry-run
```

## Contributing

Bug reports, feature requests, questions, and pull requests are welcome. Use the [bug report form](https://github.com/Somepub/felrax/issues/new?template=bug_report.yml) or [feature request form](https://github.com/Somepub/felrax/issues/new?template=feature_request.yml). Open application pull requests against `develop`.

Read the [contributor grant](CONTRIBUTING.md#contributor-grant) before submitting code. You retain copyright and allow the project author to include your contribution in future public and commercial Felrax releases.

Run the quality checks before pushing. They use the active Rust toolchain for the checkout. CI and release builds use Rust 1.100.1 for reproducibility. Install the Rust components and WebAssembly target used by the checks:

```sh
rustup component add rustfmt clippy
```

Follow [Run Felrax on Web](#run-felrax-on-web) to install the `wasm32-unknown-unknown` target and Node.js 24 with npm.

`felrax-cli lint` checks formatting and strict Clippy for the host. `felrax-cli clippy` runs strict Clippy, and `felrax-cli test` runs the host Rust tests. Prepare the host Desktop SDK before linting:

```sh
felrax-cli build desktop
felrax-cli lint
felrax-cli clippy
felrax-cli test
```

In Rust files, put file documentation and inner attributes first, followed by
file module declarations with a terminating semicolon and imports. Within
each section, put unconditional entries first. Keep ordinary imports together
and separate imports carrying `#[cfg]` or `#[cfg_attr]` with a blank line.
Inline modules stay with their implementation.

`felrax-cli lint --platform all`, `felrax-cli clippy --platform all`, and `felrax-cli test --platform all` check the supported platforms. On Linux they cover Linux, Windows, Android, and WebAssembly. On Windows they cover Windows, Android, and WebAssembly, and run Linux checks through WSL.

#### Linux: Debian, Ubuntu, Fedora, Arch, and CachyOS

Install the Linux host packages from [Prerequisites](#prerequisites). For Windows MSVC cross-checks, install the additional tools for your distribution:

**Debian / Ubuntu**

```sh
sudo apt install llvm ninja-build wine
```

**Fedora**

```sh
sudo dnf install llvm ninja-build wine
```

**Arch Linux / CachyOS**

```sh
sudo pacman -S --needed llvm ninja wine
```

Wine is needed for Windows tests, so it can be skipped when running only `lint` or `clippy`.

Install the Windows target and cross-check tools, then prepare both Desktop SDKs:

```sh
rustup component add llvm-tools
rustup target add x86_64-pc-windows-msvc
cargo install --locked cargo-xwin
felrax-cli build desktop
felrax-cli build desktop --target x86_64-pc-windows-msvc
```

Complete the [Android SDK and Rust target setup](#android-sdk-and-rust-targets), which installs the Android NDK and Rust targets. For `test --platform all`, install the Android Emulator and an x86_64 system image, then create an AVD:

```sh
"$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" --channel=3 \
  "emulator" "system-images;android-37.0;google_apis;x86_64"
"$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager" create avd \
  -n felrax_api37_x86_64 \
  -k "system-images;android-37.0;google_apis;x86_64" \
  -d pixel_2
```

Set the Android target to match that x86_64 AVD before running all-platform checks. A compatible running emulator or phone can be selected with `ANDROID_SERIAL`.

```sh
export FELRAX_ANDROID_TARGET=x86_64-linux-android
felrax-cli lint --platform all
felrax-cli clippy --platform all
felrax-cli test --platform all
```

Use `aarch64-linux-android` for an ARM64 AVD or device.

#### Windows

Install the Windows host packages from [Prerequisites](#prerequisites), the Android SDK and Rust targets from [Run Felrax on Android](#run-felrax-on-android), and Node.js 24 with npm. `felrax-cli build desktop` prepares the Windows Desktop SDK. The all-platform commands also run Linux checks through WSL. Install the Linux host packages and Rust toolchain, including `rustfmt` and `clippy`, in the WSL distribution and make the repository available there. From the WSL checkout, prepare the Linux Desktop SDK with:

```sh
cargo run --locked --no-default-features --package felrax -- build desktop
```

For `test --platform all`, create and start an Android AVD in Android Studio Device Manager or connect a phone. In PowerShell, point Felrax to `adb.exe` and select the connected Android runtime (`adb devices` shows its serial):

```powershell
$env:ADB = "$env:ANDROID_HOME\platform-tools\adb.exe"
& $env:ADB devices
$env:ANDROID_SERIAL = "emulator-5554" # Replace with the serial shown above.
$env:FELRAX_ANDROID_TARGET = "x86_64-linux-android" # Use aarch64-linux-android for ARM64.
felrax-cli build desktop
felrax-cli lint --platform all
felrax-cli clippy --platform all
felrax-cli test --platform all
```

For the example `x86_64-linux-android` target, install the Android Emulator and an x86_64 system image, then create an AVD in Android Studio Device Manager.

## AI use

I used AI minimally at the beginning of the project, but later I used Codex more heavily. I came up with Felrax’s architecture and technical direction. I review the code and do my best to keep it in good shape.
Some parts are fully vibe-coded, including the docs, tests, parts of UI design, and some core parts.

## License

Copyright © 2026 Felrax contributors.

Felrax first-party code and artwork are licensed under the [GNU Affero General Public License version 3 only](LICENSE) (AGPL-3.0-only).

Commercial use is allowed. If you distribute binaries, provide the corresponding source as described in Section 6. If you modify Felrax and users interact with that version over a network, prominently offer those users the corresponding source at no charge under Section 13.

For alternative commercial licensing or paid support, contact [info@felrax.app](mailto:info@felrax.app).

Third-party components retain their own licenses. See [Third-party notices](THIRD_PARTY_NOTICES.md).
