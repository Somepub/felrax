# Vehicle models

This chapter contains the interactive catalog of vehicle artwork available to
map markers and PLI symbols. Search by model name, select an entry to inspect the
artwork, and compare its full preview with the map-marker size.

<iframe src="vehicle-models/catalog.html" title="Felrax vehicle model catalog" loading="lazy" style="display:block;width:100%;height:860px;border:1px solid #c3cbc5;border-radius:10px;background:#101614"></iframe>

If the embedded catalog does not load in a Markdown viewer, [open the catalog directly](vehicle-models/catalog.html).

## Runtime representation

The selected model is stored as a `felrax-vehicle-model:v1/` icon identifier. It
contains the category, optional course, and encoded model name. The renderer
looks up the matching artwork in the embedded packs and falls back to a
category default when an exact profile is unavailable. The catalog previews the
same pack artwork; it does not change the runtime selection or profile.

The two artwork packs are compiled into `felrax-core`. The catalog HTML is a
documentation asset generated from those packs, outside the `felrax-web` WASM
application build.

## Source

- [Vehicle identity, categories, and SVG lookup](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/renderer/vehicle_model.rs)
- [Vehicle rendering](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/renderer/raster.rs)
- [PLI model selection](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/map/pli.rs)
- [Catalog generator](https://github.com/Somepub/felrax/blob/develop/scripts/docs/build-vehicle-models.mjs)
