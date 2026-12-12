# Plugin commands, sessions, and observations

A plugin is a local client of `PluginHost`. It sends JSON commands and consumes
JSON events. This API is separate from the protobuf application protocol carried
between group members. A network plugin may transport protobuf envelope bytes,
but its local management session still uses the plugin command/event API.

![Grant a plugin only what it needs](diagrams/plugins-01.svg)

The trusted launcher registers a token and capability set. Connecting does not grant every permission: each command is checked, and publication completes through later events.

## Registration is host policy

The host registers a policy before `Connect`; a client cannot register itself by
naming a plugin ID. Unknown capabilities are filtered during normal registration.
A configured token must match. Tokenless trusted registration is an explicit host
decision, not a claim that every process can gain all capabilities.

Capability grants are the intersection of the client's request and the policy.
Check the welcome response rather than assuming every requested capability was
granted. Reconnecting the same plugin ID disconnects its previous sessions, so
session-scoped objects can be cleaned up during reconnection.

`web.ui` is a special host-added capability. It is not in `capability::ALL`, so
normal manifest capability filtering does not grant it. A trusted web UI receives
broader object identity behavior; it should not be used as a workaround for a
third-party plugin that needs a narrower permission.

## Object ownership and publication

Non-web-UI object IDs are namespaced by plugin ID. Creating an object requires
`map.objects.write.own`; ownership records carry both plugin and session identity.
Updates check optional expected revisions and require own-write authority or
`map.objects.write.any`. Editing an object already shared with groups additionally
requires `map.objects.publish`.

Creating a local object is separate from publishing it. Publication validates the
requested groups, creates an operation ID, dispatches `FeatureInput::Share`, and
reports progress asynchronously. `PublishAccepted` means the operation was queued,
not that every group transport or peer has received it. Poll its later events.

On disconnect, objects with session persistence are scheduled for removal.
Persistent objects survive session cleanup and keep their plugin ownership
metadata. Persistence does not itself make an object publicly shared.

## Events and recovery

Each session has subscription flags and a bounded event deque. The host's event
cursor is a host-local observation counter; it is not a server history cursor.
Polling may first return pending raw network transport events before other session
events. Sessions also have an event-signal generation counter used to wake waits;
that counter is not an event ID or an acknowledgement.

![Recover after an event gap](diagrams/plugins-02.svg)

A session event queue is bounded. After Overflow, the plugin refreshes snapshots rather than treating the remaining events as a complete history.

The queue reserves room for an `Overflow` event and the next event; it cannot
provide an infinite durable event log. A consumer that detects overflow should
refresh the state it observes through list/snapshot commands. Do not reconstruct
full state from an event suffix known to have gaps.

Command responses preserve `request_id` for correlation. State change events may
carry cause/plugin/request context, while publication operations have separate
operation IDs. A successful command response and a later observed mutation are
separate stages.

The session health flag becomes unresponsive after 30 seconds without host-observed
activity. In this implementation that status calculation is not itself an automatic
disconnect. Polling and waiting refresh liveness as well as command handling.

## Source

- [API version, capability names and JSON types](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/protocol.rs)
- [Plugin registration and disconnect](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin.rs)
- [Connection and command dispatch](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/requests.rs)
- [Session queues and wake generations](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/session.rs)
- [Snapshot observation and overflow](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/observe.rs)
- [Object authorization and publication](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/map_object_commands.rs)
- [Group command authorization](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/plugin/group_commands.rs)
