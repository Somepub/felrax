# Encryption, signatures and trust

Felrax has two application group protocols. Transport-only is a distinct trust
model: the current encoder sends the protobuf content in plaintext and leaves
`TransportPayload.signature` empty. Its decoder checks the configured group mode
and roster sender mapping, but performs no application signature verification.
Confidentiality and sender trust therefore depend on the selected transport and
its host/server access controls.

| Property | Static group key | Transport-only |
| --- | --- | --- |
| Application confidentiality | AES-128-GCM | Supplied by transport, if configured |
| Application sender signature | Ed25519 | Not produced or checked by current codec |
| Group key required | Yes, 16 bytes | No |
| Sender lookup | Compact ID resolved against roster | Same lookup; not cryptographic proof by itself |
| Build availability | Static-key implementation | Requires `transport-only` feature |

## Static-key message path

![A static-key message](diagrams/security-01.svg)

The relay carries ciphertext. The receiver resolves the sender, verifies the signature, decrypts, and checks replay before applying the command. Any failed check stops processing.

GCM additional authenticated data is the concatenation of the 16-byte group ID,
big-endian sequence, compact sender ID, and key ID. This binds ciphertext to that
sender, sequence and group. The signed bytes prepend the group ID to the encoded
payload with its signature field cleared. The current encoder sets
`state_metadata_signed = true`, so retention metadata is included in that signature.
Do not move a metadata assignment after signing without updating the signed bytes.

A retained state key is the first 16 bytes of HMAC-SHA256 using the shared group
key over the domain label `felrax-state-key-v1`, group ID, and application slot
label. It lets the server match updates without receiving the plaintext slot label.
It is neither an encryption key nor a sender identity.

## Distributing a group key

Each static-key recipient gets a `StaticGroupKeyPackage`. The sender creates an
ephemeral X25519 key, derives a shared secret with the recipient's encryption
public key, then hashes a domain label, shared secret, group ID and key ID with
SHA-256 and takes 16 bytes as the wrapping key. This is the implementation's
specific derivation; it is not an HKDF call.

The group key is wrapped with AES-128-GCM. The recipient device ID is GCM AAD.
An Ed25519 signature binds the package to the group and sender. Unwrapping and
signature checking do not replace invite authorization against the local roster.
The identity's Ed25519 signing and X25519 encryption secrets serve different roles.

## Authorization, replay and removal

Discovery packets have signatures and expiration checks appropriate to each packet.
A valid signature identifies its signer; the group controller still checks whether
that signer may perform the requested membership operation.

The live application replay guard tracks `(group ID, full sender public key)` with
a 128-sequence bitmap. Sequence zero, duplicates and entries older than the window
are rejected. History delivery deliberately permits repeated sequences for replay
and route reconstruction; this exception is source-dependent, not a reason to skip
signature or decryption checks.

Removing a member marks it revoked and distributes lifecycle/roster changes. It
does not rotate the shared key in the current removal method. A removed member
that retained the key can still decrypt ciphertext it obtains using that key.
Roster enforcement prevents compliant clients from accepting its application
messages, but does not cryptographically revoke possession of an old shared key.
Key IDs and key packages are useful building blocks for a future rotation workflow;
they do not establish that such a workflow already runs on removal.

## Source

- [Encryption, signatures, wrapping and state keys](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/protocol/shared_key.rs)
- [Identity and compact sender ID](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile/identity.rs)
- [Protocol codecs](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/protocol_worker/independent.rs)
- [Inbound verification and history exception](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/protocol_worker/inbound_independent.rs)
- [Replay window](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/envelope/replay.rs)
