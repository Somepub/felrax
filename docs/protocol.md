# Wire protocol and application commands

The network format is Protocol Buffers. `Envelope` is the outer routing container;
`ApplicationContent` holds an application timestamp and one `Command`. Encryption
changes the body representation, not the command schema.

![What goes over the network](diagrams/protocol-01.svg)

Application commands are encoded into a group payload, then wrapped in an Envelope. Discovery packets use a separate body; LocalMapBatch stays on disk.

## Outer envelope

`version` identifies the envelope protocol. `transport_uid` supports message
identity and transport deduplication. `group_id` routes group application traffic.
The `body` oneof carries an acknowledgement, replay progress, discovery packet,
static-key application payload, or transport-only application payload.

Discovery has its own signed packet types. It carries announcements, presence,
invites, invite decisions and group lifecycle events; it is not an application
`Command` encrypted inside a static group payload.

| Identifier | Current representation | Meaning |
| --- | --- | --- |
| Group ID | 16 bytes, big-endian `u128` | Stable group identity |
| Local device ID | Hex encoding of the full 32-byte Ed25519 public key | Profile/roster identity |
| Application sender ID | First 16 bytes of that public key | Compact roster lookup; receiver requires exactly one match |
| Transport message ID | 8 random bytes from the envelope builder | Deduplication identity |
| Shared key ID | First 8 bytes of SHA-256 of the group key | Selects/checks the group key |
| State key | 16 bytes | Identifies a retained state slot within a group |

These identifiers are different namespaces. A compact sender ID is not enough to
verify a signature: the receiver resolves the full public key from its group roster.

## Application commands

`Command.cmd` selects feature add/update/remove/move, PLI updates, chat, pictures,
stream announcements, camera signaling, or group member role changes.
`ApplicationContent.sent_at` belongs to the application payload. Sender sequence
numbers live in the outer static/transport payload and are not duplicated inside
`ApplicationContent`.

Wire geometry uses `CompactPoint` signed integer latitude/longitude in degrees
multiplied by 10,000,000. Protobuf `sint32` uses ZigZag encoding. `PliUpdate` carries
callsign and location metadata; identity is derived from the authenticated/resolved
sender rather than an extra long sender string inside the update.

`Feature`/`Pli` also appear in local map records. `LocalMapObject` and `LocalMapBatch`
are local persistence records, not extra network commands. A local persistence
batch must not be treated as a track-history packet to broadcast over a radio link.

Optional scalar fields, such as PLI accuracy or speed, preserve the distinction
between an absent measurement and a measured zero. Ordinary proto3 scalar fields
have a default value and do not by themselves preserve that distinction.

## Protocol values and API codes

The current boundaries do not all use the same numeric values:

| Boundary | Static key | Transport-only |
| --- | --- | --- |
| Protobuf `felrax_message.GroupProtocol` | 1 | 2 |
| Core `GroupProtocol::code` / `GroupProtocol::from_code` | 1 | 2 |
| Desktop SDK `protocol_from_code` / Tauri `GroupProtocol::code` | 2 | 3 |

This is an existing integration inconsistency. Use the mapping for the called
API; do not pass a core/protobuf enum number directly into the desktop SDK's C
configuration function. The matching implementations are in
[core protocol](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/protocol/mod.rs),
[desktop runtime](https://github.com/Somepub/felrax/blob/develop/crates/felrax-desktop-sdk/src/runtime.rs), and
[Tauri setup](https://github.com/Somepub/felrax/blob/develop/crates/felrax-tauri-plugin/src/lib.rs).

## Schema and codecs

- [Envelope, transport and local storage schema](https://github.com/Somepub/felrax/blob/develop/proto/felrax_message.proto)
- [Application command schema](https://github.com/Somepub/felrax/blob/develop/proto/felrax_command.proto)
- [Discovery schema](https://github.com/Somepub/felrax/blob/develop/proto/felrax_discovery.proto)
- [Group enums](https://github.com/Somepub/felrax/blob/develop/proto/felrax_group.proto)
- [Envelope construction](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/envelope/builder.rs)
- [Group encode/decode implementations](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/protocol_worker/group_payload_codec.rs)
