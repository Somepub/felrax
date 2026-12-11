<p align="center">
  <img src="crates/felrax-core/assets/imgs/felrax-logo.png" alt="FELRAX compass logo" width="112">
</p>

<h1 align="center">FELRAX</h1>

<p align="center">
  Field mapping and team coordination software.
</p>

<p align="center">
  <a href="https://github.com/Somepub/felrax/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/Somepub/felrax?include_prereleases=true&amp;label=latest%20release"></a>
  <a href="https://github.com/Somepub/felrax/releases"><img alt="GitHub downloads" src="https://img.shields.io/github/downloads/Somepub/felrax/total?label=downloads"></a>
  <a href="https://github.com/Somepub/felrax/actions/workflows/pr-checks.yml"><img alt="Quality checks" src="https://github.com/Somepub/felrax/actions/workflows/pr-checks.yml/badge.svg"></a>
</p>

FELRAX is a field mapping and team coordination app for mobile, desktop, and web.
Teams can share live positions, map objects, and messages. They can use online or offline maps, connect to Felrax or TAK servers, and add network integrations through plugins.

Try the web version at [felrax.app/webapp](https://felrax.app/webapp).

<table>
  <tr><th align="center">Desktop</th></tr>
  <tr><td align="center"><img src="docs/images/felrax-desktop.png" alt="Felrax running on desktop" width="100%"></td></tr>
</table>

<table>
  <tr><th align="center">Mobile</th></tr>
  <tr><td align="center"><img src="docs/images/felrax-android.jpg" alt="Felrax running on Android" width="40%"></td></tr>
</table>

## Supported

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

- Add full MIL-STD-2525 tactical graphics support.
- Build iOS and macOS clients.
- Expand plugin and embedding support.
- Add a web interface for server administration.
- Continue improving the interface and automated integration coverage.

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

- **Windows:** install [LLVM](https://github.com/llvm/llvm-project/releases) and [protobuf-compiler](https://github.com/protocolbuffers/protobuf/releases) - add both to `PATH`.
- **Debian/Ubuntu:** install the native build dependencies:

  ```sh
  sudo apt update
  sudo apt install pkg-config build-essential libfontconfig1-dev libsystemd-dev \
    protobuf-compiler libprotobuf-dev clang libclang-dev
  ```

  GPSD and its client tools are optional: `sudo apt install gpsd gpsd-clients`.

- **Arch Linux / CachyOS**

  ```sh
  sudo pacman -Syu --needed base-devel fontconfig systemd-libs protobuf clang
  ```

  `base-devel` includes `pkgconf` (which provides `pkg-config`), `protobuf` includes `protoc`, and `clang` pulls in `clang-libs` for `libclang.so`.

  To install the optional GPSD daemon and client tools, run `sudo pacman -Syu --needed gpsd`.

- **Fedora**

  ```sh
  sudo dnf install pkgconf-pkg-config gcc gcc-c++ make fontconfig-devel \
    systemd-devel protobuf-compiler protobuf-devel clang clang-devel
  ```

  To install the optional GPSD daemon and client tools, run `sudo dnf install gpsd`.

- **Android:** see [Run Felrax on Android](#run-felrax-on-android) for host and SDK setup.
- **Web:** install Node.js and npm/yarn/pnpm.

### Install the development CLI

Install the CLI from the repository root. Re-run this command after changing the CLI to update the installed copy:

```sh
cargo install --path crates/felrax-cli --locked --force
```

### Run Felrax

Run these commands from the repository root. `felrax start` launches the native desktop app by default. Add a target to start Android or Web:

```sh
felrax start          # Desktop (default)
felrax start android
felrax start web
```

Start the local Felrax server separately (optional):

```sh
felrax server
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
  if [ ! -x "$sdkmanager" ]; then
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
felrax start android
```

The default build targets `arm64-v8a`. For an `x86_64` emulator, select its ABI before launching.

```sh
FELRAX_ANDROID_ABI=x86_64 felrax start android
```

```powershell
$env:FELRAX_ANDROID_ABI = "x86_64"
felrax start android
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
felrax build desktop-products
felrax build desktop-products --windows
felrax build desktop-products --linux
```

### Build SDK artifacts

These commands build SDK packages; they do not launch or package the Felrax app:

```sh
felrax build wasm --fast
felrax build npm --fast
felrax build android --debug --full
felrax build android --debug --plugin
felrax build android --debug --all
felrax build desktop --debug
felrax build desktop --release
```

### Version and release helpers

```sh
felrax version show
felrax version check
felrax version set 1.0.0 --dry-run
felrax release prepare 1.0.0 --dry-run
```

## Contributing

Bug reports, feature requests, questions, and pull requests are welcome. Use the [bug report form](https://github.com/Somepub/felrax/issues/new?template=bug_report.yml) or [feature request form](https://github.com/Somepub/felrax/issues/new?template=feature_request.yml). Open application pull requests against `develop`.

Run the quality checks before pushing. They use the active Rust toolchain for the checkout. CI and release builds use Rust 1.100.1 for reproducibility.

```sh
rustup component add rustfmt clippy
felrax build desktop
felrax lint
felrax test
```

`felrax build desktop` prepares the Desktop SDK for the host lint checks.

`felrax test --platform all` uses an installed Android SDK emulator for Android Rust tests. It starts a compatible AVD headlessly when one is not already running and shuts down only the emulator it started. Set `ANDROID_SERIAL` to run Android tests on a chosen device or emulator. Install the Android SDK, emulator, and an AVD, then run `rustup target add x86_64-linux-android` for an x86_64 emulator or use `aarch64-linux-android` for an ARM64 device. Add `wasm32-unknown-unknown` for Web checks.

## AI use

I used AI minimally at the beginning of the project, but later I used Codex more heavily. I came up with Felrax’s architecture and technical direction. I review the code and do my best to keep it in good shape.
Some parts are fully vibe-coded, including the docs, tests, parts of UI design, and some core parts.

## Third-party notices

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

