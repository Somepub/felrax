use super::app::FelraxUi;
use crate::ui::{
    format::short_object_id,
    state::Panel,
    widgets::{
        FavoritesWidgetResult, Info, MapControls, MenuToolbar, MovingObjectIndicator, ScaleBar,
    },
};
use eframe::egui::Ui;
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{MapClickContext, MarkerStateHandle, web_mercator_to_lat_lon},
    platform::gps::GpsStateHandle,
    profile::CoordinateFormat,
};

#[cfg(feature = "milgraphics")]
use crate::ui::widgets::{MilGraphicPlacementAction, MilGraphicPlacementIndicator};
#[cfg(feature = "milgraphics")]
use felrax_core::map::{GraphicMode, InteractionInput, finish_graphic_placement};

#[derive(Clone, Copy)]
struct MapUiSettings {
    coordinate_format: CoordinateFormat,
    show_info_overlay: bool,
    show_scale_bar: bool,
    show_map_controls: bool,
    show_favorites: bool,
    show_fps_widget: bool,
}

impl FelraxUi {
    fn map_ui_settings(&self) -> MapUiSettings {
        let profile = self.profile_store.profile();
        let settings = profile.read();
        MapUiSettings {
            coordinate_format: settings.settings.coordinate_format,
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
        let settings = self.map_ui_settings();
        self.feature_tools
            .set_favorites_enabled(settings.show_favorites);
        let current_gps_cached = self.runtime.map_state().read().is_current_gps_cached();
        if Info::new(
            current_gps.clone(),
            callsign,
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
            self.add_map_flow = super::app::AddMapFlow::Radial;
        }

        let replay = self.runtime.context().network.replay_status();
        let runtime_snapshot = self.runtime.snapshot();
        let replay_scanning = replay.active;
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
        } else {
            (None, None)
        };
        self.loading_indicator
            .show(ui, loading_text.as_deref(), loading_progress);

        if settings.show_scale_bar {
            if let Some(map) = self.map_state.shared_map().try_read() {
                ScaleBar::show(ui, &map, panel_open);
            } else {
                ui.ctx().request_repaint();
            }
        }

        let routes_open = self.menu_state.read().is_open(Panel::Routes);
        if settings.show_map_controls && !routes_open {
            let gps = current_gps.read().clone();
            if let Some(mut map) = self.map_state.try_map_mut() {
                MapControls::show(ui, &mut map, gps.as_ref(), panel_open);
            } else {
                ui.ctx().request_repaint();
            }
        }

        if !settings.show_favorites && self.add_map_flow == super::app::AddMapFlow::SidebarPicker {
            self.add_map_flow = super::app::AddMapFlow::Radial;
        }
        let favorites_selection_mode =
            settings.show_favorites && self.add_map_flow == super::app::AddMapFlow::SidebarPicker;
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
        );

        self.fps_counter
            .show(ui, panel_open, settings.show_fps_widget);
    }
}
