# Finding the failing stage

A blank map, missing group member, or stalled publication does not identify one
failure by itself. Capture the relevant processing stage and ownership state
before changing retry, renderer, or authorization behavior.

## Native logs

For the standalone desktop executable, from the repository root:

```sh
RUST_BACKTRACE=full RUST_LOG=info,felrax_core=debug,felrax_egui=debug cargo run --locked -p felrax-desktop > /tmp/felrax-desktop.log 2>&1
```

After reproducing and exiting:

```sh
tail -n 200 /tmp/felrax-desktop.log
```

`RUST_BACKTRACE` adds evidence for a panic. A blocked thread does not have to panic
or produce a final log line. For a live native freeze, a debugger thread backtrace
is more useful than repeatedly restarting the process:

```sh
pgrep -af felrax
# Set FELRAX_PID to the exact application process ID from the output.
gdb -q -batch -p "$FELRAX_PID" -ex 'set pagination off' -ex 'thread apply all bt' > /tmp/felrax-threads.txt 2>&1
```

Attaching depends on the host's ptrace/debug permissions. A release binary with
symbols stripped has less useful stacks; retain matching debug symbols when
investigating a production-style build. The debugger briefly stops the process
while collecting evidence. Keep the log, backtrace and exact binary/SDK build
together so addresses and dependency fingerprints are meaningful.

## Delivery checkpoints

| Observation | Establishes | Does not establish |
| --- | --- | --- |
| Command response accepted | Local handler/dispatcher accepted work | Transport or peer acceptance |
| Protocol worker encoded message | A group-specific envelope was built | Server storage |
| Bus delivered/dispatched | At least one local transport queue accepted bytes | Every transport or remote member received it |
| gRPC/WebSocket acceptance | Server accepted or recognized the envelope | A peer decrypted/applied it |
| Peer ingress observed | Bytes reached that host | Unique known sender, valid signature, or accepted command |
| Peer decoded application result | Group protocol checks/decoding completed | Final map rendering or durable local persistence |
| Local checkpoint staged | Fetch progress is available | Prior application work is processed and written |

Correlate using the right scope: transport UID for an envelope, group ID and
sender sequence for group processing, server/store ID and cursor for fetch, and
plugin request/operation IDs for local publication. See
[identifier and time scopes](identifiers-time.md).

## Targeted investigations

- **Old PLI looks newly created:** compare sender fix time, local receive time and
  delivery source. A fresh history fetch must not be treated as a fresh measurement.
- **Member offline without GPS:** inspect signed presence and application activity
  independently of PLI. Verify roster identity and revocation status before focusing
  on location acquisition.
- **Invite reaches an unexpected device:** compare full target signing key and
  recipient key-package identity, not display names or a shortened log prefix.
- **Removal does not propagate:** trace event publication before local deletion,
  target-aware server routing, receiver role checks and notification/group removal.
- **Freeze after selection:** capture all threads; inspect shared map/controller
  locks, render work and blocking storage/network calls. A standalone app working
  does not prove an embedded host uses the same lifetime or scheduling path.
- **Blank after resize/reopen:** check surface create/change/destroy commands,
  teardown acknowledgement, GPU errors and device/resource ownership. The absence
  of a Rust panic does not prove the surface is presenting frames.
- **History keeps retrying:** compare host/stream generations, sink acceptance,
  queue overflow and replay checkpoints. A stale completion can be correctly ignored.
- **Plugin state misses updates:** inspect `Overflow` and refresh snapshots;
  the session deque is bounded and its cursor is not durable replay history.

The current diagnostics include runtime pass/work/wait snapshots, network monitor
statuses and embedded Android frame/input/surface counters. Use them to narrow a
stage before enabling broad trace logging that can obscure timing and flood output.

## Source

- [Runtime processing and slow-pass diagnostics](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/runtime/common.rs)
- [Network statuses and source labels](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/network/monitor.rs)
- [Embedded Android diagnostics](https://github.com/Somepub/felrax/blob/develop/android/rust/src/embedded_view.rs)
- [UI frame diagnostics](https://github.com/Somepub/felrax/blob/develop/crates/felrax-egui/src/ui/app.rs)
