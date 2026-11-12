# Maintaining the implementation guide

Source code is the authority for these pages. Trace the production caller as well
as the helper before documenting a guarantee. A schema field or test helper may
expose a capability that production does not select. The untrusted state-metadata
ingress path is one example.

Use Rust `//!` module docs for responsibility and boundaries, `///` for caller
contracts, and `//` beside decisions whose reasons would otherwise be lost.
Explain errors, units, ownership, ordering and side effects where they matter.
Repeating a filename or the next assignment adds little information.

Document current behavior and actual limitations. Keep proposals labelled as
proposals. Do not describe optional deployment TLS, state compaction, key rotation,
media protection or acknowledgements as guarantees unless the selected path
provides them. Keep profile identity, wire identity and routing filters distinct.

Update affected pages when changing a layout, capability, lifecycle, queue policy
or trust boundary. Generated protobuf documentation belongs in the `.proto` source.

## Build and check

From the repository root:

```sh
python3 scripts/docs/draw_diagrams.py
node scripts/docs/build-vehicle-models.mjs
python3 scripts/docs/check-docs.py
mdbook build docs
```

The Python check verifies local inline Markdown file links, closed code fences,
and that every generated SVG is linked. mdBook validates the navigation and
builds the HTML. Neither check verifies external URLs or whether the prose still
matches the implementation.

## Diagrams

Diagram source lives in `scripts/docs/draw_diagrams.py`. Generated SVGs in
`docs/diagrams` are embedded in the Markdown pages and book. Each drawing shows
one flow, with short labels, dashed device or process boundaries, and a caption
that explains its limits. Teal is the main path, amber control or recovery, and
purple local state. Keep detailed checks in the surrounding prose instead of
making one drawing contain every branch.

Regenerate diagrams with:

```sh
python3 scripts/docs/draw_diagrams.py
```

Refresh the interactive vehicle catalog from the embedded artwork packs with:

```sh
node scripts/docs/build-vehicle-models.mjs
```

Then build the searchable HTML book with `mdbook build docs`. Preview edits with
`mdbook serve docs --open`. The default output is `target/felrax-docs`; use
mdBook's `--dest-dir` option to build into the future felrax.app docs directory.
