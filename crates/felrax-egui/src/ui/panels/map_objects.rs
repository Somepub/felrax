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

        // Runtime rendering acquires these in map -> renderer order. Keep the UI on the
        // same order so an incoming feature cannot deadlock against this panel.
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

fn header_icon_button(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    active: bool,
    tooltip: &str,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    ui.painter().rect_filled(
        rect,
        8.0,
        if active {
            theme.primary_soft
        } else if response.hovered() {
            theme.card_hover
        } else {
            theme.card
        },
    );
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );
    ComponentIcons::paint(
        ui,
        rect.center(),
        icon,
        if active {
            theme.primary
        } else {
            theme.text_muted
        },
        15.0,
    );
    response.on_hover_text(tooltip).clicked()
}

#[allow(clippy::too_many_arguments)]
fn top_layer(
    ui: &mut Ui,
    theme: UiTheme,
    id: &'static str,
    label: &str,
    icon: UiIcon,
    objects: &[&MapObjectInfo],
    visible: &mut bool,
    expanded: &mut HashSet<&'static str>,
    map_state: &mut EguiMapState,
) {
    layer_row(ui, theme, id, label, icon, objects.len(), visible, expanded);
    if expanded.contains(id) && !objects.is_empty() {
        ui.add_space(4.0);
        object_list_card(ui, theme, objects, *visible, map_state);
    }
}

#[allow(clippy::too_many_arguments)]
fn map_objects_group(
    ui: &mut Ui,
    theme: UiTheme,
    count: usize,
    markers: &[&MapObjectInfo],
    drawings: &[&MapObjectInfo],
    visibility: &mut Visibility,
    expanded: &mut HashSet<&'static str>,
    map_state: &mut EguiMapState,
) {
    let mut parent_visible = visibility.markers || visibility.drawings;
    layer_row(
        ui,
        theme,
        "map_objects",
        "Map Objects",
        UiIcon::Pin,
        count,
        &mut parent_visible,
        expanded,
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
                "markers",
                "Markers",
                UiIcon::MapPin,
                markers,
                &mut visibility.markers,
                expanded,
                map_state,
            );
            sub_layer(
                ui,
                theme,
                "drawings",
                "Drawings",
                UiIcon::Line,
                drawings,
                &mut visibility.drawings,
                expanded,
                map_state,
            );
        });
}

fn layer_row(
    ui: &mut Ui,
    theme: UiTheme,
    id: &'static str,
    label: &str,
    icon: UiIcon,
    count: usize,
    visible: &mut bool,
    expanded: &mut HashSet<&'static str>,
) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 9.0, theme.card_hover);
    }
    let eye_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(32.0, 32.0));
    let eye = ui.interact(eye_rect, Id::new((id, "visibility")), Sense::click());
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

#[allow(clippy::too_many_arguments)]
fn sub_layer(
    ui: &mut Ui,
    theme: UiTheme,
    id: &'static str,
    label: &str,
    icon: UiIcon,
    objects: &[&MapObjectInfo],
    visible: &mut bool,
    expanded: &mut HashSet<&'static str>,
    map_state: &mut EguiMapState,
) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 8.0, theme.card_hover);
    }
    let eye_rect =
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(28.0, 28.0));
    let eye = ui.interact(eye_rect, Id::new((id, "sub_visibility")), Sense::click());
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
    if expanded.contains(id) && !objects.is_empty() {
        for info in objects {
            object_row(ui, theme, info, *visible, map_state, 18.0);
        }
    }
}

fn object_list_card(
    ui: &mut Ui,
    theme: UiTheme,
    objects: &[&MapObjectInfo],
    visible: bool,
    map_state: &mut EguiMapState,
) {
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(1.0, theme.border_soft))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for info in objects {
                object_row(ui, theme, info, visible, map_state, 6.0);
            }
        });
}

fn object_row(
    ui: &mut Ui,
    theme: UiTheme,
    info: &MapObjectInfo,
    visible: bool,
    map_state: &mut EguiMapState,
    indent: f32,
) {
    let (age, repaint_after) = format_device_last_report(info.updated_at);
    ui.ctx().request_repaint_after(repaint_after);
    let name = object_name(info);
    let kind = object_kind(info);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    if response.hovered() && visible {
        ui.painter().rect_filled(rect, 7.0, theme.card_hover);
    }
    let left = rect.left() + indent;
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

    if visible && response.clicked() && object_position(info).is_some() {
        let mut map = map_state.map_mut();
        animate_to_map_object(&mut map, info, Some(16.0));
    }
}

pub(crate) fn paint_object_preview(
    ui: &mut Ui,
    theme: UiTheme,
    rect: Rect,
    info: &MapObjectInfo,
    visible: bool,
) {
    let foreground = if visible {
        theme.primary
    } else {
        theme.text_muted
    };
    ui.painter().rect_filled(rect, 7.0, theme.primary_soft);
    ui.painter().rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );
    let canvas = rect.shrink(5.0);

    match &info.payload {
        MapObjectPayload::SelfMarker(pli) => {
            let radius = (canvas.width().min(canvas.height()) * 0.20).clamp(6.0, 28.0);
            let center = rect.center();
            let points = vec![
                center + vec2(0.0, -radius * 1.55),
                center + vec2(radius * 1.05, radius * 1.35),
                center + vec2(0.0, radius * 1.05),
                center + vec2(-radius * 1.05, radius * 1.35),
            ];
            ui.painter().add(Shape::convex_polygon(
                points,
                Color32::from_rgb(0, 170, 255),
                Stroke::new(1.5, Color32::WHITE),
            ));
            if canvas.height() >= 72.0 && !pli.callsign.is_empty() {
                ui.painter().text(
                    pos2(rect.center().x, rect.center().y + radius * 1.55 + 14.0),
                    Align2::CENTER_CENTER,
                    &pli.callsign,
                    FontId::proportional(11.0),
                    theme.text,
                );
            }
        }
        MapObjectPayload::Pli(pli) => {
            let radius = (canvas.width().min(canvas.height()) * 0.22).clamp(7.0, 34.0);
            let points = (0..6)
                .map(|index| {
                    let angle = index as f32 * std::f32::consts::TAU / 6.0;
                    rect.center() + vec2(angle.cos(), angle.sin()) * radius
                })
                .collect::<Vec<_>>();
            ui.painter().add(Shape::convex_polygon(
                points,
                Color32::from_rgb(37, 204, 247),
                Stroke::new(1.5, Color32::WHITE),
            ));
            if canvas.height() >= 72.0 && !pli.callsign.is_empty() {
                ui.painter().text(
                    pos2(rect.center().x, rect.center().y + radius + 14.0),
                    Align2::CENTER_CENTER,
                    &pli.callsign,
                    FontId::proportional(11.0),
                    theme.text,
                );
            }
        }
        MapObjectPayload::Feature(feature) => {
            let outline = feature_color(feature, foreground, false);
            let fill = feature_color(feature, foreground, true);
            match feature.geom.as_ref() {
                Some(Geom::Dot(_)) => {
                    let radius = (canvas.width().min(canvas.height()) * 0.16).clamp(5.0, 22.0);
                    ui.painter().circle_filled(rect.center(), radius, outline);
                    ui.painter().circle_stroke(
                        rect.center(),
                        radius + 1.5,
                        Stroke::new(1.2, outline.gamma_multiply(0.65)),
                    );
                }
                Some(Geom::Circle(_)) => {
                    let radius = (canvas.width().min(canvas.height()) * 0.32).clamp(7.0, 48.0);
                    ui.painter().circle_filled(rect.center(), radius, fill);
                    ui.painter()
                        .circle_stroke(rect.center(), radius, Stroke::new(1.8, outline));
                }
                Some(Geom::Rectangle(rectangle)) => {
                    let ratio = if rectangle.height_m > 0.0 {
                        (rectangle.width_m / rectangle.height_m).clamp(0.45, 2.2) as f32
                    } else {
                        1.3
                    };
                    let size = if ratio >= 1.0 {
                        vec2(canvas.width(), canvas.height() / ratio)
                    } else {
                        vec2(canvas.width() * ratio, canvas.height())
                    };
                    let shape = Rect::from_center_size(rect.center(), size);
                    ui.painter().rect_filled(shape, 1.5, fill);
                    ui.painter().rect_stroke(
                        shape,
                        1.5,
                        Stroke::new(1.5, outline),
                        eframe::egui::StrokeKind::Inside,
                    );
                }
                Some(Geom::Text(text)) => {
                    let preview = text.value.chars().next().unwrap_or('T').to_string();
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        preview,
                        FontId::proportional(
                            (canvas.width().min(canvas.height()) * 0.42).clamp(15.0, 52.0),
                        ),
                        outline,
                    );
                }
                Some(Geom::Milsymbol(symbol)) => {
                    if let Some(texture) = milsymbol_texture(ui, symbol) {
                        let texture_size = texture.size_vec2();
                        let scale =
                            (canvas.width() / texture_size.x).min(canvas.height() / texture_size.y);
                        let preview_rect =
                            Rect::from_center_size(canvas.center(), texture_size * scale);
                        ui.painter().image(
                            texture.id(),
                            preview_rect,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            if visible {
                                Color32::WHITE
                            } else {
                                theme.text_muted
                            },
                        );
                    } else {
                        ComponentIcons::paint(ui, rect.center(), UiIcon::Shield, foreground, 14.0);
                    }
                }
                Some(Geom::Milgraphic(graphic)) => {
                    if let Some(texture) = milgraphic_texture(ui, graphic, outline) {
                        let texture_size = texture.size_vec2();
                        let scale =
                            (canvas.width() / texture_size.x).min(canvas.height() / texture_size.y);
                        let preview_rect =
                            Rect::from_center_size(canvas.center(), texture_size * scale);
                        ui.painter().image(
                            texture.id(),
                            preview_rect,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        paint_milgraphic_preview(ui, canvas, graphic, outline);
                    }
                }
                None => {
                    ComponentIcons::paint(ui, rect.center(), UiIcon::Cube, foreground, 14.0);
                }
            }
        }
    }
}

fn feature_color(
    feature: &felrax_core::felrax_message::Feature,
    fallback: Color32,
    fill: bool,
) -> Color32 {
    let rgba = feature.style.as_ref().and_then(|style| {
        if fill && style.fill {
            style.fill_rgba.as_ref().or(style.rgba.as_ref())
        } else {
            style.rgba.as_ref()
        }
    });
    rgba.map_or(fallback, |rgba| {
        let alpha = if fill { rgba.a.min(110) } else { rgba.a };
        Color32::from_rgba_unmultiplied(
            rgba.r.min(255) as u8,
            rgba.g.min(255) as u8,
            rgba.b.min(255) as u8,
            alpha.min(255) as u8,
        )
    })
}

pub(crate) fn milsymbol_texture(ui: &Ui, symbol: &FeatureMilSymbol) -> Option<TextureHandle> {
    let options = MilSymbolOptions {
        size: 72.0,
        standard: DStandard::from_wire_value(symbol.standard),
        text_fields: TextFields::from_map(&symbol.text_fields),
        ..Default::default()
    };
    let preview_symbol = MilSymbol::with_options(&symbol.sidc, options);
    let svg = preview_symbol.as_svg();
    let cache_id = Id::new(("overlay_milsymbol_preview", &svg));
    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }
    let width = preview_symbol.width().ceil().max(1.0) as u32;
    let height = preview_symbol.height().ceil().max(1.0) as u32;
    let rendered = rasterize_symbol_rgba(&svg, width, height, ui.ctx().pixels_per_point())?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture = ui.ctx().load_texture(
        format!("overlay_milsymbol_preview:{}", symbol.sidc),
        image,
        TextureOptions::LINEAR,
    );
    ui.ctx()
        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
    Some(texture)
}

fn paint_milgraphic_preview(
    ui: &Ui,
    rect: Rect,
    graphic: &felrax_core::felrax_message::MilGraphic,
    color: Color32,
) {
    let points = &graphic.control_points;
    let preview = if points.len() >= 2 {
        let min_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::INFINITY, f64::min);
        let max_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::INFINITY, f64::min);
        let max_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::NEG_INFINITY, f64::max);
        let lat_span = (max_lat - min_lat).max(f64::EPSILON);
        let lon_span = (max_lon - min_lon).max(f64::EPSILON);
        points
            .iter()
            .map(|point| {
                pos2(
                    rect.left() + ((point.lon - min_lon) / lon_span) as f32 * rect.width(),
                    rect.bottom() - ((point.lat - min_lat) / lat_span) as f32 * rect.height(),
                )
            })
            .collect::<Vec<_>>()
    } else {
        vec![rect.left_bottom(), rect.center_top(), rect.right_bottom()]
    };
    ui.painter()
        .add(Shape::line(preview, Stroke::new(1.8, color)));
}

fn milgraphic_texture(
    ui: &Ui,
    graphic: &felrax_core::felrax_message::MilGraphic,
    color: Color32,
) -> Option<TextureHandle> {
    let control_points = graphic
        .control_points
        .iter()
        .map(|point| {
            let projected = lat_lon_to_web_mercator(point.lat, point.lon);
            Cp::new(projected.x(), -projected.y())
        })
        .collect::<Vec<_>>();
    if control_points.is_empty() {
        return None;
    }

    let options = MilGraphicOptions {
        stroke: format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b()),
        fill: format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b()),
        ..Default::default()
    };
    let rendered_graphic = RenderMilGraphic::with_options(&graphic.sidc, control_points, options);
    let bounds = rendered_graphic.bbox();
    let width = bounds.width().abs();
    let height = bounds.height().abs();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }

    let max_side = 192.0;
    let scale = (max_side / width).min(max_side / height);
    let raster_width = (width * scale).round().clamp(8.0, max_side) as u32;
    let raster_height = (height * scale).round().clamp(8.0, max_side) as u32;
    let svg = rendered_graphic.as_svg();
    let cache_id = Id::new(("overlay_milgraphic_preview", svg));
    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }

    let rendered = rasterize_symbol_rgba(
        svg,
        raster_width,
        raster_height,
        ui.ctx().pixels_per_point(),
    )?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture = ui.ctx().load_texture(
        format!("overlay_milgraphic_preview:{}", graphic.sidc),
        image,
        TextureOptions::LINEAR,
    );
    ui.ctx()
        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
    Some(texture)
}

fn paint_layer_text(
    ui: &Ui,
    theme: UiTheme,
    rect: Rect,
    label: &str,
    count: usize,
    visible: bool,
    left: f32,
) {
    ui.painter().text(
        pos2(rect.left() + left, rect.center().y - 8.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        if visible {
            theme.text
        } else {
            theme.text_muted
        },
    );
    ui.painter().text(
        pos2(rect.left() + left, rect.center().y + 11.0),
        Align2::LEFT_CENTER,
        format!("{count} {}", if count == 1 { "item" } else { "items" }),
        FontId::proportional(10.0),
        theme.text_muted,
    );
}

fn toggle_expanded(expanded: &mut HashSet<&'static str>, id: &'static str) {
    if !expanded.insert(id) {
        expanded.remove(id);
    }
}

fn count_badge(count: usize) -> String {
    format!("  {count}  ")
}

fn object_name(info: &MapObjectInfo) -> String {
    match &info.payload {
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli)
            if !pli.callsign.is_empty() =>
        {
            pli.callsign.clone()
        }
        _ => short_object_id(&info.object_id),
    }
}

fn object_kind(info: &MapObjectInfo) -> &'static str {
    match &info.payload {
        MapObjectPayload::Pli(_) => "PLI · Network",
        MapObjectPayload::SelfMarker(_) => "Self · GPS",
        MapObjectPayload::Feature(feature) => match feature.geom.as_ref() {
            Some(Geom::Dot(_)) => "Marker",
            Some(Geom::Milsymbol(_)) => "Military symbol",
            Some(Geom::Milgraphic(_)) => "Military graphic",
            Some(Geom::Rectangle(_)) => "Rectangle",
            Some(Geom::Circle(_)) => "Circle",
            Some(Geom::Text(_)) => "Text",
            None => "Feature",
        },
    }
}

fn is_marker(info: &MapObjectInfo) -> bool {
    matches!(
        &info.payload,
        MapObjectPayload::Feature(feature)
            if matches!(feature.geom.as_ref(), Some(Geom::Dot(_)) | Some(Geom::Milsymbol(_)))
    )
}

fn is_drawing(info: &MapObjectInfo) -> bool {
    matches!(
        &info.payload,
        MapObjectPayload::Feature(feature)
            if matches!(feature.geom.as_ref(), Some(Geom::Rectangle(_)) | Some(Geom::Circle(_)) | Some(Geom::Text(_)) | Some(Geom::Milgraphic(_)))
    )
}

fn object_position(info: &MapObjectInfo) -> Option<(f64, f64)> {
    info.position()
}
