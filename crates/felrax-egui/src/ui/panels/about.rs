//! Application information panel for application panels.

use crate::ui::{
    components::{ComponentLayout, PanelShell, UiIcon, UiTheme},
    state::UiStateHandle,
};
use eframe::egui::{RichText, Ui};
use std::env::consts::{ARCH, OS};

pub struct AboutPanel {
    menu_state: UiStateHandle,
}

impl AboutPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self { menu_state }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_about {
            return;
        }
        let response = PanelShell::new("about_panel")
            .title("About Felrax")
            .subtitle("Version, credits, and contact")
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| {
                ComponentLayout::card(ui, theme, |ui| {
                    ui.label(RichText::new("Felrax").size(24.0).strong().color(theme.text));
                    ui.add_space(8.0);
                    detail(ui, theme, "Version", env!("CARGO_PKG_VERSION"));
                    detail(ui, theme, "Platform", if cfg!(target_arch = "wasm32") { "Web" } else { OS });
                    detail(ui, theme, "Architecture", ARCH);
                    ui.add_space(8.0);
                    ui.hyperlink_to(
                        RichText::new("Privacy policy").color(theme.primary),
                        "https://felrax.app/privacy-policy",
                    );
                });
                ui.add_space(16.0);

                ui.collapsing(RichText::new("Map sources").color(theme.text), |ui| {
                    ui.hyperlink_to(RichText::new("OpenStreetMap").color(theme.primary), "https://www.openstreetmap.org/copyright");
                    body(ui, theme, "© OpenStreetMap contributors. Map data is available under the Open Database License (ODbL).");
                    ui.add_space(8.0);
                    ui.hyperlink_to(RichText::new("OpenFreeMap").color(theme.primary), "https://openfreemap.org/");
                    body(ui, theme, "Worldwide street maps using OpenMapTiles and OpenStreetMap data. Also provides the roads and place names shown in NASA Hybrid.");
                    ui.hyperlink_to(RichText::new("© OpenMapTiles").color(theme.primary), "https://openmaptiles.org/");
                    ui.add_space(8.0);
                    ui.hyperlink_to(RichText::new("NASA Global Imagery Browse Services").color(theme.primary), "https://nasa-gibs.github.io/gibs-api-docs/");
                    body(ui, theme, "We acknowledge the use of imagery provided by services from NASA's Global Imagery Browse Services (GIBS), part of NASA's Earth Science Data and Information System (ESDIS).");
                    body(ui, theme, "NASA Satellite and NASA Hybrid use MODIS Terra true-color overview imagery, with a source resolution of approximately 250 metres. The app requests imagery from two days earlier to allow processing time. Coverage can still have gaps or clouds.");
                });
                ui.add_space(16.0);

                license_notice(
                    ui,
                    theme,
                    "Felrax",
                    "GNU Affero General Public License v3.0 only",
                    "Copyright © 2026 Felrax contributors. You may use, modify and redistribute Felrax under the AGPLv3. Felrax comes without warranty.",
                    include_str!("../../../../../LICENSE"),
                );
                ui.hyperlink_to("Felrax source code", "https://github.com/Somepub/felrax");
                ui.add_space(16.0);

                ui.collapsing(RichText::new("Third-party notices").color(theme.text), |ui| {
                    license_notice(ui, theme, "Iroh 1.4.1", "MIT",
                        "Peer-to-peer QUIC networking. Felrax uses Iroh's MIT license option.",
                        include_str!("../../../../../third_party_licenses/Iroh-MIT.txt"));
                    license_notice(ui, theme, "Iroh-derived socket code", "BSD 3-Clause",
                        "Socket code in Iroh derived from Tailscale. Copyright 2020 Tailscale Inc. and contributors.",
                        include_str!("../../../../../third_party_licenses/Iroh-derived-sockets-BSD3.txt"));
                    license_notice(ui, theme, "libsrtp 0.1.0", "MIT",
                        "SRTP encryption, authentication, and replay protection for local RTP camera streams.",
                        include_str!("../../../../../third_party_licenses/libsrtp-MIT.txt"));
                    license_notice(ui, theme, "Galileo (Felrax-modified fork)", "MIT",
                        "Originally developed by The GeoRust Project Developers. Felrax distributes its modified fork under the MIT license option.",
                        include_str!("../../../../../third_party_licenses/Galileo-MIT.txt"));
                    license_notice(ui, theme, "Noto Sans", "SIL Open Font License 1.1",
                        "Regular and bold fonts. Copyright 2022 The Noto Project Authors.",
                        include_str!("../../../../../third_party_licenses/NotoSans-OFL.txt"));
                    license_notice(ui, theme, "Phosphor Icons", "MIT",
                        "Icon font. Copyright 2020 Phosphor Icons.",
                        include_str!("../../../../../third_party_licenses/Phosphor-MIT.txt"));
                    license_notice(ui, theme, "milsymbol 3.0.5", "MIT",
                        "Symbol artwork. Copyright 2017 Måns Beckman.",
                        include_str!("../../../../../third_party_licenses/milsymbol-3.0.5-MIT.txt"));
                    license_notice(ui, theme, "milstandard-e 0.2.14", "MIT",
                        "APP-06(E)(1) symbol and modifier tables.",
                        include_str!("../../../../../third_party_licenses/milstandard-e-MIT.txt"));
                    license_notice(ui, theme, "2525C-to-2525D SIDC crosswalk", "Apache-2.0 notice",
                        "Mapping data derived from Esri's joint-military-symbology-xml legacy crosswalk.",
                        include_str!("../../../../../third_party_licenses/Joint_Military_Symbology_XML.NOTICE.txt"));
                    license_notice(ui, theme, "Apache License 2.0", "Apache-2.0",
                        "License for the source mapping data referenced in the crosswalk notice.",
                        include_str!("../../../../../third_party_licenses/Joint_Military_Symbology_XML_Apache-2.0.txt"));
                    license_notice(ui, theme, "Tactical Graphics 4.12.0", "MIT",
                        "Reference-derived graphic templates and label styles.",
                        include_str!("../../../../../third_party_licenses/TacticalGraphics-MIT.txt"));
                    license_notice(ui, theme, "Tactical Graphics upstream notice", "Notice",
                        "Third-party attribution accompanying the reference data.",
                        include_str!("../../../../../third_party_licenses/TacticalGraphics-NOTICE.txt"));
                });
                ui.add_space(16.0);
                ComponentLayout::section_title(ui, theme, "Author and contact");
                ui.add_space(8.0);
                ComponentLayout::card(ui, theme, |ui| {
                    ui.label(RichText::new("Somepub").strong().color(theme.text));
                    ui.add_space(8.0);
                    contact_link(ui, theme, "Email", "info@felrax.app", "mailto:info@felrax.app");
                    contact_link(ui, theme, "Email", "somepub@gmail.com", "mailto:somepub@gmail.com");
                    contact_link(ui, theme, "GitHub", "Somepub", "https://github.com/Somepub");
                    contact_link(ui, theme, "Website", "felrax.app", "https://felrax.app");
                });
            });
        if response.close_clicked {
            self.menu_state.write().show_about = false;
        }
    }
}

fn body(ui: &mut Ui, theme: UiTheme, text: &str) {
    ui.label(RichText::new(text).color(theme.text_muted));
}

fn license_notice(
    ui: &mut Ui,
    theme: UiTheme,
    name: &str,
    license: &str,
    description: &str,
    text: &str,
) {
    ui.collapsing(
        RichText::new(format!("{name} · {license}")).color(theme.text),
        |ui| {
            body(ui, theme, description);
            ui.add_space(8.0);
            ui.label(
                RichText::new(text.trim())
                    .size(12.0)
                    .color(theme.text_muted),
            );
        },
    );
}

fn detail(ui: &mut Ui, theme: UiTheme, label: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{label}:")).color(theme.text_muted));
        ui.label(RichText::new(value).strong().color(theme.text));
    });
}

fn contact_link(ui: &mut Ui, theme: UiTheme, label: &str, text: &str, url: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{label}:")).color(theme.text_muted));
        ui.hyperlink_to(RichText::new(text).color(theme.primary), url);
    });
}
