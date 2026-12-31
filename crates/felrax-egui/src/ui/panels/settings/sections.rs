//! Settings section definitions and navigation behavior.

mod display;
mod general;
mod location;
mod location_ui;
mod map_display;
mod notifications;
mod pli;
mod storage;

use super::{
    ComponentRows, DispatcherEvent, MaintenanceInput, PluginCommand, S18, SettingsPanel,
    TileCacheLimit, Ui, UiTheme,
};
use felrax_core::group::discovery::publish_group_roster;
use felrax_core::time::now_ts;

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

        let (general_changed, callsign_saved, section_mask) =
            self.show_general_section(ui, theme, &mut profile, open_sections);
        changed |= general_changed;
        open_sections = section_mask;

        ui.add_space(S18);
        let (location_changed, section_mask) =
            self.show_location_section(ui, theme, &mut profile, open_sections);
        changed |= location_changed;
        open_sections = section_mask;

        ui.add_space(S18);
        let (map_changed, section_mask) =
            self.show_map_section(ui, theme, &mut profile, open_sections);
        changed |= map_changed;
        open_sections = section_mask;

        ui.add_space(S18);
        let sizes_changed = map_display::marker_size_controls(
            ui,
            theme,
            &mut open_sections,
            &mut profile.settings.marker_sizes,
        );
        let pointer_down = ui.input(|input| input.pointer.any_down());
        changed |= self.marker_sizes.settle(sizes_changed, pointer_down);

        ui.add_space(S18);
        let (notification_changed, section_mask) =
            self.show_notification_section(ui, theme, &mut profile, open_sections);
        changed |= notification_changed;
        open_sections = section_mask;

        #[cfg(target_os = "android")]
        {
            let (display_changed, section_mask) =
                self.show_display_section(ui, theme, &mut profile, open_sections);
            changed |= display_changed;
            open_sections = section_mask;
        }

        ui.add_space(S18);
        open_sections = self.show_storage_section(
            ui,
            theme,
            &mut profile,
            open_sections,
            clear_local_objects_clicked,
            server_replay_cache_change,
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
        drop(profile);
        if sizes_changed && !self.profile_store.is_hosted_view() {
            self.dispatcher.dispatch(DispatcherEvent::ProfileChanged);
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
