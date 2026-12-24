# Platform services, profiles and identity

The same domain runtime runs behind platform-specific adapters. Standard app startup
uses the static group-key protocol, applies saved location settings, starts the GPS
manager, and enables host IPC and local discovery. Hosted browser startup uses an
in-memory profile and disables local discovery. Desktop SDK integrations can select
the transport-only protocol explicitly. Host IPC uses the fixed `default` namespace.
`PlatformContext` exposes shared services to runtime workers, plugins and the UI.

![Start with the local profile](diagrams/platform-profile-01.svg)

The platform selects the storage backend. ProfileStore restores identity, groups, and settings before services use them. An unreadable profile is not silently replaced by a new identity.

## Identity and sequence state

The profile's device UID is the full signing public key encoded as hex. Callsign
changes do not create a new identity. `edit_without_save` updates the local member's
display name across profile groups when it observes a callsign change. Remote names
still need discovery/presence or application traffic to synchronize.

The profile owns a monotonically allocated sender sequence reservation. The store
reserves blocks of 1,024 and saves the new upper bound before handing out a new
block. Restart skips the previously reserved range. This avoids deliberately
reusing recent sequence values on a normal successful save/restart path. `save()`
logs persistence failures and returns no error to `next_sequence`, so it must not
be described as an unconditional durability guarantee when storage fails.

## Native profile persistence

`ProfileStore` loads `profile.enc`, validates it, and tries `profile.enc.bak` if the
primary copy cannot be loaded. If existing copies cannot be recovered, it preserves
them and disables persistence for the temporary default profile. This prevents
silently replacing an unreadable identity with a new one on disk.

The profile is serialized and protected before native persistence. Plaintext
profile persistence is disabled when protection fails. Saved profile contents
include identity secrets and group keys; this is distinct from encrypted network
payloads and from local map-record persistence.

| Platform | Profile protection/integration |
| --- | --- |
| Linux (default) | AES-256-GCM with a keyring key or a restricted local key file |
| Flathub | AES-256-GCM with a key derived from the app-specific Secret portal secret using HKDF-SHA-256 |
| Windows | User-context Windows DPAPI via `CryptProtectData` / `CryptUnprotectData` |
| Android | JNI protection backend calling Android AES-GCM/Keystore code |
| Browser | Selected memory/local/session storage through web adapters; does not inherit native OS profile protection |
| Other native targets | Explicit unsupported secure-storage backend |

The desktop Cargo feature `flathub` enables the Secret portal inside Flatpak.
Startup stops if the portal is unavailable or the existing profile cannot be unlocked.
The Flathub build cannot open profiles encrypted with a native keyring or local
key file. It leaves them in place and does not migrate them.

Copying only an encrypted native profile may be insufficient to restore it on a
new machine or account because its protection key is platform-managed or stored
separately.

## Runtime and renderer lifetime

Android runtime state and its map surface have separate lifetimes. A surface can
be destroyed and recreated while the host keeps the runtime alive. JNI lifecycle
callbacks send commands to the native map render thread. That thread owns the wgpu
surface and retains an acquired `ANativeWindow` reference until the surface is
released. Surface recreation must not reuse GPU resources from a different device
as if they belonged to the new renderer.

Desktop SDK users start the runtime, create the native UI against the host's
matching egui/wgpu render state, render frames, destroy the UI, then release the
runtime when its users have stopped. C ABI response buffers must be released by
SDK free functions; the host allocator must not free SDK allocations.

Browser entry points have their own runtime/storage integration. A hosted browser
view can forward commands to its owning host; it should not accidentally create a
second independently persisted identity for the same UI session.

## Source

- [Platform context and initialization](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/platform/runtime.rs)
- [Identity generation and UID mapping](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile/identity.rs)
- [Profile model](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile.rs)
- [Profile store, sequence reservations and recovery](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile/storage.rs)
- [Native profile protection](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/platform/secure_storage.rs)
- [Android Keystore protection](https://github.com/Somepub/felrax/blob/develop/android/runtime/src/main/java/ee/felrax/runtime/ProfileProtection.kt)
- [Android embedded surface lifecycle](https://github.com/Somepub/felrax/blob/develop/android/rust/src/embedded_view.rs)
- [Desktop SDK runtime and buffers](https://github.com/Somepub/felrax/blob/develop/crates/felrax-desktop-sdk/src/runtime.rs)
