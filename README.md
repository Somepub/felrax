# Prerequisites

## NB! 
git submodule update --init

## Windows
- LLVM [https://github.com/llvm/llvm-project/releases] (or `winget install --id LLVM.LLVM -e `)
- protobuf-compiler [https://github.com/protocolbuffers/protobuf/releases] (NB! add env Path)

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

~~Fedora
sudo dnf install \
  pkg-config \
  gcc \
  fontconfig-devel \
  systemd-devel \
  protobuf-compiler \
  protobuf-devel \
  gpsd~~ - Crashes

If something missing - add it

# Building

## Android
``` cargo install cargo-ndk ```

``` rustup target add aarch64-linux-android ```

``` export ANDROID_NDK_HOME=~/Android/Sdk/ndk/30.0.14904198/ ```

# Develop

```shell
felrax start
felrax start-android
felrax build wasm --fast
felrax plugin dev
felrax plugin android-dev
```

This is a one-time install. After it, run `felrax ...` directly from anywhere
inside the repository. Without installing, the root-workspace equivalent is
`cargo run -- <command>`; no package or binary selector is required.

Start the desktop host in one terminal with `felrax start`, then use
`felrax plugin dev` in another terminal. The latter builds, stages, and runs only
the development plugin in the foreground so its logs remain visible. It does
not launch the host. `plugin android-dev` builds and installs only the Android
network plugin and then follows its filtered Logcat output. `start-android`
builds, installs, and opens the Android host before following host logs.
Development plugins are enabled automatically. The optional plugin ID currently
defaults to `network`.

`felrax build wasm` delegates to `crates/felrax-wasm-sdk/build-wasm.sh`, including
its `wasm-bindgen` generation and output cleanup. Use `--fast` (or `--dev`) for the
faster-to-compile `wasm-dev` profile; omit it for the optimized `wasm-release`
profile.
Add `--opt` to run `wasm-opt` when it is installed.

# Features
- Tiles switch
- SDK (WASM, Android, Windows, Linux)
- Plugin system (network grpc plugin Android, Windows, Linux)
- Few Drawing features
- Few Marker features
- Basic icons
- Self GPS location
- PLI
- Callsign and info box, tiles zoom info
- Milsymbol
- Very very basic Milgraphics
- Settings UI (callsign, GPS polling)
- Individual chat
- Groups system
- Horizontal Android view
- Video streams

# TODO
- README for plugins, SDK
- Features sizes differ from platform
- Add more drawing features
- Feature info (on click)
- Better style (use material design?)
- Better menu icons
- Layer manager UI
- Improve performance
- Fedora build, Arch build, etc - Figure out why it crashes
- Android 16kb alignment
- Add map controls (zoom, pan, center, etc.)
- Fix Android debug crash (build without --release); something to do with debug_symbol
- Android Vulkan backend
- Routes
