# Visual capture tooling

The capture tools exercise the pinned reference's paint-to-SVG code and
Felrax's production `MilGraphic` vector output using the same projected
coordinates and viewport. Both SVGs are rasterized by the same librsvg tool.
These are offscreen render captures. Desktop and Android map screenshots remain
separate verification work.

## Reproduce

From the Felrax root, build a clean reference archive in a temporary directory.
The commands require Node, npm, Rust, Python with Pillow, and `rsvg-convert`.

```sh
reference="$(mktemp -d)"
git -C /home/mkingsepp/dev/tactical-graphics archive \
  5702c455a3b6a9a549cd6d13d4cc5eeeab72861f | tar -x -C "$reference"
(cd "$reference" && npm ci && npm run build)
bash plans/milgraphics/capture-example.sh "$reference" /tmp/felrax-capture
python3 plans/milgraphics/capture-catalog.py \
  --reference "$reference" --output /tmp/felrax-catalog-capture --jobs 4
python3 plans/milgraphics/capture-catalog.py \
  --reference "$reference" --output /tmp/felrax-catalog-zoom-in \
  --resolution-factor 0.5 --jobs 4
python3 plans/milgraphics/capture-catalog.py \
  --reference "$reference" --output /tmp/felrax-catalog-deformed \
  --variant deformed --jobs 4
```

Open `/tmp/felrax-catalog-capture/comparisons/index.html`. Each comparison contains the
reference, Felrax, difference and side-by-side PNGs. The generated JSON contains
pixel metrics and capture errors. The capture directory also contains the
original SVGs, fixtures, and metadata including the capture binary hash.
A successful capture is not a visual pass. The output directory must be empty.
The reference adapter checks the pinned script's SHA-256 and runs its paint
emitter in memory without modifying the reference checkout.

The comparison tool also accepts existing PNG directories with one
`NAME.png` per catalog entry.

```sh
python3 plans/milgraphics/compare-captures.py \
  --reference /path/to/reference-pngs --felrax /path/to/felrax-pngs \
  --output /tmp/felrax-comparisons
python3 -m unittest discover -s plans/milgraphics -p 'test_*.py'
```

The foreground metric defaults to white. Use `--background '#000000'` for
white-on-transparent marks. The background must match the capture backdrop.
Inspect the images and geometry separately. The tool rejects empty images and
mismatched sizes. It never approves a visual match automatically.

## Example evidence

The checked-in pairs use the fixtures in `fixtures/`.
The reference is the revision above. The Felrax baseline is
`2ae193d4ffc4dfcd6567796d09b7194396f0d16c` plus the current working-tree
renderer changes. The capture uses 640 × 480 pixels, 100 projected meters per
pixel for the line and area, and 500 meters per pixel for the point. The
system sans-serif font was Noto Sans, librsvg was 2.63.5, and the background
was white. Fixture hashes can be reproduced with `sha256sum fixtures/*.json`
from this directory.

See `evidence/reviews.csv` for the three historical example reviews. They
apply only to the image hashes recorded there. The 324 baseline reviews and images are in `reviews-v12.csv` and
`evidence/catalog-v12.zip`. Platform screenshots remain pending.

## Regenerating reference scene data

The source exporter samples the pinned reference at the fixture resolutions
and at 80% and 120% of each resolution. It also probes label size, visibility
and rotation across zoom levels and rotated inputs.
The resulting scene data provides a baseline for rendering tests and generic
geometry mapping. It does not implement every reference parameter or dynamic
screen-space behavior. The selection step records differences from the old
placement contracts. Runtime catalog indices remain stable.

```sh
mkdir /tmp/felrax-scene-candidates /tmp/felrax-scene-overrides
node plans/milgraphics/export-reference-scenes.cjs \
  "$reference" /tmp/felrax-catalog-capture /tmp/felrax-scene-candidates --all
node plans/milgraphics/prepare-reference-overrides.cjs \
  /tmp/felrax-scene-candidates /tmp/felrax-scene-overrides
```

Review the generated files before updating the embedded data. The selection
output `scenes.json` corresponds to `upstream_additions.json` and includes
overrides of existing scenes. `label-styles.json` corresponds to
`upstream_addition_label_styles.json`. `placement-differences.json` records
differences from the original placement contracts. Keep the original
`upstream_templates.json` as the placement and index baseline.

## Package a review run

~~~sh
python3 plans/milgraphics/package-evidence.py --captures /tmp/felrax-catalog-capture --output /tmp/felrax-catalog.zip
python3 plans/milgraphics/check-reviews.py --captures /tmp/felrax-catalog.zip --reviews plans/milgraphics/reviews-v12.csv
~~~

Review records are valid only when both PNG hashes match. A changed image
requires another visual review. The archive includes the original paired
PNGs, side-by-side images, differences and fixtures.
