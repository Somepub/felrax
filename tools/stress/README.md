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

The CLI visual test uses real targets by default and defaults to the desktop when no platform is specified. Add `--emulator` to isolate desktop data and automatically start or select an Android Virtual Device for Android runs:

    felrax test --emulator --stream-burst --visual-objects=medium

Use `--desktop` or `--android` to run one side explicitly. Add `--end-to-end` without a platform flag to launch both. `low`, `medium`, and `high` select 1,000, 10,000, and 100,000 visual objects. Without `--emulator`, Android uses the connected physical device. With `--emulator`, the harness ignores physical devices, starts the first configured AVD (or the one named by `FELRAX_AVD`), waits for boot completion, selects its `emulator-*` serial, and only then builds/installs the test APK.

Run an isolated desktop sandbox. The harness generates map fixtures in a timestamped data directory, then starts a `stress-visual` feature build of `felrax-desktop` with `FELRAX_DATA_DIR` and a private IPC namespace set only for that child process. Normal app builds/startup cannot include the visual injector. Once the UI initializes, the child receives a real visual workload: deterministic map objects are added across the Tallinn area using the selected stream-burst, history, or cache mode, so the objects are visible in the running map. The sandbox stays open by default after the JSON report is written; pass `--close` to terminate it, or `--visual-objects` to change the workload size:

    python tools/stress/harness.py --platform desktop --visual-objects 1000 --stream-burst

    python tools/stress/harness.py --platform desktop --visual-objects 10000 --history

    python tools/stress/harness.py --platform desktop --visual-objects 10000 --cache

    python tools/stress/harness.py --platform desktop --visual-objects 10000 --stream-burst --run-seconds 30 --close

Run against a clean Android emulator sandbox (the package data is cleared on the emulator before launch; set `FELRAX_AVD` when more than one AVD is installed):

    python tools/stress/harness.py --platform android --android-sandbox --visual-objects 1000 --stream-burst

Add --screenshots to capture desktop or emulator frames. Add --end-to-end to launch both isolated endpoints and verify transport activity in their logs. `--run-seconds` is the minimum observation time; the harness waits longer when needed for the selected workload to finish. Use --clear-android-data only with a dedicated emulator package.

Desktop plus Android end-to-end launch:

    python tools/stress/harness.py --platform desktop --end-to-end --android-sandbox --visual-objects 1000 --stream-burst --run-seconds 15

The PowerShell entry point remains a compatibility wrapper:

    pwsh ./tools/stress/emulator.ps1 -Platform desktop -VisualObjects 1000 -StreamBurst -Screenshots

Each run creates a timestamped directory containing the generated fixture, report, logs, screenshots, and checkpoints.json. Headless checks prove state transitions; screenshots are visual checkpoints for self marker, PLI, map objects, and removal state. The visual workload uses the shared core `stress-visual` path on desktop and Android, creates a local `Stress test` MLS group when the sandbox has no sendable group, bypasses the publish dialog, and shares directly to active secure groups without blocking the map.
