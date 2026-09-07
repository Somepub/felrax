use crate::ui_runtime::UiRuntime;
use crate::{
    map::{BaseTile, LocalTileSource, switch_base_layer, switch_local_base_layer},
    storage::AppStorage,
    ui::format::short_object_id,
    ui::{
        components::ComponentIcons,
        get_main_frame,
        panels::{
            ACTIVE_LOCAL_TILE_ID, AboutPanel, FeatureToolsPanel, GroupsPanel, LOCAL_TILES_ID,
            MapObjectsPanel, NetworkMonitorPanel, ObjectInfoPanel, PluginsPanel,
            PowerProfilerPanel, SettingsPanel, TileSwitch,
        },
        state::{Panel, UiState, UiStateHandle},
        toast::{Toast, ToastAction, Toasts},
        widgets::{
            Chat, FavoritesWidget, FavoritesWidgetResult, FpsCounter, GroupSendWidget, Info,
            LoadingIndicator, MapControls, MenuToolbar, MovingObjectIndicator, ScaleBar,
        },
    },
};
use crate::{register_shutdown_context, shutdown_requested};
use eframe::{
    CreationContext,
    egui::{self, Align2, CentralPanel, Id, Rect, Ui, pos2},
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::Point,
    map::{
        FeatureInput, MaintenanceInput, MapClickContext, MapObjectPayload, MarkerStateHandle,
        web_mercator_to_lat_lon,
    },
    platform::gps::{GpsLocation, GpsOrigin, GpsStateHandle, apply_profile_settings},
    platform::plugins::PluginManager,
    plugin::PluginCommand,
    profile::{Identity, LocationMode, MapCamera, MapTilePreference, ProfileStoreHandle},
    time::now_ts,
};
use galileo::Map;
use galileo_egui::{EguiMap, EguiMapState};
use parking_lot::RwLock;
use std::{collections::BTreeSet, path::PathBuf, sync::Arc};
use web_time::{Duration, Instant};

#[cfg(feature = "milgraphics")]
use crate::ui::widgets::{MilGraphicPlacementAction, MilGraphicPlacementIndicator};
#[cfg(feature = "milgraphics")]
use felrax_core::map::InteractionInput;
#[cfg(feature = "milgraphics")]
use felrax_core::map::{GraphicMode, finish_graphic_placement};

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::CameraFeedPanel;

#[cfg(not(target_arch = "wasm32"))]
use crate::util::polling;
#[cfg(not(target_arch = "wasm32"))]
use sysinfo::{Pid, ProcessesToUpdate, System};

pub const STORAGE_KEY: &str = "FELRAX";
const DISPLAY_SCALE_EPSILON: f32 = 0.01;
const PENDING_ONLINE_TILE_ID: &str = "tiles_pending_online";
const PENDING_LOCAL_TILE_ID: &str = "tiles_pending_local";

#[cfg(not(target_arch = "wasm32"))]
fn process_memory_label() -> String {
    let mut system = System::new();
    let pid = Pid::from_u32(std::process::id());
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), false);
    system
        .process(pid)
        .map(|process| format!("{}B", process.memory()))
        .unwrap_or_else(|| "n/a".to_owned())
}

#[cfg(target_arch = "wasm32")]
fn process_memory_label() -> String {
    "n/a".to_owned()
}

pub struct FelraxUi {
    pub(super) map_state: EguiMapState,
    pub(super) runtime: UiRuntime,
    pub(super) storage: AppStorage,
    pub(super) menu_state: UiStateHandle,
    pub(super) tile_cache_dir: PathBuf,
    pub(super) base_tile: BaseTile,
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
    pub(super) last_camera_save_at: Instant,
    pub(super) last_map_dpi: f32,
    pub(super) last_plugin_refresh_at: Instant,
    pub(super) last_memory_log_at: Instant,
    pub(super) manual_location_placement: bool,

    pub(super) feature_tools: FeatureToolsPanel,
    pub(super) plugins: PluginsPanel,
    pub(super) settings: SettingsPanel,
    pub(super) groups: GroupsPanel,
    pub(super) object_info: ObjectInfoPanel,
    pub(super) map_objects: MapObjectsPanel,
    pub(super) network_monitor: NetworkMonitorPanel,
    pub(super) power_profiler: PowerProfilerPanel,
    pub(super) about: AboutPanel,
    pub(super) favorites: FavoritesWidget,
    pub(super) group_send: GroupSendWidget,
    pub(super) loading_indicator: LoadingIndicator,
    pub(super) chat: Chat,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) camera_feed: CameraFeedPanel,
    pub(super) fps_counter: FpsCounter,
    pub(super) toasts: Toasts,
    pub(super) notified_group_invites: BTreeSet<String>,
    pub(super) embedded_host: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AddMapFlow {
    Radial,
    FeaturePicker,
    SidebarPicker,
}

impl FelraxUi {
    pub fn create_initial_map_with_layers(map: Map) -> (Map, UiStateHandle) {
        let menu_state: UiStateHandle = Arc::new(RwLock::new(UiState::new()));

        (map, menu_state)
    }

    pub fn new(
        map_state: EguiMapState,
        runtime: UiRuntime,
        cc: &CreationContext<'_>,
        tile_cache_dir: PathBuf,
        menu_state: UiStateHandle,
    ) -> Self {
        let storage = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, STORAGE_KEY))
            .unwrap_or_default();
        Self::new_with_context(
            map_state,
            runtime,
            &cc.egui_ctx,
            storage,
            tile_cache_dir,
            menu_state,
            false,
            false,
        )
    }

    pub fn new_hosted(
        map_state: EguiMapState,
        runtime: UiRuntime,
        egui_ctx: &egui::Context,
        tile_cache_dir: PathBuf,
        menu_state: UiStateHandle,
    ) -> Self {
        Self::new_with_context(
            map_state,
            runtime,
            egui_ctx,
            AppStorage::default(),
            tile_cache_dir,
            menu_state,
            false,
            true,
        )
    }

    fn new_with_context(
        mut map_state: EguiMapState,
        runtime: UiRuntime,
        egui_ctx: &egui::Context,
        mut storage: AppStorage,
        tile_cache_dir: PathBuf,
        menu_state: UiStateHandle,
        embedded_host: bool,
        embedded_layout: bool,
    ) -> Self {
        felrax_core::platform::ui_profile::set_embedded_host(embedded_layout);
        log::info!("Starting Felrax UI");
        register_shutdown_context(egui_ctx.clone());

        egui_extras::install_image_loaders(egui_ctx);
        ComponentIcons::install_fonts(egui_ctx);

        let profile_store = runtime.context().profile_store.clone();
        let saved_tile_preference = profile_store
            .profile()
            .read()
            .settings
            .active_map_tile
            .clone();
        let saved_online_tile = match saved_tile_preference.as_ref() {
            Some(MapTilePreference::Online(tile)) => decode_base_tile(tile),
            _ => None,
        };
        let saved_local_tile = match saved_tile_preference.as_ref() {
            Some(MapTilePreference::Local(id)) => Some(id.clone()),
            _ => None,
        };
        let has_profile_tile = saved_online_tile.is_some() || saved_local_tile.is_some();

        let mut base_tile = saved_online_tile.unwrap_or(storage.active_base_tile);
        let persisted_active_local = egui_ctx.data_mut(|data| {
            data.get_persisted::<Option<String>>(Id::new(ACTIVE_LOCAL_TILE_ID))
                .flatten()
        });
        let mut active_local_tile = if has_profile_tile {
            saved_local_tile
        } else {
            storage.active_local_tile.clone().or(persisted_active_local)
        };
        let restored_local = active_local_tile.as_deref().and_then(|active_id| {
            egui_ctx.data_mut(|data| {
                data.get_persisted::<Vec<LocalTileSource>>(Id::new(LOCAL_TILES_ID))
                    .unwrap_or_default()
                    .into_iter()
                    .find(|source| source.id == active_id)
            })
        });
        let tile_restore = if let Some(source) = restored_local {
            switch_local_base_layer(&mut map_state, &source).map_err(|error| error.to_string())
        } else {
            active_local_tile = None;
            switch_base_layer(
                &mut map_state,
                base_tile,
                Some(tile_cache_dir.as_path()),
                profile_store.profile().read().settings.tile_cache_limit,
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
        };
        if let Err(error) = tile_restore {
            log::error!("Failed to restore saved map tile: {error}");
            base_tile = BaseTile::Osm;
            active_local_tile = None;
        }
        let restored_preference = active_local_tile
            .clone()
            .map(MapTilePreference::Local)
            .unwrap_or_else(|| MapTilePreference::Online(encode_base_tile(base_tile)));
        if saved_tile_preference.as_ref() != Some(&restored_preference) {
            profile_store.edit(|profile| {
                profile.settings.active_map_tile = Some(restored_preference);
            });
        }

        let toast_top = if embedded_layout {
            16.0
        } else if felrax_core::platform::ui_profile::compact_ui() {
            112.0
        } else {
            16.0
        };
        let mut toasts = Toasts::new().anchor(Align2::RIGHT_TOP, pos2(-16.0, toast_top));
        for plugin in PluginManager::discover() {
            log::info!(
                "startup plugin discovery: id={} development={} has_saved_choice={} enabled={}",
                plugin.id,
                plugin.development,
                storage.plugin_has_saved_choice(&plugin.id),
                storage.is_plugin_enabled(&plugin.id)
            );
            if plugin.development && !storage.plugin_has_saved_choice(&plugin.id) {
                storage.enable_plugin(plugin.id.clone());
            }
            if plugin.development && storage.is_plugin_enabled(&plugin.id) {
                match PluginManager::activate_development(&plugin) {
                    Ok(()) => log::info!("activated development plugin {}", plugin.id),
                    Err(error) => log::error!(
                        "Failed to prepare development plugin {}: {error}",
                        plugin.id
                    ),
                }
            } else if storage.is_plugin_enabled(&plugin.id) {
                if let Err(error) = PluginManager::start(&plugin) {
                    log::error!("Failed to start enabled plugin {}: {error}", plugin.id);
                    toasts.add(Toast::error(format!(
                        "Failed to start {}: {error}",
                        plugin.name
                    )));
                }
            }
        }

        for plugin_id in storage.disabled_plugin_ids() {
            if let Some(context) = felrax_core::platform::try_get_platform_context() {
                context.plugins.set_plugin_enabled(&plugin_id, false);
            }
        }

        let dispatcher = runtime.dispatcher();
        let map_state_handle = runtime.map_state();
        let platform = runtime.context();
        let saved_camera = profile_store
            .profile()
            .read()
            .map_camera
            .filter(|camera| camera.is_valid());

        {
            let state = map_state_handle.read();
            state
                .hidden_feature_uids
                .write()
                .extend(storage.deleted_feature_uids.iter().cloned());
        }
        for uid in &storage.deleted_feature_uids {
            dispatcher.dispatch_feature(FeatureInput::Remove { uid: uid.clone() });
        }

        let (drawing, marker_meta, graphic_meta) = {
            let state = map_state_handle.read();

            (
                state.draw_meta.clone(),
                state.marker_meta.clone(),
                state.graphic_meta.clone(),
            )
        };

        let feature_tools = FeatureToolsPanel::new(
            menu_state.clone(),
            drawing,
            graphic_meta,
            marker_meta,
            dispatcher.clone(),
        );

        let plugins = PluginsPanel::new(menu_state.clone());

        let settings = SettingsPanel::new(
            menu_state.clone(),
            platform.profile_store.clone(),
            platform.gps.clone(),
            dispatcher.clone(),
            map_state_handle.read().location_status.clone(),
            map_state_handle.read().current_gps.clone(),
            map_state_handle.clone(),
            storage.settings_open_sections,
        );

        let groups = GroupsPanel::new(menu_state.clone(), platform.profile_store.clone());
        let object_info = ObjectInfoPanel::new(menu_state.clone());
        let map_objects = MapObjectsPanel::new(menu_state.clone());
        let network_monitor = NetworkMonitorPanel::new(
            menu_state.clone(),
            platform.network.monitor(),
            platform.profile_store.clone(),
            platform.protocol_worker.clone(),
        );
        let power_profiler = PowerProfilerPanel::new(
            menu_state.clone(),
            runtime.clone(),
            platform.network.monitor(),
            platform.protocol_worker.clone(),
            map_state_handle.clone(),
        );
        let about = AboutPanel::new(menu_state.clone());

        let chat = Chat::new(map_state_handle.clone(), dispatcher.clone());

        #[cfg(not(target_arch = "wasm32"))]
        let camera_feed = CameraFeedPanel::new(
            dispatcher.clone(),
            platform.profile_store.clone(),
            menu_state.clone(),
        );

        let last_map_dpi = map_state.map().view().dpi_scale_factor();
        dispatcher.dispatch_maintenance(MaintenanceInput::RefreshDisplayScale);

        log::info!("UI initialized");

        Self {
            map_state,
            runtime,
            storage,
            menu_state,
            tile_cache_dir,
            base_tile,
            active_local_tile,
            map_rect: Rect::NOTHING,
            radial_menu_uid: None,
            pending_map_object_delete: None,
            pending_feature_move: None,
            editing_feature_uid: None,
            add_map_context: None,
            add_map_flow: AddMapFlow::Radial,
            profile_store,
            last_saved_camera: saved_camera,
            pending_camera_restore: saved_camera,
            last_camera_save_at: Instant::now(),
            last_map_dpi,
            last_plugin_refresh_at: Instant::now(),
            last_memory_log_at: Instant::now(),
            manual_location_placement: false,
            feature_tools,
            plugins,
            settings,
            groups,
            object_info,
            map_objects,
            network_monitor,
            power_profiler,
            about,
            favorites: FavoritesWidget::default(),
            group_send: GroupSendWidget::default(),
            loading_indicator: LoadingIndicator::default(),
            chat,
            fps_counter: FpsCounter::default(),
            toasts,
            notified_group_invites: BTreeSet::new(),
            embedded_host,
            #[cfg(not(target_arch = "wasm32"))]
            camera_feed,
        }
    }

    pub fn show_ui(&mut self, ui: &mut Ui) {
        if shutdown_requested() {
            ui.ctx()
                .send_viewport_cmd(eframe::egui::ViewportCommand::Close);
            return;
        }
        self.apply_pending_tile_changes(ui.ctx());
        if self.last_plugin_refresh_at.elapsed() >= Duration::from_secs(1) {
            self.plugins.refresh_development(&mut self.storage);
            self.last_plugin_refresh_at = Instant::now();
        }

        if self.last_memory_log_at.elapsed() >= Duration::from_secs(5) {
            self.last_memory_log_at = Instant::now();
            let stats = self.map_state.memory_stats();
            log::trace!(
                "MAP MEMORY rss={} layers={} raster_layers={} tile_states={}/{} tile_images={} decoded_bytes={}/{} active_tile_loads={} displayed_tiles={} gpu_textures={} gpu_live_textures={} gpu_image_bytes={} render_target_bytes={} packed_bundles={} packed_buffer_bytes={}",
                process_memory_label(),
                stats.layer_count,
                stats.raster_layers,
                stats.tile_states,
                stats.tile_state_capacity,
                stats.tile_images,
                stats.decoded_image_bytes,
                stats.decoded_image_capacity_bytes,
                stats.active_tile_loads,
                stats.displayed_tiles,
                stats.gpu_texture_entries,
                stats.gpu_live_texture_entries,
                stats.gpu_image_bytes,
                stats.gpu_render_target_bytes,
                stats.gpu_packed_bundles,
                stats.gpu_packed_buffer_bytes,
            );
        }

        #[cfg(not(target_arch = "wasm32"))]
        polling::poll_and_schedule(ui.ctx(), &mut self.camera_feed);

        let dispatcher = self.runtime.dispatcher();
        let map_state_handle = self.runtime.map_state();
        let profile = self.runtime.profile();

        self.notify_pending_group_invites();

        if self.manual_location_placement && !map_state_handle.read().is_manual_location_mode() {
            self.manual_location_placement = false;
        }

        {
            let state = map_state_handle.read();
            let hidden = state.hidden_feature_uids.read();
            self.storage
                .deleted_feature_uids
                .retain(|uid| hidden.contains(uid));
        }

        let (identity, show_map_grid) = {
            let profile = profile.read();
            (profile.identity.clone(), profile.settings.show_map_grid)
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

        CentralPanel::default()
            .frame(get_main_frame())
            .show_inside(ui, |ui| {
                self.show_map(ui);
                self.restore_saved_camera();
                if show_map_grid {
                    self.paint_map_grid(ui);
                }
                self.paint_internal_feature_markers(ui);
                self.paint_point_overlays(ui);
                self.paint_selection_highlights(ui);
                self.paint_marker_cursor_preview(ui, &marker_meta);
                self.show_map_widgets(ui, current_gps, identity, marker_meta, dispatcher);
                if !self.embedded_host {
                    self.show_panels(ui);
                }
            });

        for action in self.toasts.show(ui) {
            if matches!(action, ToastAction::OpenGroups) {
                self.menu_state.write().open_panel(Panel::Groups);
            }
        }
        self.persist_map_camera(false);
    }

    pub fn show_ui_with_top_inset(&mut self, ui: &mut Ui, top_inset: f32) {
        if top_inset > 0.0 {
            ui.add_space(top_inset);
        }
        self.show_ui(ui);
    }

    fn notify_pending_group_invites(&mut self) {
        for invite in felrax_core::group::discovery::pending_inbound_invites() {
            if self
                .notified_group_invites
                .insert(invite.request_id.clone())
            {
                let group_name = if invite.group_name.is_empty() {
                    "unnamed group"
                } else {
                    invite.group_name.as_str()
                };
                self.toasts.add(
                    Toast::info(format!("New invite for {group_name}"))
                        .with_duration_seconds(5.0)
                        .with_action("Open Groups", ToastAction::OpenGroups),
                );
            }
        }
    }

    fn show_map(&mut self, ui: &mut Ui) {
        self.map_rect = ui.available_rect_before_wrap();
        EguiMap::new(&mut self.map_state).show_ui(ui);
        let dpi = self.map_state.map().view().dpi_scale_factor();
        if display_scale_changed(self.last_map_dpi, dpi) {
            self.last_map_dpi = dpi;
            self.runtime
                .dispatcher()
                .dispatch_maintenance(MaintenanceInput::RefreshDisplayScale);
        }
    }

    fn show_map_widgets(
        &mut self,
        ui: &mut Ui,
        current_gps: GpsStateHandle,
        identity: Identity,
        marker_meta: MarkerStateHandle,
        dispatcher: DispatcherHandle,
    ) {
        if let Some(notice) = self.profile_store.recovery_notice() {
            egui::Area::new(Id::new("profile_recovery_notice"))
                .anchor(Align2::CENTER_TOP, [0.0, 12.0])
                .order(egui::Order::Foreground)
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(92, 62, 20))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(notice).color(egui::Color32::WHITE));
                        });
                });
        }
        if !self.embedded_host {
            MenuToolbar::new(
                self.menu_state.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                self.camera_feed.receive.streams.len(),
            )
            .show(ui);
        }

        if let Some(uid) = self.pending_feature_move.as_deref() {
            let name = {
                let state = self.runtime.map_state();
                let state = state.read();
                state
                    .object_info
                    .read()
                    .get(uid)
                    .map(|info| short_object_id(&info.object_id))
                    .unwrap_or_else(|| short_object_id(uid))
            };
            if MovingObjectIndicator::show(ui, &name, MenuToolbar::map_rect(ui.ctx())) {
                self.pending_feature_move = None;
            }
        } else if self.manual_location_placement
            && MovingObjectIndicator::show(ui, &identity.callsign, MenuToolbar::map_rect(ui.ctx()))
        {
            self.manual_location_placement = false;
            self.runtime
                .map_state()
                .read()
                .set_manual_location_mode(false);
        } else {
            #[cfg(feature = "milgraphics")]
            {
                let graphic_meta = self.runtime.map_state().read().graphic_meta.clone();
                let placement = {
                    let meta = graphic_meta.read();
                    (meta.mode != GraphicMode::None).then(|| {
                        (
                            meta.state.graphic.label().to_owned(),
                            meta.pending.len(),
                            meta.state.graphic.min_points(),
                            meta.can_finish(),
                        )
                    })
                };
                if let Some((name, point_count, min_points, can_finish)) = placement {
                    match MilGraphicPlacementIndicator::show(
                        ui,
                        &name,
                        point_count,
                        min_points,
                        can_finish,
                        MenuToolbar::map_rect(ui.ctx()),
                    ) {
                        MilGraphicPlacementAction::None => {}
                        MilGraphicPlacementAction::Undo => {
                            let points = {
                                let mut meta = graphic_meta.write();
                                meta.pending.pop();
                                meta.pending.clone()
                            };
                            dispatcher.dispatch_interaction(InteractionInput::SetDraftPoints {
                                points,
                                graphic_sidc: None,
                                graphic_label: None,
                                graphic_stroke: None,
                                graphic_fill: None,
                                graphic_stroke_width: None,
                            });
                        }
                        MilGraphicPlacementAction::Finish => {
                            finish_graphic_placement(&dispatcher, &graphic_meta);
                        }
                        MilGraphicPlacementAction::Cancel => {
                            {
                                let mut meta = graphic_meta.write();
                                meta.mode = GraphicMode::None;
                                meta.reset();
                            }
                            dispatcher.dispatch_interaction(InteractionInput::ClearDraftPoints);
                        }
                    }
                }
            }
        }

        let panel_open = self.menu_state.read().active_panel().is_some();
        let settings = self.profile_store.profile().read().settings.clone();
        self.feature_tools
            .set_favorites_enabled(settings.show_favorites);
        let current_gps_cached = self.runtime.map_state().read().is_current_gps_cached();
        if Info::new(
            current_gps.clone(),
            identity,
            settings.coordinate_format,
            current_gps_cached,
        )
        .show(
            ui,
            panel_open,
            settings.show_info_overlay,
            self.manual_location_placement,
        ) {
            self.manual_location_placement = !self.manual_location_placement;
            self.runtime
                .map_state()
                .read()
                .set_manual_location_mode(self.manual_location_placement);
            self.add_map_context = None;
            self.add_map_flow = AddMapFlow::Radial;
        }

        let replay = self.runtime.context().network.replay_status();
        let runtime_snapshot = self.runtime.snapshot();
        let (loading_text, loading_progress) = if replay.active {
            let text = if replay.scanned == 0 {
                "Syncing map history…".to_owned()
            } else {
                format!("Syncing map history · {} scanned", replay.scanned)
            };
            (
                Some(text),
                (replay.total > 0).then_some((replay.scanned, replay.total)),
            )
        } else if runtime_snapshot.local_restore_remaining > 0 {
            (
                Some(format!(
                    "Restoring map objects · {} remaining",
                    runtime_snapshot.local_restore_remaining
                )),
                (runtime_snapshot.local_restore_total > 0).then_some((
                    runtime_snapshot
                        .local_restore_total
                        .saturating_sub(runtime_snapshot.local_restore_remaining)
                        as u64,
                    runtime_snapshot.local_restore_total as u64,
                )),
            )
        } else {
            (None, None)
        };
        self.loading_indicator
            .show(ui, loading_text.as_deref(), loading_progress);

        if settings.show_scale_bar {
            let map = self.map_state.map();
            ScaleBar::show(ui, &*map, panel_open);
        }

        if settings.show_map_controls {
            let gps = current_gps.read().clone();
            let mut map = self.map_state.map_mut();
            MapControls::show(ui, &mut map, gps.as_ref(), panel_open);
        }

        if !settings.show_favorites && self.add_map_flow == AddMapFlow::SidebarPicker {
            self.add_map_flow = AddMapFlow::Radial;
        }
        let favorites_selection_mode =
            settings.show_favorites && self.add_map_flow == AddMapFlow::SidebarPicker;
        let sidebar_result = if settings.show_favorites {
            self.favorites
                .show(ui, &marker_meta, panel_open, favorites_selection_mode)
        } else {
            self.favorites.hide(ui);
            None
        };
        match sidebar_result {
            Some(FavoritesWidgetResult::MapDrop {
                action,
                screen_position,
            }) => {
                let context = {
                    let map = self.map_state.map();
                    map.view().screen_to_map(screen_position).map(|position| {
                        let (latitude, longitude) = web_mercator_to_lat_lon(position);
                        MapClickContext {
                            screen_position,
                            latitude,
                            longitude,
                        }
                    })
                };
                if let Some(context) = context {
                    self.execute_add_map_action(action, context, &dispatcher, &marker_meta);
                }
            }
            Some(FavoritesWidgetResult::Selected(action))
                if self.add_map_flow == AddMapFlow::SidebarPicker =>
            {
                if let Some(context) = self.add_map_context {
                    self.execute_add_map_action(action, context, &dispatcher, &marker_meta);
                }
                self.add_map_context = None;
                self.add_map_flow = AddMapFlow::Radial;
            }
            Some(FavoritesWidgetResult::Cancelled)
                if self.add_map_flow == AddMapFlow::SidebarPicker =>
            {
                self.add_map_flow = AddMapFlow::Radial;
            }
            _ => {}
        }

        self.show_radial_menu(ui, &dispatcher);
        self.show_add_map_radial(ui, &dispatcher, &marker_meta);
        self.group_send.show(
            ui,
            &self.runtime.map_state(),
            &self.profile_store,
            &self.menu_state,
            &dispatcher,
        );

        self.fps_counter
            .show(ui, panel_open, settings.show_fps_widget);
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

    fn show_panels(&mut self, ui: &mut Ui) {
        self.feature_tools.show(ui);
        self.show_tile_switch(ui);

        self.plugins.show(ui, &mut self.storage, &mut self.toasts);
        if let Some(limit) = self.settings.show(ui) {
            self.apply_tile_cache_limit(limit);
        }
        self.groups.show(ui, &mut self.toasts);
        let bulk_deleted = self
            .map_objects
            .show(ui, &self.runtime, &mut self.map_state);
        if !bulk_deleted.is_empty() {
            let dispatcher = self.runtime.dispatcher();
            for uid in bulk_deleted {
                self.delete_map_object(&uid, &dispatcher);
            }
        }
        self.object_info.show(ui, &self.runtime);
        self.network_monitor.show(ui);
        self.power_profiler.show(ui);
        self.about.show(ui);

        if self.chat.is_open() {
            let mut map = self.map_state.map_mut();
            self.chat.show(ui, &mut *map);
        }

        #[cfg(not(target_arch = "wasm32"))]
        self.camera_feed.show(ui);
    }

    fn show_tile_switch(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_tiles_overlay {
            return;
        }

        let menu_state = self.menu_state.clone();
        let current = self.base_tile;
        let current_local = self.active_local_tile.clone();
        let tile_cache_dir = self.tile_cache_dir.clone();

        let online_ctx = ui.ctx().clone();
        let local_ctx = ui.ctx().clone();

        TileSwitch {
            menu_state,
            current,
            current_local: current_local.as_deref(),
            tile_cache_dir: Some(tile_cache_dir.clone()),
            on_change: |tile| {
                online_ctx.data_mut(|data| {
                    data.insert_temp(Id::new(PENDING_ONLINE_TILE_ID), tile);
                });
                online_ctx.request_repaint();
            },
            on_local_change: |source| {
                local_ctx.data_mut(|data| {
                    data.insert_temp(Id::new(PENDING_LOCAL_TILE_ID), source.clone());
                });
                local_ctx.request_repaint();
                Ok(())
            },
        }
        .show(ui);
    }

    fn apply_pending_tile_changes(&mut self, ctx: &egui::Context) {
        let pending_online =
            ctx.data(|data| data.get_temp::<BaseTile>(Id::new(PENDING_ONLINE_TILE_ID)));
        ctx.data_mut(|data| data.remove::<BaseTile>(Id::new(PENDING_ONLINE_TILE_ID)));
        if let Some(tile) = pending_online {
            let cache_limit = self
                .profile_store
                .profile()
                .read()
                .settings
                .tile_cache_limit;
            match switch_base_layer(
                &mut self.map_state,
                tile,
                Some(self.tile_cache_dir.as_path()),
                cache_limit,
            ) {
                Ok(tile) => {
                    self.base_tile = tile;
                    self.active_local_tile = None;
                    ctx.data_mut(|data| {
                        data.insert_persisted(Id::new(ACTIVE_LOCAL_TILE_ID), None::<String>);
                    });
                    self.profile_store.edit(|profile| {
                        profile.settings.active_map_tile =
                            Some(MapTilePreference::Online(encode_base_tile(tile)));
                    });
                }
                Err(error) => log::error!("Failed to switch base layer: {error}"),
            }
        }

        let pending_local =
            ctx.data(|data| data.get_temp::<LocalTileSource>(Id::new(PENDING_LOCAL_TILE_ID)));
        ctx.data_mut(|data| data.remove::<LocalTileSource>(Id::new(PENDING_LOCAL_TILE_ID)));
        if let Some(source) = pending_local {
            match switch_local_base_layer(&mut self.map_state, &source) {
                Ok(()) => {
                    self.active_local_tile = Some(source.id.clone());
                    ctx.data_mut(|data| {
                        data.insert_persisted(
                            Id::new(ACTIVE_LOCAL_TILE_ID),
                            Some(source.id.clone()),
                        );
                    });
                    self.profile_store.edit(|profile| {
                        profile.settings.active_map_tile =
                            Some(MapTilePreference::Local(source.id));
                    });
                }
                Err(error) => log::error!("Failed to switch local base layer: {error}"),
            }
        }
    }

    fn apply_tile_cache_limit(&mut self, limit: felrax_core::profile::TileCacheLimit) {
        if self.active_local_tile.is_some() {
            return;
        }
        if let Err(error) = switch_base_layer(
            &mut self.map_state,
            self.base_tile,
            Some(self.tile_cache_dir.as_path()),
            limit,
        ) {
            log::error!("Failed to apply tile cache limit: {error}");
        }
    }

    pub fn get_storage(&self) -> &AppStorage {
        &self.storage
    }

    pub fn sync_storage(&mut self) {
        self.storage.settings_open_sections = self.settings.open_sections();
        self.storage.active_base_tile = self.base_tile;
        self.storage.active_local_tile = self.active_local_tile.clone();
    }
}

fn encode_base_tile(tile: BaseTile) -> String {
    serde_json::to_value(tile)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn decode_base_tile(tile: &str) -> Option<BaseTile> {
    serde_json::from_value(serde_json::Value::String(tile.to_owned())).ok()
}

fn display_scale_changed(previous: f32, current: f32) -> bool {
    (previous - current).abs() > DISPLAY_SCALE_EPSILON
}

#[cfg(test)]
mod tests {
    use super::{BaseTile, decode_base_tile, display_scale_changed, encode_base_tile};

    #[test]
    fn display_scale_refresh_ignores_jitter_but_detects_real_dpi_change() {
        assert!(!display_scale_changed(2.0, 2.005));
        assert!(display_scale_changed(1.0, 2.0));
    }

    #[test]
    fn base_tile_profile_key_round_trips() {
        let tile = BaseTile::GoogleHybrid;
        assert_eq!(decode_base_tile(&encode_base_tile(tile)), Some(tile));
    }
}
