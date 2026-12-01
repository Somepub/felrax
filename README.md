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
rustup component add rustfmt clippy --toolchain 1.96.0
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

- Web development needs Node.js and Yarn.

### Install the development CLI

From the Felrax repository root:

```sh
cargo install --path crates/felrax-cli --locked --force
```

### Run Felrax

```sh
felrax start
felrax start desktop
felrax start android
felrax start web
felrax server
```

`felrax start` defaults to the native desktop app. `felrax start desktop` is the explicit equivalent. `felrax start android` builds, installs, and launches Android. `felrax start web` builds the standalone WASM app and starts its Vite server on port 7090. `felrax server` runs the server locally.

### Build SDK artifacts

These commands build SDK outputs:

```sh
felrax build wasm --fast
felrax build npm --fast
felrax build android --debug --full
felrax build android --debug --plugin
felrax build android --debug --all
felrax build desktop --debug
felrax build desktop --release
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

Felrax first-party code and artwork are available under the [Felrax Internal Use License 1.0](LICENSE). It permits personal and noncommercial use and free production use within an organization. Commercial embedding, redistribution, or providing Felrax functionality to external customers requires a separate written commercial license; contact [info@felrax.app](mailto:info@felrax.app).

This is a source-available license, not an OSI-approved open-source license. Bundled third-party components retain their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Contributing

Bug reports, feature requests, questions, and pull requests are welcome. Use the [bug report form](https://github.com/Somepub/felrax/issues/new?template=bug_report.yml) or [feature request form](https://github.com/Somepub/felrax/issues/new?template=feature_request.yml). Open application pull requests against `develop`.

By submitting a contribution for inclusion, you agree to the contribution grant in Section 9 of [LICENSE](LICENSE). It lets Felrax use the contribution under this and later public licenses, as well as separate commercial licenses. Do not submit material you cannot license on those terms.

Before pushing a change, run the CI-aligned formatting, Clippy, and test checks:

```sh
felrax lint
felrax test
```

For a stricter check that treats every project warning as an error, run:

```sh
felrax clippy
```

`felrax lint`, `felrax test`, and `felrax clippy` default to the host OS. Use `--platform linux`, `--platform windows`, or `--platform android` to select a target, or `--platform all` to run every configured platform. On Windows, Linux checks run inside the default WSL distribution; `--platform all` runs Linux in WSL, Windows natively, and Android on the connected device. WSL needs the CI-pinned Rust toolchain and Linux build dependencies. Run `felrax build desktop` first if the matching Desktop SDK has not been staged. Linux developers need MinGW-w64 and Wine for local Windows tests, plus the Android NDK and an attached Android device or emulator for Android tests. On Linux, Windows checks use `cargo-xwin` when installed; Windows runs its tests natively without Wine. Android tests use the connected device's ABI and upload each Rust test binary with `adb`.

All checks use the CI-pinned Rust 1.96.0 toolchain. Formatting is checked once per invocation; Clippy and tests compile against each selected platform target. Android CI runs tests in an x86_64 emulator, and CI also runs native Windows tests. `felrax clippy --fix` applies machine-applicable fixes for every selected target before repeating strict Clippy checks. Linux CI also runs a Rust dependency audit.
