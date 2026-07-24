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

``` cd android ```

``` .\build-rust.ps1 -Release ```

For an Android emulator use ``` .\build-rust.ps1 -Release -Abi x86_64 ```

After that you can run the application from the Android Studio.

# Develop
```shell
cd .\dev\felrax\
cargo run felrax-desktop
```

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
