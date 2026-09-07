# Felrax Tauri plugin

`felrax-tauri-plugin` is the complete desktop-native Felrax integration boundary for Tauri. It
owns the SDK, runtime lifetime, native egui/Galileo surface and transport attachment. The default
`bundled-sdk` feature links the SDK into the application, so the application developer does not
load, copy or configure a DLL/SO.

```toml
[dependencies]
felrax-tauri-plugin = "0.1"
tauri = "2"
```

```rust
use felrax_tauri_plugin::{Builder as FelraxPlugin, FelraxAppExt};

tauri::Builder::default()
    .setup(|app| {
        FelraxPlugin::new()
            .window("main")
            .top_inset(64.0)
            .rest_transport("https://example.test")
            .install(app)?;
        Ok(())
    });
```

WebView navigation can show or hide the native surface through an application command:

```rust
#[tauri::command]
fn show_felrax(app: tauri::AppHandle, visible: bool) -> Result<(), String> {
    app.felrax()
        .map_err(|error| error.to_string())?
        .set_visible(visible);
    Ok(())
}
```

`.rest_transport(...)` is for the Felrax REST protocol (`/v1/envelopes` and `/v1/live`). It is
not the ICP companion protocol. ICP hosts should adapt their existing ICP transport to
`Transport` and install it with `.custom_transport(...)`; the plugin still owns the native map,
runtime and MLS processing.

A host-owned transport implements `Transport`. Incoming envelopes are delivered through the
provided `TransportContext`; outbound envelopes arrive through `send`.

```rust
use felrax_tauri_plugin::{IngressSource, Transport, TransportContext, TransportResult};
use std::sync::Mutex;

struct BackendTransport {
    context: Mutex<Option<TransportContext>>,
}

impl Transport for BackendTransport {
    fn id(&self) -> &str {
        "third-party-backend"
    }

    fn start(&self, context: TransportContext) -> TransportResult {
        let mut slot = self.context.lock().map_err(|_| {
            std::io::Error::other("transport lock poisoned")
        })?;
        *slot = Some(context);
        Ok(())
    }

    fn send(&self, envelope: &[u8]) -> TransportResult {
        send_to_backend(envelope)
    }

    fn stop(&self) {}
}
```

When the backend receives data, it calls `context.receive(bytes, IngressSource::Stream)`. History
replay uses `IngressSource::History` and reports progress with `context.report_replay(...)`.

Distributors that specifically need a prebuilt shared SDK can disable default features and enable
`system-sdk` plus `rest-transport`. That mode finds target-specific artifacts under
`native/<target>/` or `FELRAX_DESKTOP_SDK_DIR`; it is not the normal third-party setup.
