# TAK interoperability

Felrax maps selected Cursor-on-Target (CoT) events into its application model
and publishes configured Felrax objects and position reports to TAK servers.
TAK server transport, Marti HTTP APIs, and Felrax group networking are separate
interfaces.

![TAK data through the CoT adapter](diagrams/tak-01.svg)

Incoming CoT is mapped into Felrax objects. Outgoing Felrax objects and PLI use
their configured TAK publication paths. TAK group names are separate from Felrax
group IDs and keys.

## CoT mapping

The CoT parser converts XML events into map upserts, removals, chat, or ignored
objects. Imported object IDs are namespaced as `tak:<uid>`. Conversion is a
semantic mapping into Felrax's local object model, not byte-for-byte forwarding
of every unknown XML extension into a Felrax protobuf feature.

## TAK server connections

`TakServerManager` owns configured server workers, outbound queues and status.
Its outbound message can include optional server IDs, a group name and the active
group selection. TAK group names and Marti IN/OUT subscriptions are separate from
Felrax group IDs and group keys. Selecting a TAK group does not create or join a
cryptographic Felrax group.

The profile lists TCP, SSL and QUIC connection modes. Follow the selected worker
implementation for its connection behavior. Feature publication can target
explicit TAK destinations; PLI forwarding has its own connected-server and
interval gating. A local Felrax object arriving over a server transport is not
automatically forwarded to every TAK server.

## Marti API

The Marti HTTP client queries and updates groups, fetches contacts and missions,
and downloads mission files. Its implementation requires a CA bundle and can use
imported client credentials. Socket connectivity and successful Marti
authorization are separate status checks.

## Source

- [TAK parser and conversion](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/tak/cot.rs)
- [TAK worker management](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/tak/transport.rs)
- [Marti groups, contacts and missions](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/tak/groups.rs)
- [TAK and group outbound selection](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/controller/outbound.rs)
- [Command schema](https://github.com/Somepub/felrax/blob/develop/proto/felrax_command.proto)
