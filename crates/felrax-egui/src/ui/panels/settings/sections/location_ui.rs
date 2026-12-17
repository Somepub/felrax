use super::super::{
    Button, ComponentRows, DragValue, FS, GpsOrigin, LocationFixState, LocationMode,
    LocationPowerMode, ManualIntervalUnit, ReportingRate, RichText, S4, S6, S8, S12,
    SECTION_LOCATION, SW, SettingsPanel, Stroke, TextInputSpec, Ui, UiIcon, UiTheme,
};
use super::super::{collapsible_card, format_device_last_report};
#[cfg(not(target_arch = "wasm32"))]
use super::location::radio_location_card;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use super::location::serial_location_card;
use super::location::{
    ActiveLocationState, LocationEndpointState, LocationOptionState, active_location_card,
    desktop_endpoint_location_mode, location_endpoint_card, location_option_card,
    location_power_title, location_share_card, location_source_badge, location_source_description,
    location_source_title, location_status_matches, manual_location_card, manual_resume_mode,
    reporting_rate_badge, reporting_rate_description, reporting_rate_title, select_location_source,
};
use felrax_core::profile::{LocalProfile, NativeLocationPlatform};

impl SettingsPanel {
    pub(super) fn show_location_section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        profile: &mut LocalProfile,
        section_mask: u8,
    ) -> (bool, u8) {
        let mut open_sections = section_mask;
        let mut changed = false;
        #[cfg(not(target_arch = "wasm32"))]
        let radio_gnss_port_draft = &mut self.radio_gnss_port_draft;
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
        (changed, open_sections)
    }
}
