use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentLayout, PanelShell,
        UiIcon, UiTheme,
    },
    state::UiStateHandle,
};
use eframe::egui::{Id, RichText, Ui};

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
        let mut open_guide = false;
        let response = PanelShell::new("about_panel")
            .title("About Felrax")
            .subtitle("Version, credits, and contact")
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| {
                ComponentLayout::card(ui, theme, |ui| {
                    ui.label(RichText::new("Felrax").size(24.0).strong().color(theme.text));
                    ui.add_space(8.0);
                    detail(ui, theme, "Version", env!("CARGO_PKG_VERSION"));
                    detail(ui, theme, "Platform", std::env::consts::OS);
                    detail(ui, theme, "Architecture", std::env::consts::ARCH);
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

                ui.collapsing(RichText::new("Third-party notices").color(theme.text), |ui| {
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
                });
                ui.add_space(16.0);
                ComponentLayout::section_title(ui, theme, "Author and contact");
                ui.add_space(8.0);
                ComponentLayout::card(ui, theme, |ui| {
                    ui.label(RichText::new("Mallor Kingsepp").strong().color(theme.text));
                    ui.add_space(8.0);
                    contact_link(ui, theme, "Email", "info@felrax.app", "mailto:info@felrax.app");
                    contact_link(ui, theme, "Email", "somepub@gmail.com", "mailto:somepub@gmail.com");
                    contact_link(ui, theme, "GitHub", "Somepub", "https://github.com/Somepub");
                    contact_link(ui, theme, "Website", "felrax.app", "https://felrax.app");
                });
            });
        if open_guide {
            let mut menu = self.menu_state.write();
            menu.show_about = false;
            menu.show_codex = true;
        }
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
