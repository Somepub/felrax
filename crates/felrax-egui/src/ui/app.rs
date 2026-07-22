use crate::{
    map::{BaseTile, switch_base_layer},
    storage::AppStorage,
    ui::{
        components::{
            ComponentButtons, ComponentIcons, RadialAction, RadialMenu, RadialMenuStyle,
            RadialTarget, UiIcon, UiTheme, marker_radial_items,
        },
        get_main_frame,
        map_focus::animate_to_object,
        panels::{
            CameraFeedPanel, FeatureToolsPanel, GroupsPanel, MapObjectsPanel, ObjectInfoPanel,
            PluginsPanel, SettingsPanel, TileSwitch,
        },
        state::{UiState, UiStateHandle},
        widgets::{Chat, GroupsSidebar, Info, MenuToolbar, ScaleBar, SmartSidebarWidget},
    },
    util::polling,
};
use eframe::{
    CreationContext, Frame,
    egui::{
        Align2, Area, CentralPanel, Color32, FontId, Frame as EguiFrame, Id, Margin, Order, Rect,
        ScrollArea, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
    },
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::feature::Geom as FeatureGeom,
    map::{
        ChatInput, FeatureInput, InteractionInput, MapObjectInfo, MapObjectPayload, MapSymbolSize,
        MarkerStateHandle, lat_lon_to_web_mercator,
    },
    milsymbol::{DStandard, MilSymbol, MilSymbolOptions, TextFields},
    platform::extensions::ExtensionManager,
    platform::gps::GpsStateHandle,
    profile::Identity,
    runtime::RuntimeHandle,
};
use galileo::Map;
use galileo_egui::{EguiMap, EguiMapState};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use log::{debug, error};
use parking_lot::RwLock;
use std::{path::PathBuf, sync::Arc};

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use crate::ui::components::ComponentMedia;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use eframe::egui::{TextureHandle, TextureOptions};
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use felrax_core::{
    felrax_message::MilSymbol as FeatureMilSymbol,
    map::{MarkerMode, rasterize_symbol_rgba},
};

pub const STORAGE_KEY: &str = "FELRAX";

pub struct FelraxUi {
    map_state: EguiMapState,
    runtime: RuntimeHandle,
    storage: AppStorage,
    menu_state: UiStateHandle,
    tile_cache_dir: PathBuf,
    base_tile: BaseTile,
    map_rect: Rect,
    radial_menu_uid: Option<String>,

    feature_tools: FeatureToolsPanel,
    plugins: PluginsPanel,
    settings: SettingsPanel,
    groups: GroupsPanel,
    object_info: ObjectInfoPanel,
    map_objects: MapObjectsPanel,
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
        );

        let groups = GroupsPanel::new(menu_state.clone(), platform.profile_store.clone());
        let object_info = ObjectInfoPanel::new(menu_state.clone());
        let map_objects = MapObjectsPanel::new(menu_state.clone());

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
            map_rect: Rect::NOTHING,
            radial_menu_uid: None,
            feature_tools,
            plugins,
            settings,
            groups,
            object_info,
            map_objects,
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
                self.paint_selection_highlights(ui);
                self.paint_marker_cursor_preview(ui, &marker_meta);
                self.show_map_widgets(ui, current_gps, identity, marker_meta, dispatcher);
                self.show_panels(ui);
            });
    }

    fn show_map(&mut self, ui: &mut Ui) {
        self.map_rect = ui.available_rect_before_wrap();
        EguiMap::new(&mut self.map_state).show_ui(ui);
    }

    fn paint_selection_highlights(&self, ui: &mut Ui) {
        let selected = {
            let state = self.runtime.map_state();
            let state = state.read();
            let selected = state.selected_features.read();
            let objects = state.object_info.read();
            selected
                .iter()
                .filter_map(|uid| objects.get(uid).cloned())
                .collect::<Vec<_>>()
        };

        if selected.is_empty() {
            return;
        }

        let map = self.map_state.map();
        let accent = Color32::from_rgb(255, 198, 54);
        let map_point_to_screen = |point: galileo_types::cartesian::Point2| {
            map.view()
                .map_to_screen(point)
                .map(|point| self.map_rect.min + vec2(point.x() as f32, point.y() as f32))
        };
        let lat_lon_to_screen =
            |lat: f64, lon: f64| map_point_to_screen(lat_lon_to_web_mercator(lat, lon));

        for info in selected {
            match &info.payload {
                MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
                    if let Some(pos) = &pli.pos
                        && let Some(center) = lat_lon_to_screen(pos.lat, pos.lon)
                    {
                        paint_selected_frame(
                            ui,
                            Rect::from_center_size(center, vec2(44.0, 44.0)),
                            accent,
                        );
                    }
                }
                MapObjectPayload::Feature(feature) => match feature.geom.as_ref() {
                    Some(FeatureGeom::Circle(circle)) => {
                        if let Some(pos) = &feature.pos {
                            let center_map = lat_lon_to_web_mercator(pos.lat, pos.lon);
                            if let (Some(center), Some(edge)) = (
                                map_point_to_screen(center_map),
                                map_point_to_screen(
                                    center_map
                                        + galileo_types::cartesian::Vector2::new(
                                            circle.radius_m,
                                            0.0,
                                        ),
                                ),
                            ) {
                                let radius = center.distance(edge).max(6.0);
                                ui.painter().circle_stroke(
                                    center,
                                    radius,
                                    Stroke::new(6.0, Color32::BLACK),
                                );
                                ui.painter().circle_stroke(
                                    center,
                                    radius,
                                    Stroke::new(2.5, accent),
                                );
                                paint_selected_tag(ui, pos2(center.x, center.y - radius), accent);
                            }
                        }
                    }
                    Some(FeatureGeom::Rectangle(rectangle)) => {
                        if let Some(pos) = &feature.pos {
                            let center = lat_lon_to_web_mercator(pos.lat, pos.lon);
                            let half_w = rectangle.width_m * 0.5;
                            let half_h = rectangle.height_m * 0.5;
                            let corners = [
                                center + galileo_types::cartesian::Vector2::new(-half_w, -half_h),
                                center + galileo_types::cartesian::Vector2::new(-half_w, half_h),
                                center + galileo_types::cartesian::Vector2::new(half_w, half_h),
                                center + galileo_types::cartesian::Vector2::new(half_w, -half_h),
                            ];
                            let points = corners
                                .iter()
                                .filter_map(|corner| map_point_to_screen(*corner))
                                .collect::<Vec<_>>();
                            paint_selected_polygon(ui, &points, accent);
                        }
                    }
                    Some(FeatureGeom::Milgraphic(graphic)) => {
                        let points = graphic
                            .control_points
                            .iter()
                            .filter_map(|point| lat_lon_to_screen(point.lat, point.lon))
                            .collect::<Vec<_>>();
                        if points.len() >= 2 {
                            ui.painter().add(Shape::line(
                                points.clone(),
                                Stroke::new(7.0, Color32::BLACK),
                            ));
                            ui.painter()
                                .add(Shape::line(points.clone(), Stroke::new(3.0, accent)));
                            let bounds = points.iter().fold(Rect::NOTHING, |rect, point| {
                                rect.union(Rect::from_min_max(*point, *point))
                            });
                            paint_selected_frame(ui, bounds.expand(10.0), accent);
                        }
                    }
                    Some(FeatureGeom::Dot(_)) => {
                        if let Some(pos) = &feature.pos
                            && let Some(center) = lat_lon_to_screen(pos.lat, pos.lon)
                        {
                            ui.painter().circle_stroke(
                                center,
                                11.0,
                                Stroke::new(5.0, Color32::BLACK),
                            );
                            ui.painter()
                                .circle_stroke(center, 11.0, Stroke::new(2.5, accent));
                            paint_selected_tag(ui, pos2(center.x, center.y - 11.0), accent);
                        }
                    }
                    Some(FeatureGeom::Milsymbol(symbol)) => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            let options = MilSymbolOptions {
                                size: MapSymbolSize::FeatureMilSymbol.physical_pixels(&map) as f64,
                                standard: DStandard::from_wire_value(symbol.standard),
                                text_fields: TextFields::from_map(&symbol.text_fields),
                                ..Default::default()
                            };
                            let rendered = MilSymbol::with_options(&symbol.sidc, options);
                            let dpi = map.view().dpi_scale_factor().max(1.0);
                            let size = vec2(
                                rendered.width().ceil() as f32 / dpi,
                                rendered.height().ceil() as f32 / dpi,
                            );
                            let (anchor_x, anchor_y) = rendered.anchor();
                            let anchor = vec2(
                                anchor_x as f32 / rendered.width().max(1.0) as f32,
                                anchor_y as f32 / rendered.height().max(1.0) as f32,
                            );
                            paint_selected_frame(
                                ui,
                                Rect::from_min_size(center - anchor * size, size).expand(5.0),
                                accent,
                            );
                        }
                    }
                    Some(FeatureGeom::Text(_)) | None => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            paint_selected_frame(
                                ui,
                                Rect::from_center_size(center, vec2(40.0, 30.0)),
                                accent,
                            );
                        }
                    }
                },
            }
        }
    }

    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    fn paint_marker_cursor_preview(&self, ui: &mut Ui, marker_meta: &MarkerStateHandle) {
        use crate::ui::components::DEFAULT_PANEL_W;

        let meta = marker_meta.read().clone();
        if meta.mode == MarkerMode::None {
            return;
        }

        let Some(pointer) = ui.ctx().pointer_hover_pos() else {
            return;
        };
        let mut visible_map = self.map_rect;
        if self.menu_state.read().active_panel().is_some() {
            visible_map.max.x = (visible_map.max.x - DEFAULT_PANEL_W).max(visible_map.min.x);
        }
        if !visible_map.contains(pointer) {
            return;
        }

        match meta.mode {
            MarkerMode::Dot => {
                let color = meta.style.color;
                let preview = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 125);
                ui.painter().circle_filled(
                    pointer,
                    MapSymbolSize::FeatureDot.points() * 0.5,
                    preview,
                );
            }
            MarkerMode::Text => {
                ui.painter().text(
                    pointer,
                    Align2::CENTER_CENTER,
                    "T",
                    FontId::proportional(16.0),
                    Color32::from_white_alpha(125),
                );
            }
            MarkerMode::MilSymbol => {
                let builder = meta.milsymbol_builder.unwrap_or_default();
                let symbol = FeatureMilSymbol {
                    sidc: meta.sidc.unwrap_or_else(|| builder.to_sidc()),
                    text_fields: builder.text.to_map(),
                    standard: builder.standard.wire_value(),
                };
                let map = self.map_state.map();
                if let Some(preview) = marker_cursor_texture(ui, &map, &symbol) {
                    let rect = Rect::from_min_size(
                        pointer
                            - vec2(
                                preview.anchor.x * preview.size.x,
                                preview.anchor.y * preview.size.y,
                            ),
                        preview.size,
                    );
                    ui.painter().image(
                        preview.texture.id(),
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::from_white_alpha(130),
                    );
                }
            }
            MarkerMode::None => {}
        }
    }

    #[cfg(any(target_os = "android", feature = "android-preview"))]
    fn paint_marker_cursor_preview(&self, _ui: &mut Ui, _marker_meta: &MarkerStateHandle) {}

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
            let panel_open = self.menu_state.read().active_panel().is_some();

            SmartSidebarWidget::show(ui, &marker_meta, dispatcher.clone(), &mut *map, panel_open);
        }

        self.groups_sidebar.show(ui);
        self.show_radial_menu(ui, &dispatcher);
    }

    fn show_radial_menu(&mut self, ui: &mut Ui, dispatcher: &DispatcherHandle) {
        let map_state = self.runtime.map_state();
        let self_uid = self.runtime.profile().read().identity.uid.clone();
        let selection = {
            let state = map_state.read();
            let uids = state.selected_features.read().clone();
            let position = *state.selection_screen_position.read();
            position.map(|position| (uids, position))
        };
        let Some((uids, position)) = selection else {
            if let Some(uid) = self.radial_menu_uid.take() {
                log::info!("Radial menu closed for uid={uid}");
            }
            return;
        };

        if uids.len() > 1 {
            self.radial_menu_uid = None;
            self.show_object_chooser(ui, dispatcher, &uids, position, &self_uid);
            return;
        }

        let Some(uid) = uids.first().cloned() else {
            self.radial_menu_uid = None;
            return;
        };
        let (is_pli, is_self) = {
            let state = map_state.read();
            let is_pli = state.pli.read().get(&uid).is_some();
            let is_self = uid == self_uid;
            (is_pli, is_self)
        };

        if self.radial_menu_uid.as_deref() != Some(uid.as_str()) {
            log::info!(
                "Radial menu opened for uid={uid}, kind={}, screen_position={position:?}",
                if is_self {
                    "self marker"
                } else if is_pli {
                    "PLI"
                } else {
                    "feature"
                }
            );
            self.radial_menu_uid = Some(uid.clone());
        }

        let style = RadialMenuStyle::default();
        let margin = style.outer_radius + 4.0;
        let desired = pos2(
            self.map_rect.left() + position.x() as f32,
            self.map_rect.top() + position.y() as f32,
        );
        let center = pos2(
            clamp_axis(
                desired.x,
                self.map_rect.left(),
                self.map_rect.right(),
                margin,
            ),
            clamp_axis(
                desired.y,
                self.map_rect.top(),
                self.map_rect.bottom(),
                margin,
            ),
        );
        let target = if is_self {
            RadialTarget::SelfMarker
        } else if is_pli {
            RadialTarget::Pli
        } else {
            RadialTarget::Feature
        };
        let items = marker_radial_items(target);
        let radial_id = Id::new(("map_radial_menu", uid.as_str()));
        let menu_size = style.outer_radius * 2.0 + 8.0;
        let menu_origin = center - Vec2::splat(menu_size * 0.5);

        let result = Area::new(radial_id.with("foreground"))
            .order(Order::Foreground)
            .fixed_pos(menu_origin)
            .movable(false)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(Vec2::splat(menu_size));
                RadialMenu::new(radial_id, center, &items)
                    .style(style)
                    .show(ui)
            })
            .inner;

        let close = match result.clicked_action {
            Some(RadialAction::Info) => {
                log::info!("Radial menu Info clicked for uid={uid}");
                let coordinates = {
                    let state = map_state.read();
                    let info = state.object_info.read();
                    info.get(&uid).and_then(object_coordinates)
                };
                if let Some((lat, lon)) = coordinates {
                    let map_handle = self.runtime.map();
                    let mut map = map_handle.write();
                    animate_to_object(&mut map, lat, lon, None);
                }
                self.object_info.open(uid);
                true
            }
            Some(RadialAction::Chat) if is_pli => {
                let chat_is_open = {
                    let map_state = self.runtime.map_state();
                    let state = map_state.read();
                    let chat = state.chat.read();
                    chat.active_uid.as_deref() == Some(uid.as_str())
                };

                if chat_is_open {
                    log::info!("Radial menu closing Chat for PLI uid={uid}");
                    dispatcher.dispatch_chat(ChatInput::Close);
                } else {
                    log::info!("Radial menu opening Chat for PLI uid={uid}");
                    dispatcher.dispatch_chat(ChatInput::Open { uid });
                }
                true
            }
            Some(RadialAction::Delete) if target != RadialTarget::SelfMarker => {
                let local_only = {
                    let state = map_state.read();
                    state
                        .object_info
                        .read()
                        .get(&uid)
                        .is_some_and(|info| info.sender_uid != self_uid)
                };

                if local_only {
                    self.storage.deleted_feature_uids.insert(uid.clone());
                    log::info!("Radial menu locally deleting remote object uid={uid}");
                } else {
                    self.storage.deleted_feature_uids.remove(&uid);
                    log::info!("Radial menu deleting owned feature uid={uid}");
                }
                dispatcher.dispatch_feature(FeatureInput::Remove { uid });
                true
            }
            Some(_) => false,
            None => result.response.clicked(),
        };

        if close || ui.input(|input| input.key_pressed(eframe::egui::Key::Escape)) {
            log::info!("Radial menu requested selection clear");
            dispatcher.dispatch_interaction(InteractionInput::ClearSelection);
        }
    }

    fn show_object_chooser(
        &mut self,
        ui: &mut Ui,
        dispatcher: &DispatcherHandle,
        uids: &[String],
        position: galileo_types::cartesian::Point2,
        self_uid: &str,
    ) {
        let map_state = self.runtime.map_state();
        let group_names = {
            let profile = self.runtime.profile();
            let profile = profile.read();
            profile
                .groups
                .entries
                .values()
                .map(|group| (group.id, group.name.clone()))
                .collect::<Vec<_>>()
        };
        let choices = {
            let state = map_state.read();
            let info = state.object_info.read();
            uids.iter()
                .map(|uid| {
                    let entry = info.get(uid);
                    let (name, kind, icon, accent, report_ts) = match entry
                        .map(|entry| &entry.payload)
                    {
                        Some(MapObjectPayload::SelfMarker(pli)) => (
                            pli.callsign.clone(),
                            "Self marker".to_owned(),
                            UiIcon::Crosshair,
                            Color32::from_rgb(235, 236, 238),
                            pli.ts,
                        ),
                        Some(MapObjectPayload::Pli(pli)) => (
                            pli.callsign.clone(),
                            "PLI".to_owned(),
                            UiIcon::Compass,
                            Color32::from_rgb(56, 189, 248),
                            pli.ts,
                        ),
                        Some(MapObjectPayload::Feature(feature)) => {
                            let (kind, icon, accent) = match feature.geom.as_ref() {
                                Some(felrax_core::felrax_message::feature::Geom::Milsymbol(_)) => (
                                    "Military symbol",
                                    UiIcon::MapPin,
                                    Color32::from_rgb(250, 204, 21),
                                ),
                                Some(felrax_core::felrax_message::feature::Geom::Milgraphic(_)) => {
                                    (
                                        "Military graphic",
                                        UiIcon::Line,
                                        Color32::from_rgb(192, 132, 252),
                                    )
                                }
                                Some(felrax_core::felrax_message::feature::Geom::Dot(_)) => {
                                    ("Marker", UiIcon::MapPin, Color32::from_rgb(250, 204, 21))
                                }
                                Some(felrax_core::felrax_message::feature::Geom::Rectangle(_)) => {
                                    ("Rectangle", UiIcon::Rect, Color32::from_rgb(192, 132, 252))
                                }
                                Some(felrax_core::felrax_message::feature::Geom::Circle(_)) => {
                                    ("Circle", UiIcon::Circle, Color32::from_rgb(192, 132, 252))
                                }
                                Some(felrax_core::felrax_message::feature::Geom::Text(_)) => {
                                    ("Text", UiIcon::Text, Color32::from_rgb(192, 132, 252))
                                }
                                None => ("Feature", UiIcon::Cube, Color32::from_rgb(250, 204, 21)),
                            };
                            (
                                kind.to_owned(),
                                kind.to_owned(),
                                icon,
                                accent,
                                entry.map_or(0, |entry| entry.updated_at),
                            )
                        }
                        None if uid == self_uid => (
                            "My location".to_owned(),
                            "Self marker".to_owned(),
                            UiIcon::Crosshair,
                            Color32::from_rgb(235, 236, 238),
                            0,
                        ),
                        None => (
                            uid.clone(),
                            "Map object".to_owned(),
                            UiIcon::MapPin,
                            Color32::from_rgb(250, 204, 21),
                            0,
                        ),
                    };
                    let group = entry
                        .and_then(|entry| entry.groups.first())
                        .and_then(|id| {
                            group_names
                                .iter()
                                .find(|(group_id, _)| group_id == id)
                                .map(|(_, name)| name.clone())
                        })
                        .unwrap_or_else(|| "Public".to_owned());
                    let last_report = if report_ts == 0 {
                        "just now".to_owned()
                    } else {
                        felrax_core::time::format_device_last_report(report_ts).0
                    };
                    let is_mine = entry.is_some_and(|entry| entry.internal) || uid == self_uid;
                    (
                        uid.clone(),
                        name,
                        kind,
                        group,
                        last_report,
                        is_mine,
                        icon,
                        accent,
                    )
                })
                .collect::<Vec<_>>()
        };

        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
        let theme = UiTheme::tactical_dark();
        let width = (self.map_rect.width() - 24.0).clamp(260.0, 390.0);
        let desired_list_height = (choices.len().min(5) as f32 * 72.0).max(72.0);
        let height = (84.0 + desired_list_height)
            .min(self.map_rect.height() - 24.0)
            .max(156.0);
        let list_height = (height - 84.0).max(72.0);
        let card_rect = Rect::from_center_size(self.map_rect.center(), vec2(width, height));
        let mut close = false;
        let mut chosen_uid = None;

        Area::new(Id::new("map_object_chooser"))
            .order(Order::Foreground)
            .fixed_pos(self.map_rect.min)
            .show(ui.ctx(), |ui| {
                let full_rect = self.map_rect;
                ui.set_min_size(full_rect.size());
                ui.painter()
                    .rect_filled(full_rect, 0.0, Color32::from_black_alpha(130));
                let scrim = ui.interact(full_rect, Id::new("object_chooser_scrim"), Sense::click());

                let local_card = card_rect;
                ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(local_card), |ui| {
                    EguiFrame::new()
                        .fill(theme.bg)
                        .stroke(Stroke::new(1.0, theme.border))
                        .corner_radius(14.0)
                        .shadow(eframe::egui::epaint::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: Color32::from_black_alpha(150),
                        })
                        .show(ui, |ui| {
                            ui.set_width(width);
                            let (header_rect, _) =
                                ui.allocate_exact_size(vec2(width, 61.0), Sense::hover());
                            ui.painter().line_segment(
                                [header_rect.left_bottom(), header_rect.right_bottom()],
                                Stroke::new(1.0, theme.border),
                            );
                            let icon_rect = Rect::from_center_size(
                                pos2(header_rect.left() + 29.0, header_rect.center().y),
                                Vec2::splat(30.0),
                            );
                            ui.painter().rect_filled(icon_rect, 7.0, theme.primary_soft);
                            ui.painter().rect_stroke(
                                icon_rect,
                                7.0,
                                Stroke::new(1.0, theme.border_active),
                                eframe::egui::StrokeKind::Inside,
                            );
                            ComponentIcons::paint(
                                ui,
                                icon_rect.center(),
                                UiIcon::Stack,
                                theme.text,
                                15.0,
                            );
                            ui.painter().text(
                                pos2(header_rect.left() + 51.0, header_rect.top() + 17.0),
                                Align2::LEFT_CENTER,
                                format!("{} objects here", choices.len()),
                                FontId::proportional(14.0),
                                theme.text,
                            );
                            ui.painter().text(
                                pos2(header_rect.left() + 51.0, header_rect.top() + 37.0),
                                Align2::LEFT_CENTER,
                                "Choose an object to inspect",
                                FontId::proportional(11.0),
                                theme.text_muted,
                            );
                            let close_rect = Rect::from_center_size(
                                pos2(header_rect.right() - 23.0, header_rect.center().y),
                                Vec2::splat(30.0),
                            );
                            close = ComponentButtons::icon_button(
                                ui,
                                close_rect,
                                theme,
                                UiIcon::Close,
                                Id::new("close_map_object_chooser"),
                            );

                            EguiFrame::new()
                                .inner_margin(Margin::same(11))
                                .show(ui, |ui| {
                                    ScrollArea::vertical()
                                        .max_height(list_height)
                                        .show(ui, |ui| {
                                            for (
                                                uid,
                                                name,
                                                kind,
                                                group,
                                                last_report,
                                                is_mine,
                                                icon,
                                                accent,
                                            ) in &choices
                                            {
                                                let (rect, response) = ui.allocate_exact_size(
                                                    vec2(ui.available_width(), 64.0),
                                                    Sense::click(),
                                                );
                                                ui.painter().rect_filled(
                                                    rect,
                                                    11.0,
                                                    if response.hovered() {
                                                        theme.secondary_hover
                                                    } else {
                                                        theme.secondary
                                                    },
                                                );
                                                ui.painter().rect_stroke(
                                                    rect,
                                                    11.0,
                                                    Stroke::new(1.0, theme.border),
                                                    eframe::egui::StrokeKind::Inside,
                                                );
                                                let type_icon = Rect::from_center_size(
                                                    pos2(rect.left() + 33.0, rect.center().y),
                                                    Vec2::splat(42.0),
                                                );
                                                ui.painter().rect_filled(
                                                    type_icon,
                                                    9.0,
                                                    Color32::from_rgba_unmultiplied(
                                                        accent.r(),
                                                        accent.g(),
                                                        accent.b(),
                                                        38,
                                                    ),
                                                );
                                                ui.painter().rect_stroke(
                                                    type_icon,
                                                    9.0,
                                                    Stroke::new(1.5, *accent),
                                                    eframe::egui::StrokeKind::Inside,
                                                );
                                                ComponentIcons::paint(
                                                    ui,
                                                    type_icon.center(),
                                                    *icon,
                                                    *accent,
                                                    22.0,
                                                );
                                                let text_x = rect.left() + 63.0;
                                                ui.painter().text(
                                                    pos2(text_x, rect.top() + 21.0),
                                                    Align2::LEFT_CENTER,
                                                    name,
                                                    FontId::proportional(14.0),
                                                    theme.text,
                                                );
                                                if *is_mine {
                                                    let badge_rect = Rect::from_min_size(
                                                        pos2(text_x + 58.0, rect.top() + 12.0),
                                                        vec2(38.0, 17.0),
                                                    );
                                                    ui.painter().rect_filled(
                                                        badge_rect,
                                                        3.0,
                                                        theme.primary_soft,
                                                    );
                                                    ui.painter().rect_stroke(
                                                        badge_rect,
                                                        3.0,
                                                        Stroke::new(1.0, theme.border_active),
                                                        eframe::egui::StrokeKind::Inside,
                                                    );
                                                    ui.painter().text(
                                                        badge_rect.center(),
                                                        Align2::CENTER_CENTER,
                                                        "MINE",
                                                        FontId::proportional(9.0),
                                                        theme.text,
                                                    );
                                                }
                                                ui.painter().text(
                                                    pos2(text_x, rect.top() + 43.0),
                                                    Align2::LEFT_CENTER,
                                                    format!("{kind}  ·  {group}  ·  {last_report}"),
                                                    FontId::proportional(11.0),
                                                    *accent,
                                                );
                                                if response.clicked() {
                                                    chosen_uid = Some(uid.clone());
                                                }
                                                ui.add_space(8.0);
                                            }
                                        });
                                });
                        });
                });

                close |= scrim.clicked()
                    && !local_card.contains(scrim.interact_pointer_pos().unwrap_or_default());
            });

        if let Some(uid) = chosen_uid {
            log::info!("Map object chooser selected uid={uid}");
            let coordinates = {
                let map_state = self.runtime.map_state();
                let state = map_state.read();
                let info = state.object_info.read();
                info.get(&uid).and_then(object_coordinates)
            };
            let mut radial_position = position;

            if coordinates.is_some() {
                let map = self.runtime.map();
                let map = map.read();
                let view_size = map.view().size();
                radial_position = Point2::new(view_size.half_width(), view_size.half_height());
            }

            dispatcher.dispatch_interaction(InteractionInput::Select {
                uids: vec![uid],
                screen_position: radial_position,
            });
        } else if close || ui.input(|input| input.key_pressed(eframe::egui::Key::Escape)) {
            dispatcher.dispatch_interaction(InteractionInput::ClearSelection);
        }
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

fn clamp_axis(value: f32, min: f32, max: f32, margin: f32) -> f32 {
    if max - min <= margin * 2.0 {
        (min + max) * 0.5
    } else {
        value.clamp(min + margin, max - margin)
    }
}

fn paint_selected_frame(ui: &Ui, rect: Rect, accent: Color32) {
    ui.painter().rect_filled(
        rect,
        7.0,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 18),
    );
    ui.painter().rect_stroke(
        rect,
        7.0,
        Stroke::new(6.0, Color32::BLACK),
        eframe::egui::StrokeKind::Outside,
    );
    ui.painter().rect_stroke(
        rect,
        7.0,
        Stroke::new(2.5, accent),
        eframe::egui::StrokeKind::Outside,
    );
    paint_selected_tag(ui, rect.center_top(), accent);
}

fn paint_selected_polygon(ui: &Ui, points: &[eframe::egui::Pos2], accent: Color32) {
    if points.len() < 3 {
        return;
    }
    ui.painter().add(Shape::closed_line(
        points.to_vec(),
        Stroke::new(7.0, Color32::BLACK),
    ));
    ui.painter().add(Shape::closed_line(
        points.to_vec(),
        Stroke::new(3.0, accent),
    ));
    if let Some(top) = points
        .iter()
        .min_by(|left, right| left.y.total_cmp(&right.y))
    {
        paint_selected_tag(ui, *top, accent);
    }
}

fn paint_selected_tag(ui: &Ui, anchor: eframe::egui::Pos2, accent: Color32) {
    let rect = Rect::from_center_size(anchor - vec2(0.0, 9.0), vec2(52.0, 16.0));
    ui.painter().rect_filled(rect, 3.0, Color32::BLACK);
    ui.painter().rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, accent),
        eframe::egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "SELECTED",
        FontId::proportional(8.0),
        accent,
    );
}

fn object_coordinates(info: &MapObjectInfo) -> Option<(f64, f64)> {
    info.position()
}

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
struct MarkerCursorTexture {
    texture: TextureHandle,
    size: Vec2,
    anchor: eframe::egui::Pos2,
}

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
fn marker_cursor_texture(
    ui: &Ui,
    map: &Map,
    symbol: &FeatureMilSymbol,
) -> Option<MarkerCursorTexture> {
    let symbol_size = MapSymbolSize::FeatureMilSymbol.physical_pixels(map) as f64;
    let options = MilSymbolOptions {
        size: symbol_size,
        standard: DStandard::from_wire_value(symbol.standard),
        text_fields: TextFields::from_map(&symbol.text_fields),
        ..Default::default()
    };
    let preview_symbol = MilSymbol::with_options(&symbol.sidc, options);
    let width = preview_symbol.width().ceil().max(1.0) as u32;
    let height = preview_symbol.height().ceil().max(1.0) as u32;
    let (anchor_x, anchor_y) = preview_symbol.anchor();
    let dpi = map.view().dpi_scale_factor().max(1.0);
    let size = vec2(width as f32 / dpi, height as f32 / dpi);
    let anchor = pos2(
        anchor_x as f32 / width as f32,
        anchor_y as f32 / height as f32,
    );
    let svg = preview_symbol.as_svg();
    let cache_id = Id::new(("marker_cursor_preview", &svg));
    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(MarkerCursorTexture {
            texture,
            size,
            anchor,
        });
    }

    let rendered = rasterize_symbol_rgba(
        &svg,
        width,
        height,
        MapSymbolSize::FeatureMilSymbol.raster_scale(map),
    )?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture = ui
        .ctx()
        .load_texture("marker_cursor_preview", image, TextureOptions::LINEAR);
    ui.ctx()
        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
    Some(MarkerCursorTexture {
        texture,
        size,
        anchor,
    })
}
