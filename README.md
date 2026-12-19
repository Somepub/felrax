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

Felrax lets teams share live positions, exchange messages, and coordinate on a shared map. Use online or offline maps, connect to Felrax or TAK servers, and integrate external networks and devices through plugins.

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
| <a name="linux"></a>Linux | <a><img src="https://img.shields.io/badge/Flathub-555555?logo=flathub&amp;logoColor=aaaaaa&amp;style=for-the-badge" alt="Flathub (unavailable)" height="40"></a> | [GitHub Releases](https://github.com/Somepub/felrax/releases) · Debian / Ubuntu (`.deb`), Fedora and other RPM-based distributions (`.rpm`), Arch Linux / CachyOS (`.pkg.tar.zst`), Flatpak (`.flatpak`) or standalone archive (`.tar.gz`). |

Native Linux releases after RC7 target **glibc 2.35 or newer** (Ubuntu 22.04+, Debian 12+). RC7 requires glibc 2.38. The Flatpak bundle uses its own runtime.

## Features

- **Clients:** Android, Windows, Linux, and browser/WASM.
- **Map objects:** Milsymbol-based military symbols, icons, markers, drawings, and pictures.
- **Groups:** create and manage groups, membership, invitations, and shared team activity.
- **Felrax Server:** public or self-hosted server for relaying team messages and position updates, with live delivery and history retrieval. See [server behavior](docs/server-relay.md).
- **TAK Server:** native apps connect to TAK servers, send and receive Cursor-on-Target (CoT) data, and access Marti APIs.
- **Maps:** online map sources and offline MBTiles/PMTiles archives.
- **Video streams:** native apps can stream and view video over Iroh or local-network RTP/SRTP.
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

#### Native desktop builds

- **Windows:** Install Visual Studio Build Tools with **Desktop development with C++**, the Windows SDK and CMake tools. Extract the [Protocol Buffers compiler](https://github.com/protocolbuffers/protobuf/releases) with its `include` directory and add its `bin` directory to `PATH`.
- **Debian 12 / Ubuntu 22.04 or newer**

  ```sh
  sudo apt update
  sudo apt install build-essential pkg-config clang libclang-dev cmake \
    libfontconfig1-dev libudev-dev protobuf-compiler libprotobuf-dev
  ```

  GPSD and its client tools are optional: `sudo apt install gpsd gpsd-clients`.

- **Arch Linux / CachyOS**

  ```sh
  sudo pacman -Syu --needed base-devel clang cmake fontconfig systemd-libs protobuf
  ```

  To install the optional GPSD daemon and client tools, run `sudo pacman -Syu --needed gpsd`.

- **Fedora**

  ```sh
  sudo dnf install gcc gcc-c++ make cmake pkgconf-pkg-config clang clang-devel \
    fontconfig-devel systemd-devel protobuf-compiler protobuf-devel
  ```

#### Other targets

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

To run the desktop app directly from source without installing the CLI:

```sh
cargo run --manifest-path desktop/Cargo.toml
```

### Run Felrax server

To start the local Felrax server:

```sh
felrax-cli server
```

Or run the server directly from source without installing the CLI:

```sh
cargo run --manifest-path server/Cargo.toml
```

### Run Felrax on Android

Install the Android SDK, NDK and a JDK. We recommend JDK 21, which CI uses. Newer JDKs may also work if supported by the project’s Gradle wrapper and Android build tools. Run the setup commands for your host, then [install the development CLI](#install-the-development-cli) from the repository root.

#### Linux host packages

**Debian 13 / Ubuntu 24.04 or newer**

```sh
sudo apt update
sudo apt install build-essential cmake pkg-config protobuf-compiler libprotobuf-dev \
  openjdk-21-jdk android-sdk-platform-tools-common curl unzip
```

On an older Debian or Ubuntu release without `openjdk-21-jdk`, install [Temurin 21](https://adoptium.net/temurin/releases/?version=21) and omit that package from the apt command.

**Arch Linux / CachyOS**

```sh
sudo pacman -Syu --needed base-devel cmake protobuf jdk21-openjdk android-udev curl unzip
```

**Fedora**

```sh
sudo dnf install gcc gcc-c++ make cmake pkgconf-pkg-config protobuf-compiler \
  protobuf-devel java-21-openjdk-devel android-tools curl unzip
```

#### Windows host packages

Install the [Windows build tools and Protocol Buffers compiler](#native-desktop-builds). The Android NDK supplies Clang for Android targets. To install the recommended JDK, run this in PowerShell.

```powershell
winget install --exact --id Microsoft.OpenJDK.21
```

Open a new PowerShell after installation. On any host with multiple JDKs, set `JAVA_HOME` to your chosen JDK directory, put its `bin` directory first on `PATH` and check `java -version`.

#### Android SDK and Rust targets

The Linux commands below install `sdkmanager` automatically if needed. If you use Android Studio, you can install **Android SDK Command-line Tools (latest)** under **SDK Manager → SDK Tools**. Use your **Android SDK Location** for `ANDROID_HOME` if it differs from the default below.

On Linux, run the entire block to install the SDK packages and Rust targets.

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

Start each command block from the repository root.

#### Web prerequisites

- Install [Node.js 24](https://nodejs.org/en/download/) with npm and [pnpm](https://pnpm.io/installation) 11.25.0 or newer.
- Install `protoc` and the standard Protobuf definitions for your [host platform](#native-desktop-builds).
- On Windows, install [Git for Windows](https://gitforwindows.org/) for Git Bash, which the CLI uses to build WASM.

```sh
rustup target add wasm32-unknown-unknown
node --version
npm --version
pnpm --version
```

The build script installs the `wasm-bindgen-cli` version from `Cargo.lock` if needed.

#### Start the Web app

With the [development CLI](#install-the-development-cli) installed, run:

```sh
felrax-cli start web
```

This builds the standalone WASM package, installs browser dependencies on first start, and starts Vite. Open [http://localhost:7090](http://localhost:7090). Press `Ctrl+C` to stop the server.

To run the steps manually instead:

```sh
felrax-cli build wasm --fast --standalone
cd web/felrax-web
pnpm install --frozen-lockfile
pnpm dev --host 0.0.0.0 --port 7090
```

Without the CLI, replace the first command with `bash crates/felrax-wasm-sdk/build-wasm.sh --fast --standalone`. Restart the development server after rebuilding Rust code so it copies the updated WASM files.

#### Optional local server

To test sharing, start the server in a second terminal. Allow the exact origin shown in the browser address bar, including the port.

**Bash or Zsh**

```sh
FELRAX_ALLOWED_ORIGINS=http://localhost:7090 felrax-cli server
```

**PowerShell**

```powershell
$env:FELRAX_ALLOWED_ORIGINS = "http://localhost:7090"
felrax-cli server
```

In the web app, open **Plugins → Felrax Servers**, add `http://localhost:8080` and enable it.

#### Production build

```sh
felrax-cli build wasm --standalone
cd web/felrax-web
pnpm install --frozen-lockfile
pnpm build
```

Serve the contents of `web/felrax-web/dist/` over HTTPS. If you host your own server, include the deployed site's origin in `FELRAX_ALLOWED_ORIGINS`. See [Browser support](docs/browser.md) for details.

#### Web checks

```sh
felrax-cli lint --platform wasm
felrax-cli test --platform wasm
```

Lint runs formatting and Clippy. The test command runs native Rust tests, checks WASM compilation and runs the JavaScript tests with npm. On Linux, install the [native desktop packages](#native-desktop-builds) for the host tests.

### Cross-target Rust analysis in IDEs

Install Python 3 for the editor tasks. Both editors use [scripts/select_target.py](scripts/select_target.py).

Choose a target below to make Rust Analyzer analyze the code for that platform. Its `#[cfg]` branches, completions, and diagnostics will match that target. You can view one target at a time.

#### Gram

In the Command Palette, run `task: spawn` and choose **Felrax: IDE Target - Linux**, **Windows**, **Android (ARM64)**, or **WebAssembly**. The project task updates `.gram/settings.jsonc`, which is project-level and appears as a Git change when the selected target changes.

#### VS Code

Install the [official rust-analyzer extension](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer). From the Command Palette (`Ctrl+Shift+P`), run **Tasks: Run Task** and choose the matching **Felrax: IDE Target - ...** task. The generated `.vscode/settings.json` is ignored by Git, so the selection stays local to your checkout.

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

Build desktop installers on the target operating system. Choose the command for your host.

- **Windows** requires [Inno Setup](https://jrsoftware.org/isinfo.php). Install it in the default location or add `ISCC.exe` to `PATH`.
- **Linux** always produces a `.tar.gz` archive. Install `dpkg-deb` for Debian packages, `rpmbuild` for RPMs or `makepkg` for Arch packages. The build skips formats whose tools are missing.

```sh
felrax-cli build desktop-products            # Detect the host
felrax-cli build desktop-products --windows  # Windows only
felrax-cli build desktop-products --linux    # Linux only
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

Android `--debug` writes AARs to `android/<module>/build/outputs/aar/`. Use `--release` (the default) to publish them to the local Maven repository under `android/build/repository/`.

### Version and release helpers

```sh
felrax-cli version show
felrax-cli version check
felrax-cli version set 1.0.0 --dry-run
felrax-cli release prepare 1.0.0 --dry-run
```

## Dev documentation
The [implementation guide](docs/README.md) covers the runtime, wire protocol, groups, encryption, message replay, platform services, and profile storage. Build the searchable engineering guide with [mdBook](docs/book.toml).

## Contributing

Bug reports, feature requests, questions, and pull requests are welcome. Use the [bug report form](https://github.com/Somepub/felrax/issues/new?template=bug_report.yml) or [feature request form](https://github.com/Somepub/felrax/issues/new?template=feature_request.yml). Open application pull requests against `develop`.

Read the [contributor grant](CONTRIBUTING.md#contributor-grant) before submitting code. You retain copyright and allow the project author to include your contribution in future public and commercial Felrax releases.

Run the quality checks before pushing. They use the active Rust toolchain for the checkout. CI and release builds use Rust 1.100.1 for reproducibility. Install the Rust components and WebAssembly target used by the checks:

```sh
rustup component add rustfmt clippy
```

Follow [Run Felrax on Web](#run-felrax-on-web) to install the `wasm32-unknown-unknown` target and Node.js 24 with npm.

`felrax-cli lint` checks formatting and strict Clippy for the host. `felrax-cli clippy` runs strict Clippy, and `felrax-cli test` runs the host Rust tests. For full Linux lint checks, install the additional development packages listed in the [Linux CI job](.github/workflows/pr-checks.yml). Prepare the host Desktop SDK before linting:

```sh
felrax-cli build desktop
felrax-cli lint
felrax-cli test
```

In Rust files, put file documentation and inner attributes first, followed by
file module declarations with a terminating semicolon and imports. Within
each section, put unconditional entries first. Keep ordinary imports together
and separate imports carrying `#[cfg]` or `#[cfg_attr]` with a blank line.
Inline modules stay with their implementation.

`felrax-cli lint --platform all`, `felrax-cli clippy --platform all`, and `felrax-cli test --platform all` check the supported platforms. On Linux they cover Linux, Windows, Android, and WebAssembly. On Windows they cover Windows, Android, and WebAssembly, and run Linux checks through WSL.

#### Linux: Debian, Ubuntu, Fedora, Arch, and CachyOS

Install the [native desktop packages](#native-desktop-builds). For Windows MSVC cross-checks, install the additional tools for your distribution:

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
felrax-cli test --platform all
```

Use `aarch64-linux-android` for an ARM64 AVD or device.

#### Windows

Install the Windows host packages from [Prerequisites](#prerequisites), the Android SDK and Rust targets from [Run Felrax on Android](#run-felrax-on-android), and Node.js 24 with npm. `felrax-cli build desktop` prepares the Windows Desktop SDK. The all-platform commands also run Linux checks through WSL. Install the [Linux desktop packages](#native-desktop-builds) and Rust toolchain, including `rustfmt` and `clippy`, in the WSL distribution and make the repository available there. From the WSL checkout, prepare the Linux Desktop SDK with:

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
felrax-cli test --platform all
```

For the example `x86_64-linux-android` target, install the Android Emulator and an x86_64 system image, then create an AVD in Android Studio Device Manager.

## AI use

I used AI minimally at the beginning of the project, but later I used Codex more heavily. I came up with Felrax’s architecture and technical direction. I review the code and do my best to keep it in good shape.

## License

Copyright © 2026 Felrax contributors.

Felrax first-party code and artwork are licensed under the [GNU Affero General Public License version 3 only](LICENSE) (AGPL-3.0-only).

Commercial use is allowed. If you distribute binaries, provide the corresponding source as described in Section 6. If you modify Felrax and users interact with that version over a network, prominently offer those users the corresponding source at no charge under Section 13.

For alternative commercial licensing or paid support, contact [info@felrax.app](mailto:info@felrax.app).

Third-party components retain their own licenses. See [Third-party notices](THIRD_PARTY_NOTICES.md).
