# Felrax

## Prerequisites

Initialize the submodules:

```shell
git submodule update --init
```

## Windows
- LLVM ([releases](https://github.com/llvm/llvm-project/releases)) or:
  `winget install --id LLVM.LLVM -e`
- protobuf-compiler ([releases](https://github.com/protocolbuffers/protobuf/releases)); add it to `PATH`

## Debian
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
```

## Develop

Install the local CLI first:

```shell
cargo install --path crates/felrax-cli --locked --force
```

```shell
felrax start
felrax start --webview
felrax start --android
felrax server

felrax build wasm --fast
felrax build npm --fast
felrax build android --debug --full
felrax build android --debug --plugin
felrax build android --debug --webview
felrax build android --debug --all
felrax build desktop --debug
felrax build desktop --release
felrax build desktop --release --webview
felrax build desktop-products
felrax build desktop-products --windows
felrax build desktop-products --linux
```

Build the native desktop product directly:

```shell
cargo build --locked --release -p felrax-desktop
```

Release packages are built by `.github/workflows/desktop-products.yml` from a `v*` tag:

- Windows: `felrax-<version>-windows-x86_64-installer.exe`
- Linux: `.deb`, `.rpm`, and `.tar.gz` for `x86_64`

On Linux, the tarball is suitable for Arch and other distributions. A Linux desktop session with D-Bus is required for the tray icon. The desktop app stays in the system tray when its window is closed; use `Open Felrax` or `Exit Felrax` from the tray menu.

`felrax build desktop-products` builds every product format for the current operating system by default. Use `--windows` or `--linux` to select a platform explicitly. Windows packaging requires Inno Setup; Linux packaging requires `dpkg-deb`, `rpmbuild`, and `bash`.

```shell
felrax version show
felrax version check
felrax version set 1.0.0 --dry-run
felrax release prepare 1.0.0 --dry-run
```

Without the CLI:

```shell
cargo run --manifest-path desktop/Cargo.toml
cd android
.\gradlew.bat :app:installDebug
```

Start the desktop WebView directly:

```shell
cd desktop/tauri-app
yarn install
yarn dev
```

Build the WASM bundle directly:

```shell
bash crates/felrax-wasm-sdk/build-wasm.sh
```

## Server

Server deployment is managed in the separate `felrax-infra` repository, which owns the Compose stack for the server, website, and TLS proxy. The public relay does not require a shared access token or group subscription token: clients automatically send the IDs of their active groups and the server filters delivery to those groups. This filter controls routing for normal clients; a modified client can request other group IDs. Static Group Key message bodies are encrypted end to end. Transport Only messages and relay metadata are visible to the server. See that repository's deployment instructions before exposing a server publicly.

The relay limits envelopes to 4 MiB, gRPC subscribers to 256, queued stream data to 8 MiB per subscriber and 256 MiB total, ingress to 64 MiB/s, and the SQLite database to 4 GiB by default. Override these with `FELRAX_MAX_MESSAGE_BYTES`, `FELRAX_MAX_CONNECTIONS`, `FELRAX_MAX_SUBSCRIBER_BUFFER_BYTES`, `FELRAX_MAX_TOTAL_SUBSCRIBER_BUFFER_BYTES`, `FELRAX_MAX_INGRESS_BYTES_PER_SECOND`, and `FELRAX_MAX_DATABASE_BYTES`. gRPC streams also have a per-connection byte limit controlled by `FELRAX_MAX_BYTES_PER_CONNECTION_PER_SECOND`; REST has a concurrent request limit based on `FELRAX_MAX_CONNECTIONS`.

## Samples

Desktop network plugin:

```shell
cargo run --manifest-path samples/felrax-desktop-network-plugin/Cargo.toml
```

Android network plugin:

```shell
cd samples/felrax-android-network-plugin
.\gradlew.bat :app:installDebug
```

Tauri:

```shell
cd samples/tauri-app
yarn install
yarn dev
```

Python WebView sample:

```shell
cd samples/python-webview
python -m http.server
```

## Features

- Live position sharing (PLI)
- Groups and member management
- Encrypted messaging
- Markers, drawings, and milsymbols
- Map tiles with online and offline sources
- Chat
- Camera/video streaming
- Network monitor and delivery status
- Persistent map and chat history
- GPS: Android GNSS/network, Windows Location, Linux GPSD, WebView location
- Desktop and Android applications
- WebView and native SDKs
- Plugin support
- Public/private Felrax server support

## License

Felrax is licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party component notices.
