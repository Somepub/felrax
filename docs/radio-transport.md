# Radio-first transport contract

Felrax core produces opaque protobuf envelopes containing MLS messages. A radio,
mesh, serial, satellite, or server plugin transports those bytes without decrypting
or rewriting them. The same encoded envelope is used on desktop, Android, and the
server path.

## Current hot-path budget

The core regression suite builds real MLS-encrypted messages and enforces a
256-byte envelope ceiling for the common hot path. With a one-member test Group,
the current encoded sizes are:

| Operation | Encoded envelope |
| --- | ---: |
| Remove map object | 194 bytes |
| Move map object | 226 bytes |
| PLI/location update | 226 bytes |
| Add a plain dot | 226 bytes |

MLS size can vary with the Group/tree state. Complex graphics, text, chat, camera
signaling, commits, KeyPackages, Welcomes, and pictures can exceed 256 bytes. A
transport with a smaller MTU must fragment and reassemble the opaque envelope.

## Wire-size decisions

- Transport message IDs are 8 raw random bytes rather than textual UUIDs.
- Newly generated map object IDs use 8 random bytes encoded as 11 URL-safe
  characters for the app model.
- MLS credentials contain the raw app identity public key. Normal commands do not
  repeat a public key or a second Ed25519 signature.
- MLS application envelopes omit the outer Group ID because the MLS private frame
  already contains it. Commits and Welcomes retain the outer ID for serialization
  and routing.
- PLI sends E7 integer coordinates and a timestamp. Callsign/display name comes
  from the authenticated Group roster.
- Network features use E7 integer points. The in-app feature model remains `f64`,
  so quantization is isolated to transport encoding.
- Position-only edits use `MoveFeature` instead of retransmitting the entire
  feature, style, and geometry.
- The stream server sends no ACK for ordinary application messages. A rejected MLS
  commit gets a negative ACK; an accepted commit is confirmed by its echo.
- History requests have both an item limit and `max_bytes`. Desktop and Android
  request 256 KiB pages.
- Presence is advertised every 60 seconds with a 180-second expiry.
- The core outbox coalesces repeated PLI, position, stream, and WebRTC updates and
  rejects expired transient messages before draining after a reconnect.

## Plugin/gateway rules

1. Preserve each envelope byte-for-byte end to end.
2. Fragment below the physical-link MTU and authenticate/check fragments at the
   link layer. Reassemble before calling `sendNetworkEnvelope`.
3. Use the 8-byte `transport_uid` to suppress duplicate complete envelopes. Do not
   treat it as a cryptographic identity.
4. Deliver MLS commits and Welcomes reliably and in order. Application messages
   may use a transport-specific reliability policy, but dropping state updates can
   leave peers stale until a later update.
5. Do not compress MLS ciphertext; encrypted bytes are intentionally
   incompressible. If compression is added later, it belongs inside core before
   MLS encryption and only for payloads above a measured threshold.
6. Enforce bounded queues and expiry at the radio gateway. Pictures and video
   signaling should use an explicitly suitable bearer rather than blocking small
   tactical updates.

The gRPC server is a broadband store-and-forward transport, not a physical radio
framing protocol. A radio plugin can communicate peer-to-peer or through a gateway;
the gateway stores and forwards the same opaque envelopes and applies its own
fragmentation, retry, duty-cycle, and link-ACK policy.
