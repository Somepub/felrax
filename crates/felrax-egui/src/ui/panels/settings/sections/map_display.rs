use super::super::collapsible_card;
use super::super::{
    CoordinateFormat, FS, RichText, S4, S6, S8, S12, SECTION_MAP, SettingsPanel, TileCacheLimit,
    Ui, UiIcon, UiTheme,
};
use super::location::{
    LocationOptionState, coordinate_format_badge, coordinate_format_description,
    coordinate_format_title, location_option_card,
};
use super::setting_toggle_card;
use felrax_core::profile::LocalProfile;

impl SettingsPanel {
    pub(super) fn show_map_section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        profile: &mut LocalProfile,
        section_mask: u8,
    ) -> (bool, u8) {
        let mut open_sections = section_mask;
        let mut changed = false;
        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_MAP,
            UiIcon::Map,
            "MAP DISPLAY",
            |ui| {
                let active_count = [
                    profile.settings.show_map_controls,
                    profile.settings.show_info_overlay,
                    profile.settings.show_scale_bar,
                    profile.settings.show_map_grid,
                    profile.settings.hide_overlapping_map_objects,
                    profile.settings.show_favorites,
                    profile.settings.show_fps_widget,
                    profile.settings.confirm_map_object_delete,
                ]
                .into_iter()
                .filter(|value| *value)
                .count();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} active", active_count))
                            .size(10.0)
                            .color(theme.text_muted),
                    );
                });
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Map controls",
                    "Show zoom and map action controls",
                    &mut profile.settings.show_map_controls,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Callsign and coordinates",
                    "Display identity and position labels",
                    &mut profile.settings.show_info_overlay,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Scale bar",
                    "Show distance scale at the map edge",
                    &mut profile.settings.show_scale_bar,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Grid lines",
                    "Overlay a coordinate reference grid",
                    &mut profile.settings.show_map_grid,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Hide overlapping objects",
                    "Hide ordinary map objects behind priority markers",
                    &mut profile.settings.hide_overlapping_map_objects,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Favorites widget",
                    "Keep pinned map objects within reach",
                    &mut profile.settings.show_favorites,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Performance overlay",
                    "Rates UI and map speed by how many milliseconds each update takes",
                    &mut profile.settings.show_fps_widget,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Confirm before deleting",
                    "Ask before removing map objects",
                    &mut profile.settings.confirm_map_object_delete,
                );
                ui.add_space(S12);
                ui.label(
                    RichText::new("Coordinate format")
                        .size(FS)
                        .strong()
                        .color(theme.text),
                );
                ui.add_space(S6);
                let formats = CoordinateFormat::ALL;
                let format_width = ((ui.available_width() - S8) / 2.0).max(120.0);
                for row in formats.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = S8;
                        for format in row {
                            if location_option_card(
                                ui,
                                theme,
                                LocationOptionState {
                                    width: format_width,
                                    selected: profile.settings.coordinate_format == *format,
                                    enabled: true,
                                    title: coordinate_format_title(*format),
                                    subtitle: coordinate_format_description(*format),
                                    badge: coordinate_format_badge(*format),
                                },
                            ) && profile.settings.coordinate_format != *format
                            {
                                profile.settings.coordinate_format = *format;
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(S8);
                }

                ui.add_space(S4);
                ui.label(
                    RichText::new("Tile cache")
                        .size(FS)
                        .strong()
                        .color(theme.text),
                );
                ui.add_space(S6);
                let cache_width = ((ui.available_width() - S8) / 2.0).max(120.0);
                for row in TileCacheLimit::ALL.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = S8;
                        for limit in row {
                            let description = match limit {
                                TileCacheLimit::Unlimited => "No storage limit",
                                TileCacheLimit::Mb256 => "Small device cache",
                                TileCacheLimit::Mb500 => "Balanced offline cache",
                                TileCacheLimit::Gb1 => "Large offline cache",
                            };
                            if location_option_card(
                                ui,
                                theme,
                                LocationOptionState {
                                    width: cache_width,
                                    selected: profile.settings.tile_cache_limit == *limit,
                                    enabled: true,
                                    title: limit.label(),
                                    subtitle: description,
                                    badge: "CACHE",
                                },
                            ) && profile.settings.tile_cache_limit != *limit
                            {
                                profile.settings.tile_cache_limit = *limit;
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(S8);
                }
            },
        );
        (changed, open_sections)
    }
}
