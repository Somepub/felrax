# Third-party notices

Felrax first-party source and artwork are covered by the root [LICENSE](LICENSE).
These notices identify bundled third-party components that retain separate
license terms.

| Component | Included content | License text |
| --- | --- | --- |
| Desktop and runtime | Earlier Apache-licensed contributions | [Apache 2.0](third_party_licenses/Joint_Military_Symbology_XML_Apache-2.0.txt) |
| Iroh 1.4.1 | Peer-to-peer QUIC networking crate; Felrax uses its MIT license option | [`third_party_licenses/Iroh-MIT.txt`](third_party_licenses/Iroh-MIT.txt) |
| Iroh-derived socket code | Socket code derived from Tailscale in Iroh's `src/socket/` | [`third_party_licenses/Iroh-derived-sockets-BSD3.txt`](third_party_licenses/Iroh-derived-sockets-BSD3.txt) |
| libsrtp 0.1.0 | SRTP packet protection for local RTP camera streams | [`third_party_licenses/libsrtp-MIT.txt`](third_party_licenses/libsrtp-MIT.txt) |
| Galileo (Felrax-modified fork) | Map engine source in `galileo/`, compiled into Felrax | [`third_party_licenses/Galileo-MIT.txt`](third_party_licenses/Galileo-MIT.txt) |
| Noto Sans | Regular and bold font files in `crates/felrax-core/assets/fonts/` | [`third_party_licenses/NotoSans-OFL.txt`](third_party_licenses/NotoSans-OFL.txt) |
| Phosphor Icons | `crates/felrax-core/assets/fonts/Phosphor.ttf` | [`third_party_licenses/Phosphor-MIT.txt`](third_party_licenses/Phosphor-MIT.txt) |
| milsymbol 3.0.5 | SVG symbol artwork packed into `crates/felrax-core/assets/milsymbol/milsymbol.json.gz` from `scripts/milsymbol/tables.json` | [`third_party_licenses/milsymbol-3.0.5-MIT.txt`](third_party_licenses/milsymbol-3.0.5-MIT.txt) |
| milstandard-e 0.2.14 | APP-06(E)(1) symbol and modifier tables in `scripts/milsymbol/tables.json` | [`third_party_licenses/milstandard-e-MIT.txt`](third_party_licenses/milstandard-e-MIT.txt) |
| Esri joint-military-symbology-xml crosswalk | 2525C-to-2525D SIDC mapping data in `crates/felrax-core/assets/milsymbol/2525c_to_2525d.json.gz`, generated from `scripts/milsymbol/2525c_to_2525d.json` | Apache-2.0; see the [derived-data notice](third_party_licenses/Joint_Military_Symbology_XML.NOTICE.txt) and [license text](third_party_licenses/Joint_Military_Symbology_XML_Apache-2.0.txt) |
| @zaes/tactical-graphics 4.12.0 | Reference-derived graphic templates and label styles in `crates/felrax-core/src/milgraphics/` | [MIT](third_party_licenses/TacticalGraphics-MIT.txt) and [upstream notice](third_party_licenses/TacticalGraphics-NOTICE.txt) |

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
