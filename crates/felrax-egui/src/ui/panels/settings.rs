use crate::ui::components::tokens::*;
use crate::ui::{
    components::{
        ComponentButtons, ComponentIcons, ComponentInputs, ComponentLayout, InputWidth, PanelShell,
        SectionHeader, TextInputSpec, UiIcon, UiTheme,
    },
    state::UiStateHandle,
};
use eframe::egui::{
    Align2, DragValue, FontId, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use felrax_core::profile::{LocationSource, ProfileStoreHandle, ReportingRate};
use felrax_core::platform::gps::GpsManager;
use std::sync::Arc;

#[cfg(target_os = "android")]
use felrax_core::profile::ScreenOrientation;

#[cfg(target_os = "android")]
use felrax_core::platform::orientation::set_orientation;

pub struct SettingsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
    gps: Option<Arc<GpsManager>>,
}

impl SettingsPanel {
    pub fn new(
        menu_state: UiStateHandle,
        profile_store: ProfileStoreHandle,
        gps: Option<Arc<GpsManager>>,
    ) -> Self {
        Self {
            menu_state,
            profile_store,
            gps,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_settings {
            return;
        }

        let mut reset_clicked = false;
        let mut save_clicked = false;

        let response = PanelShell::new("settings_panel")
            .title("Settings")
            .subtitle("Device & reporting")
            .icon(UiIcon::Settings)
            .show_with_footer(
                ui,
                |ui, theme| {
                    self.show_body(ui, theme);
                },
                |ui, theme| {
                    let (row_rect, _) = ui
                        .allocate_exact_size(vec2(ui.available_width(), BUTTON_H), Sense::hover());

                    let reset_rect = Rect::from_min_size(row_rect.left_top(), vec2(82.0, BUTTON_H));

                    if ComponentButtons::secondary_button(
                        ui,
                        reset_rect,
                        theme,
                        "Reset",
                        Id::new("settings_panel_reset"),
                    ) {
                        reset_clicked = true;
                    }

                    let save_rect = Rect::from_min_size(
                        pos2(row_rect.right() - 88.0, row_rect.top()),
                        vec2(88.0, BUTTON_H),
                    );

                    if ComponentButtons::primary_button(
                        ui,
                        save_rect,
                        theme,
                        "Save",
                        Id::new("settings_panel_save"),
                    ) {
                        save_clicked = true;
                    }
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_settings = false;
        }

        if reset_clicked {
            self.reset_settings();
        }

        if save_clicked {
            self.profile_store.save();
            self.menu_state.write().show_settings = false;
        }
    }

    fn show_body(&self, ui: &mut Ui, theme: UiTheme) {
        let mut changed = false;
        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();

        ComponentLayout::card(ui, theme, |ui| {
            ComponentLayout::section_header(
                ui,
                theme,
                SectionHeader {
                    icon: UiIcon::Radio,
                    title: "DEVICE",
                },
            );

            ui.add_space(S14);

            ui.label(RichText::new("Callsign").size(FS).color(theme.text_muted));

            ui.add_space(S6);

            changed |= ComponentInputs::text_input(
                ui,
                theme,
                TextInputSpec::text("settings.callsign", "e.g. Echo18"),
                &mut profile.identity.callsign,
            );
        });

        ui.add_space(S18);

        ComponentLayout::card(ui, theme, |ui| {
            ComponentLayout::section_header(
                ui,
                theme,
                SectionHeader {
                    icon: UiIcon::MapPin,
                    title: "LOCATION REPORTING",
                },
            );

            ui.add_space(S14);

            changed |= enabled_toggle(ui, theme, "Enabled", &mut profile.settings.location_enabled);

            ui.add_space(S16);

            let enabled = profile.settings.location_enabled;

            ui.add_enabled_ui(enabled, |ui| {
                let before_source = profile.settings.location_source;

                ComponentInputs::select_row(ui, theme, "Source", |ui| {
                    ComponentInputs::combo(
                        ui,
                        "settings.source",
                        profile.settings.location_source.label(),
                        InputWidth::Exact(180.0),
                        theme,
                        |ui| {
                            ui.selectable_value(
                                &mut profile.settings.location_source,
                                LocationSource::Auto,
                                LocationSource::Auto.label(),
                            );

                            ui.selectable_value(
                                &mut profile.settings.location_source,
                                LocationSource::GpsOnly,
                                LocationSource::GpsOnly.label(),
                            );

                            ui.selectable_value(
                                &mut profile.settings.location_source,
                                LocationSource::NetworkOnly,
                                LocationSource::NetworkOnly.label(),
                            );
                        },
                    );
                });

                if profile.settings.location_source != before_source {
                    changed = true;
                }

                ui.add_space(S12);

                let before_rate = profile.settings.reporting_rate;

                ComponentInputs::select_row(ui, theme, "Rate", |ui| {
                    ComponentInputs::combo(
                        ui,
                        "settings.rate",
                        profile.settings.reporting_rate.label(),
                        InputWidth::Exact(180.0),
                        theme,
                        |ui| {
                            for &rate in ReportingRate::ALL {
                                ui.selectable_value(
                                    &mut profile.settings.reporting_rate,
                                    rate,
                                    rate.label(),
                                );
                            }
                        },
                    );
                });

                if profile.settings.reporting_rate != before_rate {
                    changed = true;
                }

                if profile.settings.reporting_rate == ReportingRate::Manual {
                    ui.add_space(S12);

                    ComponentInputs::select_row(ui, theme, "Interval", |ui| {
                        let response = ui.add_sized(
                            [180.0, 34.0],
                            DragValue::new(&mut profile.settings.manual_interval_seconds)
                                .range(5..=3600)
                                .speed(1.0)
                                .suffix(" s"),
                        );

                        if response.changed() {
                            changed = true;
                        }
                    });
                }
            });
        });

        #[cfg(target_os = "android")]
        {
            ui.add_space(S18);

            ComponentLayout::card(ui, theme, |ui| {
                ComponentLayout::section_header(
                    ui,
                    theme,
                    SectionHeader {
                        icon: UiIcon::Settings,
                        title: "DISPLAY",
                    },
                );

                ui.add_space(S14);

                let before = profile.settings.screen_orientation;

                ComponentInputs::select_row(ui, theme, "Orientation", |ui| {
                    ComponentInputs::combo(
                        ui,
                        "settings.orientation",
                        profile.settings.screen_orientation.label(),
                        InputWidth::Exact(180.0),
                        theme,
                        |ui| {
                            ui.selectable_value(
                                &mut profile.settings.screen_orientation,
                                ScreenOrientation::Auto,
                                ScreenOrientation::Auto.label(),
                            );

                            ui.selectable_value(
                                &mut profile.settings.screen_orientation,
                                ScreenOrientation::Landscape,
                                ScreenOrientation::Landscape.label(),
                            );

                            ui.selectable_value(
                                &mut profile.settings.screen_orientation,
                                ScreenOrientation::Portrait,
                                ScreenOrientation::Portrait.label(),
                            );
                        },
                    );
                });

                if profile.settings.screen_orientation != before {
                    changed = true;
                    set_orientation(profile.settings.screen_orientation);
                }
            });
        }

        if changed {
            let location_settings = profile.settings.clone();

            drop(profile);

            self.apply_location_settings(&location_settings);

            self.profile_store.save();
        }
    }

    fn reset_settings(&self) {
        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();

        profile.settings.location_enabled = true;
        profile.settings.location_source = LocationSource::Auto;
        profile.settings.reporting_rate = ReportingRate::Default;
        profile.settings.manual_interval_seconds = 30;

        #[cfg(target_os = "android")]
        {
            profile.settings.screen_orientation = ScreenOrientation::Auto;
            set_orientation(ScreenOrientation::Auto);
        }

        let location_settings = profile.settings.clone();

        drop(profile);

        self.apply_location_settings(&location_settings);

        self.profile_store.save();
    }

    fn apply_location_settings(&self, settings: &felrax_core::profile::Settings) {
        let Some(gps) = &self.gps else {
            return;
        };
        let interval_ms = settings
            .reporting_rate
            .interval_seconds(settings.manual_interval_seconds) as i64
            * 1000;
        let source = match settings.location_source {
            LocationSource::Auto => 0,
            LocationSource::GpsOnly => 1,
            LocationSource::NetworkOnly => 2,
        };

        gps.apply_settings(settings.location_enabled, interval_ms, source);
    }
}

fn enabled_toggle(ui: &mut Ui, theme: UiTheme, label: &str, value: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());

    let box_rect = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - 10.0),
        vec2(ICON_CHIP, ICON_CHIP),
    );

    let fill = if *value { theme.primary } else { theme.input };

    let stroke = if *value {
        Stroke::new(SW, theme.primary)
    } else {
        Stroke::new(SW, theme.border)
    };

    ui.painter().rect_filled(box_rect, R5, fill);

    ui.painter()
        .rect_stroke(box_rect, R5, stroke, StrokeKind::Inside);

    if *value {
        ComponentIcons::paint(ui, box_rect.center(), UiIcon::Check, theme.primary_text, FS);
    }

    ui.painter().text(
        pos2(box_rect.right() + S10, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(FM),
        theme.text,
    );

    if response.clicked() {
        *value = !*value;
        return true;
    }

    false
}
