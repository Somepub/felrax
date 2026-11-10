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
            .subtitle("App details, help, and credits")
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| {
                ComponentLayout::card(ui, theme, |ui| {
                    ui.label(RichText::new("Felrax").size(24.0).strong().color(theme.text));
                    ui.add_space(6.0);
                    body(ui, theme, "Share locations, messages, and map objects with your groups.");
                    ui.add_space(8.0);
                    body(ui, theme, "Use online or downloaded maps, mark places, draw on the map, and follow group members. Connect through Felrax servers or a configured TAK server.");
                });
                ui.add_space(16.0);

                ComponentLayout::section_title(ui, theme, "App details");
                ui.add_space(8.0);
                ComponentLayout::card(ui, theme, |ui| {
                    detail(ui, theme, "Version", env!("CARGO_PKG_VERSION"));
                    detail(ui, theme, "Platform", std::env::consts::OS);
                    detail(ui, theme, "Architecture", std::env::consts::ARCH);
                    ui.add_space(10.0);
                    let copied_id = Id::unique("about_details_copied_until");
                    let now = ui.input(|input| input.time);
                    let copied = ui.ctx().data(|data| {
                        data.get_temp::<f64>(copied_id).is_some_and(|until| now < until)
                    });
                    if ComponentButtons::action_button(
                        ui, theme, if copied { "Copied" } else { "Copy app details" },
                        Id::unique("about_copy_details"), ButtonVariant::Secondary,
                        ButtonContent::IconLeading(if copied { UiIcon::Check } else { UiIcon::Copy }),
                        ButtonSize::Regular, true,
                    ) {
                        ui.ctx().copy_text(format!(
                            "Felrax {}\nPlatform: {}\nArchitecture: {}",
                            env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH,
                        ));
                        ui.ctx().data_mut(|data| data.insert_temp(copied_id, now + 2.0));
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
                    }
                });
                ui.add_space(16.0);

                ComponentLayout::section_title(ui, theme, "Help and feedback");
                ui.add_space(8.0);
                ComponentLayout::card(ui, theme, |ui| {
                    body(ui, theme, "The Codex guide explains maps, groups, location sharing, and server connections.");
                    ui.add_space(10.0);
                    open_guide = ComponentButtons::action_button(
                        ui, theme, "Open Codex guide", Id::unique("about_open_guide"),
                        ButtonVariant::Secondary, ButtonContent::IconLeading(UiIcon::Info),
                        ButtonSize::Regular, true,
                    );
                    ui.add_space(12.0);
                    ui.hyperlink_to(
                        RichText::new("Email Felrax support").color(theme.primary),
                        "mailto:info@felrax.app?subject=Felrax%20support",
                    );
                    body(ui, theme, "For a bug report, include your app details, what you expected, and the steps that caused the problem.");
                    ui.add_space(8.0);
                    ui.hyperlink_to(
                        RichText::new("Felrax website").color(theme.primary),
                        "https://felrax.app",
                    );
                });
                ui.add_space(16.0);

                ComponentLayout::section_title(ui, theme, "Maps and connectivity");
                ui.add_space(8.0);
                body(ui, theme, "For use without internet access, download the maps you need before leaving coverage. Sharing locations and messages still requires a connection to the people or server you use.");
                ui.add_space(16.0);

                ui.collapsing(RichText::new("Credits and licenses").color(theme.text), |ui| {
                    body(ui, theme, "Felrax uses third-party software, including egui / eframe for the interface, Galileo for the map, and Phosphor for interface icons.");
                    ui.add_space(8.0);
                    body(ui, theme, "Felrax uses egui / eframe for its interface, Galileo for maps, and Phosphor icons. For licensing questions, email info@felrax.app.");
                    ui.hyperlink_to(
                        RichText::new("Email info@felrax.app").color(theme.primary),
                        "mailto:info@felrax.app?subject=Felrax%20licensing",
                    );
                });
                ui.add_space(16.0);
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

fn detail(ui: &mut Ui, theme: UiTheme, label: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{label}:")).color(theme.text_muted));
        ui.label(RichText::new(value).strong().color(theme.text));
    });
}
