# Asset provenance

This document records the provenance information currently present in the Felrax repository. It distinguishes known third-party assets from assets whose per-file history is not recorded.

## Recorded third-party assets

| Asset | Repository record |
| --- | --- |
| Noto Sans fonts | License text: [Noto Sans OFL](https://github.com/Somepub/felrax/blob/develop/third_party_licenses/NotoSans-OFL.txt). Upstream: [Google Fonts](https://github.com/google/fonts/tree/main/ofl/notosans). |
| Phosphor icon font | License text: [Phosphor MIT](https://github.com/Somepub/felrax/blob/develop/third_party_licenses/Phosphor-MIT.txt). Upstream: [Phosphor Icons](https://github.com/phosphor-icons/homepage). |
| milsymbol 3.0.5 symbol artwork | License text: [milsymbol MIT](https://github.com/Somepub/felrax/blob/develop/third_party_licenses/milsymbol-3.0.5-MIT.txt). Upstream: [milsymbol 3.0.5](https://github.com/spatialillusions/milsymbol/tree/v3.0.5). |
| milstandard-e 0.2.14 data | License text: [milstandard-e MIT](https://github.com/Somepub/felrax/blob/develop/third_party_licenses/milstandard-e-MIT.txt). Upstream: [milstandard-e](https://github.com/spatialillusions/milstandard-e). |

The notices record the versions and licenses used by the checked-in files. The current tree includes `scripts/milsymbol/build_asset.py` and `scripts/milsymbol/tables.json`, but not a generator that documents how the current table file was assembled. Reproducible table generation therefore needs a separate source/process record.

## Vehicle artwork

The current vehicle assets are:

- `crates/felrax-core/assets/vehicle_models/vehicles.svg` — 93 embedded WebP image elements.
- `crates/felrax-core/assets/vehicle_models/estonian-vehicles.svg` — 20 embedded WebP image elements.
- `scripts/vehicle_models/renders/` — source render files used by the sprite packing scripts.
- [`Vehicle model catalog`](vehicle-models.md) — interactive preview generated from both embedded artwork packs.

The SVG files are wrappers containing embedded raster renders; the pixels are not vector vehicle drawings. The repository has sprite packing/import scripts, but it does not include a manifest that maps every render to its designer, source references, creation date, and applicable license or permission.
