# Desktop integration demos

There are two separate Tauri examples, plus the combined host mode:

| Demo | Directory | Rendering |
| --- | --- | --- |
| WebView | `desktop/tauri-app` | Felrax canvas/WASM in the WebView |
| Native egui + WebView navigation | `desktop/tauri-native-app` | WebView Chat/Config/Settings navigation with the native map shown only on Map |

Both examples import the same native SDK library. The native example depends only on the public
`felrax-tauri-plugin` crate; that crate owns Tauri integration and automatic SDK linkage.
The WebView demo is started by `felrax start --webview`; the native-egui demo is intentionally
available through `felrax start --native-webview` (or can be run directly while its integration is
being embedded into a third-party Tauri application):

```shell
cargo build -p felrax-desktop-sdk
cd desktop/tauri-native-app
yarn install
yarn tauri dev
```

The combined demo uses the imported SDK and attaches the REST transport endpoint. The WebView
is opaque for Chat/Config/Settings, while the native egui/Galileo surface is shown only for Map.
Runtime state, profile, groups, transport, GPS, and events come from one runtime; there is no
second embedded runtime.
