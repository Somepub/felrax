# Build a plugin

Choose this path when Felrax is already running and your code needs to read
groups, publish objects or subscribe to events. If your application needs to
start Felrax itself, see [Embed Felrax](embed.md). Both paths use the same
[SDK download](https://github.com/Somepub/felrax/releases) for each platform.

## Connect to a host

| Platform | Plugin entry point |
| --- | --- |
| Android | Extract the Android SDK ZIP and add its `maven/` directory as a Gradle Maven repository. Use `ee.felrax:felrax-android-plugin-api:<version>` and `FelraxPluginClient`. |
| Linux and Windows | Use the shared library and `felrax_sdk.h` from the desktop SDK ZIP. Send commands with `felrax_plugin_request` and read events with `felrax_plugin_poll_event` or `felrax_plugin_wait_event`. |
| Web | Install `@felrax/wasm-sdk-web@next` and use the plugin client with a host bridge. |

## List groups from a web plugin

The host must register the plugin ID and allow `groups.read` before this
example can list groups. Replace `example.group-list` with the registered ID.
Run the code after the host has installed its bridge.

```js
import { FelraxPlugin } from "@felrax/wasm-sdk-web/plugin";
import { detectFelraxHost } from "@felrax/wasm-sdk-web/host";

const host = detectFelraxHost();
if (!host) throw new Error("Open this plugin inside a Felrax host");

const plugin = await FelraxPlugin.connect({
  id: "example.group-list",
  capabilities: ["groups.read"],
}, host);

try {
  console.log(await plugin.listGroups());
} finally {
  plugin.close();
}
```

For a long-running plugin, keep the session open while listening for events
and call `plugin.close()` when the plugin unloads. The host owns the runtime.

## Commands and events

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

## Map tasks

Tasks have their own IDs, revisions and group commands. A task may have no location,
a fixed position, or a reference to an existing feature. Removing a task leaves
the referenced feature intact.

Tasks can reference a located map object through `assigneeFeatureUid`. The
optional `destinationSymbol` field accepts any point symbol of the standard's
control measures (symbol set 25) as a 30-digit code, such as
`130325000013010000000000000000` for an Action Point,
`130325000013100300000000000000` for a Fly-To-Point (Normal) or
`130325000024060100000000000000` for a Point or Single Target. It also accepts a
mission task from the Felrax MilGraph catalog, such as `TG:Control` or
`TG:Breach`. Leave
it empty to use the symbol of the task type: Point of Interest for `Survey` and
other types, Logistics Release Point for `Delivery`, Checkpoint for `Inspection`
and Distress Call for `Emergency`. The older default `GFGPPOI-------X` means the
same as empty, and older `FELRAX:SURVEY` and `FELRAX:DELIVERY` values can still
be read from existing tasks and also follow the task type. Set
`estimatedDurationMinutes` to the estimated task duration in minutes. Zero
leaves it unset. The map shows straight-line distance from the assignee to the
destination and estimates travel time when a valid speed is available.

Arrival detection uses a 25 m radius and 15 seconds of dwell by default.
`arrivalRadiusMeters` and `arrivalDwellSeconds` override those defaults when
nonzero, up to 10,000 m and 3,600 seconds. `autoCompleteOnArrival` defaults to
false. When enabled, arrival also marks the task completed. Otherwise the task
remains open and `arrivedAt` records the Unix timestamp in seconds. Changing
the assignee, destination or arrival thresholds clears the recorded arrival.

The owner or the assigned device for a shared task can record arrival. GPS/PLI
reports must be at most 60 seconds old and provide distinct samples spanning
the dwell interval. Devices reporting less frequently can detect arrival locally
on the assigned device when it has fresh fixes. A static map feature can be
evaluated from its stored position.

- `openMapTasks` opens the native panel in `browse`, `create` or `selectLocation` mode.
  Supply `externalReference` to scope the panel to a host record.
- `createMapTask` accepts a payload such as
  `{"task":{"title":"Inspect site","status":"open","location":{"position":{"lat":59.4,"lon":24.7}}}}`.
  Use `{"featureUid":"existing-id"}` for a linked location.
- `listMapTasks` optionally filters by `externalReference` and returns `tasks`.
  Each record contains `task`, `groups` and optional `ownerPluginId`.
  `getMapTask` takes `id` and returns a single record under `task`.
- `updateMapTask` takes the full inner task, including its UID and current revision.
  On `revisionConflict`, reload the record before editing again.
- New tasks are private. The owner can add groups with `publishMapTask`
  using `id`, `groups` and `expectedRevision`. Subsequent changes go to those groups.
  The owner can also remove group access in the native task editor.
  `removeMapTask` takes `id` and `expectedRevision`.
- Refresh the list on `mapTasksChanged`. Task access uses the map object read,
  write and publish capabilities.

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
