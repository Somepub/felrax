# Felrax Desktop SDK

This crate produces the full native SDK used by desktop hosts:

```text
cargo build --release -p felrax-desktop-sdk
```

Artifacts are `felrax_desktop_sdk.dll` on Windows, `libfelrax_desktop_sdk.so` on Linux and
`libfelrax_desktop_sdk.dylib` on macOS. The complete C ABI is in `include/felrax_sdk.h`.

The full library supports both integration directions:

- `felrax_runtime_*` embeds and owns a Felrax runtime inside a third-party desktop application.
- `felrax_client_*` and `felrax_plugin_*` connect an external native plugin to a running Felrax host.

Plugins that do not embed the runtime should use the plugin-only product:

```text
felrax build desktop --release --plugin
```

It produces `felrax_plugin_sdk.dll`, `libfelrax_plugin_sdk.so`, or
`libfelrax_plugin_sdk.dylib` with `felrax_plugin_sdk.h`. The default full SDK build does not build
the WebView canvas; request it explicitly with `--webview`.

The Tauri WebView example links this library through the C ABI at build time. Its `build.rs`
stages the platform library and import library, while `felrax start --webview` builds the SDK
before starting Tauri. A host that already manages native libraries can link the same artifacts
directly instead.

`felrax-tauri-plugin` is the public Tauri adapter over this SDK and does not create a second
runtime. Its default feature links this crate privately into the final Tauri application. An
optional system-SDK mode retains the shared-library ABI for prebuilt distributions.

Rust hosts can supply a `DesktopTransport` through `DesktopRuntimeConfig::transport`. The native
Felrax desktop app keeps its external gRPC plugin. The shared-library ABI is host-driven: the host
selects REST, WebSocket, radio, ICP, or another transport without the SDK knowing that protocol.

Non-Rust hosts use the same boundary from the shared library:

- `felrax_runtime_attach_host_transport` creates a bounded outbound queue owned by the host.
- `felrax_runtime_wait_outbound` waits for the next serialized protobuf envelope.
- `felrax_runtime_deliver_inbound` submits an inbound protobuf envelope with stream, history,
  cache or control provenance.
- `felrax_runtime_set_transport_connected` reports host transport state to Felrax.
- `felrax_runtime_detach_host_transport` stops the attachment.

`felrax_runtime_wait_outbound` returns `FELRAX_NO_MSG` on timeout. On `FELRAX_OK`, the host owns
the returned buffer until it calls `felrax_free`. This keeps Python, Node, .NET, and other hosts in
control of their own event loops rather than receiving callbacks from an SDK worker thread.
