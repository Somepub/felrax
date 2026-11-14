//! Application UI composition for the Felrax UI.

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
use crate::desktop_notifications::DesktopNotificationService;
#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
use crate::desktop_tray::DesktopTray;
use crate::map;
#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::PowerProfilerPanel;
use crate::ui_runtime::UiRuntime;
use crate::{
    shutdown_requested,
    ui::{
        get_main_frame,
        panels::{
            AboutPanel, CodexPanel, FeatureToolsPanel, GroupsPanel, MapObjectsPanel,
            NetworkMonitorPanel, ObjectInfoPanel, PluginsPanel, SettingsPanel, TrackHistoryPanel,
        },
        state::{Panel, UiSessionState, UiStateHandle},
        toast::{ToastAction, Toasts},
        widgets::{Chat, FavoritesWidget, FpsCounter, GroupSendWidget, LoadingIndicator},
    },
};
use eframe::egui::{CentralPanel, Rect, Ui};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::Point,
    map::{FeatureInput, MaintenanceInput, MapClickContext, MapObjectPayload},
    platform::gps::{GpsLocation, GpsOrigin, apply_profile_settings},
    plugin::PluginCommand,
    profile::{LocationMode, MapCamera, ProfileStoreHandle},
    time::now_ts,
};
use galileo_egui::{EguiMap, EguiMapState};
use std::{collections::BTreeSet, path::PathBuf};
use web_time::{Duration, Instant};

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::CameraFeedPanel;
#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::NotificationsPanel;

const DISPLAY_SCALE_EPSILON: f32 = 0.01;

/// Stateful egui application view for the Felrax map and its panels.
pub struct FelraxUi {
    pub(super) map_state: EguiMapState,
    pub(super) runtime: UiRuntime,
    pub(super) storage: UiSessionState,
    pub(super) menu_state: UiStateHandle,
    pub(super) tile_cache_dir: PathBuf,
    pub(super) base_tile: map::BaseTile,
    pub(super) active_local_tile: Option<String>,
    pub(super) map_rect: Rect,
    pub(super) radial_menu_uid: Option<String>,
    pub(super) pending_map_object_delete: Option<String>,
    pub(super) pending_feature_move: Option<String>,
    pub(super) editing_feature_uid: Option<String>,
    pub(super) add_map_context: Option<MapClickContext>,
    pub(super) add_map_flow: AddMapFlow,
    pub(super) profile_store: ProfileStoreHandle,
    pub(super) last_saved_camera: Option<MapCamera>,
    pub(super) pending_camera_restore: Option<MapCamera>,
    pub(super) pending_initial_location: Option<Instant>,
    pub(super) last_camera_save_at: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) camera_save_tx: std::sync::mpsc::Sender<MapCamera>,
    pub(super) last_map_dpi: f32,
    pub(super) last_ui_perf_log_at: Instant,
    pub(super) last_memory_log_at: Instant,
    pub(super) last_invite_poll_at: Instant,
    pub(super) manual_location_placement: bool,

    pub(super) feature_tools: FeatureToolsPanel,
    pub(super) plugins: PluginsPanel,
    pub(super) settings: SettingsPanel,
    pub(super) groups: GroupsPanel,
    pub(super) object_info: ObjectInfoPanel,
    pub(super) map_objects: MapObjectsPanel,
    pub(super) network_monitor: NetworkMonitorPanel,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) power_profiler: PowerProfilerPanel,
    pub(super) routes: TrackHistoryPanel,
    pub(super) about: AboutPanel,
    pub(super) codex: CodexPanel,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) notifications: NotificationsPanel,
    pub(super) guide_tour_prompt: bool,
    pub(super) favorites: FavoritesWidget,
    pub(super) group_send: GroupSendWidget,
    pub(super) loading_indicator: LoadingIndicator,
    pub(super) chat: Chat,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) camera_feed: CameraFeedPanel,
    pub(super) fps_counter: FpsCounter,
    pub(super) toasts: Toasts,
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub(super) _desktop_notifications: Option<DesktopNotificationService>,
    pub(super) notified_group_invites: BTreeSet<String>,
    pub(super) notified_group_events: BTreeSet<String>,
    pub(super) embedded_host: bool,
    #[cfg(all(
        feature = "desktop-tray",
        not(target_os = "android"),
        not(target_arch = "wasm32")
    ))]
    pub(super) desktop_tray: Option<DesktopTray>,
    #[cfg(all(
        feature = "desktop-tray",
        not(target_os = "android"),
        not(target_arch = "wasm32")
    ))]
    pub(super) desktop_tray_attempted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AddMapFlow {
    Radial,
    FeaturePicker,
    SidebarPicker,
}

impl FelraxUi {
    /// Release map and tile caches in response to platform memory pressure.
    pub fn trim_map_memory(&mut self, aggressive: bool) {
        self.map_state.trim_memory(aggressive);
    }

    /// Draw one UI frame into the host egui surface.
    pub fn show_ui(&mut self, ui: &mut Ui) {
        #[cfg(all(
            feature = "desktop-tray",
            not(target_os = "android"),
            not(target_arch = "wasm32")
        ))]
        self.poll_desktop_tray(ui.ctx());

        if shutdown_requested() {
            ui.ctx()
                .send_viewport_cmd(eframe::egui::ViewportCommand::Close);
            return;
        }
        #[cfg(all(
            feature = "desktop-tray",
            not(target_os = "android"),
            not(target_arch = "wasm32")
        ))]
        if self
            .desktop_tray
            .as_ref()
            .is_some_and(|tray| tray.hide_on_close(ui.ctx()))
        {
            return;
        }
        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        self.runtime
            .context()
            .notifications
            .set_app_foreground(crate::desktop_notifications::is_window_available(ui.ctx()));
        #[cfg(target_os = "android")]
        self.runtime
            .context()
            .notifications
            .set_app_foreground(true);
        let frame_started_at = Instant::now();
        let (frame_time, frame_has_input) = ui
            .ctx()
            .input(|input| (input.time, !input.raw.events.is_empty()));
        let maintenance_started_at = Instant::now();
        self.run_maintenance(ui.ctx());
        let maintenance_ms = maintenance_started_at.elapsed().as_millis();

        let dispatcher = self.runtime.dispatcher();
        let map_state_handle = self.runtime.map_state();
        let profile = self.runtime.profile();

        self.manual_location_placement = map_state_handle.read().is_manual_location_mode();

        {
            let state = map_state_handle.read();
            let hidden = state.hidden_feature_uids.read();
            self.storage
                .deleted_feature_uids
                .retain(|uid| hidden.contains(uid));
        }

        let (callsign, show_map_grid) = {
            let profile = profile.read();
            (
                profile.identity.callsign.clone(),
                profile.settings.show_map_grid,
            )
        };

        let (marker_meta, current_gps, mut empty_map_click, mut add_menu_request) = {
            let state = map_state_handle.read();

            (
                state.marker_meta.clone(),
                state.current_gps.clone(),
                state.take_empty_map_clicked(),
                state.add_menu_request.write().take(),
            )
        };

        if let Some(uid) = self.pending_feature_move.clone()
            && let Some(context) = add_menu_request.or(empty_map_click)
        {
            let feature = {
                let state = map_state_handle.read();
                state
                    .object_info
                    .read()
                    .get(&uid)
                    .and_then(|info| match &info.payload {
                        MapObjectPayload::Feature(feature) => Some(feature.clone()),
                        _ => None,
                    })
            };
            if let Some(mut feature) = feature {
                feature.pos = Some(Point {
                    lat: context.latitude,
                    lon: context.longitude,
                });
                dispatcher.dispatch_feature(FeatureInput::Update { feature });
            }
            self.pending_feature_move = None;
            add_menu_request = None;
            empty_map_click = None;
        }

        if empty_map_click.is_some() || add_menu_request.is_some() {
            self.object_info.close();
        }

        if self.manual_location_placement {
            if let Some(context) = add_menu_request.or(empty_map_click) {
                self.set_manual_location(context, &dispatcher);
            }
        } else if let Some(context) = add_menu_request {
            self.add_map_context = Some(context);
            self.add_map_flow = AddMapFlow::Radial;
        }

        let mut map_widget_ms = 0_u128;
        let mut map_widget_duration = Duration::ZERO;
        let mut overlays_ms = 0_u128;
        CentralPanel::default()
            .frame(get_main_frame())
            .show(ui, |ui| {
                let map_started_at = Instant::now();
                self.show_map(ui);
                map_widget_duration = map_started_at.elapsed();
                map_widget_ms = map_widget_duration.as_millis();
                let overlays_started_at = Instant::now();
                self.restore_saved_camera(ui.ctx());
                if show_map_grid {
                    self.paint_map_grid(ui);
                }
                if let Some(map) = self.map_state.shared_map().try_read() {
                    self.routes.paint_overlay(ui, &map, self.map_rect);
                } else {
                    ui.ctx().request_repaint();
                }
                self.paint_internal_feature_markers(ui);
                self.paint_point_overlays(ui);
                self.paint_selection_highlights(ui);
                self.paint_marker_cursor_preview(ui, &marker_meta);
                self.show_map_widgets(ui, current_gps, callsign, marker_meta, dispatcher);
                if !self.embedded_host {
                    let mut menu_state = self.menu_state.write();
                    if menu_state.return_to_codex_when_closed && menu_state.active_panel().is_none()
                    {
                        menu_state.return_to_codex_when_closed = false;
                        menu_state.open_panel(Panel::Codex);
                    }
                }
                if !self.embedded_host {
                    self.show_panels(ui);
                }
                overlays_ms = overlays_started_at.elapsed().as_millis();
            });

        let toast_started_at = Instant::now();
        for action in self.toasts.show(ui) {
            if matches!(action, ToastAction::OpenGroups) {
                self.menu_state.write().open_panel(Panel::Groups);
            }
        }
        if self.guide_tour_prompt
            && crate::ui::panels::show_first_launch_prompt(
                ui.ctx(),
                &self.profile_store,
                &self.menu_state,
            )
        {
            self.guide_tour_prompt = false;
        }
        let toast_ms = toast_started_at.elapsed().as_millis();
        let persist_started_at = Instant::now();
        self.persist_map_camera(false);
        let persist_ms = persist_started_at.elapsed().as_millis();
        let frame_duration = frame_started_at.elapsed();
        let total_ms = frame_duration.as_millis();
        let map_redraw_count = self.map_state.map_redraw_count();
        if self.fps_counter.is_enabled() {
            let (map_gpu_render_ms, map_gpu_sample_count) = self.map_state.renderer().gpu_timing();
            self.fps_counter.record_frame(
                frame_time,
                frame_has_input,
                map_redraw_count,
                map_gpu_sample_count,
                map_gpu_render_ms,
                frame_duration
                    .saturating_sub(map_widget_duration)
                    .as_secs_f64()
                    * 1000.0,
                map_widget_duration.as_secs_f64() * 1000.0,
            );
        }
        if total_ms >= 50 && self.last_ui_perf_log_at.elapsed() >= Duration::from_secs(5) {
            let (map_gpu_render_ms, map_gpu_sample_count) = self.map_state.renderer().gpu_timing();
            let (map_render_cpu_ms, map_draw_batches, map_bundles, map_resolves) =
                self.map_state.renderer().render_workload();
            log::warn!(
                "Felrax UI frame breakdown maintenance_ms={} map_ms={} map_render_cpu_ms={:.1} map_draw_batches={} map_bundles={} map_resolves={} map_gpu_ms={:?} map_gpu_samples={} overlays_ms={} toast_ms={} camera_persist_ms={} total_ms={}",
                maintenance_ms,
                map_widget_ms,
                map_render_cpu_ms,
                map_draw_batches,
                map_bundles,
                map_resolves,
                map_gpu_render_ms,
                map_gpu_sample_count,
                overlays_ms,
                toast_ms,
                persist_ms,
                total_ms
            );
            self.last_ui_perf_log_at = Instant::now();
        }
    }

    /// Draw one frame below a reserved inset, measured in egui points.
    pub fn show_ui_with_top_inset(&mut self, ui: &mut Ui, top_inset: f32) {
        if top_inset > 0.0 {
            ui.add_space(top_inset);
        }
        self.show_ui(ui);
    }

    fn show_map(&mut self, ui: &mut Ui) {
        self.map_rect = ui.available_rect_before_wrap();
        EguiMap::new(&mut self.map_state).show_ui(ui);
        let shared_map = self.map_state.shared_map();
        let Some(map) = shared_map.try_read() else {
            ui.ctx().request_repaint();
            return;
        };
        let dpi = map.view().dpi_scale_factor();
        if display_scale_changed(self.last_map_dpi, dpi) {
            self.last_map_dpi = dpi;
            self.runtime
                .dispatcher()
                .dispatch_maintenance(MaintenanceInput::RefreshDisplayScale);
        }
    }

    fn set_manual_location(&mut self, context: MapClickContext, dispatcher: &DispatcherHandle) {
        let hosted_update = {
            let profile_handle = self.profile_store.profile();
            let mut profile = profile_handle.write();
            if !profile.settings.manual_location_device_override
                && profile.settings.location_mode != LocationMode::Manual
            {
                profile.settings.manual_location_resume_mode = profile.settings.location_mode;
                profile.settings.location_mode = LocationMode::Manual;
                Some((
                    profile.identity.callsign.clone(),
                    profile.settings.clone(),
                    profile.map_camera,
                ))
            } else {
                None
            }
        };
        if let Some((callsign, settings, map_camera)) = hosted_update {
            if self.profile_store.is_hosted_view() {
                self.profile_store
                    .forward_hosted_command(PluginCommand::UpdateUiProfile {
                        callsign,
                        settings,
                        map_camera,
                    });
            } else {
                let context = self.runtime.context();
                if let Some(gps) = &context.gps
                    && let Err(error) = apply_profile_settings(gps, &settings)
                {
                    log::warn!("Unable to pause device location for manual position: {error}");
                }
                self.profile_store.save();
            }
        }
        dispatcher.dispatch_gps(GpsLocation {
            latitude: context.latitude,
            longitude: context.longitude,
            accuracy: 0.0,
            timestamp: now_ts().seconds.max(0) as u64,
            origin: GpsOrigin::Manual,
            ..GpsLocation::default()
        });
        self.manual_location_placement = false;
        self.runtime
            .map_state()
            .read()
            .set_manual_location_mode(false);
        self.add_map_context = None;
        self.add_map_flow = AddMapFlow::Radial;
    }

    #[cfg(all(
        feature = "desktop-tray",
        not(target_os = "android"),
        not(target_arch = "wasm32")
    ))]
    fn poll_desktop_tray(&mut self, ctx: &eframe::egui::Context) {
        if !self.desktop_tray_attempted {
            self.desktop_tray_attempted = true;
            match DesktopTray::create(ctx) {
                Ok(tray) => self.desktop_tray = Some(tray),
                Err(error) => log::warn!("Desktop tray is unavailable: {error}"),
            }
        }
    }
}

fn display_scale_changed(previous: f32, current: f32) -> bool {
    (previous - current).abs() > DISPLAY_SCALE_EPSILON
}

#[cfg(test)]
mod tests {
    use super::display_scale_changed;
    use crate::map::BaseTile;
    use crate::ui::tiles::{decode_base_tile, encode_base_tile};

    #[test]
    fn display_scale_refresh_ignores_jitter_but_detects_real_dpi_change() {
        assert!(!display_scale_changed(2.0, 2.005));
        assert!(display_scale_changed(1.0, 2.0));
    }

    #[test]
    fn base_tile_profile_key_round_trips() {
        let tile = BaseTile::NasaGibsHybrid;
        assert_eq!(decode_base_tile(&encode_base_tile(tile)), Some(tile));
    }

    #[test]
    fn custom_base_and_overlay_preferences_round_trip() {
        let id = uuid::Uuid::new_v4();
        for tile in [BaseTile::Custom(id), BaseTile::CustomOverlay(id)] {
            assert_eq!(decode_base_tile(&encode_base_tile(tile)), Some(tile));
        }
    }

    #[test]
    fn removed_tile_sources_cannot_be_restored() {
        for source in [
            "GoogleHybrid",
            "GoogleSatelliteOnly",
            "BingMaps",
            "BingHybrid",
            "OpenAerialMap",
        ] {
            assert_eq!(decode_base_tile(source), None);
        }
        assert_eq!(BaseTile::default(), BaseTile::Osm);
    }
}
