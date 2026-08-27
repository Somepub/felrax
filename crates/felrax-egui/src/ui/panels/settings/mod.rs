use crate::ui::components::tokens::*;

mod controls;
mod sections;

use crate::ui::{
    components::{
        ComponentButtons, ComponentIcons, ComponentInputs, ComponentLayout, InputWidth, PanelShell,
        TextInputSpec, UiIcon, UiTheme,
    },
    state::UiStateHandle,
    widgets::{Confirmation, ConfirmationResult},
};
use controls::*;
use eframe::egui::{
    Align2, DragValue, FontId, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use felrax_core::dispatcher::DispatcherHandle;
use felrax_core::map::MaintenanceInput;
use felrax_core::platform::gps::GpsManager;
use felrax_core::plugin::PluginCommand;
use felrax_core::profile::{CoordinateFormat, LocationSource, ProfileStoreHandle, ReportingRate};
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
    confirm_clear_local_objects: bool,
    open_sections: u8,
}

impl SettingsPanel {
    pub fn new(
        menu_state: UiStateHandle,
        profile_store: ProfileStoreHandle,
        gps: Option<Arc<GpsManager>>,
        dispatcher: DispatcherHandle,
        open_sections: u8,
    ) -> Self {
        Self {
            menu_state,
            profile_store,
            gps,
            dispatcher,
            confirm_clear_local_objects: false,
            open_sections,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_settings {
            return;
        }

        let mut clear_local_objects_clicked = false;

        let response = PanelShell::new("settings_panel")
            .title("Settings")
            .subtitle("Device & reporting")
            .icon(UiIcon::Settings)
            .show(ui, |ui, theme| {
                self.show_body(ui, theme, &mut clear_local_objects_clicked);
            });

        if response.close_clicked {
            self.menu_state.write().show_settings = false;
        }

        if clear_local_objects_clicked {
            self.confirm_clear_local_objects = true;
        }

        if self.confirm_clear_local_objects {
            match (Confirmation {
                id: "clear_local_map_objects",
                title: "Clear locally stored objects?",
                message: "This removes locally cached map objects from this device and the current map. Nothing is deleted from the network; shared objects can be downloaded again on the next sync.",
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
    }

    pub fn open_sections(&self) -> u8 {
        self.open_sections
    }

    pub(crate) fn set_device_location_enabled(&self, enabled: bool) {
        let (callsign, settings, map_camera) = {
            let profile_handle = self.profile_store.profile();
            let mut profile = profile_handle.write();
            if profile.settings.location_enabled == enabled {
                return;
            }
            profile.settings.location_enabled = enabled;
            (
                profile.identity.callsign.clone(),
                profile.settings.clone(),
                profile.map_camera,
            )
        };
        if self.profile_store.is_hosted_view() {
            self.profile_store
                .forward_hosted_command(PluginCommand::UpdateUiProfile {
                    callsign,
                    settings,
                    map_camera,
                });
            return;
        }
        self.apply_location_settings(&settings);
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
