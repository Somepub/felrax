//! Map widgets handling for the Felrax UI.

use super::app::{AddMapFlow, FelraxUi};
use crate::map::{BaseTile, map_tiles_loading};
use crate::ui::platform::margin::{safe_insets, safe_rect};
use crate::ui::{
    format::short_object_id,
    state::Panel,
    widgets::{
        FavoritesWidgetResult, Info, MapControlAction, MapControlSnapshot, MapControls, MapCredit,
        MenuToolbar, MovingObjectIndicator, ScaleBar, ScaleBarSnapshot,
    },
};
use eframe::egui::{Align, Color32, Id, Layout, Rect, RichText, Ui, UiBuilder, pos2, vec2};
use felrax_core::ui_profile::compact_ui;
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{MapClickContext, MarkerStateHandle, web_mercator_to_lat_lon},
    network::bus::ServerConnectionState,
    platform::location::{GpsLocation, GpsStateHandle, LocationStatus},
    profile::CoordinateFormat,
};
use std::{collections::VecDeque, sync::Arc};
use web_time::{Duration, Instant};

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use galileo_types::cartesian::Point2;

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

impl Default for MapUiSettings {
    fn default() -> Self {
        Self {
            coordinate_format: CoordinateFormat::default(),
            location_enabled: true,
            show_info_overlay: true,
            show_scale_bar: true,
            show_map_controls: true,
            show_favorites: true,
            show_fps_widget: false,
        }
    }
}

#[derive(Clone, Default)]
struct MapWidgetsCache {
    controls: MapControlSnapshot,
    scale_bar: ScaleBarSnapshot,
    pending_control_actions: VecDeque<MapControlAction>,
    gps: Option<Option<GpsLocation>>,
    gps_cached: Option<bool>,
    location_status: Option<LocationStatus>,
    map_credits_for: Option<BaseTile>,
    map_credits: Vec<MapCredit>,
}

#[derive(Clone, Copy, Default)]
struct MapMenuSnapshot {
    panel_open: bool,
    codex_open: bool,
}

const MAP_WIDGETS_CACHE_ID: &str = "map_widgets_cache";
const MAP_UI_SETTINGS_CACHE_ID: &str = "map_ui_settings_cache";
const MAP_MENU_SNAPSHOT_ID: &str = "map_menu_snapshot";
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
const DESKTOP_MAP_KEYBOARD_PAN_SPEED: f32 = 600.0;

impl FelraxUi {
    fn map_ui_settings(&self, ui: &Ui) -> MapUiSettings {
        let profile = self.profile_store.profile();
        let Some(profile) = profile.try_read() else {
            ui.ctx().request_repaint();
            return ui
                .ctx()
                .data(|data| data.get_temp::<MapUiSettings>(Id::unique(MAP_UI_SETTINGS_CACHE_ID)))
                .unwrap_or_default();
        };
        let settings = MapUiSettings {
            coordinate_format: profile.settings.coordinate_format,
            location_enabled: profile.settings.location_enabled,
            show_info_overlay: profile.settings.show_info_overlay,
            show_scale_bar: profile.settings.show_scale_bar,
            show_map_controls: profile.settings.show_map_controls,
            show_favorites: profile.settings.show_favorites,
            show_fps_widget: profile.settings.show_fps_widget,
        };
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::unique(MAP_UI_SETTINGS_CACHE_ID), settings);
        });
        settings
    }

    pub(crate) fn show_map_widgets(
        &mut self,
        ui: &mut Ui,
        current_gps: GpsStateHandle,
        callsign: String,
        marker_meta: MarkerStateHandle,
        dispatcher: DispatcherHandle,
    ) {
        let menu_snapshot_id = Id::unique(MAP_MENU_SNAPSHOT_ID);
        let cached_menu_snapshot = ui
            .ctx()
            .data(|data| data.get_temp::<MapMenuSnapshot>(menu_snapshot_id))
            .unwrap_or_default();
        let menu_snapshot = if let Some(menu) = self.menu_state.try_read() {
            let snapshot = MapMenuSnapshot {
                panel_open: menu.active_panel().is_some(),
                codex_open: menu.is_open(Panel::Codex),
            };
            ui.ctx()
                .data_mut(|data| data.insert_temp(menu_snapshot_id, snapshot));
            snapshot
        } else {
            ui.ctx().request_repaint();
            cached_menu_snapshot
        };
        let startup_profile = self.startup_started_at.elapsed() < Duration::from_secs(10);
        let mut startup_stages = Vec::new();
        macro_rules! record_startup_stage {
            ($name:literal, $started:ident) => {
                if startup_profile {
                    let elapsed = $started.elapsed().as_micros();
                    if elapsed >= 10_000 {
                        startup_stages.push(($name, elapsed));
                    }
                }
            };
        }
        let stage_started = Instant::now();
        if !self.embedded_host {
            MenuToolbar::new(
                self.menu_state.clone(),
                self.runtime.map_state(),
                self.profile_store.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                self.camera_feed.receive.stream_count(),
            )
            .show(ui);
        }
        record_startup_stage!("toolbar", stage_started);

        let stage_started = Instant::now();
        if let Some(uid) = self.pending_feature_move.as_deref() {
            let name = {
                let state = self.runtime.map_state();
                state
                    .try_read()
                    .and_then(|state| {
                        state.object_info.try_read().and_then(|objects| {
                            objects
                                .get(uid)
                                .map(|info| short_object_id(&info.object_id))
                        })
                    })
                    .unwrap_or_else(|| {
                        ui.ctx().request_repaint();
                        short_object_id(uid)
                    })
            };
            if MovingObjectIndicator::show(ui, &name, MenuToolbar::map_rect(ui.ctx())) {
                self.pending_feature_move = None;
            }
        } else if self.manual_location_placement
            && MovingObjectIndicator::show(ui, &callsign, MenuToolbar::map_rect(ui.ctx()))
        {
            self.manual_location_placement = false;
            if let Some(state) = self.runtime.map_state().try_read() {
                state.set_manual_location_mode(false);
            } else {
                ui.ctx().request_repaint();
            }
        } else {
            #[cfg(feature = "milgraphics")]
            {
                let graphic_meta = self
                    .runtime
                    .map_state()
                    .try_read()
                    .map(|state| state.graphic_meta.clone());
                if let Some(graphic_meta) = graphic_meta {
                    let placement = graphic_meta.try_read().map(|meta| {
                        (meta.mode != GraphicMode::None).then(|| {
                            (
                                meta.state.graphic.label().to_owned(),
                                meta.pending.len(),
                                meta.state.graphic.min_points(),
                                meta.can_finish(),
                            )
                        })
                    });
                    match placement {
                        Some(Some((name, point_count, min_points, can_finish))) => {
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
                                    dispatcher.dispatch_interaction(
                                        InteractionInput::SetDraftPoints {
                                            points,
                                            connect_draft_points: false,
                                            graphic_sidc: None,
                                        },
                                    );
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
                                    dispatcher
                                        .dispatch_interaction(InteractionInput::ClearDraftPoints);
                                }
                            }
                        }
                        Some(None) => {}
                        None => ui.ctx().request_repaint(),
                    }
                } else {
                    ui.ctx().request_repaint();
                }
            }
        }
        record_startup_stage!("placement_indicators", stage_started);

        let stage_started = Instant::now();
        let panel_open = menu_snapshot.panel_open;
        let codex_open = menu_snapshot.codex_open;
        let settings = self.map_ui_settings(ui);
        self.feature_tools
            .set_favorites_enabled(settings.show_favorites);
        let map_state = self.runtime.map_state();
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
        if let Some(state) = map_state.try_read() {
            widgets_cache.gps_cached = Some(state.is_current_gps_cached());
            let location_status = state.location_status.clone();
            drop(state);
            if let Some(status) = location_status.try_read() {
                widgets_cache.location_status = Some(status.clone());
            } else {
                ui.ctx().request_repaint();
            }
        } else {
            ui.ctx().request_repaint();
        }
        if let Some(gps) = current_gps.try_read() {
            widgets_cache.gps = Some(gps.clone());
        } else {
            ui.ctx().request_repaint();
        }
        self.apply_pending_map_control_actions(ui, &mut widgets_cache);
        record_startup_stage!("settings_and_map_snapshots", stage_started);

        let stage_started = Instant::now();
        let info_clicked = if let Some(location_status) = widgets_cache.location_status.clone() {
            Info::new(
                widgets_cache.gps.clone().unwrap_or(None),
                location_status,
                settings.location_enabled,
                callsign,
                settings.coordinate_format,
                widgets_cache.gps_cached.unwrap_or(false),
            )
            .with_map_credits(self.map_source_credits(ui, &mut widgets_cache))
            .show(
                ui,
                panel_open,
                settings.show_info_overlay,
                self.manual_location_placement,
            )
        } else {
            ui.ctx().request_repaint();
            false
        };
        if info_clicked {
            let manual_location_placement = !self.manual_location_placement;
            if let Some(state) = map_state.try_read() {
                state.set_manual_location_mode(manual_location_placement);
                self.manual_location_placement = manual_location_placement;
            } else {
                ui.ctx().request_repaint();
            }
            self.add_map_context = None;
            self.add_map_flow = AddMapFlow::Radial;
        }
        record_startup_stage!("info_widget", stage_started);

        let stage_started = Instant::now();
        let network = self.runtime.context().network.clone();
        let replay = network.try_replay_status().unwrap_or_else(|| {
            ui.ctx().request_repaint();
            Default::default()
        });
        let has_connected_felrax_server = self
            .profile_store
            .profile()
            .try_read()
            .map(|profile| {
                profile
                    .settings
                    .felrax_servers
                    .iter()
                    .filter(|server| server.enabled)
                    .any(|server| {
                        network.server_connection(&server.id)
                            == Some(ServerConnectionState::Connected)
                    })
            })
            .unwrap_or_else(|| {
                ui.ctx().request_repaint();
                false
            });
        let runtime_snapshot = self.runtime.try_snapshot().unwrap_or_else(|| {
            ui.ctx().request_repaint();
            Default::default()
        });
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
        } else if map_tiles_loading() {
            (Some("Loading map…".to_owned()), None)
        } else {
            (None, None)
        };
        self.loading_indicator
            .show(ui, loading_text.as_deref(), loading_progress);
        record_startup_stage!("network_and_loading", stage_started);

        let stage_started = Instant::now();
        if settings.show_scale_bar {
            ScaleBar::show_snapshot(ui, widgets_cache.scale_bar, panel_open);
        }

        if settings.show_map_controls {
            let gps = if let Some(gps) = current_gps.try_read() {
                gps.clone()
            } else {
                ui.ctx().request_repaint();
                None
            };
            if let Some(action) =
                MapControls::show_snapshot(ui, widgets_cache.controls, gps.as_ref(), panel_open)
            {
                widgets_cache.pending_control_actions.push_back(action);
                self.apply_pending_map_control_actions(ui, &mut widgets_cache);
            }
        }
        record_startup_stage!("scale_and_controls", stage_started);

        let stage_started = Instant::now();
        #[cfg(not(target_arch = "wasm32"))]
        let camera_fullscreen = self.camera_feed.receive.fullscreen_uid.is_some();
        #[cfg(target_arch = "wasm32")]
        let camera_fullscreen = false;
        let favorites_visible = settings.show_favorites
            && !camera_fullscreen
            && !self.object_info.is_fullscreen_image_open()
            && !codex_open;
        if !favorites_visible && self.add_map_flow == AddMapFlow::SidebarPicker {
            self.add_map_flow = AddMapFlow::Radial;
        }
        let favorites_selection_mode =
            favorites_visible && self.add_map_flow == AddMapFlow::SidebarPicker;
        let sidebar_result = if favorites_visible {
            self.favorites
                .show(ui, &marker_meta, panel_open, favorites_selection_mode)
        } else {
            self.favorites.hide(ui);
            None
        };
        record_startup_stage!("favorites", stage_started);
        match sidebar_result {
            Some(FavoritesWidgetResult::MapDrop {
                action,
                screen_position,
            }) => {
                let context = self
                    .map_state
                    .last_rendered_view()
                    .and_then(|view| view.screen_to_map(screen_position))
                    .map(|position| {
                        let (latitude, longitude) = web_mercator_to_lat_lon(position);
                        MapClickContext {
                            screen_position,
                            latitude,
                            longitude,
                        }
                    });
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

        let stage_started = Instant::now();
        self.show_radial_menu(ui, &dispatcher);
        record_startup_stage!("object_radial_menu", stage_started);
        let stage_started = Instant::now();
        self.show_add_map_radial(ui, &dispatcher, &marker_meta);
        record_startup_stage!("add_map_radial", stage_started);
        let stage_started = Instant::now();
        self.group_send.show(
            ui,
            &self.runtime.map_state(),
            &self.profile_store,
            &self.menu_state,
            &dispatcher,
            &self.runtime,
        );
        record_startup_stage!("group_send", stage_started);

        let stage_started = Instant::now();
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
            self.show_map_source_credit(ui, &mut widgets_cache);
        }

        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        self.apply_desktop_keyboard_pan(ui);
        ui.ctx().data_mut(|data| {
            data.insert_temp(widgets_cache_id, widgets_cache);
        });
        record_startup_stage!("fps_credits_keyboard", stage_started);
        if !startup_stages.is_empty() {
            log::trace!("Felrax map-widget startup stages: {startup_stages:?}");
        }
    }

    fn show_map_source_credit(&self, ui: &mut Ui, cache: &mut MapWidgetsCache) {
        let credits = self.map_source_credits(ui, cache);
        if credits.is_empty() {
            return;
        }
        let (_, bottom_inset, _, right_inset) = safe_insets(ui.ctx().pixels_per_point());
        let safe_map_rect = safe_rect(ui.ctx().content_rect(), ui.ctx().pixels_per_point());
        let bounds = Rect::from_min_max(
            pos2(
                safe_map_rect.left() + 6.0,
                safe_map_rect.bottom() - bottom_inset - 21.0,
            ),
            safe_map_rect.right_bottom() - vec2(right_inset + 6.0, bottom_inset + 3.0),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bounds)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let text = |label: &str| {
                    RichText::new(label)
                        .size(if compact_ui() { 7.0 } else { 10.0 })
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

    fn map_source_credits(&self, ui: &Ui, cache: &mut MapWidgetsCache) -> Vec<MapCredit> {
        let mut credits = self.base_map_source_credits(ui, cache);
        let shared_map = self.map_state.shared_map();
        if let Some(map) = shared_map.try_read() {
            for attribution in map.layers().iter().filter_map(|layer| layer.attribution()) {
                let label = attribution.get_text();
                if !credits.iter().any(|credit| credit.label == label) {
                    credits.push(match attribution.get_url() {
                        Some(url) => MapCredit::link(label, url),
                        None => MapCredit::label(label),
                    });
                }
            }
        } else {
            ui.ctx().request_repaint();
        }
        credits
    }

    fn base_map_source_credits(&self, ui: &Ui, cache: &mut MapWidgetsCache) -> Vec<MapCredit> {
        if self.active_local_tile.is_some() {
            cache.map_credits_for = None;
            cache.map_credits.clear();
            return Vec::new();
        }

        const OSM_URL: &str = "https://www.openstreetmap.org/copyright";
        const OPENMAPTILES_URL: &str = "https://openmaptiles.org/";
        const NASA_GIBS_URL: &str = "https://nasa-gibs.github.io/gibs-api-docs/";
        let mut credits = Vec::new();

        match self.base_tile {
            BaseTile::Osm => {
                credits.push(MapCredit::link("© OpenStreetMap contributors", OSM_URL));
            }
            BaseTile::OpenFreeMap => {
                credits.push(MapCredit::link("© OpenMapTiles", OPENMAPTILES_URL));
                credits.push(MapCredit::link("Data from OpenStreetMap", OSM_URL));
            }
            BaseTile::NasaGibsTrueColor => {
                credits.push(MapCredit::link("NASA GIBS", NASA_GIBS_URL));
            }
            BaseTile::NasaGibsHybrid => {
                credits.push(MapCredit::link("NASA GIBS", NASA_GIBS_URL));
                credits.push(MapCredit::link("© OpenMapTiles", OPENMAPTILES_URL));
                credits.push(MapCredit::link("Data from OpenStreetMap", OSM_URL));
            }
            BaseTile::Custom(id) | BaseTile::CustomOverlay(id) => {
                let profile_store = self.profile_store.profile();
                let Some(profile) = profile_store.try_read() else {
                    ui.ctx().request_repaint();
                    return if cache.map_credits_for == Some(self.base_tile) {
                        cache.map_credits.clone()
                    } else {
                        credits
                    };
                };
                if let Some(source) = profile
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
        cache.map_credits_for = Some(self.base_tile);
        cache.map_credits.clone_from(&credits);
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
