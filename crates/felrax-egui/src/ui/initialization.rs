//! Application initialization for the Felrax UI.

use super::app::{AddMapFlow, FelraxUi};
use crate::ui_runtime::UiRuntime;
use crate::{
    map::{LocalTileSource, restore_active_tile},
    register_shutdown_context,
    ui::{
        components::ComponentIcons,
        panels::{
            ACTIVE_LOCAL_TILE_ID, AboutPanel, CodexPanel, FeatureToolsPanel, GroupsPanel,
            LOCAL_TILES_ID, MapObjectsPanel, NetworkMonitorPanel, ObjectInfoPanel, PluginsPanel,
            SettingsPanel, SettingsPanelDependencies, TrackHistoryPanel, tasks::TasksPanel,
        },
        state::{UiSessionState, UiState, UiStateHandle},
        toast::{Toast, Toasts},
        widgets::{Chat, FavoritesWidget, FpsCounter, GroupSendWidget, LoadingIndicator},
    },
};
use eframe::{
    CreationContext,
    egui::{self, Align2, Id, Rect, pos2},
};
use felrax_core::map::{MaintenanceInput, MapCameraStartup};
use felrax_core::platform::plugins::PluginManager;
use felrax_core::platform::try_get_platform_context;
use felrax_core::ui_profile;
use galileo::Map;
use galileo_egui::EguiMapState;
use parking_lot::RwLock;
use std::{path::PathBuf, sync::Arc};
use web_time::Instant;

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
use crate::desktop_notifications::start_desktop_notifications;

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::PowerProfilerPanel;

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::CameraFeedPanel;

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::NotificationsPanel;

struct UiInitialization<'a> {
    map_state: EguiMapState,
    runtime: UiRuntime,
    egui_ctx: &'a egui::Context,
    storage: UiSessionState,
    tile_cache_dir: PathBuf,
    menu_state: UiStateHandle,
    embedded_host: bool,
    embedded_layout: bool,
}

impl FelraxUi {
    /// Prepare the initial map and create its shared panel state.
    pub fn create_initial_map_with_layers(map: Map) -> (Map, UiStateHandle) {
        let menu_state: UiStateHandle = Arc::new(RwLock::new(UiState::new()));

        (map, menu_state)
    }

    /// Create a Felrax UI hosted by an eframe application.
    pub fn new(
        map_state: EguiMapState,
        runtime: UiRuntime,
        cc: &CreationContext<'_>,
        tile_cache_dir: PathBuf,
        menu_state: UiStateHandle,
    ) -> Self {
        Self::new_with_context(UiInitialization {
            map_state,
            runtime,
            egui_ctx: &cc.egui_ctx,
            storage: UiSessionState::default(),
            tile_cache_dir,
            menu_state,
            embedded_host: false,
            embedded_layout: false,
        })
    }

    /// Create a Felrax UI inside an existing egui host and runtime.
    pub fn new_hosted(
        map_state: EguiMapState,
        runtime: UiRuntime,
        egui_ctx: &egui::Context,
        tile_cache_dir: PathBuf,
        menu_state: UiStateHandle,
    ) -> Self {
        Self::new_with_context(UiInitialization {
            map_state,
            runtime,
            egui_ctx,
            storage: UiSessionState::default(),
            tile_cache_dir,
            menu_state,
            embedded_host: false,
            embedded_layout: true,
        })
    }

    fn new_with_context(context: UiInitialization<'_>) -> Self {
        let UiInitialization {
            mut map_state,
            runtime,
            egui_ctx,
            mut storage,
            tile_cache_dir,
            menu_state,
            embedded_host,
            embedded_layout,
        } = context;
        ui_profile::set_embedded_host(embedded_layout);
        log::info!("Starting Felrax UI");
        register_shutdown_context(egui_ctx.clone());

        egui_extras::install_image_loaders(egui_ctx);
        ComponentIcons::install_fonts(egui_ctx);

        let selection_ui = runtime.map_selection_ui();
        let profile_store = runtime.context().profile_store.clone();
        let (
            guide_tour_prompt,
            local_tile_sources,
            cached_uid,
            cached_callsign,
            cached_show_map_grid,
            marker_sizes,
        ) = {
            let profile = profile_store.profile();
            let profile = profile.read();
            (
                !profile.settings.guide_tour_seen,
                profile.settings.local_tile_sources.clone(),
                profile.identity.uid.clone(),
                profile.identity.callsign.clone(),
                profile.settings.show_map_grid,
                profile.settings.marker_sizes,
            )
        };
        #[cfg(target_os = "android")]
        let cached_edge_to_edge_map = {
            let profile = profile_store.profile();
            profile.read().settings.edge_to_edge_map
        };
        egui_ctx.data_mut(|data| {
            data.insert_temp(Id::unique(LOCAL_TILES_ID), local_tile_sources);
        });
        let persisted_active_local = egui_ctx.data_mut(|data| {
            data.get_temp::<Option<String>>(Id::unique(ACTIVE_LOCAL_TILE_ID))
                .flatten()
        });
        let local_sources = egui_ctx.data_mut(|data| {
            data.get_temp::<Vec<LocalTileSource>>(Id::unique(LOCAL_TILES_ID))
                .unwrap_or_default()
        });
        let (tile_selection, tile_restore_error) = restore_active_tile(
            &mut map_state,
            &profile_store,
            &tile_cache_dir,
            &local_sources,
            persisted_active_local,
        );
        let base_tile = tile_selection.base;
        let active_local_tile = tile_selection.local_id;
        if let Some(error) = tile_restore_error {
            log::error!("Failed to restore saved map tile: {error}");
        }

        let toast_top = if embedded_layout {
            16.0
        } else if ui_profile::compact_ui() {
            112.0
        } else {
            16.0
        };
        let mut toasts = Toasts::new().anchor(Align2::RIGHT_TOP, pos2(-16.0, toast_top));
        let discovered_plugins = PluginManager::discover();
        for plugin in &discovered_plugins {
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
                match PluginManager::activate_development(plugin) {
                    Ok(()) => log::info!("activated development plugin {}", plugin.id),
                    Err(error) => log::error!(
                        "Failed to prepare development plugin {}: {error}",
                        plugin.id
                    ),
                }
            } else if storage.is_plugin_enabled(&plugin.id)
                && let Err(error) = PluginManager::start(plugin)
            {
                log::error!("Failed to start enabled plugin {}: {error}", plugin.id);
                toasts.add(Toast::error(format!(
                    "Failed to start {}: {error}",
                    plugin.name
                )));
            }
        }

        for plugin_id in storage.disabled_plugin_ids() {
            if let Some(context) = try_get_platform_context() {
                context.plugins.set_plugin_enabled(&plugin_id, false);
            }
        }

        runtime
            .renderer()
            .read()
            .set_messenger(Arc::new(map_state.messenger()));

        let dispatcher = runtime.dispatcher();
        let map_state_handle = runtime.map_state();
        let platform = runtime.context();
        #[cfg(not(target_arch = "wasm32"))]
        let notifications = NotificationsPanel::new(
            menu_state.clone(),
            platform.notifications.clone(),
            egui_ctx.clone(),
        );
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        if !embedded_layout {
            start_desktop_notifications(&platform.notifications);
        }
        let saved_camera = profile_store
            .profile()
            .read()
            .map_camera
            .filter(|camera| camera.is_valid());
        let camera_startup = MapCameraStartup::new(saved_camera, Instant::now());

        let (drawing, marker_meta, graphic_meta, current_gps, location_status) = {
            let state = map_state_handle.read();

            (
                state.draw_meta.clone(),
                state.marker_meta.clone(),
                state.graphic_meta.clone(),
                state.current_gps.clone(),
                state.location_status.clone(),
            )
        };

        let feature_tools = FeatureToolsPanel::new(
            menu_state.clone(),
            drawing,
            graphic_meta,
            marker_meta.clone(),
            dispatcher.clone(),
        );

        let plugins = PluginsPanel::new(menu_state.clone(), discovered_plugins);

        let settings = SettingsPanel::new(SettingsPanelDependencies {
            menu_state: menu_state.clone(),
            profile_store: platform.profile_store.clone(),
            location: platform.location.clone(),
            dispatcher: dispatcher.clone(),
            location_status,
            gps_state: current_gps.clone(),
            map_state: map_state_handle.clone(),
            open_sections: storage.settings_open_sections,
        });

        let groups = GroupsPanel::new(
            menu_state.clone(),
            platform.profile_store.clone(),
            map_state_handle.clone(),
            dispatcher.clone(),
        );
        let object_info = ObjectInfoPanel::new(menu_state.clone());
        let map_objects = MapObjectsPanel::new(menu_state.clone());
        let network_monitor = NetworkMonitorPanel::new(
            menu_state.clone(),
            platform.network.monitor(),
            platform.profile_store.clone(),
            platform.protocol_worker.clone(),
        );
        #[cfg(not(target_arch = "wasm32"))]
        let power_profiler = PowerProfilerPanel::new(
            menu_state.clone(),
            runtime.clone(),
            platform.network.monitor(),
            platform.protocol_worker.clone(),
            map_state_handle.clone(),
        );
        let routes = TrackHistoryPanel::new(
            menu_state.clone(),
            map_state_handle.clone(),
            runtime.renderer(),
            profile_store.clone(),
            platform.network.clone(),
        );
        let about = AboutPanel::new(menu_state.clone());
        let codex = CodexPanel::new(menu_state.clone());

        let chat = Chat::new(map_state_handle.clone(), dispatcher.clone());

        #[cfg(not(target_arch = "wasm32"))]
        let camera_feed = CameraFeedPanel::new(
            dispatcher.clone(),
            platform.profile_store.clone(),
            menu_state.clone(),
            map_state_handle.clone(),
            marker_meta.clone(),
        );

        let last_map_dpi = 0.0;
        dispatcher.dispatch_maintenance(MaintenanceInput::RefreshDisplayScale);

        runtime.map_state().read().set_object_editing(false);
        let task_ui_registration = runtime.map_state().read().register_task_ui();
        log::info!("UI initialized");

        Self {
            map_state,
            runtime,
            selection_ui,
            storage,
            menu_state,
            tile_cache_dir,
            base_tile,
            active_local_tile,
            map_rect: Rect::NOTHING,
            map_pointer_buttons: [None; eframe::egui::NUM_POINTER_BUTTONS],
            radial_menu_uid: None,
            pending_map_object_delete: None,
            pending_feature_move: None,
            pending_feature_move_context: None,
            pending_map_focus: None,
            editing_feature_uid: None,
            #[cfg(feature = "milgraphics")]
            graphic_editor: None,
            add_map_context: None,
            add_map_flow: AddMapFlow::Radial,
            #[cfg(not(target_arch = "wasm32"))]
            camera_save_tx: super::camera_persistence::spawn_camera_save_worker(
                profile_store.clone(),
            ),
            profile_store,
            last_saved_camera: saved_camera,
            camera_startup,
            pending_startup_camera: None,
            last_camera_save_at: Instant::now(),
            last_map_dpi,
            #[cfg(feature = "milgraphics")]
            map_zoom: Default::default(),
            startup_started_at: Instant::now(),
            last_ui_perf_log_at: Instant::now(),
            last_memory_log_at: Instant::now(),
            last_invite_poll_at: Instant::now(),
            manual_location_placement: false,
            cached_uid,
            cached_callsign,
            cached_show_map_grid,
            marker_sizes,
            #[cfg(target_os = "android")]
            cached_edge_to_edge_map,
            cached_marker_meta: marker_meta.clone(),
            cached_current_gps: current_gps,
            feature_tools,
            plugins,
            settings,
            groups,
            object_info,
            map_objects,
            tasks: TasksPanel::default(),
            _task_ui_registration: task_ui_registration,
            network_monitor,
            #[cfg(not(target_arch = "wasm32"))]
            power_profiler,
            routes,
            about,
            codex,
            #[cfg(not(target_arch = "wasm32"))]
            notifications,
            guide_tour_prompt,
            favorites: FavoritesWidget::default(),
            group_send: GroupSendWidget::default(),
            loading_indicator: LoadingIndicator::default(),
            chat,
            fps_counter: FpsCounter::default(),
            toasts,
            notified_group_invites: std::collections::BTreeSet::new(),
            notified_group_events: std::collections::BTreeSet::new(),
            embedded_host,
            #[cfg(not(target_arch = "wasm32"))]
            camera_feed,
        }
    }
}
