# Third-party notices

These notices apply to third-party assets and generated data included with
Felrax, in addition to the license selected for Felrax source code.

| Component | Included content | License text |
| --- | --- | --- |
| Galileo (Felrax-modified fork) | Map engine source in `galileo/`, compiled into Felrax | [`third_party_licenses/Galileo-MIT.txt`](third_party_licenses/Galileo-MIT.txt) |
| Noto Sans | Regular and bold font files in `crates/felrax-core/assets/fonts/` | [`third_party_licenses/NotoSans-OFL.txt`](third_party_licenses/NotoSans-OFL.txt) |
| Phosphor Icons | `crates/felrax-core/assets/fonts/Phosphor.ttf` | [`third_party_licenses/Phosphor-MIT.txt`](third_party_licenses/Phosphor-MIT.txt) |
| milsymbol 3.0.5 | SVG symbol artwork packed into `crates/felrax-core/assets/milsymbol/milsymbol.json.gz` from `scripts/milsymbol/tables.json` | [`third_party_licenses/milsymbol-3.0.5-MIT.txt`](third_party_licenses/milsymbol-3.0.5-MIT.txt) |
| milstandard-e 0.2.14 | APP-06(E)(1) symbol and modifier tables in `scripts/milsymbol/tables.json` | [`third_party_licenses/milstandard-e-MIT.txt`](third_party_licenses/milstandard-e-MIT.txt) |
| Vehicle artwork | `vehicles.svg` and `estonian-vehicles.svg` in `crates/felrax-core/assets/vehicle_models/`; the SVG files embed WebP renders | Provenance status and follow-up in [`docs/asset-provenance.md`](docs/asset-provenance.md) |

Felrax distributes the Galileo fork under the MIT option of Galileo's upstream
dual license. Galileo was originally developed by [The GeoRust Project
Developers](https://github.com/galileo-map/galileo). Felrax's modifications are
not an upstream Galileo release.

The Noto Sans files are copyright 2022 The Noto Project Authors. Phosphor Icons
are copyright 2020 Phosphor Icons. Milsymbol is copyright 2017 Måns Beckman. Their upstream projects are
[Noto Sans](https://github.com/google/fonts/tree/main/ofl/notosans),
[Phosphor Icons](https://github.com/phosphor-icons/homepage),
[milsymbol](https://github.com/spatialillusions/milsymbol/tree/v3.0.5), and
[milstandard-e](https://github.com/spatialillusions/milstandard-e).
Felrax's numeric SIDC catalog and generated symbol builder target APP-06(E)(1).

The vehicle sheets are maintained as Felrax application artwork. Each SVG is
an SVG wrapper with embedded WebP renders. The current repository does not
contain a per-model source, attribution, or permission manifest.
