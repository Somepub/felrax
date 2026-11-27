//! Application settings controls and sections.

use felrax_core::profile::Settings;

use crate::request_shutdown;
use crate::ui::components::tokens::*;

mod controls;
mod sections;

use crate::ui::{
    components::{
        ChoiceChip, ComponentButtons, ComponentIcons, ComponentInputs, ComponentLayout,
        ComponentRows, ComponentSelect, ComponentSelection, MilSymbolBuilder, PanelShell,
        TextInputSpec, UiIcon, UiTheme, paint_named_phosphor_icon,
    },
    state::UiStateHandle,
    widgets::{Confirmation, ConfirmationResult},
};
use controls::*;
use eframe::egui::{
    Align, Align2, Button, DragValue, FontId, Id, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use egui_phosphor_icons::Icon;
use felrax_core::dispatcher::{DispatcherEvent, DispatcherHandle};
use felrax_core::map::{
    MaintenanceInput, MapStateHandle, VehicleModelCategory, VehicleModelIdentity,
};
use felrax_core::platform::gps::{
    GpsLocation, GpsManager, GpsOrigin, GpsStateHandle, LocationFixState, LocationProviderKind,
    LocationStatusHandle, apply_profile_settings,
};
use felrax_core::plugin::PluginCommand;
use felrax_core::profile::{
    CoordinateFormat, LocationMode, LocationPowerMode, ManualIntervalUnit, PliSymbolStyle,
    ProfileStoreHandle, ReportingRate, TileCacheLimit,
};
use felrax_core::time::format_device_last_report;
use std::sync::{Arc, OnceLock};

const SECTION_DEVICE: u8 = 1 << 0;
const SECTION_LOCATION: u8 = 1 << 1;
const SECTION_MAP: u8 = 1 << 2;
#[cfg(target_os = "android")]
const SECTION_DISPLAY: u8 = 1 << 3;
const SECTION_STORAGE: u8 = 1 << 4;
const SECTION_NOTIFICATIONS: u8 = 1 << 5;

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
    confirm_clear_chat_history: bool,
    confirm_clear_tile_cache: bool,
    confirm_reset_profile: bool,
    confirm_delete_all_local_data: bool,
    pending_server_replay_cache_enabled: Option<bool>,
    open_sections: u8,
    callsign_draft: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    radio_gnss_port_draft: Option<String>,
    pli_icon_search: String,
    pli_vehicle_search: String,
    pli_settings_open: bool,
    #[cfg(target_arch = "wasm32")]
    browser_notification_default_initialized: bool,
}

/// Runtime dependencies used to create the settings panel.
pub struct SettingsPanelDependencies {
    /// Shared UI state controlling panel visibility.
    pub menu_state: UiStateHandle,
    /// Profile storage and update handle.
    pub profile_store: ProfileStoreHandle,
    /// Optional native GNSS manager.
    pub gps: Option<Arc<GpsManager>>,
    /// Runtime dispatcher for settings actions.
    pub dispatcher: DispatcherHandle,
    /// Current location provider status.
    pub location_status: LocationStatusHandle,
    /// Current location fix state.
    pub gps_state: GpsStateHandle,
    /// Shared map state used by location controls.
    pub map_state: MapStateHandle,
    /// Bitmask of settings sections that should start open.
    pub open_sections: u8,
}

impl SettingsPanel {
    pub fn new(dependencies: SettingsPanelDependencies) -> Self {
        let SettingsPanelDependencies {
            menu_state,
            profile_store,
            gps,
            dispatcher,
            location_status,
            gps_state,
            map_state,
            open_sections,
        } = dependencies;
        Self {
            menu_state,
            profile_store,
            gps,
            dispatcher,
            location_status,
            gps_state,
            map_state,
            confirm_clear_local_objects: false,
            confirm_clear_chat_history: false,
            confirm_clear_tile_cache: false,
            confirm_reset_profile: false,
            confirm_delete_all_local_data: false,
            pending_server_replay_cache_enabled: None,
            open_sections,
            callsign_draft: None,
            #[cfg(not(target_arch = "wasm32"))]
            radio_gnss_port_draft: None,
            pli_icon_search: String::new(),
            pli_vehicle_search: String::new(),
            pli_settings_open: true,
            #[cfg(target_arch = "wasm32")]
            browser_notification_default_initialized: false,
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
                message: "This removes locally materialized map objects from this device and the current map. Nothing is deleted from the network. Static-key and transport-only history can rebuild from the server.",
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

        self.show_file_cleanup_confirmations(ui);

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
                    "Felrax will close after saving this setting. Open it again to fetch server history from cursor zero. The encrypted map snapshot remains available because previously consumed encrypted messages cannot be decrypted twice.",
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
                    request_shutdown();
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

    fn show_file_cleanup_confirmations(&mut self, ui: &mut Ui) {
        if self.confirm_clear_chat_history {
            match (Confirmation {
                id: "clear_chat_history",
                title: "Delete local chat history?",
                message: "This deletes this device's encrypted chat-history file. Network messages are not deleted.",
                confirm_label: "Delete chat history",
                destructive: true,
            }).show(ui.ctx()) {
                Some(ConfirmationResult::Confirmed) => {
                    self.remove_data_file("chat-history.enc");
                    self.confirm_clear_chat_history = false;
                }
                Some(ConfirmationResult::Cancelled) => self.confirm_clear_chat_history = false,
                None => {}
            }
        }
        if self.confirm_clear_tile_cache {
            match (Confirmation {
                id: "clear_tile_cache",
                title: "Delete cached tiles?",
                message: "This clears only downloaded online map tiles. Local tile sources are kept.",
                confirm_label: "Delete tile cache",
                destructive: true,
            }).show(ui.ctx()) {
                Some(ConfirmationResult::Confirmed) => {
                    self.remove_tile_cache();
                    self.confirm_clear_tile_cache = false;
                }
                Some(ConfirmationResult::Cancelled) => self.confirm_clear_tile_cache = false,
                None => {}
            }
        }
        if self.confirm_reset_profile {
            match (Confirmation {
                id: "reset_profile",
                title: "Delete local profile?",
                message: "This permanently deletes this device identity, group credentials, and settings. Felrax will close afterward.",
                confirm_label: "Delete profile and close",
                destructive: true,
            }).show(ui.ctx()) {
                Some(ConfirmationResult::Confirmed) => {
                    self.remove_data_file("profile.enc");
                    request_shutdown();
                    self.confirm_reset_profile = false;
                }
                Some(ConfirmationResult::Cancelled) => self.confirm_reset_profile = false,
                None => {}
            }
        }
        if self.confirm_delete_all_local_data {
            match (Confirmation {
                id: "delete_all_local_data",
                title: "Delete all local data?",
                message: "This permanently deletes the profile, device identity, group credentials, map objects, chat history, replay state, location state, and downloaded tiles. Felrax will close afterward.",
                confirm_label: "Delete everything and close",
                destructive: true,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    request_shutdown();
                    self.remove_all_local_data();
                    self.confirm_delete_all_local_data = false;
                }
                Some(ConfirmationResult::Cancelled) => {
                    self.confirm_delete_all_local_data = false;
                }
                None => {}
            }
        }
    }

    fn remove_data_file(&self, name: &str) {
        let Some(directory) = self.profile_store.data_dir() else {
            return;
        };
        let path = directory.join(name);
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::error!("Unable to remove {}: {error}", path.display());
        }
    }

    fn remove_tile_cache(&self) {
        let Some(directory) = self.profile_store.data_dir() else {
            return;
        };
        let path = directory.join("tile_cache");
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                log::error!("Refusing to clear symlinked tile cache {}", path.display());
            }
            Ok(_) => {
                if let Err(error) = std::fs::remove_dir_all(&path) {
                    log::error!("Unable to clear tile cache {}: {error}", path.display());
                } else if let Err(error) = std::fs::create_dir_all(&path) {
                    log::error!("Unable to recreate tile cache {}: {error}", path.display());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::error!("Unable to inspect tile cache {}: {error}", path.display()),
        }
    }

    fn remove_all_local_data(&self) {
        let Some(directory) = self.profile_store.data_dir() else {
            return;
        };
        let metadata = match std::fs::symlink_metadata(&directory) {
            Ok(metadata) => metadata,
            Err(error) => {
                log::error!(
                    "Unable to inspect local data {}: {error}",
                    directory.display()
                );
                return;
            }
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            log::error!(
                "Refusing to clear invalid local data directory {}",
                directory.display()
            );
            return;
        }
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                log::error!(
                    "Unable to enumerate local data {}: {error}",
                    directory.display()
                );
                return;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let result = match entry.file_type() {
                Ok(kind) if kind.is_dir() && !kind.is_symlink() => std::fs::remove_dir_all(&path),
                Ok(_) => std::fs::remove_file(&path),
                Err(error) => {
                    log::error!(
                        "Unable to inspect local data item {}: {error}",
                        path.display()
                    );
                    continue;
                }
            };
            if let Err(error) = result {
                log::error!(
                    "Unable to remove local data item {}: {error}",
                    path.display()
                );
            }
        }
    }

    fn apply_location_settings(&self, settings: &Settings) {
        let Some(gps) = &self.gps else {
            return;
        };
        if let Err(error) = apply_profile_settings(gps, settings) {
            log::warn!("Unable to apply location settings: {error}");
        }
    }
}
