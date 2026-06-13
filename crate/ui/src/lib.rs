#[cfg(not(target_os = "android"))]
mod camera;
mod components;
mod decode;
mod overlay;
mod rtp_receiver;
mod storage;
mod symbols;
mod util;
use eframe::CreationContext;
use eframe::egui::ahash::HashSet;
use egui_toast::Toasts;
use felrax_core::device::Device;
use felrax_core::plugin::discover::PluginDiscovery;
use galileo::Map;
use galileo::error::GalileoError;
use log::{debug, error};
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use thiserror::Error;

// Not sure if "overlay" is best module to use here
pub use overlay::SelfPlacedHandle;
pub use overlay::drawing::{DrawingInProgressHandle, DrawingMode, create_draw_handler};
pub use overlay::marker::create_marker_handler;
pub use overlay::milgraphic::create_graphic_handler;
pub use overlay::pli::BubbleClickHandler;
pub use overlay::selection::create_selection_handler;

use felrax_core::gps::GpsLocation;
use felrax_core::plugin::bus::PluginBus;

use components::{DrawingIndicator, FeatureSelectionPopup, Info, MenuIcons, Toast};
use eframe::egui::{Align2, CentralPanel, Direction, Ui};
use galileo_egui::{EguiMap, EguiMapState};

use crate::components::smart_sidebar::SmartSidebarWidget;
use crate::components::{
    CameraFeedPanel, Chat, FeatureActionPopup, GroupsPanel, GroupsSidebar, MarkerIndicator,
    MarkerSelectionPopup, Plugins, ScaleBar, SettingsPopup,
};
use crate::overlay::pli::handle_map_click;
use crate::util::plugin::PluginFeatureIndex;
use crate::util::polling;
use crate::{
    components::{TileSwitch, UiState, UiStateHandle, get_main_frame},
    overlay::{Overlay, OverlayHandle},
    storage::AppStorage,
    util::tile_layer::{BaseTile, switch_base_layer},
};

#[derive(Debug, Error)]
pub enum UiError {
    #[error(transparent)]
    Galileo(#[from] GalileoError),

    #[error("Missing required field: {0}")]
    MissingField(&'static str),

    #[error("Unsupported geometry: {0}")]
    UnsupportedGeom(String),
}

pub struct FelraxUi {
    map_state: EguiMapState,
    storage: AppStorage,
    menu_state: UiStateHandle,
    overlay_state: OverlayHandle,
    gps_rx: Receiver<GpsLocation>,
    current_gps: Option<RwLock<GpsLocation>>,
    tile_cache_dir: std::path::PathBuf,
    base_tile: BaseTile,
    plugin_bus: Option<Arc<PluginBus>>,
    plugin_index: PluginFeatureIndex,
    self_placed_index: crate::overlay::SelfPlacedHandle,
    device: Device,
    chat: Chat,
    camera_feed: CameraFeedPanel,
}

const STORAGE_KEY: &str = "FELRAX";

impl polling::PollingAccess for FelraxUi {
    fn with_plugin_ctx<R>(
        &mut self,
        f: impl FnOnce(
            Option<&PluginBus>,
            &OverlayHandle,
            &mut EguiMapState,
            &mut PluginFeatureIndex,
            &Device,
            &mut HashSet<String>,
        ) -> R,
    ) -> R {
        f(
            self.plugin_bus.as_deref(),
            &self.overlay_state,
            &mut self.map_state,
            &mut self.plugin_index,
            &self.device,
            &mut self.storage.deleted_feature_uids,
        )
    }

    fn with_gps_ctx<R>(
        &mut self,
        f: impl FnOnce(&OverlayHandle, &Receiver<GpsLocation>, &mut Option<RwLock<GpsLocation>>) -> R,
    ) -> R {
        f(&self.overlay_state, &self.gps_rx, &mut self.current_gps)
    }
}

impl FelraxUi {
    pub fn create_initial_map_with_layers(map: Map) -> (Map, OverlayHandle, UiStateHandle) {
        let overlay_state = Arc::new(RwLock::new(Overlay::new()));
        let menu_state: UiStateHandle = Arc::new(RwLock::new(UiState::new()));

        (map, overlay_state, menu_state)
    }

    pub fn new(
        mut map_state: EguiMapState,
        cc: &CreationContext<'_>,
        gps_rx: Receiver<GpsLocation>,
        tile_cache_dir: std::path::PathBuf,
        overlay_state: OverlayHandle,
        menu_state: UiStateHandle,
        device: Device,
        plugin_bus: Option<Arc<PluginBus>>,
        self_placed_index: crate::overlay::SelfPlacedHandle,
    ) -> Self {
        let plugin_index = PluginFeatureIndex::default();

        egui_extras::install_image_loaders(&cc.egui_ctx);

        let base_tile = BaseTile::Osm;

        let mut overlay = overlay_state.write();
        overlay.init_self_marker_layer(map_state.map_mut());
        overlay.init_pli_layer(map_state.map_mut());
        drop(overlay);

        let mut storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let device = storage.load_device(device);

        let plugins = PluginDiscovery::discover_plugins();
        for p in &plugins {
            if storage.is_plugin_enabled(&p.id) {
                PluginDiscovery::start_plugin(p);
            }
        }

        {
            let overlay = overlay_state.read();
            let mut chat_state = overlay.chat.write();
            chat_state.chats = storage.chat_history.clone();
            chat_state.seen_uids = storage.chat_seen_uids.clone();
        }

        let chat = Chat::new(overlay_state.clone(), device.clone(), plugin_bus.clone());

        Self {
            map_state,
            storage,
            menu_state,
            overlay_state: overlay_state.clone(),
            gps_rx,
            current_gps: None,
            device,
            tile_cache_dir,
            base_tile,
            plugin_bus,
            plugin_index,
            self_placed_index,
            chat,
            camera_feed: CameraFeedPanel::new(),
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // Todo:: Implement saving functionality for resolution, etc
        let chat = self.overlay_state.read().chat.read().clone();
        self.storage.chat_history = chat.chats.clone();
        self.storage.chat_seen_uids = chat.seen_uids.clone();
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        //debug!("UI update tick");
        let ctx = ui.ctx().clone();
        polling::poll_and_schedule(&ctx, self);

        // Drain incoming stream announcements into the camera feed panel
        let announces: Vec<felrax_core::felrax_message::StreamAnnounce> = {
            self.overlay_state
                .read()
                .active_streams
                .values()
                .cloned()
                .collect()
        };
        for sa in &announces {
            // Look up callsign from PLI entries for a friendly display name
            let callsign = {
                let overlay = self.overlay_state.read();
                let pli = overlay.pli.read();
                pli.entries
                    .get(&sa.stream_uid)
                    .map(|e| e.callsign.clone())
                    .unwrap_or_else(|| sa.stream_uid.clone())
            };
            self.camera_feed.set_callsign(&sa.stream_uid, &callsign);
            self.camera_feed.upsert_stream(sa);
            // Remove inactive entries so they don't reset the removal timer every frame
            if !sa.active {
                self.overlay_state
                    .write()
                    .active_streams
                    .remove(&sa.stream_uid);
            }
        }

        // Drain incoming IROH connection offers (signalled via WebRtcSignal OFFER).
        let signals: Vec<felrax_core::felrax_message::WebRtcSignal> = {
            let mut overlay = self.overlay_state.write();
            std::mem::take(&mut overlay.pending_iroh_signals)
        };
        // Only keep the latest OFFER per sender (deduplicate).
        let mut offers: std::collections::HashMap<
            String,
            felrax_core::felrax_message::WebRtcSignal,
        > = std::collections::HashMap::new();
        for sig in signals {
            use felrax_core::felrax_message::WebRtcSignalType;
            if sig.r#type == WebRtcSignalType::Offer as i32 {
                offers.insert(sig.from_uid.clone(), sig);
            }
        }
        for (_, sig) in offers {
            log::info!("IROH offer from {} — starting viewer", sig.from_uid);
            self.camera_feed.on_iroh_offer(sig);
        }

        // Drain decoded H.264 frames into textures and keep repainting while streams are active
        if self.camera_feed.poll_frames(ui.ctx()) || !self.camera_feed.streams_empty() {
            ui.ctx().request_repaint();
        }
        self.camera_feed.tick_removals();

        let (
            draw_meta,
            drawing_in_progress,
            marker_meta,
            selection_items,
            layer_manager,
            graphic_meta,
        ) = {
            let overlay = self.overlay_state.read();
            (
                overlay.draw_meta.clone(),
                overlay.drawing_in_progress.clone(),
                overlay.marker_meta.clone(),
                overlay.selection_items.clone(),
                overlay.layer_manager.clone(),
                overlay.graphic_meta.clone(),
            )
        };

        let mut toasts = Toasts::new()
            .anchor(Align2::RIGHT_BOTTOM, (-10.0, -10.0))
            .direction(Direction::BottomUp);

        CentralPanel::default()
            .frame(get_main_frame())
            .show_inside(ui, |ui| {
                EguiMap::new(&mut self.map_state).show_ui(ui);

                handle_map_click(ui, &self.overlay_state, self.map_state.map_mut());

                MenuIcons::new(self.menu_state.clone(), self.camera_feed.streams.len()).show(ui);

                DrawingIndicator::new(
                    draw_meta.clone(),
                    drawing_in_progress.clone(),
                    graphic_meta.clone(),
                )
                .show(ui);

                FeatureSelectionPopup::new(
                    self.menu_state.clone(),
                    draw_meta.clone(),
                    graphic_meta.clone(),
                )
                .show(ui);

                MarkerIndicator::new(marker_meta.clone()).show(ui);

                MarkerSelectionPopup::new(self.menu_state.clone(), marker_meta.clone()).show(ui);

                Plugins::new(self.menu_state.clone()).show(ui, &mut self.storage);

                TileSwitch {
                    menu_state: self.menu_state.clone(),
                    current: self.base_tile,
                    on_change: |tile| match switch_base_layer(
                        &mut self.map_state,
                        tile,
                        Some(&self.tile_cache_dir),
                    ) {
                        Ok(tile) => debug!("Base layer switched to {}", tile),
                        Err(e) => {
                            error!("Failed to switch base layer: {}", e);
                            Toast::error(&e.to_string());
                        }
                    },
                }
                .show(ui);

                FeatureActionPopup::new(
                    self.menu_state.clone(),
                    selection_items.clone(),
                    layer_manager.clone(),
                )
                .show(
                    ui,
                    self.map_state.map_mut(),
                    &mut self.plugin_index,
                    &mut self.storage.deleted_feature_uids,
                    &self.self_placed_index,
                    self.plugin_bus.as_ref(),
                    &self.device.uid,
                );

                ScaleBar::show(ui, self.map_state.map());

                Info::new(self.current_gps.as_ref(), self.device.clone()).show(ui);

                SettingsPopup::new(self.menu_state.clone()).show(ui, &mut self.device);

                GroupsPanel::new(self.menu_state.clone()).show(ui, &mut self.device);

                self.chat.show(ui, self.map_state.map_mut());

                {
                    let show = self.menu_state.read().show_camera_feed;
                    let mut sending = self.menu_state.read().camera_sending;
                    let mut mode = self.menu_state.read().stream_mode;
                    self.camera_feed.show(
                        ui,
                        show,
                        &mut sending,
                        &mut mode,
                        &self.device.uid.clone(),
                        self.plugin_bus.as_deref(),
                    );
                    let mut state = self.menu_state.write();
                    state.camera_sending = sending;
                    state.stream_mode = mode;
                }

                SmartSidebarWidget::show(
                    ui,
                    &marker_meta,
                    &layer_manager,
                    self.map_state.map_mut(),
                    self.plugin_bus.as_deref(),
                    &self.device.uid,
                    Some(&self.self_placed_index),
                );

                GroupsSidebar::show(ui, &mut self.device);

                toasts.show(ui);
            });
    }
}
