use super::super::{
    BUTTON_H, ComponentButtons, ComponentInputs, FS, Id, Rect, RichText, S6, S16, SECTION_DEVICE,
    SettingsPanel, TextInputSpec, Ui, UiIcon, UiTheme, pos2, vec2,
};
use super::super::{collapsible_card, collapsible_subsection};
use super::pli::pli_symbol_settings;
use eframe::egui::Sense;
use felrax_core::profile::LocalProfile;

impl SettingsPanel {
    pub(super) fn show_general_section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        profile: &mut LocalProfile,
        section_mask: u8,
    ) -> (bool, bool, u8) {
        let mut open_sections = section_mask;
        let mut changed = false;
        let callsign_draft = &mut self.callsign_draft;
        let pli_icon_search = &mut self.pli_icon_search;
        let pli_vehicle_search = &mut self.pli_vehicle_search;
        let pli_settings_open = &mut self.pli_settings_open;
        let mut callsign_saved = false;

        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_DEVICE,
            UiIcon::Radio,
            "GENERAL",
            |ui| {
                ui.label(RichText::new("Callsign").size(FS).color(theme.text_muted));

                ui.add_space(S6);

                let draft = callsign_draft.get_or_insert_with(|| profile.identity.callsign.clone());

                ComponentInputs::text_input(
                    ui,
                    theme,
                    TextInputSpec::text("settings.callsign", "e.g. Echo18"),
                    draft,
                );

                let trimmed = draft.trim().to_owned();
                if trimmed != profile.identity.callsign {
                    ui.add_space(S6);

                    let (row, _) = ui
                        .allocate_exact_size(vec2(ui.available_width(), BUTTON_H), Sense::hover());
                    let half = (row.width() - S6) * 0.5;
                    let save_rect = Rect::from_min_size(row.min, vec2(half, row.height()));
                    let revert_rect = Rect::from_min_size(
                        pos2(row.min.x + half + S6, row.min.y),
                        vec2(half, row.height()),
                    );

                    let can_save = !trimmed.is_empty();
                    if can_save
                        && ComponentButtons::primary_button(
                            ui,
                            save_rect,
                            theme,
                            "Save",
                            Id::unique("settings_callsign_save"),
                        )
                    {
                        profile.identity.callsign = trimmed.clone();
                        let own_uid = profile.identity.uid.clone();
                        for group in profile.groups.entries.values_mut() {
                            if let Some(member) = group.members.get_mut(&own_uid) {
                                member.display_name.clone_from(&trimmed);
                            }
                        }
                        callsign_saved = true;
                    }

                    if ComponentButtons::secondary_button(
                        ui,
                        revert_rect,
                        theme,
                        "Revert",
                        Id::unique("settings_callsign_revert"),
                    ) {
                        draft.clone_from(&profile.identity.callsign);
                    }
                }

                ui.add_space(S16);
                collapsible_subsection(
                    ui,
                    theme,
                    pli_settings_open,
                    UiIcon::MapPin,
                    "PLI SYMBOL",
                    profile.settings.pli_symbol.style.label(),
                    |ui| {
                        changed |= pli_symbol_settings(
                            ui,
                            theme,
                            &mut profile.settings.pli_symbol,
                            pli_icon_search,
                            pli_vehicle_search,
                        );
                    },
                );
            },
        );

        if callsign_saved {
            self.callsign_draft = None;
            changed = true;
        }
        (changed, callsign_saved, open_sections)
    }
}
