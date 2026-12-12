//! Map object layers and previews.

mod layers;
mod preview;

use crate::ui::widgets::{Confirmation, ConfirmationResult};
use crate::ui::{
    components::{
        BulkAction, ComponentButtons, ComponentIcons, ComponentMedia, ComponentPanelControls,
        PanelShell, UiIcon, UiTheme, paint_named_phosphor_icon,
    },
    format::short_object_id,
    state::{Panel, UiStateHandle},
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Pos2, Rect, RichText,
    Sense, Shape, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use felrax_core::{
    felrax_message::{MilSymbol as FeatureMilSymbol, feature::Geom},
    map::{
        MapFocusViewport, MapObjectInfo, MapObjectLayer, MapObjectPayload, focus_map_object,
        rasterize_symbol_rgba, rasterize_symbol_rgba_with_outline,
    },
    milsymbol::{MilSymbol, MilSymbolOptions, TextFields},
    time::format_device_last_report,
};
use galileo_egui::EguiMapState;
use layers::*;
use preview::paint_layer_text;
pub(crate) use preview::{milsymbol_texture, paint_object_preview, paint_pli_symbol_preview};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};

#[cfg(feature = "milgraphics")]
use felrax_core::map::lat_lon_to_web_mercator;

#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::{Cp, MilGraphic as RenderMilGraphic, MilGraphicOptions};

#[cfg(feature = "milgraphics")]
use galileo_types::cartesian::CartesianPoint2d as _;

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
    deleting: bool,
    selected_for_delete: HashSet<String>,
    pending_bulk_delete: Option<Vec<String>>,
    pending_focus: Option<MapObjectInfo>,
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
            deleting: false,
            selected_for_delete: HashSet::new(),
            pending_bulk_delete: None,
            pending_focus: None,
        }
    }

    pub(crate) fn markers_visible(&self) -> bool {
        self.visibility.markers
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        runtime: &UiRuntime,
        map_state: &mut EguiMapState,
    ) -> Vec<String> {
        self.apply_pending_focus(map_state, ui);
        self.apply_visibility(runtime, map_state);

        if !self.menu_state.read().is_open(Panel::MapObjects) {
            return Vec::new();
        }

        if let Some(pending) = self.pending_bulk_delete.clone() {
            match (Confirmation {
                id: "bulk_delete_map_objects_confirmation",
                title: "Delete selected objects?",
                message: "This removes every selected object. Objects you own are also deleted from their shared groups.",
                confirm_label: "Delete selected",
                destructive: true,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    self.pending_bulk_delete = None;
                    self.selected_for_delete.clear();
                    return pending;
                }
                Some(ConfirmationResult::Cancelled) => {
                    self.pending_bulk_delete = None;
                }
                None => {}
            }
        }

        let mut objects = {
            let state = runtime.map_state();
            let state = state.read();

            state.object_info.read().all().cloned().collect::<Vec<_>>()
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
        let feature_bytes = objects.iter().map(|info| info.encoded_size).sum::<usize>();
        let deletable_uids = objects
            .iter()
            .filter(|info| !matches!(info.payload, MapObjectPayload::SelfMarker(_)))
            .map(|info| info.object_id.clone())
            .collect::<HashSet<_>>();
        self.selected_for_delete
            .retain(|uid| deletable_uids.contains(uid));
        let visible_count = self.visibility.visible_count();
        let subtitle = format!("{visible_count} of 3 visible");
        let visibility = RefCell::new(self.visibility);
        let search = RefCell::new(std::mem::take(&mut self.search));
        let searching = Cell::new(self.searching);
        let deleting = Cell::new(self.deleting);
        let selected_for_delete = RefCell::new(std::mem::take(&mut self.selected_for_delete));
        let request_delete = Cell::new(false);

        let response = PanelShell::new("map_objects_panel")
            .title("Overlay")
            .subtitle(subtitle)
            .icon(UiIcon::Stack)
            .show_with_header_actions(
                ui,
                |ui, theme| {
                    if ComponentPanelControls::button(
                        ui,
                        theme,
                        "map_objects_delete_mode",
                        UiIcon::Trash,
                        deleting.get(),
                        "Select multiple objects to delete",
                    ) {
                        deleting.set(!deleting.get());
                        if !deleting.get() {
                            selected_for_delete.borrow_mut().clear();
                        }
                    }
                    let mut visibility = visibility.borrow_mut();
                    if ComponentPanelControls::button(
                        ui,
                        theme,
                        "map_objects_visibility",
                        UiIcon::Funnel,
                        visibility.all_visible(),
                        "Show or hide all overlays",
                    ) {
                        let show = !visibility.all_visible();
                        visibility.set_all(show);
                    }
                    if ComponentPanelControls::button(
                        ui,
                        theme,
                        "map_objects_search",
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
                    let mut selected = selected_for_delete.borrow_mut();

                    if deleting.get() {
                        let all_selected = !deletable_uids.is_empty()
                            && deletable_uids.iter().all(|uid| selected.contains(uid));
                        ui.vertical_centered(|ui| {
                            if ComponentButtons::select_all_button(
                                ui,
                                theme,
                                all_selected,
                                deletable_uids.len(),
                                Id::unique("map_objects_select_all"),
                            ) {
                                if !all_selected {
                                    selected.extend(deletable_uids.iter().cloned());
                                } else {
                                    selected.clear();
                                }
                            }
                        });
                        ui.add_space(8.0);
                        match ComponentButtons::bulk_action_row(
                            ui,
                            theme,
                            selected.len(),
                            Id::unique("map_objects_bulk"),
                        ) {
                            BulkAction::Cancel => {
                                deleting.set(false);
                                selected.clear();
                            }
                            BulkAction::Delete => request_delete.set(true),
                            BulkAction::None => {}
                        }
                        ui.add_space(8.0);
                    }

                    top_layer(
                        ui,
                        theme,
                        TopLayerState {
                            id: "pli",
                            label: "PLI",
                            icon: UiIcon::Compass,
                            objects: &pli,
                            visible: &mut visibility.pli,
                            expanded: &mut self.expanded,
                            actions: ObjectLayerActions {
                                map_state,
                                deleting: deleting.get(),
                                selected: &mut selected,
                                pending_focus: &mut self.pending_focus,
                            },
                        },
                    );
                    ui.add_space(8.0);

                    let map_object_count = markers.len() + drawings.len();
                    map_objects_group(
                        ui,
                        theme,
                        MapObjectsGroupState {
                            count: map_object_count,
                            markers: &markers,
                            drawings: &drawings,
                            visibility: &mut visibility,
                            expanded: &mut self.expanded,
                            actions: ObjectLayerActions {
                                map_state,
                                deleting: deleting.get(),
                                selected: &mut selected,
                                pending_focus: &mut self.pending_focus,
                            },
                        },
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
                        let indicator_color = if visible_count > 0 {
                            theme.primary
                        } else {
                            theme.text_muted
                        };
                        let (indicator, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                        ui.painter()
                            .circle_filled(indicator.center(), 3.0, indicator_color);
                        ui.label(
                            RichText::new(format!("{visible_count} of 3 layers shown"))
                                .size(11.0)
                                .color(theme.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{total_items} total items · {}",
                                    format_feature_bytes(feature_bytes)
                                ))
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
        self.deleting = deleting.get();
        self.selected_for_delete = selected_for_delete.into_inner();
        if request_delete.get() {
            self.pending_bulk_delete = Some(self.selected_for_delete.iter().cloned().collect());
            self.deleting = false;
        }

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::MapObjects);
        }
        Vec::new()
    }

    fn apply_visibility(&mut self, runtime: &UiRuntime, map_state: &mut EguiMapState) {
        if self.applied_visibility == Some(self.visibility) {
            return;
        }

        let Some(mut map) = map_state.try_map_mut() else {
            map_state.request_redraw();
            return;
        };
        let renderer = runtime.renderer();
        let Some(mut renderer) = renderer.try_write() else {
            map_state.request_redraw();
            return;
        };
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

    fn apply_pending_focus(&mut self, map_state: &mut EguiMapState, ui: &Ui) {
        let Some(info) = self.pending_focus.clone() else {
            return;
        };
        let Some(mut map) = map_state.try_map_mut() else {
            map_state.request_redraw();
            ui.ctx().request_repaint();
            return;
        };
        focus_map_object(&mut map, &info, Some(16.0), MapFocusViewport::Panel);
        self.pending_focus = None;
    }
}

fn format_feature_bytes(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    match bytes {
        bytes if bytes < KB as usize => format!("{bytes}B"),
        bytes if bytes < MB as usize => format!("{:.1}KB", bytes as f64 / KB),
        bytes if bytes < GB as usize => format!("{:.1}MB", bytes as f64 / MB),
        bytes => format!("{:.1}GB", bytes as f64 / GB),
    }
}

#[cfg(test)]
mod tests {
    use super::format_feature_bytes;

    #[test]
    fn feature_byte_units_advance_at_binary_thresholds() {
        assert_eq!(format_feature_bytes(1023), "1023B");
        assert_eq!(format_feature_bytes(1024), "1.0KB");
        assert_eq!(format_feature_bytes(1024 * 1024), "1.0MB");
        assert_eq!(format_feature_bytes(1024 * 1024 * 1024), "1.0GB");
        assert_eq!(format_feature_bytes(3 * 1024 * 1024 * 1024), "3.0GB");
    }
}
