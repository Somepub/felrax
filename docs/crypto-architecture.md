# Felrax cryptography and transport ownership

Felrax core owns all semantic publication, signing, encryption, decryption, replay
protection, and Group secrets. A transport plugin only moves opaque encoded
envelopes between Felrax and a network.

## Group secrets

New Groups contain a random traffic secret. The traffic secret encrypts messages
and is included only inside protected profile storage and encrypted Group
invitations. Users do not create or manage a Group passphrase. Existing profiles
retain their effective encryption secret while obsolete passphrase and permanent
PIN fields are removed when the profile is saved.

Removing a member advances the Group epoch and replaces the traffic secret. Core
creates an X25519/XChaCha20-Poly1305 key package for every retained device, so a
revoked device cannot decrypt the replacement secret. Core retains the latest
packages and transport plugins retry delivery; a package is never removed merely
because one unreliable transport send was attempted.

Each command is signed by the device Ed25519 identity, then encrypted with
XChaCha20-Poly1305. Argon2id derives the working encryption key from the Group
traffic secret and Group ID. Receivers decrypt, verify the signature, and enforce a
per-Group/per-sender replay sequence before applying the command.

## Publish flow

1. UI or plugin requests a semantic operation.
2. Core validates ownership and publish capabilities.
3. Core creates and signs a command for every selected Group.
4. Core encrypts the command and publishes the opaque envelope to `NetworkBus`.
5. With active transports, the envelope is fanned out immediately.
6. Without transports, the bounded core outbox retains it. Newer map snapshots
   replace older snapshots for the same Group/object key.
7. A plugin with `network.transport` subscribes and becomes an active transport.
8. The outbox drains to it, followed by live envelopes.
9. Inbound opaque envelopes return through `sendNetworkEnvelope`; core alone
   decrypts and validates them.

Plugin publication returns an operation ID. Per-Group lifecycle events distinguish
core outbox queuing from dispatch into a transport plugin. Dispatch is deliberately
not described as remote delivery: end-to-end delivery receipts require a transport
protocol acknowledgement from the server or peer.

Plugin-created map objects are local by default. `map.objects.publish` and an
explicit `publishMapObject` request are required for their first transmission.
Later updates or removal of a shared object require the same capability.

## Secret boundaries

- `groups.read` exposes metadata only.
- `groups.settings.write` changes non-secret behavior.
- `groups.credentials.write` permits rotating the traffic key; it never returns a
  stored traffic secret.
- `groups.members.read` and `groups.members.manage` expose roster operations.
- `groups.presence` transports short-lived active-member heartbeats.
- `discovery.nearby` transports rotating nearby announcements and end-to-end
  encrypted invitations.
- `network.transport` exposes encrypted envelope bytes, not plaintext or keys.
- Map listeners receive decrypted domain objects only when `map.objects.read` is
  granted.

Native profiles use platform protected storage. The browser build still has a
weaker threat model because browser storage and same-origin scripts can access the
running application context; it must not be treated as equivalent to a hardware-
backed native keystore.
