# Felrax cryptography and transport ownership

Felrax core owns all semantic publication, signing, encryption, decryption, replay
protection, and Group secrets. A transport plugin only moves opaque encoded
envelopes between Felrax and a network.

## MLS Groups

Felrax Groups use Messaging Layer Security (RFC 9420) through `mls-rs`. Core
persists the MLS ratchet tree, current state, up to 32 prior epochs for delayed
ordered delivery and one-time KeyPackage private data in protected profile storage.
The app Ed25519 identity key is also the MLS signing key, and the raw 32-byte public
key is the MLS BasicCredential identifier. Users do not create Group passwords.

Signed nearby discovery announcements carry a cached one-time MLS KeyPackage.
Adding a device creates an MLS Add commit and Welcome. Removing a device creates
an MLS Remove commit; the removed device cannot derive keys for later epochs.
Ordinary map, chat, location, and camera commands are MLS application messages.
MLS authenticates the sender and binds it directly to the Felrax device identity.
Application messages therefore do not carry a second public key or signature. The
application replay sequence remains as an additional replay/order guard.

The server stores opaque protobuf envelopes. It serializes MLS commits per Group
epoch and echoes an accepted commit to its sender so the sender can merge its
pending commit. Offline clients replay stored commits in cursor order before later
application messages. A conflicting commit for the same or an unexpected epoch is
rejected. Rejected-commit acknowledgements clear rejected local pending commits;
accepted commits are confirmed by their serialized echo. Ordinary application
messages do not generate transport acknowledgements. Welcomes
are released to discovery only after the corresponding Add commit is accepted.
Nearby invite metadata is signed by the active Owner/Admin that authored it.

Membership-changing MLS commits are accepted only from a Felrax member whose
current role is Owner or Admin. Role updates are signed MLS application commands,
validated against the current Owner, and replayed to every client in order.

## Publish flow

1. UI or plugin requests a semantic operation.
2. Core validates ownership and publish capabilities.
3. Core creates a compact command for every selected Group.
4. Core encrypts it as an MLS application message and publishes the opaque envelope to `NetworkBus`.
5. With active transports, the envelope is fanned out immediately.
6. Without transports, the bounded core outbox retains it.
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
- `groups.credentials.write` permits requesting a fresh MLS epoch; it never
  returns MLS state or an exported secret.
- `groups.members.read` and `groups.members.manage` expose roster operations.
- `groups.presence` transports short-lived active-member heartbeats.
- `discovery.nearby` transports rotating signed announcements, MLS KeyPackages,
  commits, and Welcomes.
- `network.transport` exposes opaque MLS envelope bytes, not plaintext or keys.
- Map listeners receive decrypted domain objects only when `map.objects.read` is
  granted.

Native profiles use platform protected storage. The browser build still has a
weaker threat model because browser storage and same-origin scripts can access the
running application context; it must not be treated as equivalent to a hardware-
backed native keystore.
