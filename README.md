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

Install the pinned Rust toolchain and components:

```sh
rustup toolchain install 1.96.0 --profile minimal
rustup component add rustfmt clippy --toolchain 1.96.0
rustup default 1.96.0
```

Clone Felrax with its required submodules:

```sh
git clone --recurse-submodules https://github.com/Somepub/felrax.git
cd felrax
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

- **Android:** install Android Studio with Android SDK Platform 37 and JDK 21.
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

Start the local Felrax server separately:

```sh
felrax server
```

To run the desktop app directly from source without installing the CLI:

```sh
cargo run --manifest-path desktop/Cargo.toml
```

To build, install, and launch the Android debug app without the CLI:

```sh
cd android
./gradlew :app:installDebug
```

### Build applications

Build the native desktop app:

```sh
cargo build --locked --release -p felrax-desktop
```

Build the Android debug APK from the repository root:

```sh
cd android
./gradlew :app:assembleDebug
```

Build the Felrax server:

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

Before pushing, run the CI-aligned checks:

```sh
felrax lint
felrax test
```

`felrax test --platform all` uses an installed Android SDK emulator for Android Rust tests. It starts a compatible AVD headlessly when one is not already running and shuts down only the emulator it started. Set `ANDROID_SERIAL` to explicitly run Android tests on a chosen device or emulator. The Android SDK, emulator, an AVD, and the matching Rust target must be installed; a physical phone is not required.

## AI use

I used AI minimally at the beginning of the project, but later I used Codex more heavily. I came up with Felrax’s architecture and technical direction. I review the code and do my best to keep it in good shape.
Some parts are fully vibe-coded, including the docs, tests, parts of UI design, and some core parts.

## Third-party notices

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

