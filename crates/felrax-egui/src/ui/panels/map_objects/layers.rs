//! Layer visibility and object management controls.

use super::{
    Align2, ComponentIcons, CornerRadius, EguiMapState, FontId, Frame, Geom, HashSet,
    MapObjectInfo, MapObjectPayload, Margin, Rect, Sense, Stroke, Ui, UiIcon, UiTheme, Visibility,
    format_device_last_report, paint_layer_text, paint_object_preview, pos2, short_object_id, vec2,
};
use felrax_core::felrax_message::drawing::Kind;

pub(super) struct ObjectLayerActions<'a> {
    pub(super) map_state: &'a mut EguiMapState,
    pub(super) deleting: bool,
    pub(super) selected: &'a mut HashSet<String>,
    pub(super) pending_focus: &'a mut Option<MapObjectInfo>,
}

pub(super) struct TopLayerState<'a> {
    pub(super) id: &'static str,
    pub(super) label: &'a str,
    pub(super) icon: UiIcon,
    pub(super) objects: &'a [&'a MapObjectInfo],
    pub(super) visible: &'a mut bool,
    pub(super) expanded: &'a mut HashSet<&'static str>,
    pub(super) actions: ObjectLayerActions<'a>,
}

pub(super) struct MapObjectsGroupState<'a> {
    pub(super) count: usize,
    pub(super) markers: &'a [&'a MapObjectInfo],
    pub(super) drawings: &'a [&'a MapObjectInfo],
    pub(super) visibility: &'a mut Visibility,
    pub(super) expanded: &'a mut HashSet<&'static str>,
    pub(super) actions: ObjectLayerActions<'a>,
}

pub(super) struct SubLayerState<'a> {
    id: &'static str,
    label: &'a str,
    icon: UiIcon,
    objects: &'a [&'a MapObjectInfo],
    visible: &'a mut bool,
    expanded: &'a mut HashSet<&'static str>,
    actions: ObjectLayerActions<'a>,
}

pub(super) fn top_layer(ui: &mut Ui, theme: UiTheme, state: TopLayerState<'_>) {
    let TopLayerState {
        id,
        label,
        icon,
        objects,
        visible,
        expanded,
        actions,
    } = state;
    let ObjectLayerActions {
        map_state,
        deleting,
        selected,
        pending_focus,
    } = actions;
    layer_row(
        ui,
        theme,
        LayerRowState {
            id,
            label,
            icon,
            count: objects.len(),
            visible,
            expanded,
        },
    );
    if deleting {
        select_all_group_row(ui, theme, &format!("Select all {label}"), objects, selected);
    }
    if expanded.contains(id) && !objects.is_empty() {
        ui.add_space(4.0);
        object_list_card(
            ui,
            theme,
            objects,
            ObjectListState {
                visible: *visible,
                map_state,
                deleting,
                selected,
                pending_focus,
            },
        );
    }
}

pub(super) fn map_objects_group(ui: &mut Ui, theme: UiTheme, state: MapObjectsGroupState<'_>) {
    let MapObjectsGroupState {
        count,
        markers,
        drawings,
        visibility,
        expanded,
        actions,
    } = state;
    let ObjectLayerActions {
        map_state,
        deleting,
        selected,
        pending_focus,
    } = actions;
    let mut parent_visible = visibility.markers || visibility.drawings;
    layer_row(
        ui,
        theme,
        LayerRowState {
            id: "map_objects",
            label: "Map Objects",
            icon: UiIcon::Pin,
            count,
            visible: &mut parent_visible,
            expanded,
        },
    );
    if parent_visible != (visibility.markers || visibility.drawings) {
        visibility.markers = parent_visible;
        visibility.drawings = parent_visible;
    }

    if !expanded.contains("map_objects") {
        return;
    }
    ui.add_space(4.0);
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(1.0, theme.border_soft))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            sub_layer(
                ui,
                theme,
                SubLayerState {
                    id: "markers",
                    label: "Markers",
                    icon: UiIcon::MapPin,
                    objects: markers,
                    visible: &mut visibility.markers,
                    expanded,
                    actions: ObjectLayerActions {
                        map_state: &mut *map_state,
                        deleting,
                        selected: &mut *selected,
                        pending_focus: &mut *pending_focus,
                    },
                },
            );
            sub_layer(
                ui,
                theme,
                SubLayerState {
                    id: "drawings",
                    label: "Drawings",
                    icon: UiIcon::Line,
                    objects: drawings,
                    visible: &mut visibility.drawings,
                    expanded,
                    actions: ObjectLayerActions {
                        map_state: &mut *map_state,
                        deleting,
                        selected: &mut *selected,
                        pending_focus: &mut *pending_focus,
                    },
                },
            );
        });
}

pub(super) struct LayerRowState<'a> {
    pub(super) id: &'static str,
    pub(super) label: &'a str,
    pub(super) icon: UiIcon,
    pub(super) count: usize,
    pub(super) visible: &'a mut bool,
    pub(super) expanded: &'a mut HashSet<&'static str>,
}

pub(super) fn layer_row(ui: &mut Ui, theme: UiTheme, state: LayerRowState<'_>) {
    let LayerRowState {
        id,
        label,
        icon,
        count,
        visible,
        expanded,
    } = state;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 9.0, theme.card_hover);
    }
    let eye_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(32.0, 32.0));
    let eye = ui.interact(
        eye_rect,
        ui.scope_id().with((id, "visibility")),
        Sense::click(),
    );
    if eye.clicked() {
        *visible = !*visible;
    }
    ComponentIcons::paint(
        ui,
        eye_rect.center(),
        if *visible {
            UiIcon::Eye
        } else {
            UiIcon::EyeSlash
        },
        if *visible {
            theme.text
        } else {
            theme.text_muted
        },
        15.0,
    );

    let badge = Rect::from_center_size(pos2(rect.left() + 66.0, rect.center().y), vec2(38.0, 38.0));
    ui.painter().rect_filled(badge, 10.0, theme.card);
    ui.painter().rect_stroke(
        badge,
        10.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );
    ComponentIcons::paint(
        ui,
        badge.center(),
        icon,
        if *visible {
            theme.primary
        } else {
            theme.text_muted
        },
        17.0,
    );
    paint_layer_text(ui, theme, rect, label, count, *visible, 94.0);
    ComponentIcons::paint(
        ui,
        pos2(rect.right() - 18.0, rect.center().y),
        if expanded.contains(id) {
            UiIcon::CaretDown
        } else {
            UiIcon::CaretRight
        },
        theme.text_muted,
        13.0,
    );
    if response.clicked() && !eye.clicked() {
        toggle_expanded(expanded, id);
    }
}

pub(super) fn sub_layer(ui: &mut Ui, theme: UiTheme, state: SubLayerState<'_>) {
    let SubLayerState {
        id,
        label,
        icon,
        objects,
        visible,
        expanded,
        actions,
    } = state;
    let ObjectLayerActions {
        map_state,
        deleting,
        selected,
        pending_focus,
    } = actions;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 8.0, theme.card_hover);
    }
    let eye_rect =
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(28.0, 28.0));
    let eye = ui.interact(
        eye_rect,
        ui.scope_id().with((id, "sub_visibility")),
        Sense::click(),
    );
    if eye.clicked() {
        *visible = !*visible;
    }
    ComponentIcons::paint(
        ui,
        eye_rect.center(),
        if *visible {
            UiIcon::Eye
        } else {
            UiIcon::EyeSlash
        },
        theme.text_muted,
        13.0,
    );
    let badge = Rect::from_center_size(pos2(rect.left() + 52.0, rect.center().y), vec2(26.0, 26.0));
    ui.painter().rect_filled(badge, 7.0, theme.primary_soft);
    ComponentIcons::paint(
        ui,
        badge.center(),
        icon,
        if *visible {
            theme.primary
        } else {
            theme.text_muted
        },
        12.0,
    );
    ui.painter().text(
        pos2(rect.left() + 74.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        if *visible {
            theme.text
        } else {
            theme.text_muted
        },
    );
    let count_text = count_badge(objects.len());
    ui.painter().text(
        pos2(
            rect.left() + 74.0 + label.len() as f32 * 7.2 + 10.0,
            rect.center().y,
        ),
        Align2::LEFT_CENTER,
        count_text,
        FontId::proportional(10.0),
        theme.text_muted,
    );
    ComponentIcons::paint(
        ui,
        pos2(rect.right() - 14.0, rect.center().y),
        if expanded.contains(id) {
            UiIcon::CaretDown
        } else {
            UiIcon::CaretRight
        },
        theme.text_muted,
        11.0,
    );
    if response.clicked() && !eye.clicked() {
        toggle_expanded(expanded, id);
    }
    if deleting {
        select_all_group_row(ui, theme, &format!("Select all {label}"), objects, selected);
    }
    if expanded.contains(id) && !objects.is_empty() {
        for info in objects {
            object_row(
                ui,
                theme,
                info,
                ObjectRowContext {
                    visible: *visible,
                    map_state,
                    indent: 18.0,
                    deleting,
                    selected,
                    pending_focus,
                },
            );
        }
    }
}

fn select_all_group_row(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    objects: &[&MapObjectInfo],
    selected: &mut HashSet<String>,
) {
    let uids = objects
        .iter()
        .filter(|info| !matches!(info.payload, MapObjectPayload::SelfMarker(_)))
        .map(|info| info.object_id.as_str())
        .collect::<Vec<_>>();
    if uids.is_empty() {
        return;
    }
    let mut all_selected = uids.iter().all(|uid| selected.contains(*uid));
    Frame::new()
        .fill(theme.empty_frame_bg)
        .corner_radius(6.0)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            if ui.checkbox(&mut all_selected, label).changed() {
                if all_selected {
                    selected.extend(uids.iter().map(|uid| (*uid).to_owned()));
                } else {
                    for uid in &uids {
                        selected.remove(*uid);
                    }
                }
            }
        });
}

pub(super) struct ObjectRowContext<'a> {
    pub(super) visible: bool,
    pub(super) map_state: &'a mut EguiMapState,
    pub(super) indent: f32,
    pub(super) deleting: bool,
    pub(super) selected: &'a mut HashSet<String>,
    pub(super) pending_focus: &'a mut Option<MapObjectInfo>,
}

pub(super) struct ObjectListState<'a> {
    pub(super) visible: bool,
    pub(super) map_state: &'a mut EguiMapState,
    pub(super) deleting: bool,
    pub(super) selected: &'a mut HashSet<String>,
    pub(super) pending_focus: &'a mut Option<MapObjectInfo>,
}

pub(super) fn object_list_card(
    ui: &mut Ui,
    theme: UiTheme,
    objects: &[&MapObjectInfo],
    state: ObjectListState<'_>,
) {
    let ObjectListState {
        visible,
        map_state,
        deleting,
        selected,
        pending_focus,
    } = state;
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(1.0, theme.border_soft))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for info in objects {
                object_row(
                    ui,
                    theme,
                    info,
                    ObjectRowContext {
                        visible,
                        map_state,
                        indent: 6.0,
                        deleting,
                        selected,
                        pending_focus,
                    },
                );
            }
        });
}

pub(super) fn object_row(
    ui: &mut Ui,
    theme: UiTheme,
    info: &MapObjectInfo,
    context: ObjectRowContext<'_>,
) {
    let ObjectRowContext {
        visible,
        map_state,
        indent,
        deleting,
        selected,
        pending_focus,
    } = context;
    let (age, repaint_after) = format_device_last_report(info.last_report_at());
    ui.ctx().request_repaint_after(repaint_after);
    let name = object_name(info);
    let kind = object_kind(info);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    if response.hovered() && visible {
        ui.painter().rect_filled(rect, 7.0, theme.card_hover);
    }
    let can_delete = !matches!(info.payload, MapObjectPayload::SelfMarker(_));
    let checkbox_width = if deleting { 28.0 } else { 0.0 };
    let left = rect.left() + indent + checkbox_width;
    if deleting {
        let checkbox_rect = Rect::from_center_size(
            pos2(rect.left() + indent + 9.0, rect.center().y),
            vec2(18.0, 18.0),
        );
        let checked = selected.contains(&info.object_id);
        ui.painter().rect_stroke(
            checkbox_rect,
            4.0,
            Stroke::new(
                1.0,
                if can_delete {
                    theme.border
                } else {
                    theme.text_muted
                },
            ),
            eframe::egui::StrokeKind::Inside,
        );
        if checked {
            ui.painter().rect_filled(checkbox_rect, 4.0, theme.primary);
            ComponentIcons::paint(ui, checkbox_rect.center(), UiIcon::Check, theme.card, 12.0);
        }
    }
    let preview_rect = Rect::from_center_size(pos2(left + 17.0, rect.center().y), vec2(30.0, 30.0));
    paint_object_preview(ui, theme, preview_rect, info, visible);
    ui.painter().text(
        pos2(left + 42.0, rect.center().y - 8.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(12.0),
        if visible {
            theme.text
        } else {
            theme.text_muted
        },
    );
    ui.painter().text(
        pos2(left + 42.0, rect.center().y + 9.0),
        Align2::LEFT_CENTER,
        kind,
        FontId::proportional(10.0),
        theme.text_muted,
    );
    ComponentIcons::paint(
        ui,
        pos2(rect.right() - 67.0, rect.center().y),
        UiIcon::Clock,
        theme.text_muted,
        10.0,
    );
    ui.painter().text(
        pos2(rect.right() - 54.0, rect.center().y),
        Align2::LEFT_CENTER,
        age,
        FontId::proportional(9.0),
        theme.text_muted,
    );
    ComponentIcons::paint(
        ui,
        pos2(rect.right() - 10.0, rect.center().y),
        UiIcon::CaretRight,
        theme.text_muted,
        10.0,
    );

    if deleting && response.clicked() && can_delete {
        if !selected.insert(info.object_id.clone()) {
            selected.remove(&info.object_id);
        }
    } else if visible && response.clicked() && object_position(info).is_some() {
        *pending_focus = Some(info.clone());
        map_state.request_redraw();
    }
}

pub(super) fn toggle_expanded(expanded: &mut HashSet<&'static str>, id: &'static str) {
    if !expanded.insert(id) {
        expanded.remove(id);
    }
}

pub(super) fn count_badge(count: usize) -> String {
    format!("  {count}  ")
}

pub(super) fn object_name(info: &MapObjectInfo) -> String {
    match &info.payload {
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli)
            if !pli.callsign.is_empty() =>
        {
            pli.callsign.clone()
        }
        _ => short_object_id(&info.object_id),
    }
}

pub(super) fn object_kind(info: &MapObjectInfo) -> &'static str {
    match &info.payload {
        MapObjectPayload::Pli(_) => "PLI · Network",
        MapObjectPayload::SelfMarker(_) => "Self · GPS",
        MapObjectPayload::Feature(feature) => match feature.geom.as_ref() {
            Some(Geom::Dot(_)) => "Marker",
            Some(Geom::Milsymbol(_)) => "Military symbol",
            Some(Geom::PhosphorIcon(_)) => "Icon marker",
            Some(Geom::Image(_)) => "Image",
            Some(Geom::Milgraphic(_)) => "Military graphic",
            Some(Geom::Rectangle(_)) => "Rectangle",
            Some(Geom::Circle(_)) => "Circle",
            Some(Geom::Drawing(drawing)) => match Kind::try_from(drawing.kind).ok() {
                Some(Kind::Ellipse) => "Ellipse",
                Some(Kind::Shape) => "Shape",
                Some(Kind::Freehand) => "Freehand",
                Some(Kind::Line) => "Line",
                _ => "Drawing",
            },
            Some(Geom::Text(_)) => "Text",
            None => "Feature",
        },
    }
}

pub(super) fn is_marker(info: &MapObjectInfo) -> bool {
    matches!(
        &info.payload,
        MapObjectPayload::Feature(feature)
            if matches!(
                feature.geom.as_ref(),
                Some(Geom::Dot(_))
                    | Some(Geom::Milsymbol(_))
                    | Some(Geom::PhosphorIcon(_))
                    | Some(Geom::Image(_))
                    | Some(Geom::Text(_))
            )
    )
}

pub(super) fn is_drawing(info: &MapObjectInfo) -> bool {
    matches!(
        &info.payload,
        MapObjectPayload::Feature(feature)
            if matches!(feature.geom.as_ref(), Some(Geom::Rectangle(_)) | Some(Geom::Circle(_)) | Some(Geom::Drawing(_)) | Some(Geom::Milgraphic(_)))
    )
}

pub(super) fn object_position(info: &MapObjectInfo) -> Option<(f64, f64)> {
    info.position()
}
