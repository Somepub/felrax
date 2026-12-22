# Encryption, signatures and trust

By default, Felrax groups encrypt application messages with AES-256-GCM using
a shared 32-byte group key. Each sender signs its messages with its own Ed25519
key.

Existing AES-128 groups are incompatible. Upgrade all members, recreate the
group, and send new invitations. New keys cannot decrypt old messages.

## Static-key message path

![A static-key message](/docs/diagrams/security-01.svg)

The relay carries ciphertext. The receiver uses the compact sender ID to find
a unique roster entry, verifies the signature with that member's full signing
public key, and decrypts the message. Live delivery also checks the sequence
for replay before applying the command.

GCM additional authenticated data concatenates the 16-byte big-endian group ID,
8-byte big-endian sequence, compact sender ID, and key ID. The Ed25519 signature
covers the same group ID followed by the protobuf-encoded payload with its
signature field cleared. The encoder sets the retention metadata and
`state_metadata_signed = true` before signing. During verification, payloads with
that flag unset have their retention fields cleared when reconstructing the
signed bytes.

A retained state key is the first 16 bytes of HMAC-SHA256 using the shared group
key over the domain label `felrax-state-key-v1`, group ID, and application slot
label. It lets the server match updates without receiving the plaintext slot label.

## Distributing a group key

Each static-key recipient gets a `StaticGroupKeyPackage`. The sender creates an
ephemeral X25519 key, derives a shared secret with the recipient's encryption
public key, then hashes `felrax-static-group-key-v2`, the shared secret, the
big-endian group ID, and the key ID with SHA-256. The full 32-byte
digest forms the wrapping key.

The group key is wrapped with AES-256-GCM. The recipient device ID is GCM AAD.
An Ed25519 signature binds the package to the group and sender. The recipient
verifies the package signature against the invite sender's signing key before
unwrapping it.

## Authorization, replay and removal

Discovery packets have signatures and expiration checks appropriate to each packet.
A valid signature identifies its signer. The group controller separately checks
whether that signer may perform the requested membership operation.

The live application replay guard tracks `(group ID, full sender public key)` with
a 128-sequence bitmap. Sequence zero, duplicates and entries older than the window
are rejected on live delivery. History, route history, snapshots, and archives can
pass even when the replay guard rejects the sequence. These sources still require
signature verification and successful decryption.

Removing a member marks it revoked and triggers a roster update and removal
notification. Clients with the updated roster reject that member's application
messages. The group continues using the same shared key, so a removed member
that kept a copy can still decrypt any ciphertext it obtains under that key.

The optional `transport-only` Cargo feature is off by default. In that mode,
confidentiality and sender authentication depend on the transport and its access
controls.

## Android local data

The Android runtime protects the local profile with a non-exportable Android
Keystore key. Felrax excludes app-private data from cloud backup and device
transfer because restored ciphertext cannot be decrypted with another device's
key. Move profiles with an explicit export/import flow when one is available.

Android's native manifests leave platform-managed cleartext networking disabled.
Rust networking still permits user-configured HTTP sources. The WebView app also
allows HTTP for LAN map sources. HTTP requests can expose source URLs and query
credentials on the network, so use HTTPS when the source supports it.

## Source

- [Encryption, signatures, wrapping and state keys](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/protocol/shared_key.rs)
- [Identity and compact sender ID](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile/identity.rs)
- [Protocol codecs](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/protocol_worker/group_payload_codec.rs)
- [Inbound verification and history exception](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/protocol_worker/inbound.rs)
- [Replay window](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/envelope/replay.rs)
