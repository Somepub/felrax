# Developing

git submodule update --init

## Android
NB! Use Linux or WSL to build this; It is possible on Windows but need correct OpenSSL installation and configuration.

``` cargo install cargo-ndk ```

``` rustup target add aarch64-linux-android ```

``` export ANDROID_NDK_HOME=~/Android/Sdk/ndk/26.1.10909125/ ``` (for example I have ~/Android/Sdk/ndk/android-ndk-r27d)

``` cd android/rust ```

``` cargo ndk -t arm64-v8a -o ../app/src/main/jniLibs/ build --release ```

If you want it to work on Android emulator add ``` -t x86_64 ```

After that you can run the application from the Android Studio.

## Windows
openssl
protobuf-compiler

## Debian
```shell
sudo apt update
sudo apt install \
  pkg-config \
  build-essential \
  libssl-dev \
  libfontconfig1-dev \
  libsystemd-dev \
  protobuf-compiler \
  libprotobuf-dev \
  gpsd \
  gpsd-clients
```

## Fedora
```shell
sudo dnf install \
  pkg-config \
  gcc \
  openssl-devel \
  fontconfig-devel \
  systemd-devel \
  protobuf-compiler \
  protobuf-devel \
  gpsd
``

```shell
cd .\dev\felrax\
cargo run felrax-desktop
```

If something missing - add it

# TODO
-  ~~Fix Windows crash ```thread 'main' (20188) panicked at C:\Users\Mallor\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\wgpu-27.0.1\src\backend\wgpu_core.rs:2169:18:
Error in Buffer::get_mapped_range: Validation Error
Caused by:
  Buffer with '' label is invalid ```~~ Should be fixed
- ~~Add tiles switch~~
- Fix Android crash
- Better menu icons
- Settings UI (change name, change GPS polling, etc)
- Fix current drawing
- Add more drawing features
- Horizontal Android view
- Improve Android performance
- Android 16kb alignment
- Add map controls (zoom, pan, center, etc.)
- Add plugin system (maybe implement networking/transport on plugin side?)
- milsymbol MIL-STD-2525 and STANAG APP-6(D)
- Fix Android debug crash (build without --release); something to do with debug_symbol
- Android Vulkan backend
- Routes
- Browser based build
