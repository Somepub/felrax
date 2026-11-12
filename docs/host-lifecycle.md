# Host, runtime, and renderer lifetimes

A runtime processes application work. A native UI renders shared state through a
host graphics context. An OS surface gives the renderer somewhere to present.
These have related but different lifetimes, especially during Android surface
recreation and desktop window operations.

## Native runtime ownership

`RuntimeHost::start` initializes the dispatcher/map, wires bounded wake channels,
starts server managers, and spawns the runtime worker. `RuntimeHandle` gives other
components shared access and a stop/wake interface. The worker handles a command,
a wake token, or its idle timeout before processing available work.

Wake tokens are coalesced: the channel has capacity one. They mean “check the
queues,” not “exactly one command arrived.” The queues and pending-state flags
remain authoritative. A producer must enqueue state before requesting a wake.

Runtime processing pumps protocol work and restore/results before taking the map
write lock for application/render changes. The UI also uses the shared map. Short
lock scopes matter: blocking network or filesystem operations inside shared map
critical sections can stall frame input as well as runtime work.

`FelraxUi::show_map` uses a best-effort `try_read` for its DPI refresh check after
showing the map widget. That one nonblocking read does not establish that the
entire renderer/UI path can never block. Follow the actual call and lock stack
when diagnosing a freeze.

`RuntimeHandle::stop` stops the server managers and signals the runtime worker.
The returned handle does not expose a join operation for that worker. Treat it as
a stop request and state transition, not a universal synchronous join of every
consumer of shared handles.

## Android surface recreation

![Recreate the surface, keep the runtime](diagrams/host-lifecycle-01.svg)

The render thread owns surface changes. Android waits up to 750 ms for teardown acknowledgement; a timeout is logged and does not prove GPU work completed. The application runtime has its own lifetime.

The acquired window reference outlives raw-handle surface use. `NativeWindow::drop`
releases the reference. The render thread handles lifecycle commands so JNI does
not directly reconfigure the surface concurrently with a frame.

Surface teardown has a 750 ms acknowledgement wait. GPU synchronization also has
a finite wait and logs failure. These bounds prevent interpreting a successful
callback return as an unconditional guarantee that every GPU operation completed.
A later surface creation can reuse the existing renderer/device path; resources
belonging to a destroyed/replaced device must not be reused across a different one.

## Desktop SDK and custom transports

Create the runtime, then the native UI against matching host egui/wgpu objects.
Use the native UI API to render and destroy that UI. Response buffers stay owned
by the SDK until released with its corresponding free function. Passing an opaque
pointer does not remove the Rust object/dependency-layout requirements checked by
the native UI fingerprint.

The Tauri custom transport worker keeps retryable sends in a bounded pending set,
uses backoff, and can proceed with other messages while a failed item waits.
This permits out-of-order sends. A transport requiring strict FIFO must not
silently assume that contract. Permanent failures are logged and dropped.

Stopping a custom binding sets cancellation, calls `Transport::stop`, then joins
its outbound worker. A custom implementation's blocking `send` must therefore be
made interruptible by its stop behavior; the cancellation flag cannot interrupt
arbitrary third-party blocking code by itself.

Transport callbacks hold a runtime pointer read guard around SDK calls; stop takes
a write guard before releasing the pointer and replaces it with null. The raw
pointer accessor is a narrower internal primitive and does not carry a lifetime
guard after return. Keep teardown and callers coordinated rather than treating
all raw pointer uses as automatically protected by `TransportContext`.

## Source

- [Runtime startup and worker loop](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/host.rs)
- [Stop/wake handle](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/mod.rs)
- [Runtime pass and map critical section](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/common.rs)
- [UI frame and DPI check](https://github.com/Somepub/felrax/blob/develop/crates/felrax-egui/src/ui/app.rs)
- [Android surface commands and teardown](https://github.com/Somepub/felrax/blob/develop/android/rust/src/embedded_view.rs)
- [Native UI C boundary](https://github.com/Somepub/felrax/blob/develop/crates/felrax-desktop-sdk/src/native_ui.rs)
- [Tauri pointer and retry worker](https://github.com/Somepub/felrax/blob/develop/crates/felrax-tauri-plugin/src/transport.rs)
