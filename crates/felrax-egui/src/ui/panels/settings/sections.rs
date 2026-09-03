use super::*;
#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::ui::components::InputWidth;

impl SettingsPanel {
    pub(super) fn show_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        clear_local_objects_clicked: &mut bool,
    ) -> Option<TileCacheLimit> {
        let mut changed = false;
        let mut open_sections = self.open_sections;
        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let previous_tile_cache_limit = profile.settings.tile_cache_limit;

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
                ui.label(
                    RichText::new("Set a callsign that teammates can recognize. This device identity is generated locally and is used for group membership and signing.")
                        .size(FS)
                        .color(theme.text_muted),
                );
                ui.add_space(S8);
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
                let status = self.location_status.read().clone();
                let gps_fix = self.gps_state.read().clone();
                let manual_active = profile.settings.location_mode == LocationMode::Manual
                    || self.map_state.read().is_manual_location_mode()
                    || gps_fix
                        .as_ref()
                        .is_some_and(|fix| fix.origin == GpsOrigin::Manual);
                let status_matches_selection = if manual_active {
                    true
                } else {
                    location_status_matches(profile.settings.location_mode, status.provider)
                };
                let effective_state = if !profile.settings.location_enabled {
                    LocationFixState::Disabled
                } else if manual_active {
                    if gps_fix.is_some() {
                        LocationFixState::Fix
                    } else {
                        LocationFixState::Disabled
                    }
                } else if profile.settings.location_enabled && !status_matches_selection {
                    LocationFixState::Searching
                } else {
                    status.state
                };
                changed |= location_share_card(ui, theme, &mut profile.settings.location_enabled);
                ui.add_space(S12);
                active_location_card(
                    ui,
                    theme,
                    profile.settings.location_enabled,
                    manual_active,
                    profile.settings.location_mode,
                    profile.settings.native_location_platform,
                    status.provider,
                    effective_state,
                    status.satellites_visible,
                    status.satellites_used,
                    gps_fix.as_ref(),
                    self.map_state.read().is_current_gps_cached(),
                );

                ui.add_space(S12);
                let mut source_modes = vec![LocationMode::Auto];
                if profile.settings.native_location_available {
                    if profile.settings.native_gnss_available {
                        source_modes.push(LocationMode::Gnss);
                        source_modes.push(LocationMode::Network);
                    } else {
                        source_modes.push(LocationMode::Native);
                    }
                }
                if cfg!(target_arch = "wasm32") || self.profile_store.is_hosted_view() {
                    source_modes.push(LocationMode::WebNetwork);
                }

                ui.label(
                    RichText::new("Source")
                        .size(FS)
                        .strong()
                        .color(theme.text_muted),
                );
                ui.add_space(S6);
                let manual_description = if let Some(fix) = gps_fix
                    .as_ref()
                    .filter(|fix| fix.origin == GpsOrigin::Manual)
                {
                    format!(
                        "Last fix: {} · Fixed map location",
                        format_device_last_report(fix.timestamp).0
                    )
                } else {
                    "Keep a fixed chosen position".to_owned()
                };
                let source_width = ((ui.available_width() - S8) / 2.0).max(120.0);
                for row in source_modes.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = S8;
                        for mode in row {
                            let clicked = location_option_card(
                                ui,
                                theme,
                                source_width,
                                !manual_active && profile.settings.location_mode == *mode,
                                profile.settings.location_enabled,
                                location_source_title(
                                    *mode,
                                    profile.settings.native_location_platform,
                                ),
                                location_source_description(
                                    *mode,
                                    profile.settings.native_location_platform,
                                ),
                                location_source_badge(*mode),
                            );
                            if clicked {
                                self.map_state.read().set_manual_location_mode(false);
                                if gps_fix
                                    .as_ref()
                                    .is_some_and(|fix| fix.origin == GpsOrigin::Manual)
                                {
                                    *self.gps_state.write() = None;
                                }
                                profile.settings.manual_location_resume_mode = *mode;
                                if profile.settings.location_mode != *mode {
                                    profile.settings.location_mode = *mode;
                                    changed = true;
                                }
                            }
                        }
                    });
                    ui.add_space(S8);
                }

                let (manual_clicked, override_clicked) = manual_location_card(
                    ui,
                    theme,
                    manual_active,
                    profile.settings.location_enabled,
                    profile.settings.manual_location_device_override,
                    &manual_description,
                );
                if override_clicked {
                    profile.settings.manual_location_device_override =
                        !profile.settings.manual_location_device_override;
                    if manual_active {
                        if profile.settings.manual_location_device_override {
                            if profile.settings.location_mode == LocationMode::Manual {
                                profile.settings.location_mode = manual_resume_mode(
                                    profile.settings.manual_location_resume_mode,
                                );
                            }
                        } else if profile.settings.location_mode != LocationMode::Manual {
                            profile.settings.manual_location_resume_mode =
                                profile.settings.location_mode;
                            profile.settings.location_mode = LocationMode::Manual;
                        }
                    }
                    changed = true;
                }
                if manual_clicked {
                    self.map_state.read().set_manual_location_mode(true);
                    if profile.settings.location_mode != LocationMode::Manual {
                        profile.settings.manual_location_resume_mode =
                            profile.settings.location_mode;
                    }
                    if !profile.settings.manual_location_device_override
                        && profile.settings.location_mode != LocationMode::Manual
                    {
                        profile.settings.location_mode = LocationMode::Manual;
                        changed = true;
                    }
                }

                #[cfg(target_os = "linux")]
                if matches!(
                    profile.settings.location_mode,
                    LocationMode::Auto | LocationMode::Native | LocationMode::Gnss
                ) {
                    ComponentInputs::select_row(ui, theme, "GPSD address", |ui| {
                        changed |= ComponentInputs::text_input(
                            ui,
                            theme,
                            TextInputSpec::text("settings.gpsd_address", "127.0.0.1:2947")
                                .width(InputWidth::Exact(180.0))
                                .max_chars(128),
                            &mut profile.settings.linux_gpsd_address,
                        );
                    });
                }

                ui.add_space(S4);
                ui.label(
                    RichText::new("Reporting rate")
                        .size(FS)
                        .strong()
                        .color(theme.text_muted),
                );
                ui.add_space(S6);
                let rates = [
                    ReportingRate::Realtime,
                    ReportingRate::VeryFast,
                    ReportingRate::Fast,
                    ReportingRate::Default,
                    ReportingRate::Slow,
                    ReportingRate::BatterySaver,
                    ReportingRate::Manual,
                ];
                let rate_width = ((ui.available_width() - S8) / 2.0).max(120.0);
                for row in rates.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = S8;
                        for rate in row {
                            if location_option_card(
                                ui,
                                theme,
                                rate_width,
                                profile.settings.reporting_rate == *rate,
                                profile.settings.location_enabled,
                                reporting_rate_title(*rate),
                                reporting_rate_description(*rate),
                                &reporting_rate_badge(*rate, &profile.settings),
                            ) && profile.settings.reporting_rate != *rate
                            {
                                profile.settings.reporting_rate = *rate;
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(S8);
                }
                if profile.settings.reporting_rate == ReportingRate::Manual {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Custom").size(FS).color(theme.text_muted));
                        let response = ui.add(
                            DragValue::new(&mut profile.settings.manual_interval_seconds)
                                .range(1..=86_400)
                                .speed(1.0),
                        );
                        if response.changed() {
                            changed = true;
                        }
                        for (unit, label) in [
                            (ManualIntervalUnit::Seconds, "s"),
                            (ManualIntervalUnit::Minutes, "min"),
                        ] {
                            let selected = profile.settings.manual_interval_unit == unit;
                            let response = ui.add_sized(
                                [if label == "min" { 34.0 } else { 24.0 }, 28.0],
                                Button::new(RichText::new(label).size(10.0).color(if selected {
                                    theme.text
                                } else {
                                    theme.text_muted
                                }))
                                .fill(if selected {
                                    theme.primary_soft
                                } else {
                                    theme.secondary
                                })
                                .stroke(Stroke::new(SW, theme.primary_soft)),
                            );
                            if response.clicked() && !selected {
                                profile.settings.manual_interval_unit = unit;
                                changed = true;
                            }
                        }
                    });
                }
                ui.add_space(S4);
                let smart_response = ui.checkbox(
                    &mut profile.settings.location_smart_movement,
                    RichText::new("Smart movement suppression").size(FS),
                );
                if smart_response.changed() {
                    changed = true;
                }
                ui.label(
                    RichText::new("Suppress unchanged positions until the maximum silence period")
                        .size(10.0)
                        .color(theme.text_muted),
                );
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
                let active_count = [
                    profile.settings.show_map_controls,
                    profile.settings.show_info_overlay,
                    profile.settings.show_scale_bar,
                    profile.settings.show_map_grid,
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
                    "Favorites widget",
                    "Keep pinned map objects within reach",
                    &mut profile.settings.show_favorites,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "FPS widget",
                    "Show the current map frame rate",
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
                                format_width,
                                profile.settings.coordinate_format == *format,
                                true,
                                coordinate_format_title(*format),
                                coordinate_format_description(*format),
                                coordinate_format_badge(*format),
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
                changed |= tile_cache_limit_card(ui, theme, &mut profile.settings.tile_cache_limit);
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
                    "Profile, identity secrets, and group keys are encrypted at rest. Map objects and replay data are stored separately and may be larger. Device or OS keyring loss can make protected data unrecoverable.",
                )
                .size(FS)
                .color(theme.text_muted),
            );
                ui.add_space(S12);

                ui.label(
                    RichText::new("Retention: monitor history and temporary replay data are bounded; map storage follows the selected tile/cache limits. Backups are kept to support recovery—review them before removing them.")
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
                        settings: location_settings.clone(),
                        map_camera,
                    });
                self.open_sections = open_sections;
                return (location_settings.tile_cache_limit != previous_tile_cache_limit)
                    .then_some(location_settings.tile_cache_limit);
            }
            self.apply_location_settings(&location_settings);

            self.profile_store.save();
            return (location_settings.tile_cache_limit != previous_tile_cache_limit)
                .then_some(location_settings.tile_cache_limit);
        }
        self.open_sections = open_sections;
        None
    }
}

fn tile_cache_limit_card(ui: &mut Ui, theme: UiTheme, value: &mut TileCacheLimit) -> bool {
    let before = *value;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    ui.painter().rect(
        rect,
        R8,
        theme.card,
        Stroke::new(SW, theme.primary_soft),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 11.0),
        Align2::LEFT_TOP,
        "Tile cache",
        FontId::proportional(FM),
        theme.text,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 35.0),
        Align2::LEFT_TOP,
        "Limit decoded map tile memory",
        FontId::proportional(9.0),
        theme.text_muted,
    );
    let combo_rect = Rect::from_min_size(
        pos2(rect.right() - 132.0, rect.top() + 18.0),
        vec2(120.0, 28.0),
    );
    ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(combo_rect), |ui| {
        ComboBox::from_id_salt("settings_tile_cache_limit")
            .selected_text(value.label())
            .width(112.0)
            .show_ui(ui, |ui| {
                for limit in TileCacheLimit::ALL {
                    ui.selectable_value(value, *limit, limit.label());
                }
            });
    });
    *value != before
}

fn setting_toggle_card(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    description: &str,
    value: &mut bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
    ui.painter().rect(
        rect,
        R8,
        if *value { theme.card_hover } else { theme.card },
        Stroke::new(SW, theme.primary_soft),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(FM),
        theme.text,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 32.0),
        Align2::LEFT_TOP,
        description,
        FontId::proportional(10.0),
        theme.text_muted,
    );
    let switch_rect =
        Rect::from_center_size(pos2(rect.right() - 28.0, rect.center().y), vec2(42.0, 24.0));
    ui.painter().rect(
        switch_rect,
        12.0,
        if *value {
            theme.accent_green
        } else {
            theme.input
        },
        Stroke::new(
            SW,
            if *value {
                theme.accent_green
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        pos2(
            if *value {
                switch_rect.right() - 12.0
            } else {
                switch_rect.left() + 12.0
            },
            switch_rect.center().y,
        ),
        8.0,
        if *value {
            theme.primary_text
        } else {
            theme.text_muted
        },
    );
    if response.clicked() {
        *value = !*value;
        true
    } else {
        false
    }
}

fn location_share_card(ui: &mut Ui, theme: UiTheme, enabled: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
    let fill = if *enabled {
        theme.card_hover
    } else {
        theme.card
    };
    ui.painter().rect(
        rect,
        R8,
        fill,
        Stroke::new(
            SW,
            if *enabled {
                theme.border_active
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 12.0),
        Align2::LEFT_TOP,
        "Share device location",
        FontId::proportional(FM),
        theme.text,
    );
    let subtitle = "Allow this device to send position updates";
    ui.painter().text(
        rect.left_top() + vec2(12.0, 32.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(10.0),
        theme.text_muted,
    );
    let switch_rect =
        Rect::from_center_size(pos2(rect.right() - 28.0, rect.center().y), vec2(42.0, 24.0));
    ui.painter().rect(
        switch_rect,
        12.0,
        if *enabled {
            theme.accent_green
        } else {
            theme.input
        },
        Stroke::new(
            SW,
            if *enabled {
                theme.accent_green
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        pos2(
            if *enabled {
                switch_rect.right() - 12.0
            } else {
                switch_rect.left() + 12.0
            },
            switch_rect.center().y,
        ),
        8.0,
        if *enabled {
            theme.primary_text
        } else {
            theme.text_muted
        },
    );
    if response.clicked() {
        *enabled = !*enabled;
        true
    } else {
        false
    }
}

fn coordinate_format_title(format: CoordinateFormat) -> &'static str {
    match format {
        CoordinateFormat::DecimalDegrees => "Latitude / longitude",
        CoordinateFormat::DegreesMinutes => "Degrees / minutes",
        CoordinateFormat::Mgrs => "Military grid",
        CoordinateFormat::Utm => "UTM",
    }
}

fn coordinate_format_description(format: CoordinateFormat) -> &'static str {
    match format {
        CoordinateFormat::DecimalDegrees => "Universal decimal coordinates",
        CoordinateFormat::DegreesMinutes => "Traditional navigation format",
        CoordinateFormat::Mgrs => "Compact tactical grid reference",
        CoordinateFormat::Utm => "Metric projected coordinates",
    }
}

fn coordinate_format_badge(format: CoordinateFormat) -> &'static str {
    match format {
        CoordinateFormat::DecimalDegrees => "DD",
        CoordinateFormat::DegreesMinutes => "DMS",
        CoordinateFormat::Mgrs => "MGRS",
        CoordinateFormat::Utm => "UTM",
    }
}

fn active_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    location_enabled: bool,
    manual: bool,
    selected_mode: LocationMode,
    native_platform: felrax_core::profile::NativeLocationPlatform,
    provider: LocationProviderKind,
    state: LocationFixState,
    satellites_visible: u16,
    satellites_used: u16,
    fix: Option<&GpsLocation>,
    cached: bool,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let active = location_enabled && state == LocationFixState::Fix;
    let fill = if location_enabled {
        theme.card_hover
    } else {
        theme.card
    };
    let border = if location_enabled {
        theme.border_active
    } else {
        theme.border
    };
    ui.painter()
        .rect(rect, R8, fill, Stroke::new(SW, border), StrokeKind::Inside);
    let dot = if active {
        theme.accent_green
    } else {
        theme.text_muted
    };
    ui.painter()
        .circle_filled(pos2(rect.left() + 16.0, rect.top() + 16.0), 3.0, dot);
    let title = if !location_enabled {
        "Location disabled"
    } else if manual {
        "Manual position"
    } else if provider == LocationProviderKind::Unknown {
        location_source_title(selected_mode, native_platform)
    } else {
        provider.label()
    };
    ui.painter().text(
        rect.left_top() + vec2(26.0, 10.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(FM),
        theme.text,
    );
    ui.ctx()
        .request_repaint_after(web_time::Duration::from_secs(5));
    let subtitle = if !location_enabled {
        "Location reporting is disabled".to_owned()
    } else if let Some(fix) = fix {
        let mut value = if manual {
            format!(
                "Last fix: {} · Fixed map location",
                format_device_last_report(fix.timestamp).0
            )
        } else {
            format!(
                "{}: {}",
                if cached { "Last known" } else { "Last fix" },
                format_device_last_report(fix.timestamp).0
            )
        };
        if !manual && provider != LocationProviderKind::WindowsLocation && fix.accuracy > 0.0 {
            value.push_str(&format!(" · accuracy {:.0} m", fix.accuracy));
        }
        value
    } else {
        format!("{} · waiting for a fix", state.label())
    };
    ui.painter().text(
        rect.left_top() + vec2(26.0, 31.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(10.0),
        theme.text_muted,
    );
    if matches!(
        provider,
        LocationProviderKind::AndroidGps | LocationProviderKind::LinuxGpsd
    ) {
        ui.painter().text(
            rect.left_top() + vec2(26.0, 47.0),
            Align2::LEFT_TOP,
            format!(
                "GNSS: {} visible · {} used",
                satellites_visible, satellites_used
            ),
            FontId::proportional(9.0),
            theme.text_muted,
        );
    }
    let badge = if !location_enabled {
        "OFF"
    } else if active {
        "FIX"
    } else {
        "PAUSED"
    };
    let badge_rect = Rect::from_min_size(
        pos2(rect.right() - 58.0, rect.top() + 10.0),
        vec2(46.0, 18.0),
    );
    ui.painter().rect(
        badge_rect,
        8.0,
        if active {
            theme.primary_soft
        } else {
            theme.secondary
        },
        Stroke::new(SW, border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        badge,
        FontId::proportional(8.0),
        if active {
            theme.accent_green
        } else {
            theme.text_muted
        },
    );
}

fn manual_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    selected: bool,
    enabled: bool,
    device_override: bool,
    subtitle: &str,
) -> (bool, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 82.0), Sense::hover());
    let select_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 48.0));
    let override_rect = Rect::from_min_max(pos2(rect.left(), rect.top() + 48.0), rect.max);
    let select = ui.interact(
        select_rect,
        ui.make_persistent_id("settings_manual_location_select"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let override_response = ui.interact(
        override_rect,
        ui.make_persistent_id("settings_manual_location_override"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    ui.painter().rect(
        rect,
        R8,
        if selected {
            theme.group_row_active
        } else {
            theme.card
        },
        Stroke::new(
            if selected { 1.5 } else { SW },
            if selected {
                theme.accent_green
            } else {
                theme.primary_soft
            },
        ),
        StrokeKind::Inside,
    );
    let text = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    ui.painter().text(
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        "Manual position",
        FontId::proportional(FM),
        text,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 30.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(9.0),
        theme.text_muted,
    );
    ui.painter().text(
        rect.left_bottom() + vec2(12.0, -9.0),
        Align2::LEFT_BOTTOM,
        if device_override {
            "Device fix can override"
        } else {
            "GNSS/network paused"
        },
        FontId::proportional(9.0),
        theme.text_muted,
    );
    let badge_rect = Rect::from_min_size(
        pos2(rect.right() - 42.0, rect.top() + 9.0),
        vec2(32.0, 18.0),
    );
    ui.painter().rect(
        badge_rect,
        8.0,
        if selected {
            theme.primary_soft
        } else {
            theme.secondary
        },
        Stroke::new(SW, theme.border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        "PIN",
        FontId::proportional(8.0),
        text,
    );
    let switch_rect = Rect::from_center_size(
        pos2(rect.right() - 24.0, rect.bottom() - 17.0),
        vec2(36.0, 20.0),
    );
    ui.painter().rect(
        switch_rect,
        10.0,
        if device_override {
            theme.accent_green
        } else {
            theme.input
        },
        Stroke::new(
            SW,
            if device_override {
                theme.accent_green
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        pos2(
            if device_override {
                switch_rect.right() - 10.0
            } else {
                switch_rect.left() + 10.0
            },
            switch_rect.center().y,
        ),
        7.0,
        if device_override {
            theme.primary_text
        } else {
            theme.text_muted
        },
    );
    (select.clicked(), override_response.clicked())
}

fn manual_resume_mode(mode: LocationMode) -> LocationMode {
    match mode {
        LocationMode::Manual => LocationMode::Auto,
        mode => mode,
    }
}

fn location_option_card(
    ui: &mut Ui,
    theme: UiTheme,
    width: f32,
    selected: bool,
    enabled: bool,
    title: &str,
    subtitle: &str,
    badge: &str,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, 64.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if selected {
        theme.group_row_active
    } else {
        theme.card
    };
    let border = if selected {
        theme.accent_green
    } else {
        theme.primary_soft
    };
    ui.painter().rect(
        rect,
        R8,
        fill,
        Stroke::new(if selected { 1.5 } else { SW }, border),
        StrokeKind::Inside,
    );
    let text_color = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    ui.painter().text(
        rect.left_top() + vec2(12.0, 11.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(
            if (cfg!(target_os = "android") || cfg!(target_arch = "wasm32"))
                && title.chars().count() >= 12
            {
                10.0
            } else {
                FM
            },
        ),
        text_color,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 35.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(9.0),
        if enabled {
            theme.text_muted
        } else {
            theme.text_muted.gamma_multiply(0.65)
        },
    );
    if !badge.is_empty() {
        let badge_rect = Rect::from_min_size(
            pos2(rect.right() - 42.0, rect.top() + 10.0),
            vec2(32.0, 18.0),
        );
        ui.painter().rect(
            badge_rect,
            8.0,
            if selected {
                theme.primary_soft
            } else {
                theme.secondary
            },
            Stroke::new(SW, theme.border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            badge,
            FontId::proportional(8.0),
            text_color,
        );
    }
    response.clicked()
}

fn location_source_title(
    mode: LocationMode,
    platform: felrax_core::profile::NativeLocationPlatform,
) -> &'static str {
    match mode {
        LocationMode::Auto => "Automatic",
        LocationMode::Native
            if platform == felrax_core::profile::NativeLocationPlatform::Windows =>
        {
            "Windows location"
        }
        LocationMode::Gnss if platform == felrax_core::profile::NativeLocationPlatform::Android => {
            "Android GNSS"
        }
        LocationMode::Network
            if platform == felrax_core::profile::NativeLocationPlatform::Android =>
        {
            "Android Network"
        }
        LocationMode::Gnss if platform == felrax_core::profile::NativeLocationPlatform::Linux => {
            "Linux GPSD"
        }
        LocationMode::Native | LocationMode::Gnss => "Native location",
        LocationMode::Network => "Network location",
        LocationMode::WebNetwork => "WebView network",
        LocationMode::Manual => "Manual",
    }
}

fn location_source_description(
    mode: LocationMode,
    platform: felrax_core::profile::NativeLocationPlatform,
) -> &'static str {
    match mode {
        LocationMode::Auto => "Uses the best available signal",
        LocationMode::Native
            if platform == felrax_core::profile::NativeLocationPlatform::Windows =>
        {
            "Windows location services"
        }
        LocationMode::Gnss if platform == felrax_core::profile::NativeLocationPlatform::Android => {
            "Satellite positioning"
        }
        LocationMode::Gnss if platform == felrax_core::profile::NativeLocationPlatform::Linux => {
            "GPSD satellite feed"
        }
        LocationMode::Native | LocationMode::Gnss => "System location services",
        LocationMode::Network => "Wi-Fi and cellular position",
        LocationMode::WebNetwork => "Browser-provided position",
        LocationMode::Manual => "Keep a fixed chosen position",
    }
}

fn location_source_badge(mode: LocationMode) -> &'static str {
    match mode {
        LocationMode::Auto => "AUTO",
        LocationMode::Native | LocationMode::Gnss => "GPS",
        LocationMode::Network => "NET",
        LocationMode::WebNetwork => "WEB",
        LocationMode::Manual => "PIN",
    }
}

fn reporting_rate_title(rate: ReportingRate) -> &'static str {
    match rate {
        ReportingRate::Realtime => "Realtime",
        ReportingRate::VeryFast => "Very fast",
        ReportingRate::Fast => "Fast",
        ReportingRate::Default => "Default",
        ReportingRate::Slow => "Slow",
        ReportingRate::BatterySaver => "Battery saver",
        ReportingRate::Manual => "Custom",
    }
}

fn reporting_rate_description(rate: ReportingRate) -> &'static str {
    match rate {
        ReportingRate::Realtime => "Continuous tracking",
        ReportingRate::VeryFast => "Near-live movement",
        ReportingRate::Fast => "Frequent active updates",
        ReportingRate::Default => "Balanced power",
        ReportingRate::Slow => "Low power consumption",
        ReportingRate::BatterySaver => "Lower power consumption",
        ReportingRate::Manual => "Your own interval",
    }
}

fn reporting_rate_badge(rate: ReportingRate, settings: &felrax_core::profile::Settings) -> String {
    match rate {
        ReportingRate::Realtime => "1s".to_owned(),
        ReportingRate::VeryFast => "30s".to_owned(),
        ReportingRate::Fast => "1min".to_owned(),
        ReportingRate::Default => "5min".to_owned(),
        ReportingRate::Slow => "10min".to_owned(),
        ReportingRate::BatterySaver => "15min".to_owned(),
        ReportingRate::Manual => format!(
            "{}{}",
            settings.manual_interval_seconds,
            match settings.manual_interval_unit {
                ManualIntervalUnit::Seconds => "s",
                ManualIntervalUnit::Minutes => "m",
            }
        ),
    }
}

fn location_status_matches(mode: LocationMode, provider: LocationProviderKind) -> bool {
    match mode {
        LocationMode::Auto => provider != LocationProviderKind::Unknown,
        LocationMode::Native => provider != LocationProviderKind::Browser,
        LocationMode::Gnss => matches!(
            provider,
            LocationProviderKind::AndroidGps
                | LocationProviderKind::WindowsLocation
                | LocationProviderKind::LinuxGpsd
        ),
        LocationMode::Network => matches!(
            provider,
            LocationProviderKind::AndroidNetwork | LocationProviderKind::LinuxLocationApi
        ),
        LocationMode::WebNetwork => provider == LocationProviderKind::Browser,
        LocationMode::Manual => provider == LocationProviderKind::Unknown,
    }
}
