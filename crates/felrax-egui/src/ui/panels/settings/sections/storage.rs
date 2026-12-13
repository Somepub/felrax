use super::super::collapsible_card;
use super::super::{
    BUTTON_H, ComponentButtons, ComponentRows, Id, S8, S12, SECTION_STORAGE, SettingsPanel, Ui,
    UiIcon, UiTheme, vec2,
};
use felrax_core::profile::LocalProfile;

impl SettingsPanel {
    pub(super) fn show_storage_section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        profile: &mut LocalProfile,
        section_mask: u8,
        clear_local_objects_clicked: &mut bool,
        server_replay_cache_change: &mut Option<bool>,
    ) -> u8 {
        let mut open_sections = section_mask;
        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_STORAGE,
            UiIcon::Local,
            "LOCAL STORAGE",
            |ui| {
                if !self.profile_store.is_hosted_view() {
                    let mut cache_enabled = profile.settings.server_replay_cache_enabled;
                    if ComponentRows::toggle_card(
                        ui,
                        theme,
                        "Server replay cache",
                        "Remember server history progress for faster startup",
                        &mut cache_enabled,
                        58.0,
                        false,
                    ) {
                        *server_replay_cache_change = Some(cache_enabled);
                    }
                    ui.add_space(S12);
                }

                let (_, button_rect) = ui.allocate_space(vec2(ui.available_width(), BUTTON_H));
                if ComponentButtons::danger_button(
                    ui,
                    button_rect,
                    theme,
                    "Clear stored map objects",
                    Id::unique("settings_clear_local_map_objects"),
                ) {
                    *clear_local_objects_clicked = true;
                }
                ui.add_space(S8);
                let (_, button_rect) = ui.allocate_space(vec2(ui.available_width(), BUTTON_H));
                if ComponentButtons::danger_button(
                    ui,
                    button_rect,
                    theme,
                    "Delete chat history",
                    Id::unique("settings_clear_chat"),
                ) {
                    self.confirm_clear_chat_history = true;
                }
                ui.add_space(S8);
                let (_, button_rect) = ui.allocate_space(vec2(ui.available_width(), BUTTON_H));
                if ComponentButtons::danger_button(
                    ui,
                    button_rect,
                    theme,
                    "Delete downloaded tiles",
                    Id::unique("settings_clear_tiles"),
                ) {
                    self.confirm_clear_tile_cache = true;
                }
                ui.add_space(S8);
                let (_, button_rect) = ui.allocate_space(vec2(ui.available_width(), BUTTON_H));
                if ComponentButtons::danger_button(
                    ui,
                    button_rect,
                    theme,
                    "Delete local profile",
                    Id::unique("settings_reset_profile"),
                ) {
                    self.confirm_reset_profile = true;
                }
                ui.add_space(S12);
                let (_, button_rect) = ui.allocate_space(vec2(ui.available_width(), BUTTON_H));
                if ComponentButtons::danger_button(
                    ui,
                    button_rect,
                    theme,
                    "Delete all local data",
                    Id::unique("settings_delete_all_local_data"),
                ) {
                    self.confirm_delete_all_local_data = true;
                }
            },
        );
        open_sections
    }
}
