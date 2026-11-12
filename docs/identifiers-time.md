# Identifier, ordering, and time glossary

Several counters and timestamps occur in the same message path. Their scopes are
different; substituting one for another can create missed events, stale state or
incorrect “active” UI labels.

| Value | Scope and purpose | Must not be used as |
| --- | --- | --- |
| Device UID | Full Ed25519 public key as hex; stable identity | Mutable callsign |
| Application sender ID | First 16 signing-key bytes; resolve unique roster member | Full verification key |
| Presence member fingerprint | First 8 signing-key bytes in wire presence | Application sender ID |
| Group ID | Big-endian 16-byte ID | Display name or access credential |
| Transport UID | Message identity for deduplication | Sender sequence or server cursor |
| Sender sequence | Allocated by profile identity; replay/state ordering input | Consecutive per-group event count |
| Key ID | Truncated hash identifying a shared group key | Secret encryption key |
| State key | Opaque group/slot selector for retention | Device identity or encryption key |
| Server cursor | SQLite envelope position within one `store_id` | Plugin event cursor or wall time |
| Plugin event cursor | Host observation counter | Durable server replay checkpoint |
| Event-signal generation | In-process notification change counter | Wire event identifier |
| Host/stream generation | Connection/sync incarnation | Sender sequence |
| Roster revision and epoch | Per-group/per-sender roster delta baseline | Message sequence or persistent global epoch |
| Object revision | Plugin-host object snapshot revision | Server cursor or expected sender sequence |
| Request ID | Local plugin command/result correlation | Publication operation ID |
| Operation ID | Asynchronous publication progress correlation | Receipt from every remote peer |

Sender sequences are allocated across outbound work for an identity, including
different groups. A gap in a particular group's incoming sequence is therefore
not proof that that group lost a message. The replay bitmap permits gaps and
bounded reordering. Roster deltas have a different contract: their revisions must
follow a known baseline consecutively.

Server cursors can be nonconsecutive in a filtered group view and after retention.
The associated store ID identifies which database history the cursor describes.
A reconnect generation identifies a new connection; it does not reset the profile's
sender identity or replace its sequence allocator.

## Clocks

| Field/domain | Meaning |
| --- | --- |
| `ApplicationContent.sent_at` | Sender application event time |
| `PliUpdate.ts` / route `timestamp` | Position measurement/event time in seconds |
| Local `received_at` | When this runtime observed the data |
| Discovery observed/occurred/expiry times | Signed wall-clock values checked with packet-specific expiry/skew rules |
| `CameraSignal.ts_ms` | Signaling time in milliseconds |
| `Picture.ts` | Protobuf seconds/nanoseconds timestamp |
| `elapsed_realtime_ns` | Device monotonic location timing metadata |
| `Instant` | Local process durations, timeouts and backoff; not comparable across devices |

A fresh receive time does not turn an old measurement into a fresh fix. Likewise,
a recently restored profile/member record is not proof that the remote device is
currently connected. Preserve the event time and delivery source through replay.

## Source

- [Identity encodings](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile/identity.rs)
- [Wire presence fingerprint](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/discovery/presence.rs)
- [Sequence reservation](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile/storage.rs)
- [Replay bitmap](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/envelope/replay.rs)
- [Roster revision checks](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/discovery/service.rs)
- [Application and time fields](https://github.com/Somepub/felrax/blob/develop/proto/felrax_command.proto)
- [Plugin sessions and signals](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/session.rs)
