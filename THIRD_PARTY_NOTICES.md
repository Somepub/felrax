# Third-party notices

These notices apply to third-party assets and generated data included with
Felrax, in addition to the license selected for Felrax source code.

| Component | Included content | License text |
| --- | --- | --- |
| Galileo (Felrax-modified fork) | Map engine source in `galileo/`, compiled into Felrax | [`third_party_licenses/Galileo-MIT.txt`](third_party_licenses/Galileo-MIT.txt) |
| Noto Sans | Regular and bold font files in `crates/felrax-core/assets/fonts/` | [`third_party_licenses/NotoSans-OFL.txt`](third_party_licenses/NotoSans-OFL.txt) |
| Phosphor Icons | `crates/felrax-core/assets/fonts/Phosphor.ttf` | [`third_party_licenses/Phosphor-MIT.txt`](third_party_licenses/Phosphor-MIT.txt) |
| milsymbol 3.0.3 | Used by `scripts/milsymbol` to generate embedded SVG data in `crates/felrax-core/src/milsymbol/icon_data.rs` | [`third_party_licenses/milsymbol-3.0.3-MIT.txt`](third_party_licenses/milsymbol-3.0.3-MIT.txt) |

Felrax distributes the Galileo fork under the MIT option of Galileo's upstream
dual license. Galileo was originally developed by [The GeoRust Project
Developers](https://github.com/galileo-map/galileo). Felrax's modifications are
not an upstream Galileo release.

The Noto Sans files are copyright 2022 The Noto Project Authors. Phosphor Icons
are copyright 2020 Phosphor Icons. Milsymbol 3.0.3 is copyright 2017 Måns
Beckman. Their upstream projects are [Noto Sans](https://github.com/google/fonts/tree/main/ofl/notosans),
[Phosphor Icons](https://github.com/phosphor-icons/homepage), and
[milsymbol](https://github.com/spatialillusions/milsymbol/tree/v3.0.3).

The vehicle SVG sprite sheets under `crates/felrax-core/assets/vehicle_models/`
are Felrax-authored application artwork. Their development used public vehicle
references; the repository does not include ATAK vehicle model archives.
