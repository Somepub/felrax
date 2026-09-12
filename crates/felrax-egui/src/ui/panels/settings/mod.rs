use crate::ui::components::tokens::*;

mod controls;
mod sections;

use crate::ui::{
    components::{
        ComponentButtons, ComponentIcons, ComponentInputs, ComponentLayout, ComponentRows,
        InputWidth, PanelShell, TextInputSpec, UiIcon, UiTheme,
    },
    state::UiStateHandle,
    widgets::{Confirmation, ConfirmationResult},
};
use controls::*;
use eframe::egui::{
    Align, Align2, Button, ComboBox, DragValue, FontId, Id, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use felrax_core::dispatcher::{DispatcherEvent, DispatcherHandle};
use felrax_core::map::{MaintenanceInput, MapStateHandle};
use felrax_core::platform::gps::{
    GpsLocation, GpsManager, GpsOrigin, GpsStateHandle, LocationFixState, LocationProviderKind,
    LocationStatusHandle, apply_profile_settings,
};
use felrax_core::plugin::PluginCommand;
use felrax_core::profile::{
    CoordinateFormat, LocationMode, ManualIntervalUnit, ProfileStoreHandle, ReportingRate,
    TileCacheLimit,
};
use felrax_core::time::format_device_last_report;
use std::sync::Arc;

const SECTION_DEVICE: u8 = 1 << 0;
const SECTION_LOCATION: u8 = 1 << 1;
const SECTION_MAP: u8 = 1 << 2;
#[cfg(target_os = "android")]
const SECTION_DISPLAY: u8 = 1 << 3;
const SECTION_STORAGE: u8 = 1 << 4;

#[cfg(target_os = "android")]
use felrax_core::profile::ScreenOrientation;

#[cfg(target_os = "android")]
use felrax_core::platform::orientation::set_orientation;

pub struct SettingsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
    gps: Option<Arc<GpsManager>>,
    dispatcher: DispatcherHandle,
    location_status: LocationStatusHandle,
    gps_state: GpsStateHandle,
    map_state: MapStateHandle,
    confirm_clear_local_objects: bool,
    pending_server_replay_cache_enabled: Option<bool>,
    open_sections: u8,
    callsign_draft: Option<String>,
}

impl SettingsPanel {
    pub fn new(
        menu_state: UiStateHandle,
        profile_store: ProfileStoreHandle,
        gps: Option<Arc<GpsManager>>,
        dispatcher: DispatcherHandle,
        location_status: LocationStatusHandle,
        gps_state: GpsStateHandle,
        map_state: MapStateHandle,
        open_sections: u8,
    ) -> Self {
        Self {
            menu_state,
            profile_store,
            gps,
            dispatcher,
            location_status,
            gps_state,
            map_state,
            confirm_clear_local_objects: false,
            pending_server_replay_cache_enabled: None,
            open_sections,
            callsign_draft: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<TileCacheLimit> {
        if !self.menu_state.read().show_settings {
            return None;
        }

        let mut clear_local_objects_clicked = false;
        let mut server_replay_cache_change = None;
        let mut tile_cache_limit_changed = None;

        let response = PanelShell::new("settings_panel")
            .title("Settings")
            .subtitle("Device & reporting")
            .icon(UiIcon::Settings)
            .show(ui, |ui, theme| {
                tile_cache_limit_changed = self.show_body(
                    ui,
                    theme,
                    &mut clear_local_objects_clicked,
                    &mut server_replay_cache_change,
                );
            });

        if response.close_clicked {
            self.menu_state.write().show_settings = false;
        }

        if clear_local_objects_clicked {
            self.confirm_clear_local_objects = true;
        }
        if server_replay_cache_change.is_some() {
            self.pending_server_replay_cache_enabled = server_replay_cache_change;
        }

        if self.confirm_clear_local_objects {
            match (Confirmation {
                id: "clear_local_map_objects",
                title: "Clear locally stored objects?",
                message: "This removes locally materialized map objects from this device and the current map. Nothing is deleted from the network. Static-key and transport-only history can rebuild from the server; previously consumed MLS history may require a new encrypted snapshot.",
                confirm_label: "Clear objects",
                destructive: true,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    if self.profile_store.is_hosted_view() {
                        self.profile_store
                            .forward_hosted_command(PluginCommand::ClearLocalMapObjects);
                    } else {
                        self.dispatcher
                            .dispatch_maintenance(MaintenanceInput::ClearLocalMapObjects);
                    }
                    self.confirm_clear_local_objects = false;
                }
                Some(ConfirmationResult::Cancelled) => {
                    self.confirm_clear_local_objects = false;
                }
                None => {}
            }
        }

        if let Some(enabled) = self.pending_server_replay_cache_enabled {
            let (title, message, confirm_label, destructive) = if enabled {
                (
                    "Enable server replay cache?",
                    "Felrax will close after saving this setting. Open it again to resume cached server replay progress.",
                    "Enable and close",
                    false,
                )
            } else {
                (
                    "Disable server replay cache?",
                    "Felrax will close after saving this setting. Open it again to fetch server history from cursor zero. The encrypted map snapshot remains available because previously consumed MLS messages cannot be decrypted twice.",
                    "Disable and close",
                    true,
                )
            };
            match (Confirmation {
                id: "server_replay_cache_shutdown",
                title,
                message,
                confirm_label,
                destructive,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    self.profile_store.edit(|profile| {
                        profile.settings.server_replay_cache_enabled = enabled;
                    });
                    self.dispatcher.dispatch(DispatcherEvent::ProfileChanged);
                    crate::request_shutdown();
                    self.pending_server_replay_cache_enabled = None;
                }
                Some(ConfirmationResult::Cancelled) => {
                    self.pending_server_replay_cache_enabled = None;
                }
                None => {}
            }
        }

        tile_cache_limit_changed
    }

    pub fn open_sections(&self) -> u8 {
        self.open_sections
    }

    fn apply_location_settings(&self, settings: &felrax_core::profile::Settings) {
        let Some(gps) = &self.gps else {
            return;
        };
        if let Err(error) = apply_profile_settings(gps, settings) {
            log::warn!("Unable to apply location settings: {error}");
        }
    }
}
