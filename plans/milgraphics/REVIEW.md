# Screenshot review

## Baseline

The pinned reference and Felrax offscreen SVG renderers produced 324 paired
captures. Each pair was visually inspected at native foreground scale. The
review decisions apply to the exact PNG hashes in `reviews-v12.csv`.
`evidence/catalog-v12.zip` contains the reference, Felrax, side-by-side and
difference images, input fixtures, comparison manifest and HTML gallery.

The initial review used unscaled foreground crops from the full captures.
Changed pairs were inspected again. Image hashes were checked across runs
before carrying decisions forward. One mismatched shape and five captures
with inadequate framing were corrected before the final baseline review.

```sh
python3 plans/milgraphics/check-reviews.py \
  --captures plans/milgraphics/evidence/catalog-v12.zip \
  --reviews plans/milgraphics/reviews-v12.csv
unzip plans/milgraphics/evidence/catalog-v12.zip -d /tmp/felrax-review
```

Open `/tmp/felrax-review/index.html` to browse the images. These are offscreen
renders using the same rasterizer. They do not establish parity for arbitrary
control points, all zoom levels or the live map backends.

## Additional verification

Use `capture-catalog.py` with `--resolution-factor` to test zoom and
`--variant deformed` to test changed control points. These runs need their
own visual review. Geometry changes can expose differences hidden by the
baseline sample. Platform screenshots and interactive editing checks remain
outstanding.

Reference-derived scene data preserves existing catalog indices. The current
placement metadata follows the reference. `placement-differences.json` lists
26 differences from the previous placement or base geometry. Legacy scenes
remain available as a fallback where reference placement cannot be constructed.
Ambiguous old control points can still require a migration decision.

The vector structures carry additional style fields. Rust callers that construct
them with struct literals need to supply those fields. Saved map objects and wire
formats are unchanged by these style fields.

The map backend approximates some SVG stroke styles and text baselines.
Screen-dependent geometry is inferred from sampled reference output, so
topology changes and nonlinear behavior need further verification. Paint
ordering and compositing can also differ between map backends.
