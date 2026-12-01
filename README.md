<p align="center">
  <img src="desktop/assets/felrax-logo.png" alt="FELRAX compass logo" width="112">
</p>

<h1 align="center">FELRAX</h1>

<p align="center">
  Field mapping and team coordination software.
</p>

<p align="center">
  <a href="https://github.com/Somepub/felrax/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/Somepub/felrax?include_prereleases=true&amp;label=latest%20release"></a>
  <a href="https://github.com/Somepub/felrax/releases"><img alt="GitHub downloads" src="https://img.shields.io/github/downloads/Somepub/felrax/total?label=downloads"></a>
  <a href="https://github.com/Somepub/felrax/actions/workflows/pr-checks.yml"><img alt="Quality checks" src="https://github.com/Somepub/felrax/actions/workflows/pr-checks.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="Felrax Internal Use License 1.0" src="https://img.shields.io/badge/license-source--available-315f52"></a>
</p>

<p align="center">
  <a href="https://felrax.app/#downloads"><img alt="Google Play listing pending" src="https://img.shields.io/badge/Google_Play-listing_pending-414141?style=for-the-badge&amp;logo=googleplay&amp;logoColor=white"></a>
  <a href="https://felrax.app/#downloads"><img alt="Microsoft Store listing pending" src="https://img.shields.io/badge/Microsoft_Store-listing_pending-414141?style=for-the-badge&amp;logo=microsoftstore&amp;logoColor=white"></a>
  <a href="https://felrax.app/#downloads"><img alt="Flatpak listing pending" src="https://img.shields.io/badge/Flatpak-listing_pending-414141?style=for-the-badge&amp;logo=flatpak&amp;logoColor=white"></a>
</p>

FELRAX is a field mapping and team coordination app for mobile, desktop, and web.
Teams can share live positions, map objects, and messages, use online and offline maps, and connect to a Felrax or TAK server.

## Supported

- **Map objects:** Milsymbol-based military symbols, icons, markers, drawings, and pictures; objects can be shared with groups.
- **Groups:** create and manage groups, membership, invitations, and shared team activity.
- **Felrax Server:** public or self-hosted server for relaying team messages and position updates, with live delivery and history retrieval. See [server behavior](docs/server-relay.md).
- **TAK Server:** native clients exchange Cursor-on-Target data and use Marti APIs.
- **Maps:** online map sources and offline MBTiles/PMTiles archives.
- **Video streams:** native apps can stream and view video over Iroh or local-network RTP/SRTP.
- **Notifications:** chat, group invites and changes, map objects, and video-stream events; delivery depends on platform permissions and app state.
- **Tracking:** live position reports, member tracks, and route history.
- **Clients:** Android, Windows, Linux, and browser/WASM. The standalone browser build uses browser APIs; native-only features such as TAK connections, plugins, and video are not available there.

See the [implementation guide](docs/README.md) for technical details and platform-specific limits.

## Planned

- Full plugin ecosystem and embed products. Plugin and SDK foundations exist, but the complete product is not ready.
- iOS and macOS clients.
- Full MIL graphics and symbology workflows beyond the current symbol and icon tools.
- UX redesign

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

- **Windows:** install [LLVM](https://github.com/llvm/llvm-project/releases) and [protobuf-compiler](https://github.com/protocolbuffers/protobuf/releases); add both to `PATH`.
- **Debian/Ubuntu:** install the native build dependencies:

  ```sh
  sudo apt update
  sudo apt install pkg-config build-essential libfontconfig1-dev libsystemd-dev \
    protobuf-compiler libprotobuf-dev clang libclang-dev
  ```

  GPSD and its client tools are optional: `sudo apt install gpsd gpsd-clients`.

- **Android:** install Android Studio with Android SDK Platform 37 and JDK 21; connect a device or start an emulator.
- **Web:** install Node.js and Yarn.

### Install the development CLI

From the repository root:

```sh
cargo install --path crates/felrax-cli --locked --force
```

### Run Felrax

```sh
felrax start          # Native desktop
felrax start android  # Build, install, and launch Android
felrax start web      # Build the WASM app and start Vite on port 7090
felrax server         # Run the server locally
```

### Build SDK artifacts

```sh
felrax build wasm --fast
felrax build npm --fast
felrax build android --debug --full
felrax build android --debug --plugin
felrax build android --debug --all
felrax build desktop --debug
felrax build desktop --release
```

### Build applications and installers

Build the native desktop app:

```sh
cargo run --manifest-path desktop/Cargo.toml
cargo build --locked --release -p felrax-desktop
```

Build and install the Android app from the repository root:

```sh
cd android
./gradlew :app:installDebug
```

Build the FELRAX server from the repository root:

```sh
cargo build --locked --release -p felrax-server
```

Build desktop installers on their target operating system:

```sh
felrax build desktop-products
felrax build desktop-products --windows
felrax build desktop-products --linux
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

## AI use

I used AI minimally at the beginning of the project, but later I used Codex more heavily. I still review the code and will always aim to maintain good code quality.
Some parts are fully vibe-coded, including the docs, UI design, and some core parts.

## License

Felrax first-party code and artwork are available under the [Felrax Internal Use License 1.0](LICENSE). It permits personal and noncommercial use and free production use within an organization. Commercial embedding, redistribution, or providing Felrax functionality to external customers requires a separate written commercial license; contact [info@felrax.app](mailto:info@felrax.app).

This is a source-available license, not an OSI-approved open-source license. Bundled third-party components retain their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
