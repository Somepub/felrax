# Felrax stress harness

The CLI runner is deterministic and exercises real protobuf encoding/decoding, transient PLI coalescing, bounded network-monitor retention, map-cache persistence, map add/remove mutation, camera projection, and self-marker invariants.

Visual mode is deliberately not rate-configurable: `stream-burst` publishes new shared objects, `history` replays decoded history applications without publishing, and `cache` starts with a seeded local cache.

Headless run (full matrix):

    felrax test --headless

Run one headless workload only:

    felrax test --headless --mode stream-burst --messages 10000

    felrax test --headless --mode history --messages 10000

    felrax test --headless --mode cache --messages 10000

Full matrix:

    felrax test --headless --messages 1000,10000,100000 --object-rates 10,100,1000,10000 --camera-steps 5000 --json stress-report.json

## Visual tests

The CLI defaults to the desktop. A visual test injects deterministic map objects over the Tallinn area and leaves the app open so the workload can be inspected. `low`, `medium`, and `high` mean 1,000, 10,000, and 100,000 objects. The workload mode is selected explicitly:

    felrax test --desktop --stream-burst --visual-objects=medium
    felrax test --desktop --history --visual-objects=medium
    felrax test --desktop --cache --visual-objects=medium

Target selection is strict:

* `felrax test --desktop` uses the real desktop data directory (not a sandbox).
* `felrax test --android` uses a connected physical Android device.
* `felrax test --sandbox --android` ignores phones, starts or reuses an Android Virtual Device, waits for boot, selects its `emulator-*` serial, and only then builds/installs the APK in isolated app data.
* `felrax test --sandbox` runs only the isolated desktop sandbox; it does not build Android.
* `felrax test --sandbox --end-to-end` runs the isolated desktop sandbox and Android emulator together.

Examples:

    felrax test --android --stream-burst --visual-objects=low
    felrax test --sandbox --android --history --visual-objects=medium
    felrax test --sandbox --end-to-end --stream-burst --visual-objects=low

Android sandbox mode finds `emulator` through `PATH`, `ANDROID_HOME`, `ANDROID_SDK_ROOT`, or the default Windows SDK directory. It starts the first AVD returned by `emulator -list-avds`; set `FELRAX_AVD` to choose a specific one. If no AVD is available, the command fails before any Android build or install and never falls back to a physical device.

The desktop sandbox sets `FELRAX_DATA_DIR`, `FELRAX_STRESS_SANDBOX`, and a private IPC namespace only for the test process. Normal app startup does not include the visual injector. The sandbox remains open after the report is written; use `--close` to terminate it. Add `--screenshots` to capture frames and `--run-seconds` to choose the minimum observation period. Each run writes logs, reports, screenshots, and checkpoints under `stress-artifacts/<platform>-<timestamp>`.

The Python harness exposes the same behavior when the CLI is unavailable:

    python tools/stress/harness.py --platform desktop --visual-objects 10000 --stream-burst
    python tools/stress/harness.py --platform android --sandbox --visual-objects 10000 --history

Each run creates a timestamped directory containing the generated fixture, report, logs, screenshots, and checkpoints.json. Headless checks prove state transitions; screenshots are visual checkpoints for self marker, PLI, map objects, and removal state. The visual workload uses the shared core `stress-visual` path on desktop and Android, creates a local `Stress test` MLS group when the sandbox has no sendable group, bypasses the publish dialog, and shares directly to active secure groups without blocking the map.
