# Felrax Plugin API v1

Felrax plugins run outside the map core and connect through a versioned, capability-gated session. Desktop processes, Android services, and browser JavaScript use the same JSON request, response, and event shapes.

Plugin API v1 is the single plugin interface for Groups, membership, presence,
nearby discovery, map objects, and network transport subscriptions.

## Naming

Felrax has one extensibility concept: a **plugin**. In code, `PluginManifest` is the
declared metadata, `InstalledPlugin` is a discovered desktop or Android installation,
`PluginManager` owns discovery and process/service lifecycle, and `PluginHost` owns
authenticated API sessions and capability enforcement.

## Manifest

Desktop `meta.json`:

```json
{
  "id": "com.example.tracker",
  "name": "Tracker",
  "version": "1.0.0",
  "apiVersion": 1,
  "capabilities": [
    "groups.read",
    "map.objects.read",
    "map.objects.write.own"
  ]
}
```

Android service metadata uses a comma-separated capability list:

```xml
<meta-data
    android:name="felrax.plugin.capabilities"
    android:value="groups.read,map.objects.read,map.objects.write.own" />
```

Supported capabilities:

- `groups.read`
- `groups.create`
- `groups.settings.write`
- `groups.credentials.write`
- `groups.delete`
- `groups.members.read`
- `groups.members.manage`
- `groups.presence`
- `discovery.nearby`
- `map.objects.read`
- `map.objects.write.own`
- `map.objects.write.any`
- `map.objects.publish`
- `network.transport`

Group snapshots never contain passphrases, traffic keys, or verification PINs.
Felrax core owns MLS state, credentials, commits, and Welcome processing.
`groups.credentials.write` permits a plugin to request a new MLS epoch; plugins
never receive group secrets.
`map.objects.write.own` restricts local changes to IDs owned by
the connected plugin; transmitting them additionally requires `map.objects.publish`.

## Session lifecycle

Every request is a UTF-8 JSON object containing `requestId`, optional `sessionId`, and a tagged `type`.

```json
{
  "requestId": "connect-1",
  "type": "connect",
  "pluginId": "com.example.tracker",
  "apiVersion": 1,
  "token": "launch-token",
  "capabilities": ["groups.read", "map.objects.read"]
}
```

The host returns the granted subset and a numeric session ID. Native launch tokens are supplied through `FELRAX_PLUGIN_TOKEN`; Android receives the same token in the plugin service bind intent.

Install the repository developer CLI once:

```shell
cargo install --path crates/felrax-cli
```

Start the desktop host with `felrax start`, then run `felrax plugin dev` from a
second terminal. It builds, stages, and runs only the development plugin in the
foreground, with plugin logs attached to that terminal. Development plugins use
a debug-build launch policy and are enabled automatically; release plugins still
receive random host-issued launch tokens. `felrax plugin android-dev` installs
only the Android plugin and follows its filtered Logcat output.
`felrax start-android` installs and opens the Android host and follows host logs.

Subscribe before consuming events:

```json
{
  "requestId": "subscribe-1",
  "sessionId": 1,
  "type": "subscribe",
  "groups": true,
  "mapObjects": true,
  "network": false,
  "presence": true,
  "discovery": true,
  "includeSnapshot": true
}
```

The response contains a snapshot and cursor captured atomically with subscription registration. Subsequent events have increasing cursors. Each session owns an independent bounded queue; an `overflow` event reports dropped events if a plugin cannot keep up.

Every command and event poll refreshes session health. A plugin that has no events
to consume must still poll or send `{ "type": "heartbeat" }` at least once every
15 seconds. The heartbeat result contains `serverTime`. The Plugins panel reports
`starting`, `running`, `unresponsive`, `crashed`, or `stopped`; a launched plugin
that does not connect within the 15-second startup grace period is unresponsive.
Desktop process exits retain their exit code for diagnosis. Android service binding
death is reported as a crash.

## Group commands and events

Commands:

- `listGroups`
- `createGroup { name }` (core creates and persists the MLS group)
- `updateGroup { id, ...changes }`
- `removeGroup { id }`
- `updateGroupEpoch { id }`
- `listGroupMembers { id }`
- `removeGroupMember { id, deviceId }`
- `setGroupMemberRole { id, deviceId, role }`
- `createGroupPresence`, `observeGroupPresence`, and `listGroupPresence`
- `createDiscoveryAnnouncement`, `announceNearbyDevice`, and `listNearbyDevices`
- `stageNearbyInvite` for transport delivery and `acceptNearbyInvite` for an
  explicitly user-approved join

Discovery announcements include a signed, cached MLS KeyPackage. Adding a
nearby member creates an MLS Add commit and Welcome. Removal creates an MLS
Remove commit. Network plugins carry opaque protobuf MLS application, commit,
and Welcome bytes; they do not implement group cryptography.

Events:

- `groupAdded`
- `groupUpdated`, containing both `before` and `group`
- `groupRemoved`

Events contain `context.cause`, `pluginId`, and `requestId` where the originating operation is known.

## Map-object commands and events

Commands:

- `listMapObjects`
- `createMapObject { object, persistence }`
- `updateMapObject { object, expectedRevision }`
- `removeMapObject { id, expectedRevision }`

Plugin-local IDs are namespaced by the host. `target-1` created by `com.example.tracker` becomes `com.example.tracker:target-1`.

Supported geometry types are `dot`, `rectangle`, `circle`, `text`, `milSymbol`, `milGraphic`, and `phosphorIcon`. Coordinates use `{ "lat": ..., "lon": ... }`.

```json
{
  "requestId": "create-1",
  "sessionId": 1,
  "type": "createMapObject",
  "persistence": "session",
  "object": {
    "id": "target-1",
    "position": { "lat": 59.437, "lon": 24.7536 },
    "style": {
      "color": { "r": 255, "g": 64, "b": 64, "a": 255 },
      "size": 24
    },
    "geometry": { "type": "phosphorIcon", "name": "crosshair" }
  }
}
```

`session` objects are removed when the plugin disconnects and are not stored. `persistent` objects retain plugin ownership across application restarts. Updates use optimistic revisions and return `revisionConflict` when stale.

Plugin-created objects are local by default even when the user configured an
auto-send Group. Publishing is explicit:

```json
{
  "requestId": "publish-1",
  "sessionId": 1,
  "type": "publishMapObject",
  "id": "target-1",
  "groups": ["0123456789abcdef0123456789abcdef"]
}
```

Once published, updating or removing that shared object also requires
`map.objects.publish`.

The response is a `publishAccepted` result containing `operationId`. Acceptance
means the request entered the core map dispatcher; it is not a delivery receipt.
Use that operation ID to correlate the lifecycle events:

- `mapObjectPublishQueued`: core encrypted the Group envelope and retained it in
  the outbox because no transport accepted it.
- `mapObjectPublishDispatched`: at least one transport plugin accepted the opaque
  envelope. This does not claim that a server or peer received it.
- `mapObjectPublishFailed`: core could not complete that Group publication, or a
  queued snapshot was expired, evicted, or superseded.

Lifecycle events are emitted per Group, so one operation publishing to several
Groups can produce several events with the same `operationId`. A queued event can
later be followed by a dispatched event after a transport connects. Every event
contains the originating plugin and request ID in `context`.

```js
const operationId = await plugin.publishMapObject(objectId, groupIds);
plugin.addEventListener("mapObjectPublishDispatched", event => {
  if (event.detail.operationId === operationId) {
    console.log("accepted by transport", event.detail.groupId);
  }
});
```

Events:

- `mapObjectAdded`
- `mapObjectUpdated`, containing `before` and `object`
- `mapObjectRemoved`
- `mapObjectPublishQueued`
- `mapObjectPublishDispatched`
- `mapObjectPublishFailed`

## Network transport

Plugins with `network.transport` register themselves as active transports by
subscribing with `network: true`. The core owns publishing, signing, encryption, and
the pending outbox. With no registered transport, encrypted envelopes remain in a
bounded outbox; transient PLI, move, stream, and signaling updates are coalesced by
Group and object/stream key, and stale entries expire before reconnect drain. When a
transport registers, the core drains that outbox before delivering live envelopes as
base64-encoded `networkEnvelope` events. To inject an inbound envelope, send:

```json
{
  "requestId": "network-1",
  "sessionId": 1,
  "type": "sendNetworkEnvelope",
  "dataBase64": "..."
}
```

The `networkAck` result contains the protocol acknowledgement as `dataBase64`. JavaScript plugins
can call `sendNetworkEnvelope(Uint8Array)` and Android plugins can call
`sendNetworkEnvelope(ByteArray)` instead of encoding the request themselves.

Unsubscribing or disconnecting unregisters the transport. Merely opening native IPC
does not make a transport available.

The transport schema is split into `felrax_message.proto`, `felrax_command.proto`,
and `felrax_group.proto`; all three share the `felrax_message` protobuf package.
LAN discovery/control datagrams use `proto/felrax_discovery.proto`. The typed
protobuf packet carries signed device announcements, encrypted invitations,
signed Group presence, and per-device encrypted key packages. Protobuf is the
transport schema; the public plugin command API remains JSON so JavaScript and
other plugin authors do not need generated protobuf classes.

## Platform bindings

Desktop C ABI:

- `felrax_plugin_request`
- `felrax_plugin_poll_event`

Rust plugins can use `felrax_desktop_sdk::PluginSessionClient`.
Its `heartbeat()` method returns the host timestamp; normal `poll_event()` calls
already keep the session healthy.

Android plugins use `FelraxPluginClient`, constructed from an existing `FelraxBusClient`. It supplies convenience methods and an event listener loop.
The listener loop polls continuously, and `heartbeat()` is also available explicitly.

Browser plugins import `FelraxPlugin` from `crates/felrax-wasm-sdk/felrax-plugin.js`:

```js
const plugin = await FelraxPlugin.connect({
  id: "com.example.tracker",
  capabilities: ["groups.read", "map.objects.read", "map.objects.write.own"]
});

const snapshot = await plugin.subscribe({
  groups: true,
  mapObjects: true,
  includeSnapshot: true
});

plugin.addEventListener("mapObjectAdded", event => {
  console.log(event.detail.object);
});
```

Call `close()` during plugin shutdown so subscriptions are released and session objects are removed.
`FelraxPlugin.heartbeat()` is available when an application pauses its event loop.

## Installation lifecycle

The Plugins panel can start, stop, refresh, and uninstall discovered plugins. Desktop
uninstall removes only the plugin's direct directory beneath the configured plugins
root and refuses symbolic links or Windows reparse points. Android delegates removal
to the system uninstall confirmation screen; Felrax cannot silently remove another
application. Uninstall also clears the plugin's enabled state and active API sessions.
