use eframe::egui::{
    self, Align, Align2, DragValue, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea,
    Stroke, Ui, UiBuilder, pos2, vec2,
};

use felrax_core::profile::{LocationSource, ReportingRate};

#[cfg(target_os = "android")]
use felrax_core::profile::ScreenOrientation;

#[cfg(target_os = "android")]
use felrax_core::util::orientation::set_orientation;

use super::widgets::{
    card, danger_button, enabled_toggle, paint_icon, primary_button, secondary_button,
    section_header, select_row, styled_combo, text_input,
};
use super::{SettingsColors, SettingsIcon};

impl super::SettingsPanel {
    pub(super) fn show_header(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, colors.header);
        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, colors.border_soft),
        );

        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 21.0),
            vec2(34.0, 34.0),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, 8.0, colors.primary_soft);

        header_ui.painter().rect_stroke(
            icon_rect,
            8.0,
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );

        paint_icon(
            &header_ui,
            icon_rect.center(),
            SettingsIcon::Settings,
            colors.text,
            16.0,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 30.0),
            Align2::LEFT_CENTER,
            "Settings",
            FontId::proportional(15.0),
            colors.text,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 49.0),
            Align2::LEFT_CENTER,
            "Device & reporting",
            FontId::proportional(12.0),
            colors.text_muted,
        );

        let close_rect = Rect::from_min_size(
            pos2(rect.right() - 94.0, rect.top() + 22.0),
            vec2(78.0, 32.0),
        );

        if danger_button(
            &header_ui,
            close_rect,
            colors,
            "Close",
            Id::new("settings_panel_close"),
        ) {
            self.menu_state.write().show_settings = false;
        }
    }

    pub(super) fn show_body(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(rect, 0.0, colors.bg);

        Frame::new()
            .fill(colors.bg)
            .inner_margin(Margin {
                left: 16,
                right: 24,
                top: 18,
                bottom: 18,
            })
            .show(&mut body_ui, |ui| {
                let body_width = (rect.width() - 40.0).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                ScrollArea::vertical()
                    .id_salt("settings_panel_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        let mut changed = false;
                        let profile_handle = self.profile_store.profile();
                        let mut profile = profile_handle.write();

                        card(ui, colors, |ui| {
                            section_header(ui, colors, SettingsIcon::Radio, "DEVICE");
                            ui.add_space(14.0);

                            ui.label(
                                RichText::new("Callsign")
                                    .size(12.0)
                                    .color(colors.text_muted),
                            );

                            ui.add_space(6.0);

                            changed |= text_input(
                                ui,
                                colors,
                                "settings.callsign",
                                &mut profile.identity.callsign,
                                "e.g. Echo18",
                            );
                        });

                        ui.add_space(18.0);

                        card(ui, colors, |ui| {
                            section_header(ui, colors, SettingsIcon::MapPin, "LOCATION REPORTING");
                            ui.add_space(14.0);

                            changed |= enabled_toggle(
                                ui,
                                colors,
                                "Enabled",
                                &mut profile.settings.location_enabled,
                            );

                            ui.add_space(16.0);

                            let enabled = profile.settings.location_enabled;

                            ui.add_enabled_ui(enabled, |ui| {
                                let before_source = profile.settings.location_source;

                                select_row(ui, colors, "Source", |ui| {
                                    styled_combo(
                                        ui,
                                        "settings.source",
                                        profile.settings.location_source.label(),
                                        colors,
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

                                ui.add_space(12.0);

                                let before_rate = profile.settings.reporting_rate;

                                select_row(ui, colors, "Rate", |ui| {
                                    styled_combo(
                                        ui,
                                        "settings.rate",
                                        profile.settings.reporting_rate.label(),
                                        colors,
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
                                    ui.add_space(12.0);

                                    select_row(ui, colors, "Interval", |ui| {
                                        let response = ui.add_sized(
                                            [180.0, 34.0],
                                            DragValue::new(
                                                &mut profile.settings.manual_interval_seconds,
                                            )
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
                            ui.add_space(18.0);

                            card(ui, colors, |ui| {
                                section_header(ui, colors, SettingsIcon::Settings, "DISPLAY");
                                ui.add_space(14.0);

                                let before = profile.settings.screen_orientation;

                                select_row(ui, colors, "Orientation", |ui| {
                                    styled_combo(
                                        ui,
                                        "settings.orientation",
                                        profile.settings.screen_orientation.label(),
                                        colors,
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
                            drop(profile);
                            self.profile_store.save();
                        }
                    });
            });
    }

    pub(super) fn show_footer(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let footer_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center)),
        );

        footer_ui.painter().rect_filled(rect, 0.0, colors.header);
        footer_ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, colors.border_soft),
        );

        let reset_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 14.0),
            vec2(82.0, 36.0),
        );

        if secondary_button(
            &footer_ui,
            reset_rect,
            colors,
            "Reset",
            Id::new("settings_panel_reset"),
        ) {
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

            drop(profile);
            self.profile_store.save();
        }

        let save_rect = Rect::from_min_size(
            pos2(rect.right() - 104.0, rect.top() + 14.0),
            vec2(88.0, 36.0),
        );

        if primary_button(
            &footer_ui,
            save_rect,
            colors,
            "Save",
            Id::new("settings_panel_save"),
        ) {
            self.profile_store.save();
            self.menu_state.write().show_settings = false;
        }
    }
}
