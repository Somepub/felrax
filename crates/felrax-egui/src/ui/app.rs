use crate::{
    map::{BaseTile, switch_base_layer, switch_local_base_layer},
    storage::AppStorage,
    ui::{
        components::ComponentIcons,
        get_main_frame,
        panels::{
            CameraFeedPanel, FeatureToolsPanel, GroupsPanel, MapObjectsPanel, ObjectInfoPanel,
            PluginsPanel, SettingsPanel, TileSwitch,
        },
        state::{UiState, UiStateHandle},
        widgets::{
            Chat, GroupSendWidget, Info, LoadingIndicator, MenuToolbar, ScaleBar,
            SmartSidebarWidget, SmartSidebarWidgetResult,
        },
    },
    util::polling,
};
use eframe::{
    CreationContext, Frame,
    egui::{CentralPanel, Rect, Ui},
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{
        FeatureInput, MaintenanceInput, MapClickContext, MarkerStateHandle, web_mercator_to_lat_lon,
    },
    platform::extensions::ExtensionManager,
    platform::gps::GpsStateHandle,
    profile::{Identity, MapCamera, ProfileStoreHandle},
    runtime::RuntimeHandle,
};
use galileo::Map;
use galileo_egui::{EguiMap, EguiMapState};
use log::{debug, error};
use parking_lot::RwLock;
use std::{path::PathBuf, sync::Arc};
use web_time::Instant;

pub const STORAGE_KEY: &str = "FELRAX";
const DISPLAY_SCALE_EPSILON: f32 = 0.01;

pub struct FelraxUi {
    pub(super) map_state: EguiMapState,
    pub(super) runtime: RuntimeHandle,
    pub(super) storage: AppStorage,
    pub(super) menu_state: UiStateHandle,
    pub(super) tile_cache_dir: PathBuf,
    pub(super) base_tile: BaseTile,
    pub(super) active_local_tile: Option<String>,
    pub(super) map_rect: Rect,
    pub(super) radial_menu_uid: Option<String>,
    pub(super) add_map_context: Option<MapClickContext>,
    pub(super) add_map_flow: AddMapFlow,
    pub(super) profile_store: ProfileStoreHandle,
    pub(super) last_saved_camera: Option<MapCamera>,
    pub(super) pending_camera_restore: Option<MapCamera>,
    pub(super) last_camera_save_at: Instant,
    pub(super) last_map_dpi: f32,

    pub(super) feature_tools: FeatureToolsPanel,
    pub(super) plugins: PluginsPanel,
    pub(super) settings: SettingsPanel,
    pub(super) groups: GroupsPanel,
    pub(super) object_info: ObjectInfoPanel,
    pub(super) map_objects: MapObjectsPanel,
    pub(super) smart_sidebar: SmartSidebarWidget,
    pub(super) group_send: GroupSendWidget,
    pub(super) loading_indicator: LoadingIndicator,
    pub(super) chat: Chat,
    pub(super) camera_feed: CameraFeedPanel,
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
        runtime: RuntimeHandle,
        cc: &CreationContext<'_>,
        tile_cache_dir: PathBuf,
        menu_state: UiStateHandle,
    ) -> Self {
        log::info!("Starting Felrax UI");

        egui_extras::install_image_loaders(&cc.egui_ctx);
        ComponentIcons::install_fonts(&cc.egui_ctx);

        let storage: AppStorage = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, STORAGE_KEY))
            .unwrap_or_default();

        for plugin in ExtensionManager::discover() {
            if storage.is_plugin_enabled(&plugin.id) {
                ExtensionManager::start(&plugin);
            }
        }

        let dispatcher = runtime.dispatcher();
        let map_state_handle = runtime.map_state();
        let platform = runtime.context();
        let profile_store = platform.profile_store.clone();
        let saved_camera = profile_store
            .profile()
            .read()
            .map_camera
            .filter(|camera| camera.is_valid());

        {
            let state = map_state_handle.read();
            state
                .hidden_object_uids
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

        let feature_tools =
            FeatureToolsPanel::new(menu_state.clone(), drawing, graphic_meta, marker_meta);

        let plugins = PluginsPanel::new(menu_state.clone());

        let settings = SettingsPanel::new(
            menu_state.clone(),
            platform.profile_store.clone(),
            platform.gps.clone(),
            dispatcher.clone(),
        );

        let groups = GroupsPanel::new(menu_state.clone(), platform.profile_store.clone());
        let object_info = ObjectInfoPanel::new(menu_state.clone());
        let map_objects = MapObjectsPanel::new(menu_state.clone());

        let chat = Chat::new(map_state_handle.clone(), dispatcher.clone());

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
            base_tile: BaseTile::Osm,
            active_local_tile: None,
            map_rect: Rect::NOTHING,
            radial_menu_uid: None,
            add_map_context: None,
            add_map_flow: AddMapFlow::Radial,
            profile_store,
            last_saved_camera: saved_camera,
            pending_camera_restore: saved_camera,
            last_camera_save_at: Instant::now(),
            last_map_dpi,
            feature_tools,
            plugins,
            settings,
            groups,
            object_info,
            map_objects,
            smart_sidebar: SmartSidebarWidget::default(),
            group_send: GroupSendWidget::default(),
            loading_indicator: LoadingIndicator::default(),
            chat,
            camera_feed,
        }
    }

    pub fn update_inner(&mut self, ui: &mut Ui, _frame: &mut Frame) {
        polling::poll_and_schedule(ui.ctx(), &mut self.camera_feed);

        let dispatcher = self.runtime.dispatcher();
        let map_state_handle = self.runtime.map_state();
        let profile = self.runtime.profile();

        let identity = profile.read().identity.clone();

        let (marker_meta, current_gps) = {
            let state = map_state_handle.read();

            if state.take_empty_map_clicked() {
                self.object_info.close();
            }
            if let Some(context) = state.add_menu_request.write().take() {
                self.object_info.close();
                self.add_map_context = Some(context);
                self.add_map_flow = AddMapFlow::Radial;
            }

            (state.marker_meta.clone(), state.current_gps.clone())
        };

        CentralPanel::default()
            .frame(get_main_frame())
            .show_inside(ui, |ui| {
                self.show_map(ui);
                self.restore_saved_camera();
                self.paint_internal_feature_markers(ui);
                self.paint_selection_highlights(ui);
                self.paint_marker_cursor_preview(ui, &marker_meta);
                self.show_map_widgets(ui, current_gps, identity, marker_meta, dispatcher);
                self.show_panels(ui);
            });

        self.persist_map_camera(false);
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
        MenuToolbar::new(
            self.menu_state.clone(),
            self.camera_feed.receive.streams.len(),
        )
        .show(ui);

        let panel_open = self.menu_state.read().active_panel().is_some();
        Info::new(current_gps, identity).show(ui, panel_open);

        let replay = self.runtime.context().network.replay_status();
        self.loading_indicator
            .show(ui, replay.active.then_some("Syncing map history…"));

        {
            let map = self.map_state.map();
            ScaleBar::show(ui, &*map, panel_open);
        }

        let sidebar_result = self.smart_sidebar.show(
            ui,
            &marker_meta,
            panel_open,
            self.add_map_flow == AddMapFlow::SidebarPicker,
        );
        match sidebar_result {
            Some(SmartSidebarWidgetResult::MapDrop {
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
            Some(SmartSidebarWidgetResult::Selected(action))
                if self.add_map_flow == AddMapFlow::SidebarPicker =>
            {
                if let Some(context) = self.add_map_context {
                    self.execute_add_map_action(action, context, &dispatcher, &marker_meta);
                }
                self.add_map_context = None;
                self.add_map_flow = AddMapFlow::Radial;
            }
            Some(SmartSidebarWidgetResult::Cancelled)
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
    }

    fn show_panels(&mut self, ui: &mut Ui) {
        self.feature_tools.show(ui);
        self.show_tile_switch(ui);

        self.plugins.show(ui, &mut self.storage);
        self.settings.show(ui);
        self.groups.show(ui);
        self.map_objects
            .show(ui, &self.runtime, &mut self.map_state);
        self.object_info.show(ui, &self.runtime);

        if self.chat.is_open() {
            let mut map = self.map_state.map_mut();
            self.chat.show(ui, &mut *map);
        }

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

        let base_tile = &mut self.base_tile;
        let active_local_tile = std::cell::RefCell::new(&mut self.active_local_tile);
        let map_state = std::cell::RefCell::new(&mut self.map_state);

        TileSwitch {
            menu_state,
            current,
            current_local: current_local.as_deref(),
            on_change: |tile| match switch_base_layer(
                &mut *map_state.borrow_mut(),
                tile,
                Some(tile_cache_dir.as_path()),
            ) {
                Ok(tile) => {
                    *base_tile = tile;
                    **active_local_tile.borrow_mut() = None;
                    debug!("Base layer switched to {tile}");
                }
                Err(err) => {
                    error!("Failed to switch base layer: {err}");
                }
            },
            on_local_change: |source| {
                switch_local_base_layer(&mut *map_state.borrow_mut(), source)
                    .map_err(|error| error.to_string())
                    .map(|()| {
                        **active_local_tile.borrow_mut() = Some(source.id.clone());
                    })
            },
        }
        .show(ui);
    }

    pub fn get_storage(&self) -> &AppStorage {
        &self.storage
    }
}

fn display_scale_changed(previous: f32, current: f32) -> bool {
    (previous - current).abs() > DISPLAY_SCALE_EPSILON
}

#[cfg(test)]
mod tests {
    use super::display_scale_changed;

    #[test]
    fn display_scale_refresh_ignores_jitter_but_detects_real_dpi_change() {
        assert!(!display_scale_changed(2.0, 2.005));
        assert!(display_scale_changed(1.0, 2.0));
    }
}
