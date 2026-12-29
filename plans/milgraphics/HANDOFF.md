# Claude handoff

## Status

The user paused the active goal and requested a handoff plan. Resume only when
the user asks. The goal remains full visual rendering parity with the pinned
local reference, including compatibility, individual screenshot review and
platform verification. Keep the scope to graphical rendering and visual QA.
Exclude operational weapon instructions and targeting support.

The goal reported 7,685 seconds of elapsed work when paused, about 2h 8m.
The requested first checkpoint after six hours has not occurred. Do not
represent this handoff as that checkpoint or mark the goal complete.

## Workspace and constraints

- Felrax is at `/home/mkingsepp/dev/felrax`, HEAD
  `2ae193d4ffc4dfcd6567796d09b7194396f0d16c` with extensive uncommitted changes.
- Reference is `/home/mkingsepp/dev/tactical-graphics`, pinned at
  `5702c455a3b6a9a549cd6d13d4cc5eeeab72861f`. A clean built archive is at
  `/tmp/felrax-milgraph-audit.R66Vcyb9`. Rebuild from the pin if it disappears.
- Read `plans/milgraphics/PLAN.md`, `REVIEW.md`, `CAPTURE.md` and
  `placement-differences.json` first. Inspect `git status` and the actual diff.
- Keep existing changes. Do not commit, push, rewrite history or modify the
  reference checkout without the user's instruction. The user explicitly
  dislikes `super::` imports. Use explicit crate paths for new imports.
- Generated `catalog-captures*/` directories are ignored. They exist locally
  at handoff and can be recreated. The packaged baseline evidence is tracked
  as an untracked workspace file until the user commits it.

## What is implemented

- Extended vector paths, fill rules, strokes, hatching, labels, paint order,
  map rendering and editor previews. Added the pinned reference attribution
  and license notices.
- The catalog contains 324 reference names plus two legacy entries.
  Original catalog indices remain stable. Reference scene overrides and
  fallback legacy scenes are in `crates/felrax-core/src/milgraphics/`.
- The Rust mapper handles similarity transforms, piecewise lines, polygon
  mapping and an experimental three-point affine mapping. It also has
  sampled screen offsets, label rotation, size and visibility models, and
  sampled fixed components for some two-point lines.
- This is still a sampled scene approach. It is not a complete port of every
  reference painter or parameter. Arbitrary edits can produce visibly wrong
  geometry even when the baseline matches.
- The exporter currently contains an unused `orthogonalControl` probe.
  Its `controlAxes` output is not consumed by Rust and is not included in
  the current embedded scenes. Treat it as an unfinished experiment.

## Evidence and limits

- `evidence/catalog-v12.zip` contains 324 reference/Felrax pairs, side-by-side
  images, differences, fixtures and a gallery. `reviews-v12.csv` records
  individual visual decisions linked to PNG hashes. The checker reports
  324 pass, 0 fail, 0 pending, 0 stale for that archive.
- Local `catalog-captures-v14/` has 324 successful captures. Both PNG hashes
  for every pair match the reviewed v12 images. The v14 metadata records the
  newer capture binary hash. These are offscreen SVG renders, not live map
  screenshots. Repackage v14 if retaining its newer provenance is useful.
- `catalog-captures-deformed-v3/` is a separate diagnostic run using
  deterministic changes to input geometry. It captured 324 pairs but has
  median foreground IoU about 0.996 and 49 pairs below 0.5. Those pairs have
  not been individually approved. A high baseline score does not prove
  general rendering parity. Inspect the images before interpreting metrics.
- Earlier deformed runs show why the mapper needs work. The piecewise line
  and affine experiments changed results substantially and some cases
  regressed. Do not adopt a mapping rule solely because its median improves.
- The latest completed full Rust test run in `/tmp/felrax-core-v12-test.log`
  passed 293 tests with 4 ignored. The UI run in
  `/tmp/felrax-egui-v12-test.log` passed 41. These runs precede the latest
  affine and fixed-component changes. A scoped upstream test run passed
  before the latest changes. The v14 capture build compiled the then-current
  code, but does not replace a full test run.
- Earlier `felrax-egui` WASM and Android cross-checks passed in
  `/tmp/felrax-egui-wasm-check.log` and
  `/tmp/felrax-egui-android-check.log`. They precede the latest changes.
  No Android device was attached at handoff. Live Android and desktop
  screenshots and interactive checks remain outstanding.
- The reference's earlier test run reported 3,314 passed and 13 snapshot
  failures. Investigate rather than rewriting the reference snapshots.

## Recommended sequence

1. **Establish the exact current baseline.** Inspect the diff and run the
   current Rust tests and platform checks below. Run the v14 capture again
   only if source changes require it. Record source and binary hashes. Verify
   the 324 review hashes against the current captures.
2. **Replace approximations with reference-backed geometry.** Audit the
   pinned TypeScript rendering interfaces and port shared primitives and
   painter behavior into Rust. Start from the deformed run's failures.
   Separate true polylines from controls that describe dimensions or
   orientation. Test each inferred rule with independent input changes
   before enabling it. The unused `controlAxes` experiment is a lead to
   evaluate, not an accepted rule. Preserve catalog IDs and old saved
   placement behavior, including the 26 documented placement differences.
3. **Expand the differential fixtures.** Exercise nonuniform edits,
   reversals, rotations, zoom, style and label variants, degenerate input
   and supported geometry types. Keep failures visible in a manifest.
   Compare geometry and labels separately. Add regression tests for each
   repaired family and rerun the complete catalog after changes.
4. **Verify real backends.** Capture desktop and Android map and preview
   screenshots, including selection, editing and zoom. Check persistence,
   reconstruction and network round trips. Cross-compilation alone is
   insufficient. Record device and renderer details and any unavailable
   targets.
5. **Finish the audit.** Review every final baseline pair by hash and all
   ambiguous variants. Keep the full-resolution evidence and review records.
   Check the plan's remaining acceptance criteria, third-party notices and
   compatibility tests. Continue until the full objective is verified.
   Report the first checkpoint only after six hours of substantive work
   if the user resumes with that requirement still in force.

## Mandatory visual acceptance gate

Treat image-to-image comparison between Felrax and the pinned
`tactical-graphics` repository as a hard acceptance gate. A successful build,
unit test, high average similarity score or matching baseline alone is
insufficient. Do not mark the goal complete while a required pair is missing,
unreviewed, stale or visibly wrong.

1. Capture the reference and the production Felrax renderer with identical
   input coordinates, viewport, projection, resolution, device pixel ratio,
   style, labels and background. Keep the unmodified full-resolution images
   for each of the 324 registered names. Record revisions, fixture hashes,
   renderer versions and the Felrax binary hash.
2. Generate side-by-side, difference and overlay images. Measure foreground
   overlap, bounds, displacement, color, line width and label placement.
   Calibrate antialiasing and font tolerances with repeat captures of each
   renderer. Never shift, resize or align one image to hide an error.
3. Visually inspect **each pair** at native scale and zoom into ambiguous
   differences. Check geometry, orientation, line styles, fill and holes,
   text, paint order and clipping. Record a per-name pass or fail, a reason,
   and both image hashes. A metric cannot approve a pair. Re-review changed
   images after every renderer or fixture change.
4. Repeat with independent changed control points, rotations, reversals,
   zoom levels and supported style variants. The deformed run currently
   has 49 pairs below 0.5 foreground IoU. Investigate these and other visible
   discrepancies individually, add failing regression fixtures, fix the
   renderer and rerun the complete catalog. Avoid treating the median as
   evidence that every symbol works.
5. Capture actual desktop and Android map and preview screenshots. Exercise
   selection, editing, zoom and persistence. Compare these with the matched
   reference fixtures and record platform, device and renderer details.
   Cross-compilation does not satisfy this step.
6. Require the final review checker to report all required pairs passed with
   no stale or pending entries. Keep the screenshots, manifests, reviewer
   notes and reproduction commands. Include separate variant and platform
   evidence in the final audit.

The existing baseline review archive is useful starting evidence. It does
not approve the deformed or live-platform runs. The capture scripts and
review checker are described in `CAPTURE.md` and `REVIEW.md`.

## Commands

From the Felrax root, run the current tests and evidence checks.

~~~sh
cargo test --locked -p felrax-core --features milgraphics --lib
cargo test --locked -p felrax-egui --features milgraphics --lib
cargo check --locked -p felrax-core --no-default-features
cargo check --locked -p felrax-egui --no-default-features --features milgraphics --target wasm32-unknown-unknown
python3 -m unittest discover -s plans/milgraphics -p 'test_*.py'
python3 plans/milgraphics/check-reviews.py --captures plans/milgraphics/evidence/catalog-v12.zip --reviews plans/milgraphics/reviews-v12.csv
git diff --check
~~~

For Android, use the installed NDK and its LLVM toolchain.

~~~sh
ndk=/home/mkingsepp/Android/Sdk/ndk/30.0.14904198
toolchain="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
ANDROID_NDK_HOME="$ndk" \
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$toolchain/aarch64-linux-android28-clang" \
CC_aarch64_linux_android="$toolchain/aarch64-linux-android28-clang" \
CXX_aarch64_linux_android="$toolchain/aarch64-linux-android28-clang++" \
AR_aarch64_linux_android="$toolchain/llvm-ar" \
cargo check --locked -p felrax-egui --no-default-features --features milgraphics --target aarch64-linux-android
~~~

Reproduce the captures with a built pinned reference. Use fresh output
directories. See `CAPTURE.md` for reference build instructions.

~~~sh
reference=/tmp/felrax-milgraph-audit.R66Vcyb9
python3 plans/milgraphics/capture-catalog.py --reference "$reference" --output /tmp/felrax-baseline-next --jobs 4
python3 plans/milgraphics/capture-catalog.py --reference "$reference" --output /tmp/felrax-deformed-next --variant deformed --jobs 4
python3 plans/milgraphics/capture-catalog.py --reference "$reference" --output /tmp/felrax-zoom-next --resolution-factor 0.5 --jobs 4
~~~

Use `make-review-sheets.py` for native-scale foreground crops and
`package-evidence.py` for a review archive. Never automatically approve a
pair based on its metric. Any changed PNG needs a fresh review.

## Main files

- `crates/felrax-core/src/milgraphics/vector.rs` and
  `crates/felrax-core/src/map/renderer/shape.rs` for vector and map painting.
- `crates/felrax-core/src/milgraphics/upstream.rs` and
  `upstream/geometry.rs` for scene instantiation and mapping.
- `upstream_templates.json`, `upstream_additions.json` and the label-style
  JSON files for the preserved and generated scene data.
- `crates/felrax-egui/src/ui/panels/feature_tools/preview/` for previews.
- `plans/milgraphics/export-reference-scenes.cjs` and
  `capture-reference-catalog.cjs` for reference sampling and captures.
- `crates/felrax-core/examples/milgraphics_capture.rs` for the production
  Rust vector capture path.
