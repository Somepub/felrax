# Runtime architecture

Felrax separates application state from the UI that displays it. `PlatformContext`
collects shared services. `PlatformRuntime` holds the mutable processing machinery;
`RuntimeHost` starts its native worker and returns a cloneable `RuntimeHandle`.
`FelraxUi` uses that handle through `UiRuntime` and renders the shared Galileo map.

![One device, shared state, and the network](diagrams/architecture-01.svg)

The UI displays shared state. The runtime processes messages; a surface or window is only where that state is drawn.

## Responsibilities

| Component | Owns or coordinates |
| --- | --- |
| `PlatformContext` | Shared handles to profile, network, discovery, plugins, notifications and optional GPS |
| `PlatformRuntime` | Dispatcher, protocol worker and staged inbound/history work |
| `RuntimeHandle` | Access to shared state, wake requests, snapshots and stop requests |
| `GroupMessageWorker` | Group envelope encoding, decoding and replay checks |
| `MapController` | Applying application commands, map state changes and outbound updates |
| `NetworkBus` | Transport registration, envelope routing, publication policy and monitoring |
| `FelraxUi` | Frame-local input, panels, map widgets and presentation state |

A wake request is a notification to inspect pending work. It does not itself carry
an application command. The native runtime also has an idle tick, so correctness
must not depend on one wake per event.

## Hosts and boundaries

The desktop executable initializes the runtime and egui application. Android JNI
connects native state to the Android lifecycle and embedded renderer. The desktop
SDK exposes runtime and native UI functions through a C ABI; the Tauri plugin is
one consumer of that SDK. Browser entry points use the WebAssembly-specific runtime
and platform adapters.

The native UI boundary also passes opaque pointers to Rust egui/wgpu objects.
Those pointers require the host and SDK dependency fingerprints to match. The
integer C ABI version alone does not establish compatibility for these Rust
objects. Create, render and destroy the native UI through the matching SDK calls.

Plugin sessions communicate through capability-checked commands and events.
Local IPC client/host implementations are platform adapters for that interface;
they do not replace the group protocol sent over a server transport.

Standalone browser mode has no registered Felrax plugins. The WASM network
runtime connects its transport queue directly to the platform `NetworkBus`,
while JavaScript fetch calls use the REST API on the configured Felrax server.
The embedded hosted mode is separate: it uses the host's plugin command/event
interface to communicate with the native companion.

The standalone web app defaults to `https://public.felrax.app`. A `serverUrl`
query parameter, `FELRAX_CONFIG.serverUrl`, or the `felrax.serverUrl` local
storage value can select another server. The server must allow the page's exact
origin through CORS for the browser transport to connect.

## Navigation in the source

- [Runtime types and handles](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/mod.rs)
- [Native runtime host](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/host.rs)
- [Runtime work processing](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/common.rs)
- [Platform context and initialization](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/platform/runtime.rs)
- [Map controller](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/controller/mod.rs)
- [Plugin command dispatch and permissions](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/mod.rs)
- [Desktop native UI boundary](https://github.com/Somepub/felrax/blob/develop/crates/felrax-desktop-sdk/src/native_ui.rs)
