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
felrax start --android
felrax start --webview
felrax start --android --webview
felrax build wasm --fast
felrax plugin
felrax plugin --android
```

This is a one-time install. After it, run `felrax ...` directly from anywhere
inside the repository. Without installing, the root-workspace equivalent is
`cargo run -- <command>`; no package or binary selector is required.

`felrax start` opens the native desktop application. `felrax start --webview`
opens the desktop Tauri/WebView host. `felrax start --android` builds, installs,
and opens the native Android host, while `felrax start --android --webview`
starts only the Android WebView host. The Android WebView owns a separate profile
and native runtime in its application process; it does not start the native Android
application. The desktop Tauri/WebView host likewise uses its own profile and IPC
namespace, so it can run independently from native Felrax.

Native Android and desktop use the gRPC network plugin. The supplied Android and
Tauri WebView hosts inject the native REST transport. A third-party host injects
its own `FelraxTransport`/`DesktopTransport`; hosted JavaScript controls the canvas
through the Plugin API and never starts a second network transport.

Start the desktop host in one terminal, then use `felrax plugin` in another
terminal. The plugin command defaults to the `network` development plugin and
builds, stages, and runs it in the foreground. Use `felrax plugin --android` for
the Android network plugin, or pass an explicit plugin ID such as
`felrax plugin network --desktop`. Development plugins are enabled automatically.

## Stress testing

Run the deterministic headless checks with:

```shell
felrax test --headless
```

Visual tests leave the target open with generated map objects so the workload
can be inspected:

```shell
felrax test --desktop --stream-burst --visual-objects=medium
felrax test --android --history --visual-objects=medium
felrax test --sandbox --android --stream-burst --visual-objects=medium
felrax test --sandbox --end-to-end --stream-burst --visual-objects=low
```

`--android` without `--sandbox` uses a connected physical device. With
`--sandbox`, an Android Virtual Device is started or reused and selected before
the APK is built or installed; physical devices are never used. `--sandbox`
without a platform runs only the isolated desktop sandbox. Use `FELRAX_AVD` to
select a specific AVD, `--screenshots` to capture frames, and `--close` to stop
the desktop sandbox. See [the stress harness guide](tools/stress/README.md) for
all modes and artifacts.

`felrax build wasm` delegates to `crates/felrax-wasm-sdk/build-wasm.sh`, including
its `wasm-bindgen` generation and output cleanup. Use `--fast` (or `--dev`) for the
faster-to-compile `wasm-dev` profile; omit it for the optimized `wasm-release`
profile.
Add `--opt` to run `wasm-opt` when it is installed.

`felrax build npm` builds the optimized WASM SDK and creates an installable npm
tarball under `target/felrax-dist/npm`. `felrax build desktop --release --no-canvas
--target <triple>` creates a native SDK package under
`target/felrax-dist/desktop/<triple>` without building either WebView frontend.

# GitLab CI

`.gitlab-ci.yml` builds the npm/WASM SDK, the Android Maven SDK, and Linux and
Windows desktop SDK libraries. The Windows DLL is cross-compiled on the Linux
runner with `cargo-xwin`. Native applications, Tauri, and the Android WebView app
are not CI deliverables yet.

Pipelines run for merge requests, `main`, `master`, and beta/RC version tags, and
retain a combined SDK artifact. A separate `publish:gitlab` job is manual and is
shown only on `main`, `master`, and those version tags, such as `0.1.0-beta1` or
`v0.1.0-rc1`. Tags determine the package version; branch publishes receive a
pipeline-specific prerelease version so package versions remain immutable.

The manual job publishes to the current GitLab project's npm, Maven, and Generic
Package registries using `CI_JOB_TOKEN`; no personal publishing token is needed.
For public SDK downloads with restricted source, configure the GitLab project as:

- Project visibility: **Public**
- Repository visibility: **Only project members**
- CI/CD visibility: **Only project members**
- Package registry visibility: **Everyone with access**
- Releases visibility: **Everyone with access**

Protect release tags before enabling publishing. The default package version is
`0.1.0-beta1`; set `FELRAX_VERSION` to override it for a local package build.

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
