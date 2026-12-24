# Message delivery, retained state and reconnect

A successful local enqueue, server acknowledgement and remote application are
separate milestones. Transport acknowledgements and publication status do not
prove that every group member decrypted or applied the command.

![Queued is not delivered](diagrams/message-delivery-01.svg)

Dispatched means a local transport queue accepted the bytes. Server acceptance and remote application happen later; none proves every peer received the message.

## Coalescing and retention

Publication policy distinguishes replaceable updates from commands that must remain
separate. `coalesce_outbound` replaces entries only when they have a coalesce key;
that key includes the group and application slot. It caps replaceable pending work
per group. Do not give an event such as a chat message the same replacement policy
as a periodically refreshed location.

`state_key`, `expires_at`, `state_tombstone`, and `retain_state_history` are visible
outer metadata. A state slot is keyed by group ID and state key; sequence numbers
provide its version. A tombstone records deletion so an older retained value does
not become the apparent current value. Retained history and current-state snapshots
serve different queries. The server validates metadata and applies its trust rules;
a client-provided signature flag alone is not proof to a server that lacks the
verification context. In the current production relay, network ingress passes
`state_metadata_trusted = false`, so the trusted state-slot path is not enabled
merely by receiving these fields. See [server routing and trust](server-relay.md).

The server stores envelopes in SQLite, assigns cursors, deduplicates transport UIDs
and fans out accepted messages to subscribers. Queue byte budgets and rate limits
bound resource use. Slow or over-budget subscribers may be disconnected and must
recover using replay.

## Queue limits and what delivery means

These are current implementation constants, measured in entries rather than bytes:

| Queue/stage | Entry limit |
| --- | --- |
| Core ordinary/control inbound | 4,096 / 512 |
| Each registered core transport queue | 4,096 |
| Shared core outbox | 4,096 |
| Replaceable outbound worker updates per group | 256 |
| Desktop host-managed outbound queue | 1,024 |
| Tauri custom transport pending retry set | 1,024 |

The core attempts active transport queues and considers the publication dispatched
if any accepts it. A full queue on another transport does not receive a separate
retry obligation. The shared outbox is used when none accepts; registration/flush
can drain it into one available transport. This is not a per-peer reliable multicast
ledger. At capacity it can discard the oldest entry, including a distinct event.
The outbox is in-memory; queued status alone does not promise restart durability.

Retry behavior also depends on the host adapter. The desktop SDK binding logs a
failed `DesktopTransport::send`; the Tauri custom binding implements a separate
bounded retry scheduler with backoff and permanent-error classification. Do not
assume every adapter has the Tauri worker's retry behavior. See
[host lifetimes](host-lifecycle.md) for its shutdown and ordering contracts.

## History synchronization

![Reconnect and catch up](diagrams/message-delivery-02.svg)

Live arrivals are buffered during catch-up. Save replay progress only when the active host accepted synchronization; a stale generation, rejection, or overflow requires recovery.

Store identity and cursors belong together. A cursor from a replaced server store
must not be treated as a checkpoint into a different store. Fetch responses also
carry a high watermark and paging information so clients can bound a replay pass.
When an existing server database opens without the current `history_cursor_epoch`,
the server rotates its store identity once and keeps every stored envelope. Clients
see the identity change and replay their authorized history from cursor zero; the
identity stays stable on later server restarts. Each page is checked against that
identity and the initial high watermark before its cursor can be checkpointed.

If the host rejects a live envelope, the network runtime keeps it queued and starts
history catch-up. This recovers a stream event that was persisted by the server but
could not enter the local inbound queue. Normal reconnects still start from the saved
cursor. Bloom filters are not used as a correctness boundary: a false positive can
hide an envelope, and the relay cannot inspect encrypted application state to
confirm that the corresponding marker or object was applied.

`DeliverySource` distinguishes live stream, history, cache, control, route history,
snapshot and archive. The receiver uses the source to handle replay and historical
state correctly. Labelling remote live input as trusted history changes replay
behavior and is not a harmless presentation choice.

Track history is reconstructed from received PLI records. `LocalMapBatch` is a
local persistence format; no application command exists for broadcasting that
batch. Route-history fetches retrieve retained PLI history rather than inventing a
second broadcast of collected tracks.

## Source

- [Publication policy and network bus](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/bus.rs)
- [Outbound coalescing and encoding](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/protocol_worker/outbound.rs)
- [Desktop SDK binding](https://github.com/Somepub/felrax/blob/develop/crates/felrax-desktop-sdk/src/transport.rs)
- [Tauri retry adapter](https://github.com/Somepub/felrax/blob/develop/crates/felrax-tauri-plugin/src/transport.rs)
- [History/live synchronization](https://github.com/Somepub/felrax/blob/develop/crates/felrax-network-plugin/src/lib.rs)
- [Native transport history fetch](https://github.com/Somepub/felrax/blob/develop/crates/felrax-network-engine/src/transport/native.rs)
- [Server validation and fanout](https://github.com/Somepub/felrax/blob/develop/server/src/relay.rs)
- [Persistent envelopes and state slots](https://github.com/Somepub/felrax/blob/develop/server/src/store.rs)
- [Local map persistence](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/persistence.rs)
