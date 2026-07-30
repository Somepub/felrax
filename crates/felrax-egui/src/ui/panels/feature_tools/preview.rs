use super::*;

pub(super) fn style_row(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);

        ui.add_sized(
            [76.0, 22.0],
            egui::Label::new(RichText::new(label).size(13.0).color(theme.text_muted)),
        );

        add_contents(ui);
    });
}

pub(super) fn graphic_icon(graphic: GraphicSidc) -> UiIcon {
    match graphic {
        GraphicSidc::Target => UiIcon::Target,
        GraphicSidc::PointOfInterest => UiIcon::Pin,
        GraphicSidc::CbrnPoint => UiIcon::Cbrn,
        _ if graphic.is_area() => UiIcon::Rect,
        _ => UiIcon::Line,
    }
}

pub(super) fn action_display_label(action: &AddMapAction) -> &str {
    match action {
        AddMapAction::AddObject => "Add object",
        AddMapAction::QuickMarker { .. } => "Dot",
        AddMapAction::QuickText { .. } => "Text",
        AddMapAction::QuickMilSymbol | AddMapAction::MilSymbolPreset { .. } => "MilSymbol",
        AddMapAction::PhosphorIconPreset { name, .. } => name,
        AddMapAction::DrawingPreset { drawing, .. } => match drawing {
            AddMapDrawing::Rectangle => "Rectangle",
            AddMapDrawing::Circle => "Circle",
        },
        AddMapAction::MilGraphicPreset { label, .. } => label,
    }
}

pub(super) fn action_icon_fallback(action: &AddMapAction) -> UiIcon {
    match action {
        AddMapAction::AddObject => UiIcon::Plus,
        AddMapAction::QuickMarker { .. } => UiIcon::Circle,
        AddMapAction::QuickText { .. } => UiIcon::Text,
        AddMapAction::QuickMilSymbol | AddMapAction::MilSymbolPreset { .. } => {
            UiIcon::MilSymbolInfantry
        }
        AddMapAction::PhosphorIconPreset { .. } => UiIcon::Star,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Rectangle,
            ..
        } => UiIcon::Rect,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Circle,
            ..
        } => UiIcon::Circle,
        AddMapAction::MilGraphicPreset { min_points: 1, .. } => UiIcon::Target,
        AddMapAction::MilGraphicPreset { min_points, .. } if *min_points >= 3 => UiIcon::Rect,
        AddMapAction::MilGraphicPreset { .. } => UiIcon::Line,
    }
}

pub(super) fn feature_preview_chip(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    fallback_icon: UiIcon,
    active: bool,
    width: f32,
    action: &AddMapAction,
    favorites_enabled: bool,
) -> bool {
    let action_id = add_map_action_id(action);
    let (rect, _) = ui.allocate_exact_size(vec2(width, TOOL_CHIP_H), Sense::hover());
    let response = ui.interact(rect, action_id.with("chip"), Sense::click());
    let fill = if active {
        theme.primary
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        theme.secondary
    };
    let text_color = if active {
        theme.primary_text
    } else {
        theme.text
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, if active { theme.primary } else { theme.border }),
        egui::StrokeKind::Inside,
    );

    let preview_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(25.0, 25.0));
    paint_feature_preview(ui, preview_rect, action, fallback_icon, text_color);

    let grip_clicked = if favorites_enabled {
        let grip_rect =
            Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(22.0, 34.0));
        let mut grip_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(grip_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        let drag_id = action_id.with("sidebar_grip");
        let drag = grip_ui.dnd_drag_source(drag_id, action.clone(), |ui| {
            if ui.ctx().is_being_dragged(drag_id) {
                let (preview_rect, _) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::hover());
                paint_drag_preview(ui, preview_rect, action, theme);
            } else {
                let (drag_rect, _) = ui.allocate_exact_size(grip_rect.size(), Sense::hover());
                paint_sidebar_drag_grip(ui, drag_rect, text_color);
            }
        });
        drag.response.clicked()
    } else {
        false
    };

    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 40.0, rect.top()),
        pos2(
            rect.right() - if favorites_enabled { 28.0 } else { 8.0 },
            rect.bottom(),
        ),
    );
    let galley = ui.painter().layout(
        label.to_owned(),
        FontId::proportional(13.0),
        text_color,
        text_rect.width(),
    );
    ui.painter().with_clip_rect(text_rect).galley(
        pos2(
            text_rect.left(),
            text_rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_color,
    );
    response.clicked() || grip_clicked
}

fn add_map_action_id(action: &AddMapAction) -> Id {
    match action {
        AddMapAction::AddObject => Id::new(("feature_tool_action", "add_object")),
        AddMapAction::QuickMarker { rgba } => {
            Id::new(("feature_tool_action", "quick_marker", *rgba))
        }
        AddMapAction::QuickText { rgba, value, size } => {
            Id::new(("feature_tool_action", "quick_text", *rgba, value, *size))
        }
        AddMapAction::QuickMilSymbol => Id::new(("feature_tool_action", "quick_milsymbol")),
        AddMapAction::PhosphorIconPreset { name, rgba, .. } => {
            Id::new(("feature_tool_action", "phosphor", name, *rgba))
        }
        AddMapAction::DrawingPreset {
            drawing,
            rgba,
            fill,
            stroke_width,
        } => {
            let drawing = match drawing {
                AddMapDrawing::Rectangle => "rectangle",
                AddMapDrawing::Circle => "circle",
            };
            Id::new((
                "feature_tool_action",
                "drawing",
                drawing,
                *rgba,
                *fill,
                stroke_width.to_bits(),
            ))
        }
        AddMapAction::MilGraphicPreset {
            sidc,
            label,
            min_points,
        } => Id::new((
            "feature_tool_action",
            "milgraphic",
            sidc,
            label,
            *min_points,
        )),
        AddMapAction::MilSymbolPreset {
            sidc,
            label,
            standard,
            ..
        } => Id::new(("feature_tool_action", "milsymbol", sidc, label, *standard)),
    }
}

pub(super) fn paint_sidebar_drag_grip(ui: &Ui, rect: Rect, color: Color32) {
    for row in 0..3 {
        for column in 0..2 {
            let center = pos2(
                rect.center().x + (column as f32 - 0.5) * 5.5,
                rect.center().y + (row as f32 - 1.0) * 5.5,
            );
            ui.painter().circle_filled(center, 1.35, color);
        }
    }
}

pub(crate) fn paint_add_map_action_preview(
    ui: &mut Ui,
    rect: Rect,
    action: &AddMapAction,
    color: Color32,
) {
    paint_feature_preview(ui, rect, action, action_icon_fallback(action), color);
}

pub(crate) fn add_map_action_color(action: &AddMapAction, fallback: Color32) -> Color32 {
    let rgba = match action {
        AddMapAction::QuickMarker { rgba }
        | AddMapAction::QuickText { rgba, .. }
        | AddMapAction::PhosphorIconPreset { rgba, .. }
        | AddMapAction::DrawingPreset { rgba, .. } => Some(*rgba),
        _ => None,
    };
    if let Some(rgba) = rgba {
        return Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
    }

    let sidc = match action {
        AddMapAction::MilSymbolPreset { sidc, .. }
        | AddMapAction::MilGraphicPreset { sidc, .. } => Some(sidc.as_str()),
        AddMapAction::QuickMilSymbol => return Color32::from_rgb(0, 168, 220),
        _ => None,
    };
    sidc.map_or(fallback, |sidc| {
        match MilSymbol::new(sidc).metadata().affiliation {
            Affiliation::Friend => Color32::from_rgb(0, 168, 220),
            Affiliation::Hostile => Color32::from_rgb(255, 48, 49),
            Affiliation::Neutral => Color32::from_rgb(0, 226, 110),
            Affiliation::Unknown => Color32::from_rgb(235, 205, 45),
        }
    })
}

pub(super) fn paint_drag_preview(ui: &mut Ui, rect: Rect, action: &AddMapAction, theme: UiTheme) {
    ui.painter()
        .rect_filled(rect, 10.0, theme.secondary.gamma_multiply(0.94));
    ui.painter().rect_stroke(
        rect,
        10.0,
        Stroke::new(1.5, theme.primary),
        egui::StrokeKind::Inside,
    );
    let color = add_map_action_color(action, theme.text);
    paint_add_map_action_preview(ui, rect.shrink(10.0), action, color);
}

pub(super) fn paint_feature_preview(
    ui: &mut Ui,
    rect: Rect,
    action: &AddMapAction,
    fallback_icon: UiIcon,
    color: Color32,
) {
    let painter = ui.painter();
    let extent = rect.width().min(rect.height());
    let stroke = Stroke::new((extent * 0.055).clamp(1.4, 2.8), color);
    match action {
        AddMapAction::QuickMarker { .. } => {
            let radius = (extent * 0.17).clamp(4.2, 15.0);
            painter.circle_filled(rect.center(), radius, color);
            painter.circle_stroke(
                rect.center(),
                radius + (extent * 0.08).clamp(2.0, 6.0),
                Stroke::new(1.0, color.gamma_multiply(0.5)),
            );
        }
        AddMapAction::QuickText { .. } => {
            ComponentIcons::paint(
                ui,
                rect.center(),
                UiIcon::Text,
                color,
                (extent * 0.58).clamp(14.0, 34.0),
            );
        }
        AddMapAction::PhosphorIconPreset {
            name,
            label,
            label_rgba,
            label_size,
            ..
        } => {
            crate::ui::components::paint_named_phosphor_icon(
                ui,
                rect.center(),
                name,
                color,
                (extent * 0.76).clamp(18.0, 48.0),
            );
            if !label.trim().is_empty() && extent >= 48.0 {
                let display = felrax_core::text::ellipsize(
                    label,
                    felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS,
                );
                let label_color = label_rgba.map_or(color, |rgba| {
                    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
                });
                let font_size =
                    felrax_core::map::MarkerLabelSize::from_wire_value(*label_size).points();
                ui.painter().text(
                    pos2(rect.center().x, rect.top()),
                    Align2::CENTER_TOP,
                    display,
                    FontId::proportional(font_size.min(extent * 0.28)),
                    label_color,
                );
            }
        }
        AddMapAction::MilSymbolPreset {
            sidc,
            text_fields,
            standard,
            ..
        } => {
            let symbol = felrax_core::felrax_message::MilSymbol {
                sidc: sidc.clone(),
                text_fields: text_fields.clone(),
                standard: *standard,
            };
            if let Some(texture) = super::super::map_objects::milsymbol_texture(ui, &symbol) {
                ComponentMedia::paint_texture_contained(
                    ui,
                    texture.id(),
                    texture.size_vec2(),
                    rect,
                    rect.size(),
                );
            } else {
                ComponentIcons::paint(
                    ui,
                    rect.center(),
                    UiIcon::MilSymbolInfantry,
                    color,
                    (extent * 0.76).clamp(20.0, 52.0),
                );
            }
        }
        AddMapAction::QuickMilSymbol => {
            ComponentIcons::paint(
                ui,
                rect.center(),
                UiIcon::MilSymbolInfantry,
                color,
                (extent * 0.76).clamp(20.0, 52.0),
            );
        }
        AddMapAction::DrawingPreset { drawing, fill, .. } => match drawing {
            crate::ui::widgets::AddMapDrawing::Rectangle => {
                if *fill {
                    painter.rect_filled(rect.shrink(3.0), 1.0, color.gamma_multiply(0.2));
                }
                painter.rect_stroke(rect.shrink(3.0), 1.0, stroke, egui::StrokeKind::Inside);
            }
            crate::ui::widgets::AddMapDrawing::Circle => {
                let radius = extent * 0.36;
                if *fill {
                    painter.circle_filled(rect.center(), radius, color.gamma_multiply(0.2));
                }
                painter.circle_stroke(rect.center(), radius, stroke);
            }
        },
        AddMapAction::MilGraphicPreset {
            sidc,
            label,
            min_points,
        } => paint_milgraphic_tool_preview(ui, rect, sidc, label, *min_points, color),
        AddMapAction::AddObject => {
            ComponentIcons::paint(ui, rect.center(), fallback_icon, color, 17.0);
        }
    }
}

pub(super) fn paint_milgraphic_tool_preview(
    ui: &Ui,
    rect: Rect,
    sidc: &str,
    _label: &str,
    _min_points: usize,
    color: Color32,
) {
    if !ui.clip_rect().intersects(rect) {
        return;
    }

    let cache_id = Id::new(("feature_tools_milgraphic_vector_preview", sidc));
    let preview = ui
        .ctx()
        .data(|data| data.get_temp::<std::sync::Arc<ToolGraphicPreview>>(cache_id))
        .or_else(|| {
            let preview = std::sync::Arc::new(build_tool_graphic_preview(sidc)?);
            ui.ctx()
                .data_mut(|data| data.insert_temp(cache_id, preview.clone()));
            Some(preview)
        });
    let Some(preview) = preview else {
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_top()],
            Stroke::new(1.5, color),
        );
        return;
    };

    let canvas = rect.shrink(1.0);
    for path in &preview.paths {
        let points = path
            .points
            .iter()
            .map(|point| {
                pos2(
                    canvas.left() + point.x * canvas.width(),
                    canvas.top() + point.y * canvas.height(),
                )
            })
            .collect::<Vec<_>>();
        if points.len() < 2 {
            continue;
        }
        if path.closed && path.filled && points.len() >= 3 {
            ui.painter().add(Shape::convex_polygon(
                points,
                color.gamma_multiply(0.16),
                Stroke::new(1.25, color),
            ));
        } else if path.closed {
            ui.painter()
                .add(Shape::closed_line(points, Stroke::new(1.25, color)));
        } else {
            ui.painter()
                .add(Shape::line(points, Stroke::new(1.25, color)));
        }
    }
}

#[derive(Clone)]
struct ToolGraphicPath {
    points: Vec<egui::Pos2>,
    closed: bool,
    filled: bool,
}

#[derive(Clone)]
struct ToolGraphicPreview {
    paths: Vec<ToolGraphicPath>,
}

fn build_tool_graphic_preview(sidc: &str) -> Option<ToolGraphicPreview> {
    use felrax_core::milgraphics::{Cp, GraphicKind, MilGraphic as RenderMilGraphic};

    let graphic = GraphicSidc::from_code(sidc)?;
    let points = match graphic.kind() {
        GraphicKind::Point => vec![Cp::new(0.0, 0.0), Cp::new(100.0, 0.0)],
        GraphicKind::Line => vec![
            Cp::new(-100.0, 20.0),
            Cp::new(0.0, -20.0),
            Cp::new(100.0, 20.0),
        ],
        GraphicKind::Area => vec![
            Cp::new(0.0, -100.0),
            Cp::new(95.0, -31.0),
            Cp::new(59.0, 81.0),
            Cp::new(-59.0, 81.0),
            Cp::new(-95.0, -31.0),
        ],
    };
    let rendered = RenderMilGraphic::new(sidc, points);
    let bounds = rendered.bbox();
    let width = bounds.width();
    let height = bounds.height();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }

    let vector = rendered.as_vector()?;
    let scale = (1.0 / width).min(1.0 / height) as f32;
    let drawn_width = width as f32 * scale;
    let drawn_height = height as f32 * scale;
    let offset_x = (1.0 - drawn_width) * 0.5;
    let offset_y = (1.0 - drawn_height) * 0.5;
    let mut paths = Vec::new();
    for path in vector.paths {
        for contour in path.contours {
            paths.push(ToolGraphicPath {
                points: contour
                    .points
                    .into_iter()
                    .map(|point| {
                        pos2(
                            offset_x + (point.0 - bounds.x1) as f32 * scale,
                            offset_y + (point.1 - bounds.y1) as f32 * scale,
                        )
                    })
                    .collect(),
                closed: contour.closed,
                filled: path.fill.is_some() || path.hatch,
            });
        }
    }
    (!paths.is_empty()).then_some(ToolGraphicPreview { paths })
}
