# Felrax Desktop WebView

This is the WebView demo. The separate native-egui Tauri demo is in
`desktop/tauri-native-app`; it imports the same SDK DLL/SO and keeps the egui/Galileo adapter on
the host side.

Run this native-runtime desktop frontend from the repository root:

```text
felrax start --webview
```

It embeds the same canvas bundle used by Android, while Rust owns the Felrax runtime, encrypted profile, local map cache, GPS, network monitor, and plugin host. Its profile and `webview` IPC endpoint are isolated from native Felrax Desktop, so both frontends can run as separate devices.

Start its development network plugin with:

```text
felrax plugin --webview
```

The Tauri host is intentionally thin: its runtime, REST transport, profile, plugin bridge and
power snapshot come from `crates/felrax-desktop-sdk`. `src-tauri/build.rs` links the SDK's real
`felrax_desktop_sdk.dll`/`libfelrax_desktop_sdk.so` artifact and stages the runtime library next
to the executable. The CLI builds the SDK before launching Tauri; direct Cargo builds require
`cargo build -p felrax-desktop-sdk` first.

This is the same C ABI boundary available to third-party native hosts. Tauri does not link the
SDK as a Rust path dependency and does not maintain a second Felrax runtime implementation.

The host accepts `FELRAX_SERVER_URL`, `FELRAX_DATA_DIR`, `FELRAX_IPC_NAMESPACE`, `FELRAX_GPS`,
and `FELRAX_GROUP_PROTOCOL` (`0` MLS, `1` static group key, `2` transport-only) for local
development and integration tests.
