# Felrax native-egui Tauri demo

This native Tauri integration example uses the same public boundary as a third-party application:

```text
third-party Tauri app
  └── felrax-tauri-plugin
      ├── private native egui/Tauri adapter
      └── bundled Felrax Desktop SDK
```

The application does not import `felrax-core`, `felrax-egui`, Galileo, the SDK Rust crate, or the
generic egui renderer. `felrax-tauri-plugin` configures the runtime, links the packaged SDK,
creates the native surface and attaches either REST or a host-provided transport.

The existing `desktop/tauri-app` remains the separate WebView demo. Its WebView owns the HTML
navigation and the native host owns the runtime. These are intentionally two independent Tauri
projects, not two UI modes inside one runtime.

Start the demo with:

```shell
felrax start --native-webview
```

The equivalent direct development command is:

```shell
cd desktop/tauri-native-app
yarn install
yarn tauri dev
```

Set `FELRAX_SERVER_URL`, `FELRAX_DATA_DIR`, and `FELRAX_IPC_NAMESPACE` to override plugin
configuration. Consumers do not manually locate or load a DLL/SO.
