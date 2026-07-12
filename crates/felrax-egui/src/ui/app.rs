use crate::{
    map::{BaseTile, switch_base_layer},
    storage::AppStorage,
    ui::{
        components::ComponentIcons,
        get_main_frame,
        panels::{
            CameraFeedPanel, FeatureToolsPanel, GroupsPanel, PluginsPanel, SettingsPanel,
            TileSwitch,
        },
        state::{UiState, UiStateHandle},
        widgets::{Chat, GroupsSidebar, Info, MenuToolbar, ScaleBar, SmartSidebarWidget},
    },
    util::polling,
};
use eframe::{
    CreationContext, Frame,
    egui::{CentralPanel, Ui},
};
use felrax_core::{
    dispatcher::DispatcherHandle, map::MarkerStateHandle, platform::extensions::ExtensionManager,
    platform::gps::GpsStateHandle, profile::Identity, runtime::RuntimeHandle,
};
use galileo::Map;
use galileo_egui::{EguiMap, EguiMapState};
use log::{debug, error};
use parking_lot::RwLock;
use std::path::PathBuf;
use std::sync::Arc;

pub const STORAGE_KEY: &str = "FELRAX";

pub struct FelraxUi {
    map_state: EguiMapState,
    runtime: RuntimeHandle,
    storage: AppStorage,
    menu_state: UiStateHandle,
    tile_cache_dir: PathBuf,
    base_tile: BaseTile,

    feature_tools: FeatureToolsPanel,
    plugins: PluginsPanel,
    settings: SettingsPanel,
    groups: GroupsPanel,
    chat: Chat,
    camera_feed: CameraFeedPanel,
    groups_sidebar: GroupsSidebar,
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

        let settings = SettingsPanel::new(menu_state.clone(), platform.profile_store.clone());

        let groups = GroupsPanel::new(menu_state.clone(), platform.profile_store.clone());

        let chat = Chat::new(map_state_handle.clone(), dispatcher.clone());

        let camera_feed = CameraFeedPanel::new(
            dispatcher,
            platform.profile_store.clone(),
            menu_state.clone(),
        );

        let groups_sidebar = GroupsSidebar::new(platform.profile_store.clone());

        log::info!("UI initialized");

        Self {
            map_state,
            runtime,
            storage,
            menu_state,
            tile_cache_dir,
            base_tile: BaseTile::Osm,
            feature_tools,
            plugins,
            settings,
            groups,
            chat,
            camera_feed,
            groups_sidebar,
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

            (state.marker_meta.clone(), state.current_gps.clone())
        };

        CentralPanel::default()
            .frame(get_main_frame())
            .show_inside(ui, |ui| {
                self.show_map(ui);
                self.show_map_widgets(ui, current_gps, identity, marker_meta, dispatcher);
                self.show_panels(ui);
            });
    }

    fn show_map(&mut self, ui: &mut Ui) {
        EguiMap::new(&mut self.map_state).show_ui(ui);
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

        Info::new(current_gps, identity).show(ui);

        {
            let map = self.map_state.map();
            ScaleBar::show(ui, &*map);
        }

        {
            let mut map = self.map_state.map_mut();

            SmartSidebarWidget::show(ui, &marker_meta, dispatcher, &mut *map);
        }

        self.groups_sidebar.show(ui);
    }

    fn show_panels(&mut self, ui: &mut Ui) {
        self.feature_tools.show(ui);
        self.show_tile_switch(ui);

        self.plugins.show(ui, &mut self.storage);
        self.settings.show(ui);
        self.groups.show(ui);

        {
            let mut map = self.map_state.map_mut();
            self.chat.show(ui, &mut *map);
        }

        self.camera_feed.show(ui);
    }

    fn show_tile_switch(&mut self, ui: &mut Ui) {
        let menu_state = self.menu_state.clone();
        let current = self.base_tile;
        let tile_cache_dir = self.tile_cache_dir.clone();

        let base_tile = &mut self.base_tile;
        let map_state = &mut self.map_state;

        TileSwitch {
            menu_state,
            current,
            on_change: |tile| match switch_base_layer(
                map_state,
                tile,
                Some(tile_cache_dir.as_path()),
            ) {
                Ok(tile) => {
                    *base_tile = tile;
                    debug!("Base layer switched to {tile}");
                }
                Err(err) => {
                    error!("Failed to switch base layer: {err}");
                }
            },
        }
        .show(ui);
    }

    pub fn get_storage(&self) -> &AppStorage {
        &self.storage
    }
}
