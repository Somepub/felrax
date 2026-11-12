//! Map widgets handling for the Felrax UI.

use super::app::FelraxUi;
use crate::ui::{
    format::short_object_id,
    state::Panel,
    widgets::{
        FavoritesWidgetResult, Info, MapControlAction, MapControlSnapshot, MapControls, MapCredit,
        MenuToolbar, MovingObjectIndicator, ScaleBar, ScaleBarSnapshot,
    },
};
use eframe::egui::{Align, Color32, Id, Layout, Rect, RichText, Ui, UiBuilder, pos2, vec2};
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{MapClickContext, MarkerStateHandle, web_mercator_to_lat_lon},
    platform::gps::GpsStateHandle,
    profile::CoordinateFormat,
};
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use galileo_types::cartesian::Point2;
use std::{collections::VecDeque, sync::Arc};

#[cfg(feature = "milgraphics")]
use crate::ui::widgets::{MilGraphicPlacementAction, MilGraphicPlacementIndicator};
#[cfg(feature = "milgraphics")]
use felrax_core::map::{GraphicMode, InteractionInput, finish_graphic_placement};

#[derive(Clone, Copy)]
struct MapUiSettings {
    coordinate_format: CoordinateFormat,
    location_enabled: bool,
    show_info_overlay: bool,
    show_scale_bar: bool,
    show_map_controls: bool,
    show_favorites: bool,
    show_fps_widget: bool,
}

#[derive(Clone, Default)]
struct MapWidgetsCache {
    controls: MapControlSnapshot,
    scale_bar: ScaleBarSnapshot,
    pending_control_actions: VecDeque<MapControlAction>,
}

const MAP_WIDGETS_CACHE_ID: &str = "map_widgets_cache";
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
const DESKTOP_MAP_KEYBOARD_PAN_SPEED: f32 = 600.0;

impl FelraxUi {
    fn map_ui_settings(&self) -> MapUiSettings {
        let profile = self.profile_store.profile();
        let settings = profile.read();
        MapUiSettings {
            coordinate_format: settings.settings.coordinate_format,
            location_enabled: settings.settings.location_enabled,
            show_info_overlay: settings.settings.show_info_overlay,
            show_scale_bar: settings.settings.show_scale_bar,
            show_map_controls: settings.settings.show_map_controls,
            show_favorites: settings.settings.show_favorites,
            show_fps_widget: settings.settings.show_fps_widget,
        }
    }

    pub(crate) fn show_map_widgets(
        &mut self,
        ui: &mut Ui,
        current_gps: GpsStateHandle,
        callsign: String,
        marker_meta: MarkerStateHandle,
        dispatcher: DispatcherHandle,
    ) {
        if !self.embedded_host {
            MenuToolbar::new(
                self.menu_state.clone(),
                self.runtime.map_state(),
                self.profile_store.clone(),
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
            && MovingObjectIndicator::show(ui, &callsign, MenuToolbar::map_rect(ui.ctx()))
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
                                connect_draft_points: false,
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
        let codex_open = self.menu_state.read().is_open(Panel::Codex);
        let settings = self.map_ui_settings();
        self.feature_tools
            .set_favorites_enabled(settings.show_favorites);
        let current_gps_cached = self.runtime.map_state().read().is_current_gps_cached();
        let shared_map = self.map_state.shared_map();
        let widgets_cache_id =
            Id::unique((MAP_WIDGETS_CACHE_ID, Arc::as_ptr(&shared_map) as usize));
        let mut widgets_cache = ui
            .ctx()
            .data(|data| data.get_temp::<MapWidgetsCache>(widgets_cache_id))
            .unwrap_or_default();
        if let Some(map) = shared_map.try_read() {
            widgets_cache.controls = MapControls::snapshot(&map);
            widgets_cache.scale_bar = ScaleBar::snapshot(ui, &map);
        } else {
            ui.ctx().request_repaint();
        }
        self.apply_pending_map_control_actions(ui, &mut widgets_cache);

        let info_clicked = Info::new(
            current_gps.clone(),
            self.runtime.map_state().read().location_status.clone(),
            settings.location_enabled,
            callsign,
            settings.coordinate_format,
            current_gps_cached,
        )
        .with_map_credits(self.map_source_credits())
        .show(
            ui,
            panel_open,
            settings.show_info_overlay,
            self.manual_location_placement,
        );
        if info_clicked {
            self.manual_location_placement = !self.manual_location_placement;
            self.runtime
                .map_state()
                .read()
                .set_manual_location_mode(self.manual_location_placement);
            self.add_map_context = None;
            self.add_map_flow = super::app::AddMapFlow::Radial;
        }

        let network = self.runtime.context().network.clone();
        let replay = network.replay_status();
        let has_connected_felrax_server = self
            .profile_store
            .profile()
            .read()
            .settings
            .felrax_servers
            .iter()
            .filter(|server| server.enabled)
            .any(|server| {
                network.server_connection(&server.id)
                    == Some(felrax_core::network::bus::ServerConnectionState::Connected)
            });
        let runtime_snapshot = self.runtime.snapshot();
        let replay_scanning = replay.active && has_connected_felrax_server;
        let (loading_text, loading_progress) = if replay_scanning {
            let text = if replay.scanned == 0 {
                "Updating map…".to_owned()
            } else {
                format!("Updating map · {} items checked", replay.scanned)
            };
            (Some(text), None)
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
        } else if crate::map::map_tiles_loading() {
            (Some("Loading map…".to_owned()), None)
        } else {
            (None, None)
        };
        self.loading_indicator
            .show(ui, loading_text.as_deref(), loading_progress);

        if settings.show_scale_bar {
            ScaleBar::show_snapshot(ui, widgets_cache.scale_bar, panel_open);
        }

        let routes_open = self.menu_state.read().is_open(Panel::Routes);
        if settings.show_map_controls && !routes_open {
            let gps = current_gps.read().clone();
            if let Some(action) =
                MapControls::show_snapshot(ui, widgets_cache.controls, gps.as_ref(), panel_open)
            {
                widgets_cache.pending_control_actions.push_back(action);
                self.apply_pending_map_control_actions(ui, &mut widgets_cache);
            }
        }
        ui.ctx().data_mut(|data| {
            data.insert_temp(widgets_cache_id, widgets_cache);
        });

        #[cfg(not(target_arch = "wasm32"))]
        let camera_fullscreen = self.camera_feed.receive.fullscreen_uid.is_some();
        #[cfg(target_arch = "wasm32")]
        let camera_fullscreen = false;
        let favorites_visible = settings.show_favorites
            && !camera_fullscreen
            && !self.object_info.is_fullscreen_image_open()
            && !codex_open;
        if !favorites_visible && self.add_map_flow == super::app::AddMapFlow::SidebarPicker {
            self.add_map_flow = super::app::AddMapFlow::Radial;
        }
        let favorites_selection_mode =
            favorites_visible && self.add_map_flow == super::app::AddMapFlow::SidebarPicker;
        let sidebar_result = if favorites_visible {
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
                    self.map_state.shared_map().try_read().and_then(|map| {
                        map.view().screen_to_map(screen_position).map(|position| {
                            let (latitude, longitude) = web_mercator_to_lat_lon(position);
                            MapClickContext {
                                screen_position,
                                latitude,
                                longitude,
                            }
                        })
                    })
                };
                if let Some(context) = context {
                    self.execute_add_map_action(action, context, &dispatcher, &marker_meta);
                }
            }
            Some(FavoritesWidgetResult::Selected(action))
                if self.add_map_flow == super::app::AddMapFlow::SidebarPicker =>
            {
                if let Some(context) = self.add_map_context {
                    self.execute_add_map_action(action, context, &dispatcher, &marker_meta);
                }
                self.add_map_context = None;
                self.add_map_flow = super::app::AddMapFlow::Radial;
            }
            Some(FavoritesWidgetResult::Cancelled)
                if self.add_map_flow == super::app::AddMapFlow::SidebarPicker =>
            {
                self.add_map_flow = super::app::AddMapFlow::Radial;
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
            &self.runtime,
        );

        let map_redraw_count = self.map_state.map_redraw_count();
        let map_interaction = ui.ctx().input(|input| {
            input.raw.events.iter().any(|event| match event {
                eframe::egui::Event::PointerMoved(position) => {
                    input.pointer.any_down() && self.map_rect.contains(*position)
                }
                eframe::egui::Event::PointerButton { pos, .. }
                | eframe::egui::Event::Touch { pos, .. } => self.map_rect.contains(*pos),
                eframe::egui::Event::MouseWheel { .. } => input
                    .pointer
                    .hover_pos()
                    .is_some_and(|position| self.map_rect.contains(position)),
                _ => false,
            })
        });
        self.fps_counter.show(
            ui,
            panel_open,
            settings.show_fps_widget,
            map_interaction,
            map_redraw_count,
        );
        if !settings.show_info_overlay {
            self.show_map_source_credit(ui);
        }

        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        self.apply_desktop_keyboard_pan(ui);
    }

    fn show_map_source_credit(&self, ui: &mut Ui) {
        let credits = self.map_source_credits();
        if credits.is_empty() {
            return;
        }
        let (_, bottom_inset, _, right_inset) = crate::ui::platform::margin::safe_insets();
        let bounds = Rect::from_min_max(
            pos2(
                self.map_rect.left() + 6.0,
                self.map_rect.bottom() - bottom_inset - 21.0,
            ),
            self.map_rect.right_bottom() - vec2(right_inset + 6.0, bottom_inset + 3.0),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bounds)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let text = |label: &str| {
                    RichText::new(label)
                        .size(if felrax_core::ui_profile::compact_ui() {
                            7.0
                        } else {
                            10.0
                        })
                        .color(Color32::WHITE)
                        .background_color(Color32::from_black_alpha(155))
                };
                for credit in credits.iter().rev() {
                    let label = text(&credit.label);
                    if let Some(url) = &credit.url {
                        ui.hyperlink_to(label, url);
                    } else {
                        ui.label(label);
                    }
                }
            },
        );
    }

    fn map_source_credits(&self) -> Vec<MapCredit> {
        if self.active_local_tile.is_some() {
            return Vec::new();
        }

        const OSM_URL: &str = "https://www.openstreetmap.org/copyright";
        const OPENMAPTILES_URL: &str = "https://openmaptiles.org/";
        const NASA_GIBS_URL: &str = "https://nasa-gibs.github.io/gibs-api-docs/";
        let mut credits = Vec::new();

        match self.base_tile {
            crate::map::BaseTile::Osm => {
                credits.push(MapCredit::link("© OpenStreetMap contributors", OSM_URL));
            }
            crate::map::BaseTile::OpenFreeMap => {
                credits.push(MapCredit::link("© OpenMapTiles", OPENMAPTILES_URL));
                credits.push(MapCredit::link("Data from OpenStreetMap", OSM_URL));
            }
            crate::map::BaseTile::NasaGibsTrueColor => {
                credits.push(MapCredit::link("NASA GIBS", NASA_GIBS_URL));
            }
            crate::map::BaseTile::NasaGibsHybrid => {
                credits.push(MapCredit::link("NASA GIBS", NASA_GIBS_URL));
                credits.push(MapCredit::link("© OpenMapTiles", OPENMAPTILES_URL));
                credits.push(MapCredit::link("Data from OpenStreetMap", OSM_URL));
            }
            crate::map::BaseTile::Custom(id) | crate::map::BaseTile::CustomOverlay(id) => {
                if let Some(source) = self
                    .profile_store
                    .profile()
                    .read()
                    .settings
                    .online_map_sources
                    .iter()
                    .find(|source| source.id == id)
                {
                    let label = if source.attribution.is_empty() {
                        &source.name
                    } else {
                        &source.attribution
                    };
                    if source.attribution_url.is_empty() {
                        credits.push(MapCredit::label(label));
                    } else {
                        credits.push(MapCredit::link(label, &source.attribution_url));
                    }
                    if source.overlay {
                        credits.push(MapCredit::link("© OpenMapTiles", OPENMAPTILES_URL));
                        credits.push(MapCredit::link("Data from OpenStreetMap", OSM_URL));
                    }
                }
            }
        }
        credits
    }

    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    fn apply_desktop_keyboard_pan(&self, ui: &Ui) {
        let context = ui.ctx();
        if context.egui_wants_keyboard_input() {
            return;
        }

        let Some((mut direction, delta_time)) = context.input(|input| {
            if !input.focused
                || input.modifiers.any()
                || !input
                    .pointer
                    .hover_pos()
                    .is_some_and(|position| self.map_rect.contains(position))
            {
                return None;
            }

            let mut direction = eframe::egui::Vec2::ZERO;
            if input.key_down(eframe::egui::Key::A) {
                direction.x += 1.0;
            }
            if input.key_down(eframe::egui::Key::D) {
                direction.x -= 1.0;
            }
            if input.key_down(eframe::egui::Key::W) {
                direction.y += 1.0;
            }
            if input.key_down(eframe::egui::Key::S) {
                direction.y -= 1.0;
            }

            if direction.length_sq() > 0.0 {
                Some((direction.normalized(), input.stable_dt.clamp(0.0, 0.05)))
            } else {
                None
            }
        }) else {
            return;
        };

        let Some(mut map) = self.map_state.try_map_mut() else {
            context.request_repaint();
            return;
        };
        let view = map.view().clone();
        let size = view.size();
        if size.width() <= 0.0 || size.height() <= 0.0 {
            return;
        }

        let movement = DESKTOP_MAP_KEYBOARD_PAN_SPEED * delta_time;
        direction *= movement;
        let center_x = size.width() * 0.5;
        let center_y = size.height() * 0.5;
        let center = Point2::new(center_x, center_y);
        let destination = Point2::new(center_x + direction.x as f64, center_y + direction.y as f64);
        map.set_view(view.translate_by_pixels(center, destination));
        context.request_repaint();
    }

    fn apply_pending_map_control_actions(&self, ui: &mut Ui, cache: &mut MapWidgetsCache) {
        if cache.pending_control_actions.is_empty() {
            return;
        }
        let Some(mut map) = self.map_state.try_map_mut() else {
            ui.ctx().request_repaint();
            return;
        };
        while let Some(action) = cache.pending_control_actions.pop_front() {
            MapControls::apply(&mut map, action);
        }
        cache.controls = MapControls::snapshot(&map);
        cache.scale_bar = ScaleBar::snapshot(ui, &map);
    }
}
