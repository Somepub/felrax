use crate::ui::{
    components::{PanelShell, UiIcon},
    state::UiStateHandle,
};
use eframe::egui::{RichText, Ui};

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
            .subtitle("Release and security information")
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| {
                ui.label(
                    RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .strong()
                        .color(theme.text),
                );
                ui.label(
                    RichText::new("Protocol version 1 · Encrypted profile storage")
                        .color(theme.text_muted),
                );
            });
        if response.close_clicked {
            self.menu_state.write().show_about = false;
        }
    }
}
