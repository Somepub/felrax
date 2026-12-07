# Server routing, storage, and trust boundaries

The Felrax server relays encoded envelopes. It does not run a client's
`MapController`, decrypt static group commands, or own an authoritative group
membership database. WebSocket and gRPC share the same `Relay` and SQLite `Store`.

![Store first, then forward](diagrams/server-relay-01.svg)

Client claims select routing subscriptions; they do not prove group membership.
Static payload signatures are checked; transport-only depends on deployment trust.
Live delivery failure can still leave stored history.

## API representations

| API | Request or response representation |
| --- | --- |
| gRPC `Stream` | Bidirectional `Envelope` stream |
| gRPC `Send` | One protobuf envelope, protobuf `Ack` response |
| gRPC `Fetch` | Protobuf `FetchRequest` and `FetchPage` |
| WebSocket `/v1/ws` | Binary protobuf publishing, subscriptions and paged history on one connection |
| HTTP `GET /health` | Literal `ok` response |

A gRPC sender's `Ack.ok` and a WebSocket sender's `Ack.ok` describe server acceptance.
A duplicate UID can yield successful acceptance without inserting another record.
Neither response confirms remote application of the command.

The browser negotiates `felrax.protobuf.v1`, which supports live group-filter
updates. The first text message carries the same group
claims and signed device proof as the native client, as `groups`, `deviceKey`
and `deviceAuth`. The relay subscribes the client before sending the `ready`
text response. Each subsequent binary message is a protobuf `RelayFrame`. The
`body` field identifies the operation. A live subscription can be changed with
`UpdateSubscription`; the server acknowledges it on the same connection, so
group creation does not require reconnecting:

| Body | Direction | Payload |
| --- | --- | --- |
| `publish` | Client → relay | `Envelope` to publish |
| `fetch` | Client → relay | `FetchRequest` |
| `live` | Relay → client | Live `Envelope`, with ID zero |
| `ack` | Relay → client | `Ack`, with the publish request ID |
| `page` | Relay → client | `FetchPage`, with the fetch request ID |
| `error` | Relay → client | Error string, with the fetch request ID |
| `update_subscription` | Client → relay | Replacement group claims |
| `subscription_ack` | Relay → client | Whether the claims were accepted |

Requests use nonzero IDs. A publish that reconnects before receiving its
acknowledgment is retried using the original envelope UID.

## Subscription claims are client declarations

The gRPC client supplies group claims, device key, and device proof as metadata.
The WebSocket client sends the same claims in its initial credentials message.
The server validates their shape and caps the group count at 128. Group IDs and
client-declared claims do not prove that the client belongs to those groups.

Outbound static-key payloads must match the declared device's compact sender ID
and verify against the declared full key. Transport-only payloads only check the
sender-ID match. Neither check establishes group authorization from an independent
server roster. Inbound group traffic is filtered by the declared group list.
Consequently these claims are routing filters, not a group membership ACL.
Knowledge of a group ID and a claimed device key must not be documented as an
access credential. Static group encryption supplies a separate confidentiality
boundary; transport-only mode needs trust from its deployment/host transport.

Discovery routing has additional rules: announcements reach subscribers, presence
matches intersecting groups, targeted invites can reach the target before it has
the group, and targeted lifecycle events route to their named device. This is why
removal notification delivery must not depend only on the recipient's current
group subscription.

## Production retention path

`Store::add_with_state_trust` can maintain state slots, reject older state versions,
and remove superseded records when metadata is trusted. The current production
`Relay::accept` passes `state_metadata_trusted = false`. Therefore ordinary network
ingress is stored without promoting client state metadata into trusted state slots.
The test-only `Store::add` helper passes `true`; its behavior must not be used to
infer the production relay path.

The existence of `state_metadata_signed` on a payload is not sufficient to change
that trust decision. Any future trusted-ingress path must define what verified
context authorizes state-slot mutation and preserve that distinction in storage.

## Resource and failure behavior

Validation checks envelope version, size, body, IDs, discovery packet structure,
and state metadata consistency. gRPC and WebSocket streams have per-connection rate/byte limits;
`Relay` also applies global ingress limits. WebSocket Origin checks control which
browser sites may open a connection; they do not grant group membership.
The server binary defaults `FELRAX_ALLOWED_ORIGINS` to `https://felrax.app`;
set it to an exact comma-separated origin list when hosting another browser app.
The relay checks the browser's WebSocket `Origin` during upgrade. For temporary
local testing, `FELRAX_WS_ENFORCE_ORIGIN=false` disables that WebSocket check;
it defaults to `true`. Keep origin enforcement enabled on public production relays.

Queue entries charge both subscriber and global byte budgets. Removing/delivering
an entry releases those charges through `QueuedEnvelope::drop`. A queue that is
full or over budget loses its subscription, requiring reconnect and history replay.
Persistence happens before fanout, so failed live delivery can still leave a
recoverable server record. Retention policy later removes records according to
age/count/size limits; history is not unlimited.

The listeners in `server/src/lib.rs` are configured directly with bind addresses.
TLS termination or deployment authentication must be traced to deployment/host
configuration rather than inferred from the encrypted group body or filter names.

## Source

- [HTTP and WebSocket routes](https://github.com/Somepub/felrax/blob/develop/server/src/http.rs)
- [gRPC service](https://github.com/Somepub/felrax/blob/develop/server/src/grpc.rs)
- [Subscription filters and static signature check](https://github.com/Somepub/felrax/blob/develop/server/src/subscriptions.rs)
- [Relay acceptance and fanout](https://github.com/Somepub/felrax/blob/develop/server/src/relay.rs)
- [Store transactions and trusted metadata](https://github.com/Somepub/felrax/blob/develop/server/src/store.rs)
- [Limits and defaults](https://github.com/Somepub/felrax/blob/develop/server/src/config.rs)
- [Envelope validation](https://github.com/Somepub/felrax/blob/develop/server/src/validation.rs)
