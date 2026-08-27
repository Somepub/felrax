# Felrax desktop runtime SDK

`felrax-desktop-runtime` builds the native integration library used by Tauri and by third-party
desktop applications. Consumers do not embed Felrax Rust crates. Build the release artifact with:

```text
cargo build --release -p felrax-desktop-runtime
```

The result is `felrax_desktop_runtime.dll` on Windows, `libfelrax_desktop_runtime.so` on Linux, or
`libfelrax_desktop_runtime.dylib` on macOS. The stable C ABI is declared in
`include/felrax_runtime.h` and provides runtime start/stop, JavaScript-plugin registration, Plugin
API requests, and event waiting. A host WebView exposes those calls to the same
`felrax-host.js`/`felrax-plugin.js` package used by the Android AAR and Tauri app.
