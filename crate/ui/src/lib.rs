mod components;
mod overlay;
mod storage;
mod symbols;
mod util;

use eframe::CreationContext;
use egui_toast::Toasts;
use felrax_core::device::Device;
use felrax_core::plugin::discover::PluginDiscovery;
use galileo::Map;
use galileo::error::GalileoError;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use log::{debug, error};
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use thiserror::Error;

// Not sure if "overlay" is best module to use here
pub use overlay::drawing::{DrawingInProgressHandle, DrawingMode, create_draw_handler};
pub use overlay::marker::create_marker_handler;
pub use overlay::milgraphic::create_graphic_handler;
pub use overlay::pli::BubbleClickHandler;
pub use overlay::selection::create_selection_handler;

use felrax_core::gps::GpsLocation;
use felrax_core::plugin::bus::PluginBus;

use components::{DrawingIndicator, FeatureSelectionPopup, Info, MenuIcons, SmartSidebar, Toast};
use eframe::egui::{Align2, CentralPanel, Context, Direction, Id, Sense};
use galileo_egui::{EguiMap, EguiMapState};

use crate::components::{
    Chat, FeatureActionPopup, MarkerIndicator, MarkerSelectionPopup, Plugins, ScaleBar,
    SettingsPopup,
};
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
    device: Device,
    chat: Chat,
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
        ) -> R,
    ) -> R {
        f(
            self.plugin_bus.as_deref(),
            &self.overlay_state,
            &mut self.map_state,
            &mut self.plugin_index,
            &self.device,
        )
    }

    fn with_gps_ctx<R>(
        &mut self,
        f: impl FnOnce(
            Option<&PluginBus>,
            &Device,
            &OverlayHandle,
            &Receiver<GpsLocation>,
            &mut Option<RwLock<GpsLocation>>,
        ) -> R,
    ) -> R {
        f(
            self.plugin_bus.as_deref(),
            &self.device,
            &self.overlay_state,
            &self.gps_rx,
            &mut self.current_gps,
        )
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
    ) -> Self {
        let plugin_index = PluginFeatureIndex::default();

        egui_extras::install_image_loaders(&cc.egui_ctx);

        let base_tile = BaseTile::Osm;

        let mut overlay = overlay_state.write();
        overlay.init_self_marker_layer(map_state.map_mut());
        overlay.init_pli_layer(map_state.map_mut());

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

        let chat = Chat::new(overlay_state.clone());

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
            chat,
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // Todo:: Implement saving functionality for resolution, etc
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        //debug!("UI update tick");
        polling::poll_and_schedule(ctx, self);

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
            .show(ctx, |ui| {
                EguiMap::new(&mut self.map_state).show_ui(ui);

                if ui.input(|i| i.pointer.any_click()) {
                    let pointer_over_ui = ui.ctx().is_pointer_over_area();

                    if !pointer_over_ui {
                        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                            let map_rect = ui.max_rect();

                            let screen_pt = Point2::new(
                                (pos.x - map_rect.left()) as f64,
                                (pos.y - map_rect.top()) as f64,
                            );

                            let map = self.map_state.map_mut();

                            let overlay = self.overlay_state.read();

                            let clicked_bubble = overlay.pli.read().handle_bubble_click(
                                map,
                                screen_pt,
                                &overlay.chat,
                            );

                            if !clicked_bubble {
                                overlay.chat.write().active_uid = None;
                            }

                            if clicked_bubble {
                                map.redraw();
                            }
                        }
                    }
                }

                MenuIcons::new(self.menu_state.clone()).show(ui);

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
                .show(ui);

                ScaleBar::show(ui, self.map_state.map());

                Info::new(self.current_gps.as_ref(), self.device.clone()).show(ui);

                SettingsPopup::new(self.menu_state.clone()).show(ui, &mut self.device);

                self.chat.show(ui, self.map_state.map());

                // TODO:: Refactor
                let sidebar_items_id = Id::new("smart_sidebar_items");
                let sidebar_settings_id = Id::new("smart_sidebar_settings");

                let mut sidebar_items: Vec<crate::components::smart_sidebar::SmartSidebarItem> = ui
                    .ctx()
                    .data_mut(|d| d.get_persisted(sidebar_items_id).unwrap_or_default());
                let mut sidebar_settings: crate::components::smart_sidebar::SmartSidebarSettings =
                    ui.ctx()
                        .data_mut(|d| d.get_persisted(sidebar_settings_id).unwrap_or_default());

                let sel = SmartSidebar::new("smart_sidebar_main").show(
                    ui,
                    &mut sidebar_settings,
                    &mut sidebar_items,
                );

                if let Some(ix) = sel.item_index {
                    if let Some(sidc) = sidebar_items.get(ix).and_then(|it| it.sidc.clone()) {
                        let mut meta = marker_meta.write();
                        meta.mode = crate::overlay::marker::MarkerMode::MilSymbol;
                        meta.sidc = Some(sidc);
                    }
                }

                let map_rect = ui.max_rect();
                let map_drop_resp =
                    ui.interact(map_rect, Id::new("milsym_map_drop"), Sense::hover());
                if let Some(payload) = map_drop_resp
                    .dnd_release_payload::<crate::components::smart_sidebar::MilSymbolDragPayload>(
                ) {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        let map_x = (pos.x - map_rect.left()) as f64;
                        let map_y = (pos.y - map_rect.top()) as f64;
                        let screen_pt = galileo_types::cartesian::Point2::new(map_x, map_y);

                        let map = self.map_state.map_mut();

                        if let Some(position) = map.view().screen_to_map(screen_pt) {
                            use crate::overlay::{
                                LayerType, Overlay, ShapeFeature, ShapeStyle,
                                screen_points_to_symbol_diameter_px,
                            };
                            use galileo_types::cartesian::{Size, Vector2};
                            use galileo_types::geometry::Geom;

                            let size = screen_points_to_symbol_diameter_px(map, 19.0) as f64;

                            let opts = felrax_core::milsymbol::MilSymbolOptions {
                                size,
                                text_outline_color: "white".to_string(),
                                text_outline_width: 12.0,
                                ..Default::default()
                            };
                            let sym = felrax_core::milsymbol::MilSymbol::with_options(
                                &payload.sidc,
                                opts,
                            );

                            let w = sym.width().ceil() as u32;
                            let h = sym.height().ceil() as u32;

                            if w > 0 && h > 0 {
                                if let Some(image) =
                                    crate::overlay::marker::rasterize_svg(sym.as_svg(), w, h)
                                {
                                    let (ax, ay) = sym.anchor();
                                    let anchor_x = ax as f32 / w as f32;
                                    let anchor_y = ay as f32 / h as f32;

                                    let marker_id = Overlay::add_shape(
                                        &layer_manager,
                                        map,
                                        LayerType::Marker,
                                        ShapeFeature {
                                            geom: Geom::Point(position),
                                            style: ShapeStyle::ScreenImage {
                                                image,
                                                anchor: Vector2::new(anchor_x, anchor_y),
                                                size: Size::new(w, h),
                                            },
                                        },
                                    );

                                    if let Some(ref bus) = self.plugin_bus {
                                        let env = crate::overlay::marker::feature_added_milsymbol(
                                            &self.device.uid,
                                            &marker_id.uuid_string(),
                                            position.x(),
                                            position.y(),
                                            size as f32,
                                            &payload.sidc,
                                        );
                                        bus.publish_event(env);
                                    }

                                    map.redraw();
                                }
                            }
                        }
                    }
                }

                ui.ctx().data_mut(|d| {
                    d.insert_persisted(sidebar_items_id, sidebar_items);
                    d.insert_persisted(sidebar_settings_id, sidebar_settings);
                });

                toasts.show(ctx);
            });
    }
}
