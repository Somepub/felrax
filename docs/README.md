# Felrax implementation guide

This is an [mdBook](book.toml) project. It builds a static, searchable HTML book
that can be copied to `felrax.app/public/docs` when the site is ready to host it.

These pages describe the implementation in this repository. They explain the
boundaries between local state, wire messages, platform services, and host apps.
Read the source links alongside each flow when changing it.

| Topic | Read when changing |
| --- | --- |
| [Architecture](architecture.md) | Runtime ownership, workers, UI integration, plugins |
| [Wire protocol](protocol.md) | Protobuf messages, identifiers, commands, encoding |
| [Groups](groups.md) | Invites, roles, rosters, presence, removal and deletion |
| [Encryption and trust](security.md) | Encryption, signatures, key distribution, replay checks |
| [Message delivery](message-delivery.md) | Queues, retained state, reconnect and history replay |
| [Platforms and profiles](platform-profile.md) | Android/desktop/browser integration, storage, identity |
| [Server routing and trust](server-relay.md) | WebSocket/gRPC, subscription claims, limits and production retention |
| [Browser support](browser.md) | Browser storage, file imports, local maps, location and CORS |
| [Build a plugin](plugins.md) | Connect to an existing host, request capabilities and handle events |
| [Embed Felrax](embed.md) | Start a runtime or add a map to your own application |
| [Persistence and recovery](persistence.md) | Journal loading, compaction and replay checkpoint barriers |
| [Location and presence](location-presence.md) | Provider switching, per-group PLI, activity and track timestamps |
| [Host lifetimes](host-lifecycle.md) | Runtime stop, surface recreation, FFI and custom transport shutdown |
| [TAK interoperability](tak.md) | CoT mapping, TAK server connections, and Marti APIs |
| [Camera media](camera.md) | Camera signaling, Iroh, and SRTP-protected RTP LAN streaming |
| [Privacy policy](privacy-policy.md) | User-facing data and privacy notice |
| [Identifiers and clocks](identifiers-time.md) | Sequence/revision/cursor scopes and event versus receive time |
| [Debugging](debugging.md) | Capture evidence at the failing stage of a delivery or rendering flow |
| [Documentation workflow](documentation.md) | Comment conventions, link checks and diagram regeneration |
| [Vehicle models](vehicle-models.md) | Browse the vehicle artwork used by map markers and PLI |

The SVG diagrams render in GitHub and in the book. Browse the [diagram gallery](diagrams/README.md).
Arrows show data flow; sequence diagrams show processing order. These describe
the implementation, not a guarantee that every delivery or write succeeds.

## Build the book

Install mdBook and Python 3, then from the repository root preview the guide:

```sh
cargo install mdbook --locked
mdbook serve docs --open
```

Build the static files into `target/felrax-docs`:

```sh
mdbook build docs
```

When felrax.app is ready to serve the guide, build directly into its public docs
directory:

```sh
mdbook build docs --dest-dir ../felrax.app/public/docs
```

The book configuration, navigation, theme and Markdown sources are all under
`docs/`. Diagrams are authored in `scripts/docs/draw_diagrams.py` and exported as
SVG before building. The vehicle artwork catalog is generated into
`docs/vehicle-models/catalog.html` with `node scripts/docs/build-vehicle-models.mjs`.

Protocol definitions live in [`proto/`](https://github.com/Somepub/felrax/tree/develop/proto/).
Native application and SDK entry points share
[`felrax-core`](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/lib.rs).
Host-specific wrappers route commands through that runtime rather than keeping
independent group or map state.
