# Persistence and recovery boundaries

Felrax stores different kinds of state in separate stores. Sharing the word
“cache” does not make them interchangeable or give them the same crash guarantees.

| Store | Contents | Owner |
| --- | --- | --- |
| `profile.enc` and backup | Identity secrets, settings, groups, keys, profile notifications and camera | `ProfileStore` |
| `map-objects.encfx` and backup | Local map object records and per-server replay checkpoints | `LocalMapStore` worker |
| Replay cache/checkpoint payload | Store ID, cursor and replay snapshot | Network client, staged into local state |
| Server SQLite database | Encoded envelopes, cursors, discovery routes and optional trusted state slots | Server `Store` |
| Tile cache | Downloaded raster/vector map material | Tile provider/loader |

Native profile and local map journal writes use the platform's secure-storage
protection API. A protobuf checksum inside a journal record is an integrity check
for its record structure, not a substitute for that protection or a sender signature.
Browser storage follows its web backend; it does not inherit native protection.

## Local map journal

![Save and restore map state](diagrams/persistence-01.svg)

The background writer protects journal records. Failed writes leave work pending. Startup merges disk records without overwriting newer in-memory changes or resurrecting deletions.

The native writer coalesces wakes and waits for a short quiet period before flushing.
A record has a length prefix, protected protobuf batch, version, record count and
checksum. Upserts and removed IDs are applied in journal order during restore.
Replay checkpoint mutations are included in the same batch format.

Compaction writes a current snapshot to a temporary file, moves the previous file
to a backup, then installs the new primary. It tries to restore the backup if that
last rename fails. This is a recovery strategy; it is not a single transaction
spanning the profile store, map journal and server database.

Loading accepts valid records up to a damaged/truncated tail, tries the backup,
and selects recovery according to the implementation's completeness/object-count
rules. It does not invent missing tail records or guarantee the newest possible
state after every storage failure. Dirty state remains in memory until flushed.

## Startup merge

The loader runs in a background thread. New runtime writes can arrive before it
finishes. During merge, a disk object is skipped if memory already has that ID or
records a removal; dirty or removed replay checkpoints similarly take precedence.
A full in-memory replacement suppresses disk restoration. These checks prevent
slow disk loading from resurrecting an object the user just deleted.

The `ready` flag means loading/merging reached its ready stage, not that every
restored object has been rendered. Restored objects then reach the dispatcher
through its restore queue. Checkpoint reads return nothing until readiness, so an
incompletely loaded cache is not mistaken for an authoritative checkpoint.

## Checkpoint ordering

![Do not save a cursor ahead of its data](diagrams/persistence-02.svg)

The runtime defers a checkpoint while replay, protocol results, or application work remains. Processing order is enforced; background disk flushing can still fail.

`process_runtime_once` deliberately gates checkpoint persistence on replay state,
inbound/deferred work, a protocol-worker barrier and dispatcher work. Persisting a
checkpoint when fetch completes but before its commands reach local state could
skip those commands after a restart. This gate establishes processing order;
asynchronous storage still has its own failure and durability boundaries.

When the server opens an existing database that predates its current history cursor
epoch, it changes the advertised store identity once without deleting envelopes.
Clients then perform one authorized replay from the beginning, while retaining
their local map data. The next restart uses the same identity and resumes from the
newly persisted checkpoint.

## Source

- [Profile load, protection, backup and sequence reservation](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/profile/storage.rs)
- [Map loader, writer, journal and compaction](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/persistence.rs)
- [Record checksum and object conversion](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/persistence_codec.rs)
- [Runtime checkpoint barrier](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/common.rs)
- [Staged server checkpoints](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/bus.rs)
- [Server database](https://github.com/Somepub/felrax/blob/develop/server/src/store.rs)
