# Military graphics rendering parity

## Objective

Port the visual rendering behavior of the local TypeScript reference into Felrax's Rust map renderer. Cover every registered reference graphic and preserve Felrax's existing saved objects and public interfaces. Produce one paired reference and Felrax screenshot per graphic, with a review result for each pair. The initial implementation checkpoint is due only after at least six hours of substantive work. Track actual elapsed work and deliver evidence at that checkpoint. Continue until the full acceptance criteria are met.

This scope concerns graphical representation of supplied examples. It does not include operational weapon instructions, targeting calculations, or new tactical decision support.

## Baseline

- Felrax revision 2ae193d4ffc4dfcd6567796d09b7194396f0d16c
- Reference /home/mkingsepp/dev/tactical-graphics at 5702c455a3b6a9a549cd6d13d4cc5eeeab72861f, package 4.12.0
- The reference runtime lists 324 unique paintable names, with 183 LineString, 95 Polygon and 46 Point base geometries.
- Felrax stores 199 template scenes. 197 names match the reference exactly. AxisOfAttack and FightingPosition are absent from the current reference registry. Native Felrax symbols require separate compatibility accounting.
- catalog.csv records the reference inventory, category, base geometry, standards, entity code and exact-name baseline status. It is not a proof of visual parity.
- The existing Rust tests check construction and preview bounds. The TypeScript reference uses projected EPSG:3857 meters and screen-space pixel quantities. Existing Rust vector paths, labels, map painting and previews need independent comparison.
- A temporary clean archive of the reference built successfully with npm ci and npm run build. Its test run reported 3314 passed and 13 snapshot failures. Inspect floating-point differences before changing snapshots. Preserve the reference checkout untouched.

## Work stages

### 1. Establish the baseline and capture pipeline

1. Pin both revisions and record toolchain, fonts, viewport, DPI, locale, renderer and operating system. Rebuild the reference in an isolated directory using its lockfile.
2. Export the runtime registry, including names, aliases, standards, input geometry types, placement rules, supported modifiers and expected metadata. Check the CSV against this export. Map Felrax codes and legacy names explicitly, including native-only entries. Record missing and ambiguous mappings.
3. Build a deterministic fixture manifest using neutral, synthetic example shapes from the reference's published sample helpers. Record exact coordinates, style, text, view, scale, rotation, units and seeds. Use the same input for both renderers.
4. Build a reference capture harness and a Rust capture harness that exercise the real production rendering paths. Use fixed viewport, background, font, projection and pixel scale. Render one graphic per image. Keep the rendering areas comparable and exclude editor chrome.
5. Save reference.png, felrax.png, diff.png and a side-by-side image per name and fixture. Record revision, fixture hash, dimensions and status in a machine-readable manifest. Capture errors as failures. Never count an empty image as a match.
6. Demonstrate the pipeline on a small representative set and deliberately perturb one rendering to prove the comparison detects it.

### 2. Port shared rendering infrastructure

1. Audit the reference's projected geometry, coordinate transformations, paths, polygon holes, style properties, drawing order and text placement against Rust vector structures.
2. Define explicit units for projected coordinates, screen pixels and labels. Test round trips, finite bounds, degeneracy and antimeridian handling.
3. Replace fixed scene assumptions where they cannot express live geometry and style changes. Preserve multiple contours, fill rules, opacity, dash patterns, strokes, clipping, hatching and text anchors as needed.
4. Separate geometry generation from rendering and map interaction. Keep SVG export, editor preview and Galileo rendering consistent. Preserve existing wire data and handle unknown identifiers explicitly.
5. Validate at multiple zoom levels, device pixel ratios, orientations and screen sizes. Check performance and bounded allocations for complex shapes.

### 3. Complete catalog coverage

1. Organize work by rendering family and reference category. Track each name in the inventory through mapping, implementation, automated comparison and visual review.
2. Port shared graphical primitives and style handling from the reference, with tests for their geometry and drawing output. Resolve reference-specific differences and retain provenance.
3. Cover all registered names and supported visual variants. Audit standards, optional labels, colors, status, mirrored presentation, and accepted input shapes. Keep native Felrax-only graphics in a separate compatibility set.
4. Test editing, moving, undo, persistence, network serialization and reconstruction through the existing public UI. Ensure handles and selection bounds correspond to visible graphics.
5. Verify the feature is built and usable on desktop, Android and supported SDK targets. Test feature-disabled builds as well.

### 4. Review every screenshot

1. Generate at least one matched screenshot pair for every registered name. Store full-resolution images as artifacts with a searchable index and links from the manifest.
2. Compare foreground masks, bounds, color, line thickness and pixel differences. Establish tolerances using repeated captures of the same renderer. Treat antialiasing and font differences separately from missing or displaced geometry.
3. Inspect each side-by-side image visually and record pass, fail or needs review with reasons. Review all failures and borderline cases individually. Maintain a per-name checklist with reviewer notes.
4. Add additional fixtures for supported styles and relevant edge cases, including empty inputs, small shapes, scale changes, text, clipping and editing. A single screenshot establishes baseline coverage only.
5. Re-run affected comparisons after each fix and the entire catalog before completion. Retain failing examples as regression tests.

### 5. Integrate and verify

- Run Rust tests for core and UI with milgraphics enabled, relevant platform builds and the reference test suite. Document existing reference failures and their measured differences.
- Verify desktop and Android map rendering, preview, touch selection, zoom, labels and editing. Record actual device coverage and any unverified targets.
- Add CI checks for catalog drift, missing screenshots and rendering regressions. Use deterministic inputs and versioned baselines. Review baseline updates explicitly.
- Review upstream MIT and third-party notices, preserve required attribution and update provenance for imported material.
- Document reproduction commands, results, remaining discrepancies and how to update the pinned reference.

## First checkpoint

After at least six hours of substantive implementation work, report elapsed work, baseline revisions, changes made, test results, screenshot artifact location, coverage counts and unresolved issues. Deliver a working capture pipeline and reviewed examples across multiple rendering families. If the checkpoint arrives with incomplete coverage, list every remaining name and continue toward the full objective. Elapsed time alone does not establish completion.

## Acceptance

- Every reference registry name has an explicit mapping and at least one reviewed reference/Felrax screenshot pair.
- All 324 baseline names pass the agreed visual checks or have a documented, justified difference. Reconcile any reference changes separately.
- Existing Felrax native and legacy symbols retain their behavior and round-trip correctly.
- Automated tests cover geometry, rendering, bounds, edits and serialization, with platform verification recorded.
- No silent fallback, blank image, missing label or unreviewed difference is counted as a pass.

## Risks and decisions

The initial count is pinned to the reference runtime. Exact name matches do not establish shape or SIDC equivalence. Screen-space rendering may differ between browser, GPU map and SVG paths. Capture both the vector output and actual map output to isolate those differences. Do not silently regenerate golden images after a regression. Reference dependency setup and screenshot tools may require installation in the isolated workspace.

## Reproducing the initial audit

Run the following from the Felrax root after building a clean copy of the reference with its lockfile. The reference build output is the argument to the inventory check.

```sh
node plans/milgraphics/check-catalog.cjs /path/to/reference/dist/cjs
cargo test --locked --offline -p felrax-core --features milgraphics --lib milgraphics::
cargo test --locked --offline -p felrax-egui --features milgraphics --lib milgraphic
```

The catalog checker validates registry membership and metadata. The baseline Rust runs passed 16 core tests and one preview test. The reference suite ran 3327 tests with 13 snapshot failures. The observed numeric differences in those snapshots reached about 1.4e-14 degrees. Reproduce in a pinned runtime before adjusting tolerance.

The reference build and test outputs were produced in a temporary clean archive. Both source checkouts remained unchanged during the audit. Future capture tooling must use a pinned reference revision and keep the original screenshots for review.
