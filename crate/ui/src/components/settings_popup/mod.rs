use eframe::egui::{Align2, Area, ComboBox, Frame, Id, Ui};
use felrax_core::device::{Device, LocationSource, ReportingRate};
use felrax_core::gps::apply_settings;

use crate::{components::UiStateHandle, label_input, label_number_input};

pub struct SettingsPopup {
    menu_state: UiStateHandle,
}

impl SettingsPopup {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self { menu_state }
    }

    pub fn show(&self, ui: &mut Ui, device: &mut Device) {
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

                    if ui.button("aoe* Close").clicked() {
                        self.menu_state.write().show_settings = false;
                    }

                    ui.separator();
                    ui.label("Device");

                    if label_input!(ui, "settings.callsign", "Callsign", &mut device.callsign) {
                        changed = true;
                    }

                    ui.separator();
                    ui.label("Location reporting");

                    if ui
                        .checkbox(&mut device.location_enabled, "Enabled")
                        .changed()
                    {
                        changed = true;
                    }

                    ui.add_enabled_ui(device.location_enabled, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Source:");
                            let before = device.location_source;
                            ComboBox::from_id_salt("settings.source")
                                .selected_text(device.location_source.label())
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut device.location_source,
                                        LocationSource::Auto,
                                        LocationSource::Auto.label(),
                                    );
                                    ui.selectable_value(
                                        &mut device.location_source,
                                        LocationSource::GpsOnly,
                                        LocationSource::GpsOnly.label(),
                                    );
                                    ui.selectable_value(
                                        &mut device.location_source,
                                        LocationSource::NetworkOnly,
                                        LocationSource::NetworkOnly.label(),
                                    );
                                });
                            if device.location_source != before {
                                changed = true;
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.label("Rate:");
                            let before = device.reporting_rate;
                            ComboBox::from_id_salt("settings.rate")
                                .selected_text(device.reporting_rate.label())
                                .show_ui(ui, |ui| {
                                    for &rate in ReportingRate::ALL {
                                        ui.selectable_value(
                                            &mut device.reporting_rate,
                                            rate,
                                            rate.label(),
                                        );
                                    }
                                });
                            if device.reporting_rate != before {
                                changed = true;
                            }
                        });

                        if device.reporting_rate == ReportingRate::Manual {
                            if label_number_input!(
                                ui,
                                "settings.manual_interval",
                                "Interval (s):",
                                &mut device.manual_interval_seconds,
                                5,
                                3600
                            ) {
                                changed = true;
                            }
                        }
                    });

                    #[cfg(target_os = "android")]
                    {
                        use felrax_core::device::ScreenOrientation;
                        use felrax_core::util::orientation::set_orientation;

                        ui.separator();
                        ui.label("Display");

                        let before = device.screen_orientation;
                        ui.horizontal(|ui| {
                            ui.label("Orientation:");
                            ComboBox::from_id_salt("settings.orientation")
                                .selected_text(device.screen_orientation.label())
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut device.screen_orientation,
                                        ScreenOrientation::Auto,
                                        ScreenOrientation::Auto.label(),
                                    );
                                    ui.selectable_value(
                                        &mut device.screen_orientation,
                                        ScreenOrientation::Landscape,
                                        ScreenOrientation::Landscape.label(),
                                    );
                                    ui.selectable_value(
                                        &mut device.screen_orientation,
                                        ScreenOrientation::Portrait,
                                        ScreenOrientation::Portrait.label(),
                                    );
                                });
                        });

                        if device.screen_orientation != before {
                            changed = true;
                            set_orientation(device.screen_orientation);
                        }
                    }

                    if changed {
                        device.save();

                        let interval_ms = device
                            .reporting_rate
                            .interval_seconds(device.manual_interval_seconds)
                            as i64
                            * 1000;

                        let source = match device.location_source {
                            LocationSource::Auto => 0,
                            LocationSource::GpsOnly => 1,
                            LocationSource::NetworkOnly => 2,
                        };

                        apply_settings(device.location_enabled, interval_ms, source);
                    }
                });
            });
    }
}
