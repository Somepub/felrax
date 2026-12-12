//! Settings section definitions and navigation behavior.

#[cfg(target_os = "android")]
use super::SECTION_DISPLAY;
use super::{
    Align, Align2, BUTTON_H, Button, ChoiceChip, ComponentButtons, ComponentInputs,
    ComponentLayout, ComponentRows, ComponentSelect, ComponentSelection, CoordinateFormat,
    DispatcherEvent, DragValue, FM, FS, FontId, GpsLocation, GpsOrigin, GpsStateHandle, Icon, Id,
    LocationFixState, LocationMode, LocationPowerMode, LocationProviderKind, MaintenanceInput,
    ManualIntervalUnit, MapStateHandle, MilSymbolBuilder, OnceLock, PliSymbolStyle, PluginCommand,
    R8, Rect, ReportingRate, RichText, S4, S6, S8, S10, S12, S16, S18, SECTION_DEVICE,
    SECTION_LOCATION, SECTION_MAP, SECTION_NOTIFICATIONS, SECTION_STORAGE, SW, ScrollArea, Sense,
    SettingsPanel, Stroke, StrokeKind, TextInputSpec, TileCacheLimit, Ui, UiIcon, UiTheme,
    VehicleModelCategory, VehicleModelIdentity, collapsible_card, collapsible_subsection,
    format_device_last_report, paint_named_phosphor_icon, pos2, vec2,
};
use crate::ui::panels::paint_pli_symbol_preview;
use felrax_core::group::discovery::publish_group_roster;
use felrax_core::profile::{NativeLocationPlatform, PliSymbolSettings, Settings};
use felrax_core::time::now_ts;

#[cfg(target_os = "android")]
use felrax_core::{platform::orientation::set_orientation, profile::ScreenOrientation};

#[cfg(any(target_os = "linux", target_os = "windows"))]
use crate::ui::components::InputWidth;

#[cfg(any(target_os = "linux", target_os = "windows"))]
use felrax_core::platform::location::available_serial_ports;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

impl SettingsPanel {
    pub(super) fn show_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        clear_local_objects_clicked: &mut bool,
        server_replay_cache_change: &mut Option<bool>,
    ) -> Option<TileCacheLimit> {
        let mut changed = false;
        let mut open_sections = self.open_sections;
        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let previous_tile_cache_limit = profile.settings.tile_cache_limit;
        let previous_pli_symbol = profile.settings.pli_symbol.clone();
        #[cfg(target_arch = "wasm32")]
        if !self.browser_notification_default_initialized {
            self.browser_notification_default_initialized = true;
            if browser_notification_permission() != "granted"
                && profile.settings.notifications.enabled
            {
                profile.settings.notifications.enabled = false;
                changed = true;
            }
        }

        let callsign_draft = &mut self.callsign_draft;
        #[cfg(not(target_arch = "wasm32"))]
        let radio_gnss_port_draft = &mut self.radio_gnss_port_draft;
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
                    ActiveLocationState {
                        location_enabled: profile.settings.location_enabled,
                        manual: manual_active,
                        selected_mode: profile.settings.location_mode,
                        native_platform: profile.settings.native_location_platform,
                        provider: status.provider,
                        state: effective_state,
                        status_error: status.error.as_deref(),
                        satellites_visible: status.satellites_visible,
                        satellites_used: status.satellites_used,
                        fix: gps_fix.as_ref(),
                        cached: self.map_state.read().is_current_gps_cached(),
                    },
                );

                ui.add_space(S12);
                let mut source_modes = vec![LocationMode::Auto];
                if profile.settings.native_location_available {
                    if profile.settings.native_gnss_available {
                        source_modes.push(LocationMode::Gnss);
                    }
                    if cfg!(any(target_os = "linux", target_os = "windows")) {
                        source_modes.push(LocationMode::Serial);
                    }
                    if cfg!(not(target_arch = "wasm32")) {
                        source_modes.push(LocationMode::Radio);
                    }
                    if profile.settings.native_gnss_available
                        || cfg!(any(target_os = "linux", target_os = "windows"))
                    {
                        source_modes.push(LocationMode::Network);
                    }
                    if !profile.settings.native_gnss_available {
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
                let mut regular_source_modes = Vec::new();
                let mut endpoint_source_modes = Vec::new();
                for mode in source_modes {
                    if desktop_endpoint_location_mode(mode) {
                        endpoint_source_modes.push(mode);
                    } else {
                        regular_source_modes.push(mode);
                    }
                }
                let source_width = ((ui.available_width() - S8) / 2.0).max(120.0);
                for row in regular_source_modes.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = S8;
                        for mode in row {
                            let clicked = location_option_card(
                                ui,
                                theme,
                                LocationOptionState {
                                    width: source_width,
                                    selected: !manual_active
                                        && profile.settings.location_mode == *mode,
                                    enabled: profile.settings.location_enabled,
                                    title: location_source_title(
                                        *mode,
                                        profile.settings.native_location_platform,
                                    ),
                                    subtitle: location_source_description(
                                        *mode,
                                        profile.settings.native_location_platform,
                                    ),
                                    badge: location_source_badge(*mode),
                                },
                            );
                            if clicked {
                                changed |= select_location_source(
                                    &mut profile.settings,
                                    &self.map_state,
                                    &self.gps_state,
                                    gps_fix.as_ref(),
                                    *mode,
                                );
                            }
                        }
                    });
                    ui.add_space(S8);
                }

                for mode in endpoint_source_modes {
                    let selected = !manual_active && profile.settings.location_mode == mode;
                    let (clicked, field_changed) = match mode {
                        LocationMode::Gnss => location_endpoint_card(
                            ui,
                            theme,
                            LocationEndpointState {
                                width: ui.available_width(),
                                selected,
                                enabled: profile.settings.location_enabled,
                                title: location_source_title(
                                    mode,
                                    profile.settings.native_location_platform,
                                ),
                                subtitle: location_source_description(
                                    mode,
                                    profile.settings.native_location_platform,
                                ),
                                badge: location_source_badge(mode),
                                spec: TextInputSpec::text(
                                    "settings.gpsd_address",
                                    "127.0.0.1:2947",
                                )
                                .prefix("tcp://")
                                .max_chars(128),
                                value: &mut profile.settings.linux_gpsd_address,
                                description: "Host and port of the GPSD daemon",
                            },
                        ),
                        LocationMode::Network => location_endpoint_card(
                            ui,
                            theme,
                            LocationEndpointState {
                                width: ui.available_width(),
                                selected,
                                enabled: profile.settings.location_enabled,
                                title: location_source_title(
                                    mode,
                                    profile.settings.native_location_platform,
                                ),
                                subtitle: location_source_description(
                                    mode,
                                    profile.settings.native_location_platform,
                                ),
                                badge: location_source_badge(mode),
                                spec: TextInputSpec::text(
                                    "settings.location_api",
                                    "http://ip-api.com/json/{query}",
                                )
                                .max_chars(512),
                                value: &mut profile.settings.linux_location_api_url,
                                description: "Endpoint that resolves Wi-Fi and cellular position",
                            },
                        ),
                        #[cfg(any(target_os = "linux", target_os = "windows"))]
                        LocationMode::Serial => {
                            let settings = &mut profile.settings;
                            serial_location_card(
                                ui,
                                theme,
                                ui.available_width(),
                                selected,
                                settings.location_enabled,
                                &mut settings.serial_gps_port,
                                &mut settings.serial_gps_baud_rate,
                            )
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        LocationMode::Radio => radio_location_card(
                            ui,
                            theme,
                            ui.available_width(),
                            selected,
                            profile.settings.location_enabled,
                            &mut profile.settings.radio_gnss_port,
                            radio_gnss_port_draft,
                        ),
                        _ => (false, false),
                    };
                    changed |= field_changed;
                    if clicked {
                        changed |= select_location_source(
                            &mut profile.settings,
                            &self.map_state,
                            &self.gps_state,
                            gps_fix.as_ref(),
                            mode,
                        );
                    }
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
                                LocationOptionState {
                                    width: rate_width,
                                    selected: profile.settings.reporting_rate == *rate,
                                    enabled: profile.settings.location_enabled,
                                    title: reporting_rate_title(*rate),
                                    subtitle: reporting_rate_description(*rate),
                                    badge: &reporting_rate_badge(*rate, &profile.settings),
                                },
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
                changed |= ComponentRows::toggle_card(
                    ui,
                    theme,
                    "Smart movement suppression",
                    "",
                    &mut profile.settings.location_smart_movement,
                    42.0,
                    false,
                );
                if profile.settings.native_location_platform == NativeLocationPlatform::Android {
                    ui.add_space(S12);
                    ui.label(
                        RichText::new("Location power")
                            .size(FS)
                            .strong()
                            .color(theme.text_muted),
                    );
                    ui.add_space(S6);
                    let power_width = ((ui.available_width() - S8) / 2.0).max(120.0);
                    for row in LocationPowerMode::ALL.chunks(2) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = S8;
                            for mode in row {
                                if location_option_card(
                                    ui,
                                    theme,
                                    LocationOptionState {
                                        width: power_width,
                                        selected: profile.settings.location_power_mode == *mode,
                                        enabled: profile.settings.location_enabled,
                                        title: location_power_title(*mode),
                                        subtitle: "",
                                        badge: "",
                                    },
                                ) && profile.settings.location_power_mode != *mode
                                {
                                    profile.settings.location_power_mode = *mode;
                                    changed = true;
                                }
                            }
                        });
                        ui.add_space(S8);
                    }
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

        ui.add_space(S18);

        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_NOTIFICATIONS,
            UiIcon::Alert,
            "NOTIFICATIONS",
            |ui| {
                #[cfg(target_arch = "wasm32")]
                let notifications_were_enabled = profile.settings.notifications.enabled;
                #[cfg(target_arch = "wasm32")]
                let (notifications_changed, notifications_rect) =
                    ComponentRows::toggle_card_with_rect(
                        ui,
                        theme,
                        "Notifications",
                        "Allow Felrax to deliver notifications while the app is in the background",
                        &mut profile.settings.notifications.enabled,
                        58.0,
                        false,
                    );
                #[cfg(target_arch = "wasm32")]
                {
                    changed |= notifications_changed;
                    if ui.is_rect_visible(notifications_rect) {
                        position_browser_notification_toggle(
                            notifications_rect,
                            !notifications_were_enabled,
                        );
                    } else {
                        hide_browser_notification_toggle();
                    }
                    ui.add_space(S4);
                    let permission = browser_notification_permission();
                    let status = match permission.as_str() {
                        "granted" => "Browser permission is allowed.",
                        "denied" => {
                            "Blocked by the browser. Allow notifications for this site in browser settings."
                        }
                        "default" => "Turn this on to ask the browser for notification permission.",
                        _ => "Browser notifications are unavailable in this browser.",
                    };
                    ui.label(RichText::new(status).color(theme.text_muted));
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    changed |= setting_toggle_card(
                        ui,
                        theme,
                        "Notifications",
                        "Allow Felrax to deliver notifications while the app is in the background",
                        &mut profile.settings.notifications.enabled,
                    );
                }
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Map objects",
                    "Notify when a map object is received from a group",
                    &mut profile.settings.notifications.map_objects,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Chat messages",
                    "Notify when a new chat message arrives",
                    &mut profile.settings.notifications.chat,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Group invites",
                    "Notify when someone invites this device to a group",
                    &mut profile.settings.notifications.group_invites,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Group changes",
                    "Notify when group membership or access changes",
                    &mut profile.settings.notifications.group_changes,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Video streams",
                    "Notify when a group announces a video stream",
                    &mut profile.settings.notifications.video_streams,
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

        ui.add_space(S18);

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

        if changed {
            let callsign = profile.identity.callsign.clone();
            let location_settings = profile.settings.clone();
            let pli_symbol_changed = location_settings.pli_symbol != previous_pli_symbol;
            let map_camera = profile.map_camera;
            let callsign_group_ids = if callsign_saved {
                {
                    profile
                        .groups
                        .entries
                        .values()
                        .map(|group| group.id)
                        .collect::<Vec<_>>()
                }
            } else {
                Default::default()
            };

            drop(profile);

            if self.profile_store.is_hosted_view() {
                self.profile_store
                    .forward_hosted_command(PluginCommand::UpdateUiProfile {
                        callsign,
                        settings: Box::new(location_settings.clone()),
                        map_camera,
                    });
                self.open_sections = open_sections;
                return (location_settings.tile_cache_limit != previous_tile_cache_limit)
                    .then_some(location_settings.tile_cache_limit);
            }
            if callsign_saved {
                let now = now_ts().seconds.max(0) as u64;
                for group_id in callsign_group_ids {
                    if let Err(error) = publish_group_roster(&self.profile_store, group_id, now) {
                        log::warn!(
                            "Unable to publish group roster after callsign change group={group_id}: {error}"
                        );
                    }
                }
            }
            self.apply_location_settings(&location_settings);

            if pli_symbol_changed {
                self.dispatcher
                    .dispatch_maintenance(MaintenanceInput::PublishPliAppearance);
            }

            self.profile_store.save();
            self.dispatcher.dispatch(DispatcherEvent::ProfileChanged);
            return (location_settings.tile_cache_limit != previous_tile_cache_limit)
                .then_some(location_settings.tile_cache_limit);
        }
        self.open_sections = open_sections;
        None
    }
}

#[cfg(target_arch = "wasm32")]
fn call_browser_notification_api(name: &str) -> Option<wasm_bindgen::JsValue> {
    let global = js_sys::global();
    let function = js_sys::Reflect::get(&global, &name.into())
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    function.call0(&global).ok()
}

#[cfg(target_arch = "wasm32")]
fn browser_notification_permission() -> String {
    call_browser_notification_api("felraxBrowserNotificationPermission")
        .and_then(|value| value.as_string())
        .unwrap_or_else(|| "unsupported".to_owned())
}

#[cfg(target_arch = "wasm32")]
fn position_browser_notification_toggle(
    rect: eframe::egui::Rect,
    request_permission_on_click: bool,
) {
    let global = js_sys::global();
    let function = js_sys::Reflect::get(&global, &"felraxPositionBrowserNotificationToggle".into())
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Function>().ok());
    let Some(function) = function else {
        return;
    };
    let _ = function.call5(
        &global,
        &wasm_bindgen::JsValue::from_f64(rect.left() as f64),
        &wasm_bindgen::JsValue::from_f64(rect.top() as f64),
        &wasm_bindgen::JsValue::from_f64(rect.width() as f64),
        &wasm_bindgen::JsValue::from_f64(rect.height() as f64),
        &wasm_bindgen::JsValue::from_bool(request_permission_on_click),
    );
}

#[cfg(target_arch = "wasm32")]
fn hide_browser_notification_toggle() {
    let global = js_sys::global();
    let function = js_sys::Reflect::get(&global, &"felraxHideBrowserNotificationToggle".into())
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Function>().ok());
    if let Some(function) = function {
        let _ = function.call0(&global);
    }
}

fn setting_toggle_card(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    description: &str,
    value: &mut bool,
) -> bool {
    ComponentRows::toggle_card(ui, theme, label, description, value, 58.0, false)
}

fn pli_symbol_settings(
    ui: &mut Ui,
    theme: UiTheme,
    settings: &mut PliSymbolSettings,
    icon_search: &mut String,
    vehicle_search: &mut String,
) -> bool {
    ComponentLayout::section_title(ui, theme, "PLI SYMBOL");
    ui.add_space(S10);

    let mut changed = false;
    let width = ((ui.available_width() - S8) / 2.0).max(1.0);
    for row in PliSymbolStyle::ALL.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = S8;
            for style in row {
                let icon = match style {
                    PliSymbolStyle::Hexagon => UiIcon::Hexagon,
                    PliSymbolStyle::Milsymbol => UiIcon::MilSymbolInfantry,
                    PliSymbolStyle::Dot => UiIcon::Circle,
                    PliSymbolStyle::PhosphorIcon => UiIcon::Star,
                    PliSymbolStyle::VehicleModel => UiIcon::Cube,
                };
                if ComponentSelection::choice_chip(
                    ui,
                    theme,
                    ("settings_pli_symbol", *style),
                    ChoiceChip {
                        width,
                        height: 48.0,
                    },
                    style.label(),
                    icon,
                    settings.style == *style,
                ) && settings.style != *style
                {
                    settings.style = *style;
                    changed = true;
                }
            }
        });
        ui.add_space(S8);
    }

    ComponentLayout::card(ui, theme, |ui| {
        ui.horizontal(|ui| {
            let (preview, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            ui.painter().rect_filled(preview, 8.0, theme.secondary);
            ui.painter().rect_stroke(
                preview,
                8.0,
                Stroke::new(1.0, theme.border),
                StrokeKind::Inside,
            );
            let preview_icon = if settings.style == PliSymbolStyle::VehicleModel {
                &settings.vehicle_model
            } else {
                &settings.phosphor_icon
            };
            paint_pli_symbol_preview(
                ui,
                theme,
                preview.shrink(3.0),
                settings.style,
                &settings.milsymbol_builder.to_sidc(),
                preview_icon,
            );
            ui.add_space(S8);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("PLI preview")
                        .size(FS)
                        .strong()
                        .color(theme.text),
                );
                ui.label(
                    RichText::new(format!(
                        "{} · shown to other devices",
                        settings.style.label()
                    ))
                    .size(11.0)
                    .color(theme.text_muted),
                );
            });
        });
    });
    ui.add_space(S8);

    match settings.style {
        PliSymbolStyle::Milsymbol => {
            changed |= MilSymbolBuilder::show_symbol_state(ui, &mut settings.milsymbol_builder);
        }
        PliSymbolStyle::PhosphorIcon => {
            ComponentLayout::card(ui, theme, |ui| {
                let selected = settings.phosphor_icon.clone();
                ui.horizontal(|ui| {
                    let (preview, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
                    ui.painter().rect_filled(preview, 8.0, theme.secondary);
                    ui.painter().rect_stroke(
                        preview,
                        8.0,
                        Stroke::new(1.0, theme.border),
                        StrokeKind::Inside,
                    );
                    paint_named_phosphor_icon(ui, preview.center(), &selected, theme.text, 24.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&selected).size(FS).strong().color(theme.text));
                        ui.label(
                            RichText::new("Choose an icon for map PLI")
                                .size(11.0)
                                .color(theme.text_muted),
                        );
                    });
                });
                ui.add_space(S8);
                ComponentInputs::text_input(
                    ui,
                    theme,
                    TextInputSpec::text("settings.pli_icon_search", "Search all icons…"),
                    icon_search,
                );
                ui.add_space(S8);

                let query = icon_search.trim().to_ascii_lowercase();
                let names = matching_phosphor_icons(&query);
                if names.is_empty() {
                    ui.label(
                        RichText::new("No matching icons")
                            .size(13.0)
                            .color(theme.text_muted),
                    );
                    return;
                }

                let cell_width = 52.0;
                let columns = (ui.available_width() / cell_width).floor().max(1.0) as usize;
                let row_count = names.len().div_ceil(columns);
                ScrollArea::vertical()
                    .id_salt("settings_pli_phosphor_results")
                    .max_height(150.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, 52.0, row_count, |ui, range| {
                        for row in range {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for column in 0..columns {
                                    let index = row * columns + column;
                                    let Some(name) = names.get(index).copied() else {
                                        break;
                                    };
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
                                    let response = ui.interact(
                                        rect,
                                        ui.scope_id().with(("settings_pli_phosphor_option", name)),
                                        Sense::click(),
                                    );
                                    let selected = settings.phosphor_icon == name;
                                    ui.painter().rect_filled(
                                        rect,
                                        7.0,
                                        if selected {
                                            theme.primary_soft
                                        } else if response.hovered() {
                                            theme.secondary_hover
                                        } else {
                                            theme.secondary
                                        },
                                    );
                                    ui.painter().rect_stroke(
                                        rect,
                                        7.0,
                                        Stroke::new(
                                            1.0,
                                            if selected {
                                                theme.primary
                                            } else {
                                                theme.border
                                            },
                                        ),
                                        StrokeKind::Inside,
                                    );
                                    paint_named_phosphor_icon(
                                        ui,
                                        rect.center(),
                                        name,
                                        if selected { theme.primary } else { theme.text },
                                        24.0,
                                    );
                                    if response.clicked() && !selected {
                                        settings.phosphor_icon = name.to_owned();
                                        changed = true;
                                    }
                                }
                            });
                            if row + 1 < row_count {
                                ui.add_space(4.0);
                            }
                        }
                    });
            });
        }
        PliSymbolStyle::VehicleModel => {
            changed |= pli_vehicle_model_settings(ui, theme, settings, vehicle_search);
        }
        PliSymbolStyle::Hexagon | PliSymbolStyle::Dot => {}
    }

    changed
}

fn pli_vehicle_model_settings(
    ui: &mut Ui,
    theme: UiTheme,
    settings: &mut PliSymbolSettings,
    search: &mut String,
) -> bool {
    let selected = VehicleModelIdentity::from_icon_identifier(&settings.vehicle_model)
        .unwrap_or_else(|| {
            VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
        });
    let mut category = selected.category;
    let mut category_changed = false;
    ComponentSelect::field_row(ui, "Class", theme, 76.0, 38.0, |ui| {
        ComponentSelect::combo(
            ui,
            theme,
            ui.scope_id().with("settings_pli_vehicle_class"),
            category.display_name(),
            260.0,
            |ui| {
                for option in VehicleModelCategory::ALL {
                    if ComponentSelect::option_row(
                        ui,
                        ("settings_pli_vehicle_class_option", option),
                        category == option,
                        option.display_name(),
                        |ui, rect| {
                            let name = option.models().first().copied().unwrap_or("A-10");
                            let model = VehicleModelIdentity::catalogued(option, name);
                            paint_pli_symbol_preview(
                                ui,
                                theme,
                                rect,
                                PliSymbolStyle::VehicleModel,
                                "",
                                &model.icon_identifier(),
                            );
                        },
                    ) {
                        category = option;
                        category_changed = true;
                        ui.close();
                    }
                }
            },
        );
    });

    let current_name = if category_changed {
        category.models().first().copied().unwrap_or("A-10")
    } else {
        selected.name.as_str()
    };
    let mut model_name = if category.models().contains(&current_name) {
        current_name
    } else {
        category.models().first().copied().unwrap_or("A-10")
    }
    .to_owned();
    ComponentSelect::field_row(ui, "Search", theme, 76.0, 38.0, |ui| {
        ComponentInputs::text_input(
            ui,
            theme,
            TextInputSpec::text("settings.pli_vehicle_search", "Find a vehicle model…"),
            search,
        );
    });

    let query = search.trim().to_ascii_lowercase();
    let visible_models = category
        .models()
        .iter()
        .copied()
        .filter(|name| name.to_ascii_lowercase().contains(&query))
        .collect::<Vec<_>>();
    let selected_model_label = model_name.clone();
    ComponentSelect::field_row(ui, "Model", theme, 76.0, 42.0, |ui| {
        ComponentSelect::combo(
            ui,
            theme,
            ui.scope_id().with(("settings_pli_vehicle_model", category)),
            &selected_model_label,
            320.0,
            |ui| {
                let options_id = ui
                    .scope_id()
                    .with(("settings_pli_vehicle_options", category));
                ScrollArea::vertical()
                    .id_salt(options_id)
                    .max_height(320.0)
                    .show_rows(ui, 40.0, visible_models.len(), |ui, rows| {
                        for index in rows {
                            let Some(option) = visible_models.get(index).copied() else {
                                continue;
                            };
                            let model = VehicleModelIdentity::catalogued(category, option);
                            if ComponentSelect::option_row(
                                ui,
                                ("settings_pli_vehicle_option", category, option),
                                model_name == option,
                                option,
                                |ui, rect| {
                                    paint_pli_symbol_preview(
                                        ui,
                                        theme,
                                        rect,
                                        PliSymbolStyle::VehicleModel,
                                        "",
                                        &model.icon_identifier(),
                                    );
                                },
                            ) {
                                model_name = option.to_owned();
                                ui.close();
                            }
                        }
                    });
                if visible_models.is_empty() {
                    ui.label("No matching vehicle models");
                }
            },
        );
    });

    let next = VehicleModelIdentity {
        category,
        name: model_name,
        course_degrees: None,
    };
    let icon_identifier = next.icon_identifier();
    let changed = icon_identifier != settings.vehicle_model;
    if changed {
        settings.vehicle_model = icon_identifier;
    }
    changed
}

fn all_phosphor_icons() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let mut names = Icon::names().collect::<Vec<_>>();
            names.sort_unstable();
            names
        })
        .as_slice()
}

fn matching_phosphor_icons(query: &str) -> Vec<&'static str> {
    all_phosphor_icons()
        .iter()
        .copied()
        .filter(|name| query.is_empty() || name.contains(query))
        .collect()
}

fn location_share_card(ui: &mut Ui, theme: UiTheme, enabled: &mut bool) -> bool {
    ComponentRows::toggle_card(
        ui,
        theme,
        "Share device location",
        "Allow this device to share live and manually placed positions",
        enabled,
        54.0,
        false,
    )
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

struct ActiveLocationState<'a> {
    location_enabled: bool,
    manual: bool,
    selected_mode: LocationMode,
    native_platform: NativeLocationPlatform,
    provider: LocationProviderKind,
    state: LocationFixState,
    status_error: Option<&'a str>,
    satellites_visible: u16,
    satellites_used: u16,
    fix: Option<&'a GpsLocation>,
    cached: bool,
}

fn active_location_card(ui: &mut Ui, theme: UiTheme, location: ActiveLocationState<'_>) {
    let ActiveLocationState {
        location_enabled,
        manual,
        selected_mode,
        native_platform,
        provider,
        state,
        status_error,
        satellites_visible,
        satellites_used,
        fix,
        cached,
    } = location;
    let source_error = if location_enabled
        && !manual
        && ((selected_mode == LocationMode::Radio && provider == LocationProviderKind::Nmea)
            || (provider == LocationProviderKind::Browser
                && matches!(selected_mode, LocationMode::Auto | LocationMode::WebNetwork)))
    {
        status_error
    } else {
        None
    };
    let active = location_enabled && state == LocationFixState::Fix;
    let title = if !location_enabled {
        "Location disabled"
    } else if manual {
        "Manual position"
    } else if provider == LocationProviderKind::Unknown {
        location_source_title(selected_mode, native_platform)
    } else {
        provider.label()
    };
    let subtitle = if let Some(error) = source_error {
        error.to_owned()
    } else if !location_enabled {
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
    let satellite_status = matches!(
        provider,
        LocationProviderKind::AndroidGps | LocationProviderKind::LinuxGpsd
    )
    .then(|| {
        format!(
            "GNSS: {} visible · {} used",
            satellites_visible, satellites_used
        )
    });
    let width = ui.available_width();
    let title_galley = ui.painter().layout(
        title.to_owned(),
        FontId::proportional(FM),
        theme.text,
        (width - 92.0).max(1.0),
    );
    let subtitle_galley = ui.painter().layout(
        subtitle,
        FontId::proportional(10.0),
        if source_error.is_some() {
            theme.danger
        } else {
            theme.text_muted
        },
        (width - 36.0).max(1.0),
    );
    let title_y = 10.0;
    let subtitle_y = (title_y + title_galley.size().y + 4.0).max(31.0);
    let satellite_galley = satellite_status.map(|status| {
        ui.painter().layout(
            status,
            FontId::proportional(9.0),
            theme.text_muted,
            (width - 36.0).max(1.0),
        )
    });
    let satellite_y = satellite_galley
        .as_ref()
        .map(|_| subtitle_y + subtitle_galley.size().y + 4.0);
    let content_bottom = satellite_galley
        .as_ref()
        .zip(satellite_y)
        .map_or(subtitle_y + subtitle_galley.size().y, |(galley, y)| {
            y + galley.size().y
        });
    let height = 64.0_f32.max(content_bottom + 10.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let fill = if source_error.is_some() {
        theme.danger_bg
    } else if location_enabled {
        theme.card_hover
    } else {
        theme.card
    };
    let border = if source_error.is_some() {
        theme.danger_border
    } else if location_enabled {
        theme.border_active
    } else {
        theme.border
    };
    ui.painter()
        .rect(rect, R8, fill, Stroke::new(SW, border), StrokeKind::Inside);
    let dot = if source_error.is_some() {
        theme.danger
    } else if active {
        theme.accent_green
    } else {
        theme.text_muted
    };
    ui.painter()
        .circle_filled(pos2(rect.left() + 16.0, rect.top() + 16.0), 3.0, dot);
    ui.painter().galley(
        rect.left_top() + vec2(26.0, title_y),
        title_galley,
        theme.text,
    );
    ui.ctx()
        .request_repaint_after(web_time::Duration::from_secs(5));
    ui.painter().galley(
        rect.left_top() + vec2(26.0, subtitle_y),
        subtitle_galley,
        if source_error.is_some() {
            theme.danger
        } else {
            theme.text_muted
        },
    );
    if let (Some(galley), Some(y)) = (satellite_galley, satellite_y) {
        ui.painter()
            .galley(rect.left_top() + vec2(26.0, y), galley, theme.text_muted);
    }
    let badge = if source_error.is_some() {
        "ERROR"
    } else if !location_enabled {
        "OFF"
    } else {
        match state {
            LocationFixState::Fix => "FIX",
            LocationFixState::Searching => "WAIT",
            LocationFixState::Unavailable => "NO FIX",
            LocationFixState::Disabled => "OFF",
        }
    };
    let badge_rect = Rect::from_min_size(
        pos2(rect.right() - 58.0, rect.top() + 10.0),
        vec2(46.0, 18.0),
    );
    ui.painter().rect(
        badge_rect,
        8.0,
        if source_error.is_some() {
            theme.danger_bg
        } else if active {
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
        if source_error.is_some() {
            theme.danger
        } else if active {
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
    let text = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    let width = ui.available_width();
    let title_galley = ui.painter().layout(
        "Manual position".to_owned(),
        FontId::proportional(FM),
        text,
        (width - 62.0).max(1.0),
    );
    let subtitle_galley = ui.painter().layout(
        subtitle.to_owned(),
        FontId::proportional(9.0),
        theme.text_muted,
        (width - 24.0).max(1.0),
    );
    let status = if device_override {
        "Device fix can override"
    } else {
        "GNSS/network paused"
    };
    let status_galley = ui.painter().layout(
        status.to_owned(),
        FontId::proportional(9.0),
        theme.text_muted,
        (width - 68.0).max(1.0),
    );
    let title_y = 10.0;
    let subtitle_y = (title_y + title_galley.size().y + 3.0).max(30.0);
    let select_height = (subtitle_y + subtitle_galley.size().y + 8.0).max(48.0);
    let bottom_height = (status_galley.size().y + 18.0).max(34.0);
    let height = (select_height + bottom_height).max(82.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let select_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + select_height));
    let override_rect = Rect::from_min_max(pos2(rect.left(), rect.top() + select_height), rect.max);
    let select = ui.interact(
        select_rect,
        ui.scope_id().with("settings_manual_location_select"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let override_response = ui.interact(
        override_rect,
        ui.scope_id().with("settings_manual_location_override"),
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
    ui.painter()
        .galley(rect.left_top() + vec2(12.0, title_y), title_galley, text);
    ui.painter().galley(
        rect.left_top() + vec2(12.0, subtitle_y),
        subtitle_galley,
        theme.text_muted,
    );
    ui.painter().galley(
        pos2(
            rect.left() + 12.0,
            rect.top() + select_height + (bottom_height - status_galley.size().y) * 0.5,
        ),
        status_galley,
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
        pos2(
            rect.right() - 24.0,
            rect.top() + select_height + bottom_height * 0.5,
        ),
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

fn select_location_source(
    settings: &mut Settings,
    map_state: &MapStateHandle,
    gps_state: &GpsStateHandle,
    gps_fix: Option<&GpsLocation>,
    mode: LocationMode,
) -> bool {
    map_state.read().set_manual_location_mode(false);
    if gps_fix.is_some_and(|fix| fix.origin == GpsOrigin::Manual) {
        *gps_state.write() = None;
    }
    settings.manual_location_resume_mode = mode;
    if settings.location_mode == mode {
        false
    } else {
        settings.location_mode = mode;
        true
    }
}

fn desktop_endpoint_location_mode(mode: LocationMode) -> bool {
    (cfg!(not(target_arch = "wasm32")) && mode == LocationMode::Radio)
        || (cfg!(target_os = "linux")
            && matches!(
                mode,
                LocationMode::Gnss
                    | LocationMode::Serial
                    | LocationMode::Radio
                    | LocationMode::Network
            ))
        || (cfg!(target_os = "windows")
            && matches!(
                mode,
                LocationMode::Serial | LocationMode::Radio | LocationMode::Network
            ))
}

struct LocationEndpointState<'a> {
    width: f32,
    selected: bool,
    enabled: bool,
    title: &'a str,
    subtitle: &'a str,
    badge: &'a str,
    spec: TextInputSpec,
    value: &'a mut String,
    description: &'a str,
}

fn location_endpoint_card(
    ui: &mut Ui,
    theme: UiTheme,
    endpoint: LocationEndpointState<'_>,
) -> (bool, bool) {
    let LocationEndpointState {
        width,
        selected,
        enabled,
        title,
        subtitle,
        badge,
        spec,
        value,
        description,
    } = endpoint;
    let expanded_height = 108.0;
    let height = if selected { expanded_height } else { 64.0 };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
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
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(FM),
        text_color,
    );
    if !selected {
        ui.painter().text(
            rect.left_top() + vec2(12.0, 35.0),
            Align2::LEFT_TOP,
            subtitle,
            FontId::proportional(9.0),
            theme.text_muted,
        );
    }
    if !badge.is_empty() {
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
            badge,
            FontId::proportional(8.0),
            text_color,
        );
    }

    let field_changed = if selected {
        let input_rect = Rect::from_min_max(
            rect.left_top() + vec2(12.0, 35.0),
            pos2(rect.right() - 12.0, rect.top() + 67.0),
        );
        let mut input_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(input_rect));
        ComponentInputs::text_input(&mut input_ui, theme, spec, value)
    } else {
        false
    };
    if selected {
        ui.painter().text(
            rect.left_bottom() + vec2(12.0, -9.0),
            Align2::LEFT_BOTTOM,
            description,
            FontId::proportional(9.0),
            theme.text_muted,
        );
    }
    if response.clicked() {
        ui.scroll_to_rect(
            Rect::from_min_size(rect.min, vec2(rect.width(), expanded_height)),
            Some(Align::Center),
        );
    }
    (response.clicked(), field_changed)
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn serial_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    width: f32,
    selected: bool,
    enabled: bool,
    port: &mut String,
    baud_rate: &mut u32,
) -> (bool, bool) {
    let expanded_height = 166.0;
    let height = if selected { expanded_height } else { 64.0 };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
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
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        "Serial GPS",
        FontId::proportional(FM),
        text_color,
    );
    ui.painter().text(
        rect.left_top() + vec2(rect.width() - 44.0, 10.0),
        Align2::LEFT_TOP,
        "SER",
        FontId::proportional(8.0),
        text_color,
    );
    if !selected {
        ui.painter().text(
            rect.left_top() + vec2(12.0, 35.0),
            Align2::LEFT_TOP,
            "Direct NMEA receiver",
            FontId::proportional(9.0),
            theme.text_muted,
        );
        return (response.clicked(), false);
    }

    let mut changed = false;
    let ports = available_serial_ports();
    let port_label = if port.is_empty() {
        "Select serial port".to_owned()
    } else {
        port.clone()
    };
    let input_rect = Rect::from_min_max(
        rect.left_top() + vec2(12.0, 35.0),
        pos2(rect.right() - 12.0, rect.top() + 67.0),
    );
    let mut input_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(input_rect));
    ComponentInputs::combo(
        &mut input_ui,
        "settings.serial_gps_port",
        &port_label,
        InputWidth::Fill,
        theme,
        |ui| {
            if ports.is_empty() {
                ui.label("No serial ports detected");
            }
            for available in &ports {
                if ui.selectable_label(port == available, available).clicked() {
                    port.clone_from(available);
                    changed = true;
                }
            }
        },
    );
    let baud_rect = Rect::from_min_max(
        rect.left_top() + vec2(12.0, 73.0),
        pos2(rect.right() - 12.0, rect.top() + 105.0),
    );
    let mut baud_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(baud_rect));
    ComponentInputs::combo(
        &mut baud_ui,
        "settings.serial_gps_baud_rate",
        &format!("{baud_rate} baud"),
        InputWidth::Fill,
        theme,
        |ui| {
            for baud in [4800, 9600, 19200, 38400, 57600, 115200] {
                if ui
                    .selectable_label(*baud_rate == baud, format!("{baud} baud"))
                    .clicked()
                {
                    *baud_rate = baud;
                    changed = true;
                }
            }
        },
    );
    ui.painter().text(
        rect.left_bottom() + vec2(12.0, -9.0),
        Align2::LEFT_BOTTOM,
        "Reads NMEA data directly from the selected receiver",
        FontId::proportional(9.0),
        theme.text_muted,
    );
    if response.clicked() {
        ui.scroll_to_rect(
            Rect::from_min_size(rect.min, vec2(rect.width(), expanded_height)),
            Some(Align::Center),
        );
    }
    (response.clicked(), changed)
}

#[cfg(not(target_arch = "wasm32"))]
fn radio_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    width: f32,
    selected: bool,
    enabled: bool,
    port: &mut u16,
    port_draft: &mut Option<String>,
) -> (bool, bool) {
    let expanded_height = 108.0;
    let height = if selected { expanded_height } else { 64.0 };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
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
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        "Radio GNSS",
        FontId::proportional(FM),
        text_color,
    );
    ui.painter().text(
        rect.left_top() + vec2(rect.width() - 44.0, 10.0),
        Align2::LEFT_TOP,
        "UDP",
        FontId::proportional(8.0),
        text_color,
    );
    if !selected {
        ui.painter().text(
            rect.left_top() + vec2(12.0, 35.0),
            Align2::LEFT_TOP,
            "NMEA input from udp",
            FontId::proportional(9.0),
            theme.text_muted,
        );
        return (response.clicked(), false);
    }

    let port_before = *port;
    let input_id = Id::unique("component_text_input").with("settings.radio_gnss_port");
    let is_focused = ui.memory(|memory| memory.focused() == Some(input_id));
    let draft = port_draft.get_or_insert_with(|| port.to_string());
    if !is_focused && draft.parse::<u16>().ok() != Some(*port) {
        *draft = port.to_string();
    }
    let input_rect = Rect::from_min_max(
        rect.left_top() + vec2(12.0, 35.0),
        pos2(rect.right() - 12.0, rect.top() + 73.0),
    );
    let mut input_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(input_rect));
    ComponentInputs::text_input(
        &mut input_ui,
        theme,
        TextInputSpec::text("settings.radio_gnss_port", "4350").max_chars(5),
        draft,
    );
    let parsed_port = draft.parse::<u16>().ok().filter(|value| *value > 0);
    if let Some(value) = parsed_port {
        *port = value;
    }
    ui.painter().text(
        rect.left_bottom() + vec2(12.0, -9.0),
        Align2::LEFT_BOTTOM,
        if parsed_port.is_some() {
            "Raw NMEA over UDP"
        } else {
            "Port must be 1–65535"
        },
        FontId::proportional(9.0),
        if parsed_port.is_some() {
            theme.text_muted
        } else {
            theme.danger
        },
    );
    if response.clicked() {
        ui.scroll_to_rect(
            Rect::from_min_size(rect.min, vec2(rect.width(), expanded_height)),
            Some(Align::Center),
        );
    }
    (response.clicked(), *port != port_before)
}

struct LocationOptionState<'a> {
    width: f32,
    selected: bool,
    enabled: bool,
    title: &'a str,
    subtitle: &'a str,
    badge: &'a str,
}

fn location_option_card(ui: &mut Ui, theme: UiTheme, option: LocationOptionState<'_>) -> bool {
    let LocationOptionState {
        width,
        selected,
        enabled,
        title,
        subtitle,
        badge,
    } = option;
    let header_only = subtitle.is_empty() && badge.is_empty();
    let title_size = if (cfg!(target_os = "android") || cfg!(target_arch = "wasm32"))
        && title.chars().count() >= 12
    {
        10.0
    } else {
        FM
    };
    let title_y = if header_only { 13.0 } else { 11.0 };
    let title_width = (width - 24.0 - if badge.is_empty() { 0.0 } else { 38.0 }).max(1.0);
    let title_galley = ui.painter().layout(
        title.to_owned(),
        FontId::proportional(title_size),
        theme.text,
        title_width,
    );
    let subtitle_galley = (!subtitle.is_empty()).then(|| {
        ui.painter().layout(
            subtitle.to_owned(),
            FontId::proportional(9.0),
            theme.text_muted,
            (width - 24.0).max(1.0),
        )
    });
    let subtitle_y = subtitle_galley
        .as_ref()
        .map(|_| (title_y + title_galley.size().y + 4.0).max(35.0));
    let min_height: f32 = if header_only { 42.0 } else { 64.0 };
    let content_height = subtitle_galley
        .as_ref()
        .zip(subtitle_y)
        .map_or(title_y + title_galley.size().y + 10.0, |(galley, y)| {
            y + galley.size().y + 10.0
        });
    let height = min_height.max(content_height);
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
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
    ui.painter().galley(
        rect.left_top() + vec2(12.0, title_y),
        title_galley,
        text_color,
    );
    if let (Some(galley), Some(y)) = (subtitle_galley, subtitle_y) {
        ui.painter().galley(
            rect.left_top() + vec2(12.0, y),
            galley,
            if enabled {
                theme.text_muted
            } else {
                theme.text_muted.gamma_multiply(0.65)
            },
        );
    }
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

fn location_source_title(mode: LocationMode, platform: NativeLocationPlatform) -> &'static str {
    match mode {
        LocationMode::Auto => "Automatic",
        LocationMode::Native if platform == NativeLocationPlatform::Windows => "Windows location",
        LocationMode::Gnss if platform == NativeLocationPlatform::Android => "Android GNSS",
        LocationMode::Network if platform == NativeLocationPlatform::Android => "Android Network",
        LocationMode::Gnss if platform == NativeLocationPlatform::Linux => "Linux GPSD",
        LocationMode::Serial => "Serial GPS",
        LocationMode::Radio => "Radio GNSS",
        LocationMode::Native | LocationMode::Gnss => "Native location",
        LocationMode::Network => "Network location",
        LocationMode::WebNetwork => "WebView network",
        LocationMode::Manual => "Manual",
    }
}

fn location_source_description(
    mode: LocationMode,
    platform: NativeLocationPlatform,
) -> &'static str {
    match mode {
        LocationMode::Auto => "Uses the best available signal",
        LocationMode::Native if platform == NativeLocationPlatform::Windows => {
            "Windows location services"
        }
        LocationMode::Gnss if platform == NativeLocationPlatform::Android => {
            "Prefers GNSS, with network fallback until a GNSS fix returns"
        }
        LocationMode::Gnss if platform == NativeLocationPlatform::Linux => "GPSD satellite feed",
        LocationMode::Serial => "Direct NMEA receiver",
        LocationMode::Radio => "NMEA over UDP",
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
        LocationMode::Serial => "SER",
        LocationMode::Radio => "UDP",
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

fn reporting_rate_badge(rate: ReportingRate, settings: &Settings) -> String {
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

fn location_power_title(mode: LocationPowerMode) -> &'static str {
    mode.label()
}

fn location_status_matches(mode: LocationMode, provider: LocationProviderKind) -> bool {
    match mode {
        LocationMode::Auto => provider != LocationProviderKind::Unknown,
        LocationMode::Native => provider != LocationProviderKind::Browser,
        LocationMode::Gnss if cfg!(target_os = "android") => matches!(
            provider,
            LocationProviderKind::AndroidGps | LocationProviderKind::AndroidNetwork
        ),
        LocationMode::Gnss => matches!(
            provider,
            LocationProviderKind::AndroidGps
                | LocationProviderKind::WindowsLocation
                | LocationProviderKind::LinuxGpsd
        ),
        LocationMode::Serial => provider == LocationProviderKind::SerialGps,
        LocationMode::Radio => provider == LocationProviderKind::Nmea,
        LocationMode::Network => matches!(
            provider,
            LocationProviderKind::AndroidNetwork | LocationProviderKind::NetworkLocation
        ),
        LocationMode::WebNetwork => provider == LocationProviderKind::Browser,
        LocationMode::Manual => provider == LocationProviderKind::Unknown,
    }
}
