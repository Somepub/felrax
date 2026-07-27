mod layers;
mod preview;

use crate::ui::{
    components::{ComponentIcons, ComponentMedia, PanelShell, UiIcon, UiTheme},
    format::short_object_id,
    map_focus::animate_to_map_object,
    state::{Panel, UiStateHandle},
};
use eframe::egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Pos2, Rect, RichText,
    Sense, Shape, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use felrax_core::{
    felrax_message::{MilSymbol as FeatureMilSymbol, feature::Geom},
    map::{
        MapObjectInfo, MapObjectLayer, MapObjectPayload, lat_lon_to_web_mercator,
        rasterize_symbol_rgba,
    },
    milgraphics::{Cp, MilGraphic as RenderMilGraphic, MilGraphicOptions},
    milsymbol::{DStandard, MilSymbol, MilSymbolOptions, TextFields},
    runtime::RuntimeHandle,
    time::format_device_last_report,
};
use galileo_egui::EguiMapState;
use galileo_types::cartesian::CartesianPoint2d as _;
use layers::*;
use preview::paint_layer_text;
pub(crate) use preview::{milsymbol_texture, paint_object_preview};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Visibility {
    pli: bool,
    markers: bool,
    drawings: bool,
}

impl Default for Visibility {
    fn default() -> Self {
        Self {
            pli: true,
            markers: true,
            drawings: true,
        }
    }
}

impl Visibility {
    fn visible_count(self) -> usize {
        [self.pli, self.markers, self.drawings]
            .into_iter()
            .filter(|visible| *visible)
            .count()
    }

    fn all_visible(self) -> bool {
        self.visible_count() == 3
    }

    fn set_all(&mut self, visible: bool) {
        self.pli = visible;
        self.markers = visible;
        self.drawings = visible;
    }
}

pub struct MapObjectsPanel {
    menu_state: UiStateHandle,
    expanded: HashSet<&'static str>,
    visibility: Visibility,
    applied_visibility: Option<Visibility>,
    search: String,
    searching: bool,
}

impl MapObjectsPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            expanded: HashSet::from(["pli", "map_objects"]),
            visibility: Visibility::default(),
            applied_visibility: None,
            search: String::new(),
            searching: false,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, runtime: &RuntimeHandle, map_state: &mut EguiMapState) {
        self.apply_visibility(runtime, map_state);

        if !self.menu_state.read().is_open(Panel::MapObjects) {
            return;
        }

        let mut objects = {
            let state = runtime.map_state();
            let state = state.read();
            let objects = state.object_info.read().all().cloned().collect::<Vec<_>>();
            objects
        };
        objects.sort_by_key(object_name);

        let query = self.search.trim().to_lowercase();
        if !query.is_empty() {
            objects.retain(|info| {
                object_name(info).to_lowercase().contains(&query)
                    || object_kind(info).to_lowercase().contains(&query)
                    || info.object_id.to_lowercase().contains(&query)
            });
        }

        let pli = objects
            .iter()
            .filter(|info| {
                matches!(
                    &info.payload,
                    MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_)
                )
            })
            .collect::<Vec<_>>();
        let markers = objects
            .iter()
            .filter(|info| is_marker(info))
            .collect::<Vec<_>>();
        let drawings = objects
            .iter()
            .filter(|info| is_drawing(info))
            .collect::<Vec<_>>();
        let total_items = pli.len() + markers.len() + drawings.len();
        let visible_count = self.visibility.visible_count();
        let subtitle = format!("{visible_count} of 3 visible");
        let visibility = RefCell::new(self.visibility);
        let search = RefCell::new(std::mem::take(&mut self.search));
        let searching = Cell::new(self.searching);

        let response = PanelShell::new("map_objects_panel")
            .title("Overlay Manager")
            .subtitle(subtitle)
            .icon(UiIcon::Stack)
            .show_with_header_actions(
                ui,
                |ui, theme| {
                    let mut visibility = visibility.borrow_mut();
                    if header_icon_button(
                        ui,
                        theme,
                        UiIcon::Funnel,
                        visibility.all_visible(),
                        "Show or hide all overlays",
                    ) {
                        let show = !visibility.all_visible();
                        visibility.set_all(show);
                    }
                    if header_icon_button(
                        ui,
                        theme,
                        UiIcon::Search,
                        searching.get() || !search.borrow().is_empty(),
                        "Search overlays and objects",
                    ) {
                        searching.set(!searching.get());
                        if !searching.get() {
                            search.borrow_mut().clear();
                        }
                    }
                },
                |ui, theme| {
                    if searching.get() {
                        let mut search = search.borrow_mut();
                        ui.add(
                            TextEdit::singleline(&mut *search)
                                .hint_text("Search overlays and objects…")
                                .desired_width(f32::INFINITY),
                        )
                        .request_focus();
                        ui.add_space(12.0);
                    }

                    let mut visibility = visibility.borrow_mut();

                    top_layer(
                        ui,
                        theme,
                        "pli",
                        "PLI",
                        UiIcon::Compass,
                        &pli,
                        &mut visibility.pli,
                        &mut self.expanded,
                        map_state,
                    );
                    ui.add_space(8.0);

                    let map_object_count = markers.len() + drawings.len();
                    map_objects_group(
                        ui,
                        theme,
                        map_object_count,
                        &markers,
                        &drawings,
                        &mut visibility,
                        &mut self.expanded,
                        map_state,
                    );

                    if !query.is_empty() && total_items == 0 {
                        ui.add_space(24.0);
                        ui.vertical_centered(|ui| {
                            ComponentIcons::paint(
                                ui,
                                ui.cursor().min + vec2(ui.available_width() * 0.5, 12.0),
                                UiIcon::Crosshair,
                                theme.text_muted,
                                24.0,
                            );
                            ui.add_space(28.0);
                            ui.label(
                                RichText::new(format!("No objects match “{}”", search.borrow()))
                                    .size(12.0)
                                    .color(theme.text_muted),
                            );
                        });
                    }

                    ui.add_space(18.0);
                    ui.separator();
                    ui.add_space(8.0);
                    let visible_count = visibility.visible_count();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("●").size(9.0).color(if visible_count > 0 {
                            theme.primary
                        } else {
                            theme.text_muted
                        }));
                        ui.label(
                            RichText::new(format!("{visible_count} of 3 layers shown"))
                                .size(11.0)
                                .color(theme.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{total_items} total items"))
                                    .size(11.0)
                                    .color(theme.text_muted),
                            );
                        });
                    });
                },
            );

        self.visibility = visibility.into_inner();
        self.search = search.into_inner();
        self.searching = searching.get();

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::MapObjects);
        }
    }

    fn apply_visibility(&mut self, runtime: &RuntimeHandle, map_state: &mut EguiMapState) {
        if self.applied_visibility == Some(self.visibility) {
            return;
        }

        let mut map = map_state.map_mut();
        let renderer = runtime.renderer();
        let mut renderer = renderer.write();
        renderer.set_object_layer_visible(&mut map, MapObjectLayer::Pli, self.visibility.pli);
        renderer.set_object_layer_visible(
            &mut map,
            MapObjectLayer::Markers,
            self.visibility.markers,
        );
        renderer.set_object_layer_visible(
            &mut map,
            MapObjectLayer::Drawings,
            self.visibility.drawings,
        );
        self.applied_visibility = Some(self.visibility);
    }
}
