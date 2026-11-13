//! Application initialization for the Felrax UI.

use felrax_core::platform::try_get_platform_context;

use felrax_core::map::MaintenanceInput;

use super::{
    app::{AddMapFlow, FelraxUi},
    tiles::{decode_base_tile, encode_base_tile},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::PowerProfilerPanel;
use crate::ui_runtime::UiRuntime;
use crate::{
    map::{BaseTile, LocalTileSource, switch_base_layer, switch_local_base_layer},
    register_shutdown_context,
    ui::{
        components::ComponentIcons,
        panels::{
            ACTIVE_LOCAL_TILE_ID, AboutPanel, CodexPanel, FeatureToolsPanel, GroupsPanel,
            LOCAL_TILES_ID, MapObjectsPanel, NetworkMonitorPanel, ObjectInfoPanel, PluginsPanel,
            SettingsPanel, TrackHistoryPanel,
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
use felrax_core::ui_profile;
use felrax_core::{
    map::FeatureInput, platform::plugins::PluginManager, profile::MapTilePreference,
};
use galileo::Map;
use galileo_egui::EguiMapState;
use parking_lot::RwLock;
use std::{path::PathBuf, sync::Arc};
use web_time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::CameraFeedPanel;
#[cfg(not(target_arch = "wasm32"))]
use crate::ui::panels::NotificationsPanel;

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
        Self::new_with_context(
            map_state,
            runtime,
            &cc.egui_ctx,
            UiSessionState::default(),
            tile_cache_dir,
            menu_state,
            false,
            false,
        )
    }

    /// Create a Felrax UI inside an existing egui host and runtime.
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
            UiSessionState::default(),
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
        mut storage: UiSessionState,
        tile_cache_dir: PathBuf,
        menu_state: UiStateHandle,
        embedded_host: bool,
        embedded_layout: bool,
    ) -> Self {
        ui_profile::set_embedded_host(embedded_layout);
        log::info!("Starting Felrax UI");
        register_shutdown_context(egui_ctx.clone());

        egui_extras::install_image_loaders(egui_ctx);
        ComponentIcons::install_fonts(egui_ctx);

        let profile_store = runtime.context().profile_store.clone();
        let guide_tour_prompt = !profile_store.profile().read().settings.guide_tour_seen;
        let local_tile_sources = profile_store
            .profile()
            .read()
            .settings
            .local_tile_sources
            .clone();
        egui_ctx.data_mut(|data| {
            data.insert_temp(Id::unique(LOCAL_TILES_ID), local_tile_sources);
        });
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
        let has_profile_tile = saved_tile_preference.is_some();

        let mut base_tile = saved_online_tile.unwrap_or_default();
        let custom = profile_store.profile().read().settings.online_map_sources.iter().find(|source| matches!(base_tile, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id)).cloned();
        if let Some(source) = &custom {
            base_tile = if source.overlay {
                BaseTile::CustomOverlay(source.id)
            } else {
                BaseTile::Custom(source.id)
            };
        } else if matches!(base_tile, BaseTile::Custom(_) | BaseTile::CustomOverlay(_)) {
            base_tile = BaseTile::default();
        }
        let persisted_active_local = egui_ctx.data_mut(|data| {
            data.get_temp::<Option<String>>(Id::unique(ACTIVE_LOCAL_TILE_ID))
                .flatten()
        });
        let mut active_local_tile = if has_profile_tile {
            saved_local_tile
        } else {
            persisted_active_local
        };
        let restored_local = active_local_tile.as_deref().and_then(|active_id| {
            egui_ctx.data_mut(|data| {
                data.get_temp::<Vec<LocalTileSource>>(Id::unique(LOCAL_TILES_ID))
                    .unwrap_or_default()
                    .into_iter()
                    .find(|source| source.id == active_id)
            })
        });
        let tile_restore = if let Some(source) = restored_local {
            switch_local_base_layer(&mut map_state, &source, 1).map_err(|error| error.to_string())
        } else {
            active_local_tile = None;
            switch_base_layer(
                &mut map_state,
                base_tile,
                1,
                Some(tile_cache_dir.as_path()),
                profile_store.profile().read().settings.tile_cache_limit,
                custom.as_ref(),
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
            if let Some(context) = try_get_platform_context() {
                context.plugins.set_plugin_enabled(&plugin_id, false);
            }
        }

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
        let desktop_notifications = (!embedded_layout).then(|| {
            crate::desktop_notifications::DesktopNotificationService::start(
                platform.notifications.subscribe(),
                egui_ctx.clone(),
                platform.notifications.clone(),
            )
        });
        let saved_camera = profile_store
            .profile()
            .read()
            .map_camera
            .filter(|camera| camera.is_valid());
        let pending_initial_location = saved_camera.is_none().then(Instant::now);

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
            marker_meta.clone(),
            dispatcher.clone(),
        );

        let plugins = PluginsPanel::new(menu_state.clone(), discovered_plugins);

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
            marker_meta,
        );

        let last_map_dpi = 0.0;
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
            #[cfg(not(target_arch = "wasm32"))]
            camera_save_tx: super::camera_persistence::spawn_camera_save_worker(
                profile_store.clone(),
            ),
            profile_store,
            last_saved_camera: saved_camera,
            pending_camera_restore: saved_camera,
            pending_initial_location,
            last_camera_save_at: Instant::now(),
            last_map_dpi,
            last_ui_perf_log_at: Instant::now(),
            last_memory_log_at: Instant::now(),
            last_invite_poll_at: Instant::now(),
            manual_location_placement: false,
            feature_tools,
            plugins,
            settings,
            groups,
            object_info,
            map_objects,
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
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
            _desktop_notifications: desktop_notifications,
            notified_group_invites: std::collections::BTreeSet::new(),
            notified_group_events: std::collections::BTreeSet::new(),
            embedded_host,
            #[cfg(all(
                feature = "desktop-tray",
                not(target_os = "android"),
                not(target_arch = "wasm32")
            ))]
            desktop_tray: None,
            #[cfg(all(
                feature = "desktop-tray",
                not(target_os = "android"),
                not(target_arch = "wasm32")
            ))]
            desktop_tray_attempted: false,
            #[cfg(not(target_arch = "wasm32"))]
            camera_feed,
        }
    }
}
