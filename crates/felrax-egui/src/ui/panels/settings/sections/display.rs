use super::super::SettingsPanel;
#[cfg(target_os = "android")]
use super::super::{S8, S18, SECTION_DISPLAY, Ui, UiIcon, UiTheme, collapsible_card};
#[cfg(target_os = "android")]
use super::location::{LocationOptionState, location_option_card};
#[cfg(target_os = "android")]
use super::setting_toggle_card;
#[cfg(target_os = "android")]
use felrax_core::profile::LocalProfile;
#[cfg(target_os = "android")]
use felrax_core::{platform::orientation::set_orientation, profile::ScreenOrientation};

impl SettingsPanel {
    #[cfg(target_os = "android")]
    pub(super) fn show_display_section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        profile: &mut LocalProfile,
        section_mask: u8,
    ) -> (bool, u8) {
        let mut open_sections = section_mask;
        let mut changed = false;
        #[cfg(target_os = "android")]
        {
            ui.add_space(S18);

            collapsible_card(
                ui,
                theme,
                &mut open_sections,
                SECTION_DISPLAY,
                UiIcon::Settings,
                "DISPLAY",
                |ui| {
                    let before = profile.settings.screen_orientation;

                    let orientations = [
                        (ScreenOrientation::Auto, "Follow device rotation", "AUTO"),
                        (ScreenOrientation::Landscape, "Keep the map wide", "WIDE"),
                        (ScreenOrientation::Portrait, "Keep the map upright", "TALL"),
                    ];
                    let width = ((ui.available_width() - S8) / 2.0).max(120.0);
                    for row in orientations.chunks(2) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = S8;
                            for (orientation, description, badge) in row {
                                if location_option_card(
                                    ui,
                                    theme,
                                    LocationOptionState {
                                        width,
                                        selected: profile.settings.screen_orientation
                                            == *orientation,
                                        enabled: true,
                                        title: orientation.label(),
                                        subtitle: description,
                                        badge,
                                    },
                                ) {
                                    profile.settings.screen_orientation = *orientation;
                                }
                            }
                        });
                        ui.add_space(S8);
                    }

                    if profile.settings.screen_orientation != before {
                        changed = true;
                        set_orientation(profile.settings.screen_orientation);
                    }

                    if !self.profile_store.is_hosted_view() {
                        ui.add_space(S8);
                        changed |= setting_toggle_card(
                            ui,
                            theme,
                            "Map edge-to-edge",
                            "Extend the map beneath system bars",
                            &mut profile.settings.edge_to_edge_map,
                        );
                    }
                },
            );
        }
        (changed, open_sections)
    }
}
