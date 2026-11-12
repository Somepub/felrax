# Diagram exports

Small maps and sequences, with one flow per figure. Teal shows the main path,
amber control or recovery, and purple local state.

Edit `scripts/docs/draw_diagrams.py` and run `python3 scripts/docs/draw_diagrams.py`.

## One device, shared state, and the network

[Guide](../architecture.md) · [SVG](architecture-01.svg)

![One device, shared state, and the network](architecture-01.svg)

The UI displays shared state. The runtime processes messages; a surface or window is only where that state is drawn.

## What goes over the network

[Guide](../protocol.md) · [SVG](protocol-01.svg)

![What goes over the network](protocol-01.svg)

Application commands are encoded into a group payload, then wrapped in an Envelope. Discovery packets use a separate body; LocalMapBatch stays on disk.

## Invite a member

[Guide](../groups.md) · [SVG](groups-01.svg)

![Invite a member](groups-01.svg)

The invitation targets a signing key, never a callsign. The recipient validates the invite before joining; a declined invite does not install a group.

## Leave, remove, or delete

[Guide](../groups.md) · [SVG](groups-02.svg)

![Leave, remove, or delete](groups-02.svg)

Every recipient checks the signer and authority. A removed member or deleted group is removed locally and produces a notification. Other members update their roster.

## A static-key message

[Guide](../security.md) · [SVG](security-01.svg)

![A static-key message](security-01.svg)

The relay carries ciphertext. The receiver resolves the sender, verifies the signature, decrypts, and checks replay before applying the command. Any failed check stops processing.

## Queued is not delivered

[Guide](../message-delivery.md) · [SVG](message-delivery-01.svg)

![Queued is not delivered](message-delivery-01.svg)

Dispatched means a local transport queue accepted the bytes. Server acceptance and remote application happen later; none proves every peer received the message.

## Reconnect and catch up

[Guide](../message-delivery.md) · [SVG](message-delivery-02.svg)

![Reconnect and catch up](message-delivery-02.svg)

Live arrivals are buffered during catch-up. Save replay progress only when the active host accepted synchronization; a stale generation, rejection, or overflow requires recovery.

## Start with the local profile

[Guide](../platform-profile.md) · [SVG](platform-profile-01.svg)

![Start with the local profile](platform-profile-01.svg)

The platform selects the storage backend. ProfileStore restores identity, groups, and settings before services use them. An unreadable profile is not silently replaced by a new identity.

## Location and activity are separate

[Guide](../location-presence.md) · [SVG](location-presence-01.svg)

![Location and activity are separate](location-presence-01.svg)

A member can be active with location disabled. Presence refreshes activity and display name; received PLI builds track history locally, without broadcasting track batches.

## Save and restore map state

[Guide](../persistence.md) · [SVG](persistence-01.svg)

![Save and restore map state](persistence-01.svg)

The background writer protects journal records. Failed writes leave work pending. Startup merges disk records without overwriting newer in-memory changes or resurrecting deletions.

## Do not save a cursor ahead of its data

[Guide](../persistence.md) · [SVG](persistence-02.svg)

![Do not save a cursor ahead of its data](persistence-02.svg)

The runtime defers a checkpoint while replay, protocol results, or application work remains. Processing order is enforced; background disk flushing can still fail.

## Recreate the surface, keep the runtime

[Guide](../host-lifecycle.md) · [SVG](host-lifecycle-01.svg)

![Recreate the surface, keep the runtime](host-lifecycle-01.svg)

The render thread owns surface changes. Android waits up to 750 ms for teardown acknowledgement; a timeout is logged and does not prove GPU work completed. The application runtime has its own lifetime.

## Store first, then forward

[Guide](../server-relay.md) · [SVG](server-relay-01.svg)

![Store first, then forward](server-relay-01.svg)

Headers declare routing selections, not membership authority. Static payload signatures are checked; transport-only depends on deployment trust. Live delivery failure can still leave stored history.

## Grant a plugin only what it needs

[Guide](../plugins.md) · [SVG](plugins-01.svg)

![Grant a plugin only what it needs](plugins-01.svg)

The trusted launcher registers a token and capability set. Connecting does not grant every permission: each command is checked, and publication completes through later events.

## Recover after an event gap

[Guide](../plugins.md) · [SVG](plugins-02.svg)

![Recover after an event gap](plugins-02.svg)

A session event queue is bounded. After Overflow, the plugin refreshes snapshots rather than treating the remaining events as a complete history.

## TAK data through the CoT adapter

[Guide](../tak.md) · [SVG](tak-01.svg)

![TAK data through the CoT adapter](tak-01.svg)

Incoming CoT is mapped into Felrax objects. Outgoing Felrax objects and PLI use their configured TAK publication paths. TAK group names are separate from Felrax group IDs and keys.

## Camera signaling and media

[Guide](../camera.md) · [SVG](camera-01.svg)

![Camera signaling and media](camera-01.svg)

Group commands advertise or signal a stream; encoded video frames follow RTP multicast or Iroh. Felrax group encryption applies to the signaling command, not automatically to those media bytes.
