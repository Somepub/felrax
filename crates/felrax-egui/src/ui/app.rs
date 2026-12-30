//! Application UI composition for the Felrax UI.

use crate::map;
use crate::ui::panels::{show_first_launch_prompt, tasks::TasksPanel};
use crate::ui_runtime::UiRuntime;
use crate::{
    request_memory_trim, shutdown_requested,
    ui::{
        get_main_frame,
        panels::{
            AboutPanel, CodexPanel, FeatureToolsPanel, GroupsPanel, MapObjectsPanel,
            NetworkMonitorPanel, ObjectInfoPanel, PluginsPanel, SettingsPanel, TrackHistoryPanel,
        },
        state::{Panel, UiSessionState, UiStateHandle},
        toast::{ToastAction, Toasts},
        widgets::{
            Chat, FavoritesWidget, FpsCounter, FrameMeasurements, GroupSendWidget, LoadingIndicator,
        },
    },
};
use eframe::egui::{CentralPanel, Event, NUM_POINTER_BUTTONS, Rect, Ui};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::Point,
    map::{
        FeatureInput, MaintenanceInput, MapCameraStartup, MapClickContext, MapObjectPayload,
        MapSelectionUiHandles, MapTaskUiRegistration, MapTaskUiRequest, MarkerStateHandle,
    },
    platform::location::{GpsLocation, GpsOrigin, GpsStateHandle, apply_profile_settings},
    plugin::PluginCommand,
    profile::{LocationMode, MapCamera, ProfileStoreHandle},
    time::now_ts,
};
use galileo_egui::{EguiMap, EguiMapState};
use std::{collections::BTreeSet, path::PathBuf};
use web_time::{Duration, Instant};

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use crate::desktop_notifications::is_window_available;

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
use crate::desktop_tray::{ensure_tray, hide_on_close};

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::PowerProfilerPanel;

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::CameraFeedPanel;

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::NotificationsPanel;

#[cfg(feature = "milgraphics")]
use crate::ui::map_interaction::graphic_editor::GraphicEditor;

#[cfg(feature = "milgraphics")]
const ZOOM_REDRAW_OCTAVES: f64 = 0.125;
const DISPLAY_SCALE_EPSILON: f32 = 0.01;
#[cfg(not(target_arch = "wasm32"))]
static STARTUP_PROFILING: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Stateful egui application view for the Felrax map and its panels.
pub struct FelraxUi {
    pub(super) map_state: EguiMapState,
    pub(super) runtime: UiRuntime,
    pub(super) selection_ui: MapSelectionUiHandles,
    pub(super) storage: UiSessionState,
    pub(super) menu_state: UiStateHandle,
    pub(super) tile_cache_dir: PathBuf,
    pub(super) base_tile: map::BaseTile,
    pub(super) active_local_tile: Option<String>,
    pub(super) map_rect: Rect,
    pub(super) map_pointer_buttons: [Option<PointerOwner>; NUM_POINTER_BUTTONS],
    pub(super) radial_menu_uid: Option<String>,
    pub(super) pending_map_object_delete: Option<String>,
    pub(super) pending_feature_move: Option<String>,
    pub(super) pending_feature_move_context: Option<MapClickContext>,
    pub(super) pending_map_focus: Option<(f64, f64)>,
    pub(super) editing_feature_uid: Option<String>,
    #[cfg(feature = "milgraphics")]
    pub(super) graphic_editor: Option<GraphicEditor>,
    pub(super) add_map_context: Option<MapClickContext>,
    pub(super) add_map_flow: AddMapFlow,
    pub(super) profile_store: ProfileStoreHandle,
    pub(super) last_saved_camera: Option<MapCamera>,
    pub(super) camera_startup: MapCameraStartup,
    pub(super) pending_startup_camera: Option<MapCamera>,
    pub(super) last_camera_save_at: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) camera_save_tx: std::sync::mpsc::Sender<MapCamera>,
    pub(super) last_map_dpi: f32,
    #[cfg(feature = "milgraphics")]
    pub(super) map_zoom: MapZoomWatch,
    pub(super) startup_started_at: Instant,
    pub(super) last_ui_perf_log_at: Instant,
    pub(super) last_memory_log_at: Instant,
    pub(super) last_invite_poll_at: Instant,
    pub(super) manual_location_placement: bool,
    pub(super) cached_uid: String,
    pub(super) cached_callsign: String,
    pub(super) cached_show_map_grid: bool,
    pub(super) marker_sizes: felrax_core::map::MarkerSizes,
    #[cfg(target_os = "android")]
    pub(super) cached_edge_to_edge_map: bool,
    pub(super) cached_marker_meta: MarkerStateHandle,
    pub(super) cached_current_gps: GpsStateHandle,

    pub(super) feature_tools: FeatureToolsPanel,
    pub(super) plugins: PluginsPanel,
    pub(super) settings: SettingsPanel,
    pub(super) groups: GroupsPanel,
    pub(super) object_info: ObjectInfoPanel,
    pub(super) map_objects: MapObjectsPanel,
    pub(super) tasks: TasksPanel,
    pub(super) _task_ui_registration: MapTaskUiRegistration,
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
    pub(super) notified_group_invites: BTreeSet<String>,
    pub(super) notified_group_events: BTreeSet<String>,
    pub(super) embedded_host: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AddMapFlow {
    Radial,
    FeaturePicker,
    SidebarPicker,
}

/// Task controls and annotations for an existing map viewport.
#[derive(Default)]
pub struct MapTileTasks {
    tasks: TasksPanel,
    menu: UiStateHandle,
    buttons: [Option<PointerOwner>; NUM_POINTER_BUTTONS],
    focus: Option<(f64, f64)>,
    focus_object: Option<String>,
    #[cfg(feature = "milgraphics")]
    map_zoom: MapZoomWatch,
}

impl MapTileTasks {
    pub fn new(ctx: &eframe::egui::Context) -> Self {
        use crate::ui::components::ComponentIcons;
        ComponentIcons::install_fonts(ctx);
        Self::default()
    }

    pub fn open(
        &mut self,
        reference: Option<String>,
        object: Option<String>,
        label: Option<String>,
        speed_kmh: Option<u32>,
    ) -> Result<(), &'static str> {
        self.tasks
            .open_object(reference, object.clone(), label, speed_kmh, &self.menu)?;
        self.focus_object = object;
        Ok(())
    }

    pub fn render(&mut self, ui: &mut Ui, map: &mut EguiMapState, runtime: &UiRuntime) {
        use felrax_core::map::{follow_map_object, follow_map_position, web_mercator_to_lat_lon};
        use galileo_types::cartesian::Point2;
        if let Some(uid) = &self.focus_object {
            let selection = runtime.map_selection_ui();
            if let Some(objects) = selection.object_info.try_read()
                && let Some(mut view) = map.shared_map().try_write()
            {
                if follow_map_object(&mut view, &objects, uid, Some(15.))
                    || !self.menu.read().is_open(Panel::Tasks)
                {
                    self.focus_object = None;
                }
            } else {
                ui.ctx().request_repaint();
            }
        }
        if let Some((lat, lon)) = self.focus {
            if let Some(mut view) = map.shared_map().try_write() {
                follow_map_position(&mut view, lat, lon, None);
                self.focus = None;
            } else {
                ui.ctx().request_repaint();
            }
        }
        let rect = ui.available_rect_before_wrap();
        with_map_input(ui, rect, &mut self.buttons, |ui| map.render(ui));
        if let Some(view) = map.last_rendered_view() {
            #[cfg(feature = "milgraphics")]
            self.map_zoom.refresh(ui, runtime, view.resolution());
            if self.tasks.picking_location()
                && ui.input(|input| input.pointer.primary_clicked())
                && let Some(pos) = ui.input(|input| input.pointer.interact_pos())
                && rect.contains(pos)
                && ui
                    .ctx()
                    .layer_id_at(pos)
                    .is_none_or(|layer| layer == ui.layer_id())
                && let Some(point) = view.screen_to_map(Point2::new(
                    (pos.x - rect.left()) as f64,
                    (pos.y - rect.top()) as f64,
                ))
            {
                let (lat, lon) = web_mercator_to_lat_lon(point);
                self.tasks.set_location(lat, lon, runtime);
                self.menu.write().open_panel(Panel::Tasks);
            }
            self.tasks.paint(ui, runtime, view, rect);
        }
        self.tasks
            .show(ui, runtime, &self.menu, &mut self.focus, true);
    }
}

impl FelraxUi {
    /// Open the task interface on this map view.
    pub fn open_map_tasks(&mut self, request: MapTaskUiRequest) -> Result<(), &'static str> {
        self.tasks.open(request, &self.menu_state)
    }

    /// Release map and tile caches in response to platform memory pressure.
    pub fn trim_map_memory(&mut self, aggressive: bool) {
        if !self.map_state.try_trim_memory(aggressive) {
            request_memory_trim(aggressive);
        }
    }

    /// Draw one UI frame into the host egui surface.
    pub fn show_ui(&mut self, ui: &mut Ui) {
        #[cfg(all(
            feature = "desktop-tray",
            not(target_os = "android"),
            not(target_arch = "wasm32")
        ))]
        ensure_tray();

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
        if hide_on_close(ui.ctx()) {
            return;
        }
        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        self.runtime
            .context()
            .notifications
            .set_app_foreground(is_window_available());
        #[cfg(target_os = "android")]
        self.runtime
            .context()
            .notifications
            .set_app_foreground(true);
        let frame_started_at = Instant::now();
        self.apply_pending_map_focus(ui.ctx());
        let (frame_time, frame_has_input) = ui
            .ctx()
            .input(|input| (input.time, !input.raw.events.is_empty()));
        let maintenance_started_at = Instant::now();
        let camera_poll_ms = self.run_maintenance(ui.ctx());
        let maintenance_ms = maintenance_started_at.elapsed().as_millis();

        let dispatcher = self.runtime.dispatcher();
        let map_state_handle = self.runtime.map_state();
        let profile = self.runtime.profile();

        // Reuse cached UI values while the runtime holds a write lock so the frame can proceed.
        let (mut empty_map_click, mut add_menu_request) =
            if let Some(state) = map_state_handle.try_read() {
                self.manual_location_placement = state.is_manual_location_mode();
                self.cached_marker_meta = state.marker_meta.clone();
                self.cached_current_gps = state.current_gps.clone();
                state.try_take_map_requests().unwrap_or_else(|| {
                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                    (None, None)
                })
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(16));
                (None, None)
            };
        let (callsign, show_map_grid) = if let Some(profile) = profile.try_read() {
            self.cached_uid.clone_from(&profile.identity.uid);
            self.cached_callsign = profile.identity.callsign.clone();
            self.cached_show_map_grid = profile.settings.show_map_grid;
            self.marker_sizes = profile.settings.marker_sizes;
            #[cfg(target_os = "android")]
            {
                self.cached_edge_to_edge_map = profile.settings.edge_to_edge_map;
            }
            (self.cached_callsign.clone(), self.cached_show_map_grid)
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
            (self.cached_callsign.clone(), self.cached_show_map_grid)
        };

        // Keep the destination across frames if the feature is locked when the user clicks.
        if self.pending_feature_move.is_some() && self.pending_feature_move_context.is_none() {
            self.pending_feature_move_context = add_menu_request.or(empty_map_click);
            if self.pending_feature_move_context.is_some() {
                add_menu_request = None;
                empty_map_click = None;
            }
        }
        if let (Some(uid), Some(context)) = (
            self.pending_feature_move.clone(),
            self.pending_feature_move_context,
        ) {
            if let Some(state) = map_state_handle.try_read() {
                if let Some(objects) = state.object_info.try_read() {
                    let feature = objects.get(&uid).and_then(|info| match &info.payload {
                        MapObjectPayload::Feature(feature) => Some(feature.clone()),
                        _ => None,
                    });
                    if let Some(mut feature) = feature {
                        feature.pos = Some(Point {
                            lat: context.latitude,
                            lon: context.longitude,
                        });
                        dispatcher.dispatch_feature(FeatureInput::Update { feature });
                    }
                    self.pending_feature_move = None;
                    self.pending_feature_move_context = None;
                } else {
                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                }
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
        }

        let marker_meta = self.cached_marker_meta.clone();
        let current_gps = self.cached_current_gps.clone();

        if empty_map_click.is_some() || add_menu_request.is_some() {
            self.object_info.close();
        }

        if self.tasks.picking_location() {
            if let Some(context) = add_menu_request.or(empty_map_click) {
                self.tasks
                    .set_location(context.latitude, context.longitude, &self.runtime);
                self.menu_state.write().open_panel(Panel::Tasks);
            }
        } else if self.manual_location_placement {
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
        let mut map_overlay_ms = 0_u128;
        let mut map_widgets_ms = 0_u128;
        let mut panels_ms = 0_u128;
        #[cfg(target_os = "android")]
        let edge_to_edge_map = self.cached_edge_to_edge_map;
        #[cfg(not(target_os = "android"))]
        let edge_to_edge_map = false;
        let prelude_ms = frame_started_at
            .elapsed()
            .as_millis()
            .saturating_sub(maintenance_ms);
        CentralPanel::default()
            .frame(get_main_frame(
                ui.ctx().pixels_per_point(),
                edge_to_edge_map,
            ))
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
                if let Some(view) = self.map_state.last_rendered_view().cloned() {
                    self.tasks.paint(ui, &self.runtime, &view, self.map_rect);
                    if self.routes.paint_overlay(ui, &view, self.map_rect) {
                        self.map_state.request_redraw();
                    }
                } else {
                    ui.ctx().request_repaint();
                }
                let map_overlay_started = Instant::now();
                let arrow = self.self_marker_screen_points(ui);
                self.paint_internal_feature_markers(ui, arrow.as_ref());
                let text_bounds = self.paint_point_overlays(ui);
                self.paint_marker_cursor_preview(ui, &marker_meta);
                self.paint_selection_highlights(ui, &text_bounds, arrow);
                #[cfg(feature = "milgraphics")]
                self.paint_graphic_editor(ui);
                map_overlay_ms = map_overlay_started.elapsed().as_millis();
                let map_widgets_started = Instant::now();
                self.show_map_widgets(ui, current_gps, callsign, marker_meta, dispatcher);
                map_widgets_ms = map_widgets_started.elapsed().as_millis();
                if !self.embedded_host {
                    if let Some(mut menu_state) = self.menu_state.try_write() {
                        if menu_state.return_to_codex_when_closed
                            && menu_state.active_panel().is_none()
                        {
                            menu_state.return_to_codex_when_closed = false;
                            menu_state.open_panel(Panel::Codex);
                        }
                    } else {
                        ui.ctx().request_repaint();
                    }
                }
                if !self.embedded_host {
                    let panels_started = Instant::now();
                    self.show_panels(ui);
                    panels_ms = panels_started.elapsed().as_millis();
                } else {
                    self.tasks.show(
                        ui,
                        &self.runtime,
                        &self.menu_state,
                        &mut self.pending_map_focus,
                        false,
                    );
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
            && show_first_launch_prompt(ui.ctx(), &self.profile_store, &self.menu_state)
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
            self.fps_counter.record_frame(FrameMeasurements {
                now: frame_time,
                has_input: frame_has_input,
                map_redraw_count,
                map_gpu_sample_count,
                map_gpu_ms: map_gpu_render_ms,
                ui_ms: frame_duration
                    .saturating_sub(map_widget_duration)
                    .as_secs_f64()
                    * 1000.0,
                map_ms: map_widget_duration.as_secs_f64() * 1000.0,
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let detailed_timing =
            *STARTUP_PROFILING.get_or_init(|| std::env::var_os("FELRAX_PROFILE_STARTUP").is_some());
        #[cfg(target_arch = "wasm32")]
        let detailed_timing = false;
        let startup_detailed_timing = self.startup_started_at.elapsed() < Duration::from_secs(10);
        if total_ms >= 150
            && (detailed_timing
                || startup_detailed_timing
                || self.last_ui_perf_log_at.elapsed() >= Duration::from_secs(5))
        {
            let (map_gpu_render_ms, map_gpu_sample_count) = self.map_state.renderer().gpu_timing();
            let (map_render_cpu_ms, map_draw_batches, map_bundles, map_resolves) =
                self.map_state.renderer().render_workload();
            log::warn!(
                "Felrax UI frame breakdown maintenance_ms={} camera_poll_ms={} prelude_ms={} map_ms={} map_render_cpu_ms={:.1} map_draw_batches={} map_bundles={} map_resolves={} map_gpu_ms={:?} map_gpu_samples={} overlays_ms={} map_overlay_ms={} map_widgets_ms={} panels_ms={} toast_ms={} camera_persist_ms={} total_ms={}",
                maintenance_ms,
                camera_poll_ms,
                prelude_ms,
                map_widget_ms,
                map_render_cpu_ms,
                map_draw_batches,
                map_bundles,
                map_resolves,
                map_gpu_render_ms,
                map_gpu_sample_count,
                overlays_ms,
                map_overlay_ms,
                map_widgets_ms,
                panels_ms,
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
        #[cfg(feature = "milgraphics")]
        self.handle_graphic_editor_input(ui);
        with_map_input(ui, self.map_rect, &mut self.map_pointer_buttons, |ui| {
            EguiMap::new(&mut self.map_state).show_ui(ui);
        });
        let Some(view) = self.map_state.last_rendered_view() else {
            ui.ctx().request_repaint();
            return;
        };
        let dpi = view.dpi_scale_factor();
        if display_scale_changed(self.last_map_dpi, dpi) {
            self.last_map_dpi = dpi;
            self.runtime
                .dispatcher()
                .dispatch_maintenance(MaintenanceInput::RefreshDisplayScale);
        }
        #[cfg(feature = "milgraphics")]
        self.map_zoom.refresh(ui, &self.runtime, view.resolution());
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
                        settings: Box::new(settings.clone()),
                        map_camera,
                    });
            } else {
                let context = self.runtime.context();
                if let Err(error) = apply_profile_settings(&context.location, &settings) {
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PointerOwner {
    Map,
    Overlay,
}

fn with_map_input(
    ui: &mut Ui,
    map_rect: Rect,
    map_buttons: &mut [Option<PointerOwner>; NUM_POINTER_BUTTONS],
    render: impl FnOnce(&mut Ui),
) {
    let ctx = ui.ctx().clone();
    let map_layer = ui.layer_id();
    let over_map =
        |pos| map_rect.contains(pos) && ctx.layer_id_at(pos).is_none_or(|layer| layer == map_layer);
    let events = ctx.input_mut(|input| std::mem::take(&mut input.events));
    let mut pointer_pos = ctx.pointer_hover_pos();
    // Walk the batch from its first known position. A move after a press must
    // not change which surface owns that press.
    let mut filtered = Vec::with_capacity(events.len());
    for event in &events {
        let forward = match *event {
            Event::PointerMoved(pos) => {
                pointer_pos = Some(pos);
                map_buttons.contains(&Some(PointerOwner::Map))
                    || !map_buttons.contains(&Some(PointerOwner::Overlay))
            }
            Event::PointerGone => {
                pointer_pos = None;
                true
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } => {
                pointer_pos = Some(pos);
                let owned = &mut map_buttons[button as usize];
                if pressed {
                    let on_map = over_map(pos);
                    *owned = Some(if on_map {
                        PointerOwner::Map
                    } else {
                        PointerOwner::Overlay
                    });
                    on_map
                } else {
                    owned.take() == Some(PointerOwner::Map)
                }
            }
            Event::MouseWheel { .. } => {
                !map_buttons.contains(&Some(PointerOwner::Overlay))
                    && pointer_pos.is_some_and(over_map)
            }
            Event::WindowFocused(false) => {
                map_buttons.fill(None);
                true
            }
            _ => true,
        };
        if forward {
            filtered.push(event.clone());
        }
    }

    ctx.input_mut(|input| input.events = filtered);
    render(ui);
    // The filter applies only to the map. UI drawn afterward still needs the original events.
    ctx.input_mut(|input| input.events = events);
}

#[cfg(feature = "milgraphics")]
#[derive(Default)]
pub(super) struct MapZoomWatch {
    seen: f64,
    drawn: f64,
}

#[cfg(feature = "milgraphics")]
impl MapZoomWatch {
    fn refresh(&mut self, ui: &Ui, runtime: &UiRuntime, resolution: f64) {
        if self.observe(resolution) {
            runtime
                .dispatcher()
                .dispatch_maintenance(MaintenanceInput::RefreshDisplayScale);
        }
        if !self.is_settled() {
            ui.ctx().request_repaint();
        }
    }

    fn observe(&mut self, resolution: f64) -> bool {
        if !resolution.is_finite() || resolution <= 0.0 {
            return false;
        }
        let stopped = self.seen == resolution;
        self.seen = resolution;
        let redraw = !self.is_settled()
            && (stopped || (resolution / self.drawn).log2().abs() >= ZOOM_REDRAW_OCTAVES);
        if redraw {
            self.drawn = resolution;
        }
        redraw
    }

    fn is_settled(&self) -> bool {
        self.seen == self.drawn
    }
}

fn display_scale_changed(previous: f32, current: f32) -> bool {
    (previous - current).abs() > DISPLAY_SCALE_EPSILON
}

#[cfg(test)]
mod tests {
    use super::map::BaseTile;
    use super::{display_scale_changed, with_map_input};
    use crate::ui::components::ResponsivePanel;
    use eframe::egui::{
        CentralPanel, Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, Rect,
        ScrollArea, TouchPhase, pos2, vec2,
    };

    #[cfg(feature = "milgraphics")]
    #[test]
    fn zoom_redraws_graphics_in_steps_and_once_more_when_it_stops() {
        let mut zoom = super::MapZoomWatch::default();
        assert!(zoom.observe(100.0));
        assert!(!zoom.observe(100.0));
        assert!(!zoom.observe(99.0));
        assert!(!zoom.is_settled());
        assert!(zoom.observe(99.0));
        assert!(zoom.is_settled());
        assert!(!zoom.observe(99.0));
        assert!(zoom.observe(80.0));
        assert!(!zoom.observe(f64::NAN));
        assert!(zoom.is_settled());
    }

    #[test]
    fn wheel_over_a_panel_scrolls_only_the_panel() {
        let ctx = Context::default();
        let mut panel_rect = Rect::NOTHING;
        let mut map_buttons = [None; eframe::egui::NUM_POINTER_BUTTONS];

        for pointer in [
            None,
            None,
            Some(pos2(700.0, 300.0)),
            Some(pos2(100.0, 300.0)),
        ] {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                ..Default::default()
            };
            if let Some(pointer) = pointer {
                input.events.extend([
                    Event::PointerMoved(pointer),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0.0, -100.0),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Wheel,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }

            let mut output = ctx.run_ui(input, |ui| {
                let over_panel = pointer.is_some_and(|pointer| panel_rect.contains(pointer));
                CentralPanel::default().show(ui, |ui| {
                    let map_rect = ui.available_rect_before_wrap();
                    with_map_input(ui, map_rect, &mut map_buttons, |ui| {
                        ui.input(|input| {
                            assert_eq!(
                                input
                                    .events
                                    .iter()
                                    .any(|e| matches!(e, Event::MouseWheel { .. })),
                                pointer.is_some() && !over_panel,
                            );
                            if let Some(pointer) = pointer {
                                assert!(input.events.contains(&Event::PointerMoved(pointer)));
                            }
                        });
                    });
                    ResponsivePanel::new("scroll_routing_panel").show(ui, |ui, panel| {
                        panel_rect = panel.rect;
                        let scroll =
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.allocate_space(vec2(1.0, 2000.0));
                                });
                        if over_panel {
                            assert!(scroll.state.clamped_offset().y > 0.0);
                        }
                    });
                });
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn scrollbar_drag_keeps_its_press_and_release_out_of_the_map() {
        use eframe::egui::{PointerButton, scroll_area::ScrollBarVisibility};

        let ctx = Context::default();
        let mut map_buttons = [None; eframe::egui::NUM_POINTER_BUTTONS];
        let mut scroll_id = None;
        let mut offset = 0.0;
        let mut map_rect = Rect::NOTHING;
        let mut panel_rect = Rect::NOTHING;
        let mut frame = |events, map_button_events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    map_rect = ui.available_rect_before_wrap();
                    with_map_input(ui, map_rect, &mut map_buttons, |ui| {
                        assert_eq!(
                            ui.input(|input| input
                                .events
                                .iter()
                                .filter(|event| { matches!(event, Event::PointerButton { .. }) })
                                .count()),
                            map_button_events
                        );
                    });
                    ResponsivePanel::new("scrollbar_drag_panel").show(ui, |ui, panel| {
                        panel_rect = panel.rect;
                        let scroll = ScrollArea::vertical()
                            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                            .auto_shrink([false, false])
                            .show(ui, |ui| ui.allocate_space(vec2(1.0, 2000.0)));
                        scroll_id = Some(scroll.id);
                        offset = scroll.state.clamped_offset().y;
                    });
                });
            });
            output.textures_delta.clear();
            (scroll_id.unwrap(), offset, map_rect, panel_rect)
        };

        frame(vec![], 0);
        let (id, _, map_area, panel_bounds) = frame(vec![], 0);
        let bar = ctx.read_response(id.with(1_usize)).unwrap().interact_rect;
        let start = pos2(bar.center().x, bar.top() + 30.0);
        let end = pos2(start.x, start.y + 120.0);
        let map = pos2(map_area.left() + 20.0, map_area.top() + 20.0);
        assert!(map_area.contains(map));
        assert!(!panel_bounds.contains(map));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };

        frame(vec![Event::PointerMoved(start), button(start, true)], 0);
        assert!(frame(vec![Event::PointerMoved(end)], 0).1 > 0.0);
        frame(vec![Event::PointerMoved(map), button(map, false)], 0);
        frame(vec![button(map, true)], 1);
        frame(vec![Event::PointerMoved(start), button(start, false)], 1);

        // A release from before window focus loss cannot finish a later map gesture.
        frame(vec![button(map, true)], 1);
        frame(vec![Event::WindowFocused(false)], 0);
        frame(vec![Event::WindowFocused(true), button(map, false)], 0);
        frame(vec![button(map, true), button(map, false)], 2);
    }

    #[test]
    fn display_scale_refresh_ignores_jitter_but_detects_real_dpi_change() {
        assert!(!display_scale_changed(2.0, 2.005));
        assert!(display_scale_changed(1.0, 2.0));
    }

    #[test]
    fn base_tile_profile_key_round_trips() {
        let tile = BaseTile::NasaGibsHybrid;
        assert_eq!(
            BaseTile::from_preference_key(&tile.preference_key()),
            Some(tile)
        );
    }

    #[test]
    fn custom_base_and_overlay_preferences_round_trip() {
        let id = uuid::Uuid::new_v4();
        for tile in [BaseTile::Custom(id), BaseTile::CustomOverlay(id)] {
            assert_eq!(
                BaseTile::from_preference_key(&tile.preference_key()),
                Some(tile)
            );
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
            assert_eq!(BaseTile::from_preference_key(source), None);
        }
        assert_eq!(BaseTile::default(), BaseTile::Osm);
    }
}
