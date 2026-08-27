# Felrax Desktop SDK

This crate produces the single native SDK used by desktop hosts and external plugins:

```text
cargo build --release -p felrax-desktop-sdk
```

Artifacts are `felrax_desktop_sdk.dll` on Windows, `libfelrax_desktop_sdk.so` on Linux and
`libfelrax_desktop_sdk.dylib` on macOS. The complete C ABI is in `include/felrax_sdk.h`.

The same library supports both integration directions:

- `felrax_runtime_*` embeds and owns a Felrax runtime inside a third-party desktop application.
- `felrax_client_*` and `felrax_plugin_*` connect an external native plugin to a running Felrax host.

Tauri is an adapter over this SDK and does not contain a separate Felrax runtime.

Network transport is supplied by the host through `DesktopRuntimeConfig::transport`. The bundled
Felrax Tauri WebView uses `RestTransport`; the native Felrax desktop app keeps its external gRPC
plugin. An ICP Tauri host implements `DesktopTransport` and passes it into
`FelraxTauriConfig::transport`, so Felrax remains unaware of ICP REST/WebSocket details.

Non-Rust hosts use the same boundary from the shared library:

- `felrax_runtime_attach_transport` registers the host's outbound callback.
- `felrax_runtime_transport_receive` submits an inbound protobuf envelope with stream, history,
  cache or control provenance.
- `felrax_runtime_detach_transport` stops the attachment.

The callback must hand off or copy the byte slice before returning. The SDK owns the slice only for
the duration of the callback.
