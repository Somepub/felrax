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
gcc/gcc++ compiler (?)
clang (?)
protobuf-compiler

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

```shell
cd .\dev\felrax\
cargo run felrax-desktop
```

If something missing - add it

# Features
- Tiles switch
- SDK
- Plugin system (network grpc plugin Android, Windows, Linux)
- Few Drawing features
- Few Marker features
- Basic icons
- Self GPS location
- PLI
- Callsign and info box, tiles zoom info
- milsymbol
- Settings UI (callsign, GPS polling)

# TODO
- Feature send indicator - configure groups, broadcast, window that has send button (cancel, send where, broadcast)
- Groups system (?)
- README for plugins, SDK
- Features sizes differ from platform
- Tactical graphics
- Add more drawing features
- Feature info (on click)
- Better style (use material design?)
- Better menu icons
- Layer manager
- Improve performance
- Horizontal Android view
- Fedora build, Arch build, etc - Figure out why it crashes
- Android 16kb alignment
- Add map controls (zoom, pan, center, etc.)
- Fix Android debug crash (build without --release); something to do with debug_symbol
- Android Vulkan backend
- Routes
- Browser based build
