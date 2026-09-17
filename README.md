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
  gpsd \
  gpsd-clients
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

```shell
cd server
docker compose up --build
```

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
