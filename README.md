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

Native Android and desktop use their host-provided transport. The supplied Android and
Tauri WebView hosts inject the native REST transport. A third-party host injects
its own `FelraxTransport`/`DesktopTransport`; hosted JavaScript controls the canvas
through the Plugin API and never starts a second network transport.

Start the desktop host in one terminal, then use `felrax plugin` in another
terminal. The plugin command defaults to the `network` development plugin and
builds, stages, and runs it in the foreground. Use `felrax plugin --android` for
the Android network plugin, or pass an explicit plugin ID such as
`felrax plugin network --desktop`. Development plugins are enabled automatically.

Run the built-in encrypted-envelope relay with `felrax server`. Native Felrax clients can add it from Plugins & Servers under the Servers tab. TAK endpoints remain under TAK Servers, and executable extensions remain under Plugins. See [server/README.md](server/README.md) for deployment configuration.
```

# Features
- PLI
- Markers, Drawings
- Tiles
- SDK (WASM, Android, Windows, Linux)
- Plugins
- Milsymbols
- Chat
- Groups
- Network monitoring
- Video streams
