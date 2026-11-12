# Groups, membership and discovery

Group membership belongs to the local profile and is synchronized using discovery
packets and application commands. Group IDs remain stable when callsigns change;
identity comes from signing keys, while display names are mutable presentation data.

| Role | Current management authority |
| --- | --- |
| Owner | Invite/remove members, change other members' roles, delete the group |
| Admin | Invite/remove members; cannot remove the owner or assign roles |
| Member / Observer | No member-management authority from `can_manage_members` |

Role checks also require the actor to be active. The role-changing method only
allows the owner, and rejects assigning the owner role or changing the existing
owner. The observer label alone should not be read as a guarantee that every
application command has a separate read-only authorization check.

## Invite and join

![Invite a member](diagrams/groups-01.svg)

The invitation targets a signing key, never a callsign. The recipient validates the invite before joining; a declined invite does not install a group.

The invitation target is a signing public key, not a callsign. Static-key packages
are wrapped for the recipient encryption key. Invitation IDs correlate retry and
decision state. `Pending`, `Active` and `Revoked` are membership states, separate
from whether a device was recently observed online.

## Lifecycle events

`GroupEvent` unifies `GroupJoined`, `GroupMemberLeft`, `GroupDeleted`,
`GroupMemberRemoved` and `GroupRosterRequest`. A joined event carries an invite ID;
removal and roster-request events carry a target signing key. Packet verification
checks that these fields match the event type before controller authorization.

![Leave, remove, or delete](diagrams/groups-02.svg)

Every recipient checks the signer and authority. A removed member or deleted group is removed locally and produces a notification. Other members update their roster.

Deleting a non-owned group in the local UI means leaving it. Owner deletion means
ending the group for its members. These produce different lifecycle events; simply
deleting a local profile entry would not notify remote members.

## Roster and presence

Roster synchronization reuses `GroupInvite` with `roster_sync` and `full_roster`
flags. Full rosters establish a snapshot. Deltas carry changed members and removed
device IDs. Revisions are tracked by group, sender signing key and roster epoch.
A full roster can establish a new baseline, including refreshing the same revision;
an older full roster is rejected. A delta must follow the previous revision
consecutively. Repeated or older deltas are ignored, and gaps require roster
recovery rather than applying a partial roster as if it were complete.

Presence is separate from PLI. The wire `GroupPresence` schema can cover multiple group IDs and
carries member identity, observed time, expiry, signature and display name. A phone
can be active in a group without location reporting enabled. Announcements expose
discovery identity and public keys; PLI updates include callsign too, but PLI is not
the only path for refreshing activity or names. The current wire encoder emits
one group per presence packet, despite the repeated field. See
[location and presence](location-presence.md) for the two presence models and
the distinction between source timestamps and arrival time.

Audit entries record actor, target, action, roles and timestamp for invitations,
removals and role changes. They are synchronized group state, not an independent
server-enforced audit ledger.

## Source

- [Role checks and membership mutation](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/mod.rs)
- [Invites and roster publication](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/discovery/invites.rs)
- [Lifecycle event signing/validation](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/discovery/group_events.rs)
- [Roster revision tracking](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/group/discovery/service.rs)
- [Inbound lifecycle and roster authorization](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/controller/discovery_events.rs)
- [Discovery packet fields](https://github.com/Somepub/felrax/blob/develop/proto/felrax_discovery.proto)
