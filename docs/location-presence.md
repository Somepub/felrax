# Location, member activity, and track history

Location fixes, position reporting and member presence are three separate flows.
A current local fix does not imply a PLI was queued, and an active group member
does not need to publish coordinates to be seen as active.

![Location and activity are separate](diagrams/location-presence-01.svg)

A member can be active with location disabled. Presence refreshes activity and display name; received PLI builds track history locally, without broadcasting track batches.

## Provider selection

`LocationCoordinator` chooses satellite/network provider channels using configured
preference, availability, signal and fix age. In automatic mode, satellite failure
can select network fallback. The stale/signal timeout is twice the configured
interval, clamped to 5–10 seconds. Returning from network to satellite requires a
stable satellite signal for two seconds. Explicit provider preference does not use
all automatic fallback behavior.

The coordinator's provider-channel abstraction also serves serial/radio preference;
its channel names should not be interpreted as a complete enumeration of hardware.
Actual providers and platform adapters must still be checked for the current target.

A manual location can lock out device fixes unless manual-device override is enabled.
That check is in the map controller, after platform acquisition. A callback arriving
from a device is therefore not proof that it will replace the displayed manual fix.

## Reporting policy and per-group work

`pli_should_report` requires location enabled and at least one location-enabled
group. A changed origin or first fix can be due immediately. Otherwise the report
interval gates work, maximum silence forces a refresh, and movement/accuracy checks
can suppress intermediate fixes. A manual position has different movement behavior
from a device fix. Appearance changes have a separate queueing path.

The pending queue is keyed by group. Repeated copies of the same fix already
pending/in-flight are suppressed; newer pending fixes replace older ones. The
worker still encodes a group-specific message for each destination. A single PLI
ciphertext is not broadcast as if every group had the same key or state slot.
Queueing time, worker completion and actual transport/peer delivery are different
observations; `last_pli_sent_at` in controller state is not a per-peer receipt.

## Presence and names

Wire `felrax_discovery::GroupPresence` is a signed protobuf packet. Internal
`group::presence::GroupPresence` is a per-group model; it has different fields and
its own JSON signing representation. These similarly named types are not bytewise
interchangeable.

The wire schema can contain multiple group IDs and the decoder accepts a bounded,
sorted, unique list. The current encoder uses `chunks(1)` and emits one group per
packet. Do not infer actual batching from the repeated protobuf field alone.
Its member fingerprint is eight public-key prefix bytes, distinct from the
16-byte compact application sender ID. Verification resolves a full roster key.

Presence publishes a callsign without requiring coordinates. Application activity
and PLI can also refresh member observations. A local callsign edit updates local
profile memberships; remote names still need an accepted update to arrive.
Membership state (`Pending`/`Active`/`Revoked`) and recent activity are independent.
The presence constants define separate refresh, live, offline, and expiry windows;
a membership should not be deleted merely because a live window elapsed.

## Timestamp and route handling

Remote PLI uses its location timestamp as the fix's event time. Local arrival time
is stored separately as `received_at`. Receiving old history now must not be
interpreted as a new position measurement. The duplicate-observation path can update
arrival metadata without rebuilding the map marker.

Routes are collected from local and received PLI observations, labelled by source
(local/live/history/cache). They retain fix time and receive time. Route processing
has bounds, distance/interval filters and quality/outlier handling; every raw input
is not guaranteed to remain as a displayed route vertex. No track-history batch
broadcast command is added by this collection process.

## Source

- [Provider coordination](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/platform/gps/coordinator.rs)
- [GPS application and manual override](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/controller/gps.rs)
- [Reporting decisions and activity updates](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/controller/location_reporting.rs)
- [Pending per-group PLI](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/controller/outbound.rs)
- [Remote PLI application](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/controller/network.rs)
- [Wire presence encoding](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/discovery/presence.rs)
- [Internal presence model](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/presence.rs)
- [Route collection and filters](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/route.rs)
