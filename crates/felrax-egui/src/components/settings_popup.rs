use eframe::egui::{Align2, Area, ComboBox, Frame, Id, Ui};
use felrax_core::profile::{LocationSource, ProfileStoreHandle, ReportingRate, ScreenOrientation};

use crate::{components::UiStateHandle, label_input, label_number_input};

pub struct SettingsPopup {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
}

impl SettingsPopup {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_settings {
            return;
        }

        Area::new(Id::new("settings_popup"))
            .movable(true)
            .default_width(350.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    let mut changed = false;
                    let profile_handle = self.profile_store.profile();
                    let mut profile = profile_handle.write();

                    if ui.button("Close").clicked() {
                        self.menu_state.write().show_settings = false;
                    }

                    ui.separator();
                    ui.label("Device");

                    if label_input!(
                        ui,
                        "settings.callsign",
                        "Callsign",
                        &mut profile.identity.callsign
                    ) {
                        changed = true;
                    }

                    ui.separator();
                    ui.label("Location reporting");

                    if ui
                        .checkbox(&mut profile.settings.location_enabled, "Enabled")
                        .changed()
                    {
                        changed = true;
                    }

                    ui.add_enabled_ui(profile.settings.location_enabled, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Source:");

                            let before = profile.settings.location_source;

                            ComboBox::from_id_salt("settings.source")
                                .selected_text(profile.settings.location_source.label())
                                .show_ui(ui, |ui| {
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
                                });

                            if profile.settings.location_source != before {
                                changed = true;
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.label("Rate:");

                            let before = profile.settings.reporting_rate;

                            ComboBox::from_id_salt("settings.rate")
                                .selected_text(profile.settings.reporting_rate.label())
                                .show_ui(ui, |ui| {
                                    for &rate in ReportingRate::ALL {
                                        ui.selectable_value(
                                            &mut profile.settings.reporting_rate,
                                            rate,
                                            rate.label(),
                                        );
                                    }
                                });

                            if profile.settings.reporting_rate != before {
                                changed = true;
                            }
                        });

                        if profile.settings.reporting_rate == ReportingRate::Manual {
                            if label_number_input!(
                                ui,
                                "settings.manual_interval",
                                "Interval (s):",
                                &mut profile.settings.manual_interval_seconds,
                                5,
                                3600
                            ) {
                                changed = true;
                            }
                        }
                    });

                    #[cfg(target_os = "android")]
                    {
                        use felrax_core::util::orientation::set_orientation;

                        ui.separator();
                        ui.label("Display");

                        let before = profile.settings.screen_orientation;

                        ui.horizontal(|ui| {
                            ui.label("Orientation:");

                            ComboBox::from_id_salt("settings.orientation")
                                .selected_text(profile.settings.screen_orientation.label())
                                .show_ui(ui, |ui| {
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
                                });
                        });

                        if profile.settings.screen_orientation != before {
                            changed = true;
                            set_orientation(profile.settings.screen_orientation);
                        }
                    }

                    if changed {
                        #[cfg(target_os = "android")]
                        {
                            let interval_ms = profile
                                .settings
                                .reporting_rate
                                .interval_seconds(profile.settings.manual_interval_seconds)
                                as u32
                                * 1000;

                            let source = match profile.settings.location_source {
                                LocationSource::Auto => 0,
                                LocationSource::GpsOnly => 1,
                                LocationSource::NetworkOnly => 2,
                            };

                            self.profile_store.edit(|profile| {
                                profile.settings.manual_interval_seconds = interval_ms / 1000;

                                profile.settings.location_source = match source {
                                    0 => LocationSource::Auto,
                                    1 => LocationSource::GpsOnly,
                                    2 => LocationSource::NetworkOnly,
                                    _ => profile.settings.location_source,
                                };
                            });
                        }

                        drop(profile);
                        self.profile_store.save();
                    }
                });
            });
    }
}
