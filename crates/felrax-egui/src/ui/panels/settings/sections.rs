use super::*;

impl SettingsPanel {
    pub(super) fn show_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        clear_local_objects_clicked: &mut bool,
    ) {
        let mut changed = false;
        let mut open_sections = self.open_sections;
        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();

        let callsign_draft = &mut self.callsign_draft;
        let mut callsign_saved = false;

        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_DEVICE,
            UiIcon::Radio,
            "DEVICE",
            |ui| {
                ui.label(RichText::new("Callsign").size(FS).color(theme.text_muted));

                ui.add_space(S6);

                let draft =
                    callsign_draft.get_or_insert_with(|| profile.identity.callsign.clone());

                ComponentInputs::text_input(
                    ui,
                    theme,
                    TextInputSpec::text("settings.callsign", "e.g. Echo18"),
                    draft,
                );

                let trimmed = draft.trim().to_owned();
                if trimmed != profile.identity.callsign {
                    ui.add_space(S6);

                    let (row, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), BUTTON_H),
                        Sense::hover(),
                    );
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
                            Id::new("settings_callsign_save"),
                        )
                    {
                        profile.identity.callsign = trimmed.clone();
                        callsign_saved = true;
                    }

                    if ComponentButtons::secondary_button(
                        ui,
                        revert_rect,
                        theme,
                        "Revert",
                        Id::new("settings_callsign_revert"),
                    ) {
                        draft.clone_from(&profile.identity.callsign);
                    }
                }
            },
        );

        if callsign_saved {
            self.callsign_draft = None;
            changed = true;
        }

        ui.add_space(S18);

        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_LOCATION,
            UiIcon::MapPin,
            "LOCATION",
            |ui| {
                changed |=
                    enabled_toggle(ui, theme, "Enabled", &mut profile.settings.location_enabled);

                ui.add_space(S16);

                let device_enabled = profile.settings.location_enabled;

                ui.add_enabled_ui(device_enabled, |ui| {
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

                ui.add_space(S16);
                ui.separator();
                ui.add_space(S12);
                ui.label(
                    RichText::new("MANUAL LOCATION")
                        .size(10.0)
                        .strong()
                        .color(theme.text_muted),
                );
                ui.add_space(S8);
                ui.label(
                    RichText::new(
                        "A manually placed position can keep reporting when device location is disabled.",
                    )
                    .size(10.0)
                    .color(theme.text_muted),
                );
                ui.add_space(S12);

                let before_manual_rate = profile.settings.manual_location_reporting_rate;
                ComponentInputs::select_row(ui, theme, "Manual rate", |ui| {
                    ComponentInputs::combo(
                        ui,
                        "settings.manual_location_rate",
                        profile.settings.manual_location_reporting_rate.label(),
                        InputWidth::Exact(180.0),
                        theme,
                        |ui| {
                            for &rate in ReportingRate::ALL {
                                ui.selectable_value(
                                    &mut profile.settings.manual_location_reporting_rate,
                                    rate,
                                    rate.label(),
                                );
                            }
                        },
                    );
                });
                if profile.settings.manual_location_reporting_rate != before_manual_rate {
                    changed = true;
                }

                if profile.settings.manual_location_reporting_rate == ReportingRate::Manual {
                    ui.add_space(S12);
                    ComponentInputs::select_row(ui, theme, "Manual interval", |ui| {
                        let response = ui.add_sized(
                            [180.0, 34.0],
                            DragValue::new(&mut profile.settings.manual_location_interval_seconds)
                                .range(5..=3600)
                                .speed(1.0)
                                .suffix(" s"),
                        );
                        if response.changed() {
                            changed = true;
                        }
                    });
                }
            },
        );

        ui.add_space(S18);

        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_MAP,
            UiIcon::Map,
            "MAP DISPLAY",
            |ui| {
                changed |= enabled_toggle(
                    ui,
                    theme,
                    "Map controls",
                    &mut profile.settings.show_map_controls,
                );
                ui.add_space(S8);
                let before_coordinates = profile.settings.coordinate_format;
                ComponentInputs::select_row(ui, theme, "Coordinates", |ui| {
                    ComponentInputs::combo(
                        ui,
                        "settings.coordinate_format",
                        profile.settings.coordinate_format.label(),
                        InputWidth::Exact(180.0),
                        theme,
                        |ui| {
                            for &format in CoordinateFormat::ALL {
                                ui.selectable_value(
                                    &mut profile.settings.coordinate_format,
                                    format,
                                    format.label(),
                                );
                            }
                        },
                    );
                });
                if profile.settings.coordinate_format != before_coordinates {
                    changed = true;
                }
                ui.add_space(S8);
                changed |= enabled_toggle(
                    ui,
                    theme,
                    "Callsign and coordinates",
                    &mut profile.settings.show_info_overlay,
                );
                ui.add_space(S8);
                changed |=
                    enabled_toggle(ui, theme, "Scale bar", &mut profile.settings.show_scale_bar);
                ui.add_space(S8);
                changed |=
                    enabled_toggle(ui, theme, "Grid lines", &mut profile.settings.show_map_grid);
                ui.add_space(S8);
                changed |= enabled_toggle(
                    ui,
                    theme,
                    "Favorites widget",
                    &mut profile.settings.show_favorites,
                );
                ui.add_space(S8);
                changed |= enabled_toggle(
                    ui,
                    theme,
                    "Confirm before deleting map objects",
                    &mut profile.settings.confirm_map_object_delete,
                );
            },
        );

        #[cfg(target_os = "android")]
        {
            ui.add_space(S18);

            collapsible_card(
                ui,
                theme,
                &mut open_sections,
                SECTION_DISPLAY,
                UiIcon::Settings,
                "DEVICE DISPLAY",
                |ui| {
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
                },
            );
        }

        ui.add_space(S18);

        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_STORAGE,
            UiIcon::Local,
            "LOCAL STORAGE",
            |ui| {
                ui.label(
                RichText::new(
                    "Clear the offline copy of map objects stored on this device. Shared objects may be downloaded again on the next network sync.",
                )
                .size(FS)
                .color(theme.text_muted),
            );
                ui.add_space(S12);

                let (button_rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), BUTTON_H), Sense::hover());
                if ComponentButtons::danger_button(
                    ui,
                    button_rect,
                    theme,
                    "Clear stored map objects",
                    Id::new("settings_clear_local_map_objects"),
                ) {
                    *clear_local_objects_clicked = true;
                }
            },
        );

        if changed {
            let callsign = profile.identity.callsign.clone();
            let location_settings = profile.settings.clone();
            let map_camera = profile.map_camera;

            drop(profile);

            if self.profile_store.is_hosted_view() {
                self.profile_store
                    .forward_hosted_command(PluginCommand::UpdateUiProfile {
                        callsign,
                        settings: location_settings,
                        map_camera,
                    });
                self.open_sections = open_sections;
                return;
            }
            self.apply_location_settings(&location_settings);

            self.profile_store.save();
        }
        self.open_sections = open_sections;
    }
}
