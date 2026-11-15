# Felrax

Felrax is a cross-platform tactical mapping and team coordination application for Android, Windows, Linux and Web. iOS and MacOS not yet supported

![Felrax running on Android](docs/images/felrax-mobile.jpg) ![Felrax running on desktop](docs/images/felrax-desktop.jpg)

## Overview

- Share position and course with group members.
- Send encrypted group messages and manage group members.
- Add map markers, drawings, and military symbology.
- Use online and offline map sources.
- Connect clients through a Felrax server or TAK server or a specific network plugin.

## Downloads

Tagged releases are published on the [GitHub Releases page](https://github.com/Somepub/felrax/releases).

## Development

The [implementation guide](docs/README.md) explains the runtime, wire protocol,
groups, encryption, message replay, platform services, and profile storage with diagrams.
Build the searchable [engineering guide](docs/book.toml) with mdBook.

### Prerequisites

```sh
rustup toolchain install 1.96.0 --profile minimal
rustup default 1.96.0
```

```sh
git clone --recurse-submodules https://github.com/Somepub/felrax.git
cd felrax
```

#### Windows
- LLVM [https://github.com/llvm/llvm-project/releases] (or `winget install --id LLVM.LLVM -e `)
- protobuf-compiler [https://github.com/protocolbuffers/protobuf/releases] (NB! add env Path)

#### Debian/Ubuntu
```shell
sudo apt update
sudo apt install \
  pkg-config \
  build-essential \
  libfontconfig1-dev \
  libsystemd-dev \
  protobuf-compiler \
  libprotobuf-dev \
  clang \
  libclang-dev \
  gpsd \ # optional
  gpsd-clients # optional
```

- Android development also needs Android Studio with Android SDK Platform 37, JDK 21, and a connected device or emulator for installation.

- The WebView workflow needs Node.js and npm/yarn/pnpm.

### Install the development CLI

From the Felrax repository root:

```sh
cargo install --path crates/felrax-cli --locked --force
```

### Run Felrax

```sh
felrax start
felrax start --webview
felrax start --android
felrax server
```

`felrax start` launches the native desktop app. Use `--webview` to build the standalone WASM package and run the browser app through Vite, or `--android` to build, install, and launch the Android app. The WebView command starts Yarn in the foreground and streams the dev-server logs; open the printed local URL and press Ctrl+C to stop it. `felrax server` runs the server locally.

`felrax start --webview` handles the standalone WASM build and starts the web
dev server. To run those steps manually, use:

```sh
felrax build wasm --fast --standalone
cd web/felrax-web
yarn install --frozen-lockfile
yarn dev --host 0.0.0.0 --port 7090
```

Do not serve the source directory with `python -m http.server`; the browser
cannot load the app's CSS import as a JavaScript module from a plain file server.

### Build SDK artifacts

These commands build SDK outputs:

```sh
felrax build wasm --fast
felrax build npm --fast
felrax build android --debug --full
felrax build android --debug --plugin
felrax build android --debug --webview
felrax build android --debug --all
felrax build desktop --debug
felrax build desktop --release
felrax build desktop --release --webview
```

### Build applications and installers directly

Build the native desktop application:

```sh
cargo run --manifest-path desktop/Cargo.toml
cargo build --locked --release -p felrax-desktop
```

Build and install the Android app from the repository root:

```sh
cd android
./gradlew :app:installDebug
```

On Windows, run `gradlew.bat :app:installDebug`.

Build the felrax server:

```sh
cargo build --locked --release -p felrax-server
```

Build desktop installers on their target operating system:

```sh
felrax build desktop-products
felrax build desktop-products --windows
felrax build desktop-products --linux
```

Windows packaging requires Inno Setup. Linux packaging requires `dpkg-deb`, `rpmbuild`, and Bash. Release packages are written to `target/desktop-products` by default.

### Version and release helpers

```sh
felrax version show
felrax version check
felrax version set 1.0.0 --dry-run
felrax release prepare 1.0.0 --dry-run
```

Production server deployment configuration is maintained separately and is not included in this repository.

## License and asset notices

Felrax is licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party component notices.

## Contributing

Bug reports, feature requests, questions, and pull requests are welcome. Use the [bug report form](https://github.com/Somepub/felrax/issues/new?template=bug_report.yml) or [feature request form](https://github.com/Somepub/felrax/issues/new?template=feature_request.yml). Open application pull requests against `develop`.

Before pushing a change, run the checks used in CI:

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path tools/tak-integration/Cargo.toml -- --check
cargo test --locked --package felrax-core --package felrax-egui --package felrax-server --package felrax-network-engine --package felrax-network-plugin
```
