//! Feature preview display for feature tool application panels.

use super::{
    AddMapAction, AddMapDrawing, Affiliation, Align, Align2, Color32, ComponentIcons,
    ComponentMedia, FontId, Id, Layout, MilSymbol, Rect, RichText, Sense, Stroke, TOOL_CHIP_H, Ui,
    UiBuilder, UiIcon, UiTheme, egui, paint_named_phosphor_icon, pos2, vec2,
};
use crate::ui::components::paint_contrast_outlined_galley;
use crate::ui::panels::map_objects;
use felrax_core::felrax_message::MilSymbol as WireMilSymbol;
use felrax_core::map::{MarkerLabelSize, VehicleModelIdentity};
use felrax_core::map::{rasterize_symbol_rgba_with_outline, vehicle_model_svg};
use felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS;
use felrax_core::text::ellipsize;

#[cfg(feature = "milgraphics")]
use eframe::egui::Shape;
#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicSidc;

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

#[cfg(feature = "milgraphics")]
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
        AddMapAction::PhosphorIconPreset { name, .. }
            if VehicleModelIdentity::is_icon_identifier(name) =>
        {
            "Vehicles"
        }
        AddMapAction::PhosphorIconPreset { name, .. } => name,
        AddMapAction::ImagePreset => "Image",
        AddMapAction::DrawingPreset { drawing, .. } => match drawing {
            AddMapDrawing::Rectangle => "Rectangle",
            AddMapDrawing::Circle => "Circle",
            AddMapDrawing::Ellipse => "Ellipse",
            AddMapDrawing::Shape => "Shape",
            AddMapDrawing::Freehand => "Freehand",
            AddMapDrawing::Line => "Line",
        },
        #[cfg(feature = "milgraphics")]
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
        AddMapAction::PhosphorIconPreset { name, .. }
            if VehicleModelIdentity::is_icon_identifier(name) =>
        {
            UiIcon::Cube
        }
        AddMapAction::PhosphorIconPreset { .. } => UiIcon::Star,
        AddMapAction::ImagePreset => UiIcon::Image,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Rectangle,
            ..
        } => UiIcon::Rect,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Circle,
            ..
        } => UiIcon::Circle,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Ellipse,
            ..
        } => UiIcon::Circle,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Shape,
            ..
        } => UiIcon::Hexagon,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Freehand,
            ..
        } => UiIcon::Pencil,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Line,
            ..
        } => UiIcon::Line,
        #[cfg(feature = "milgraphics")]
        AddMapAction::MilGraphicPreset { min_points: 1, .. } => UiIcon::Target,
        #[cfg(feature = "milgraphics")]
        AddMapAction::MilGraphicPreset { min_points, .. } if *min_points >= 3 => UiIcon::Rect,
        #[cfg(feature = "milgraphics")]
        AddMapAction::MilGraphicPreset { .. } => UiIcon::Line,
    }
}

pub(super) struct FeaturePreviewChip<'a> {
    pub(super) theme: UiTheme,
    pub(super) chip_id: Id,
    pub(super) label: &'a str,
    pub(super) fallback_icon: UiIcon,
    pub(super) active: bool,
    pub(super) width: f32,
    pub(super) action: &'a AddMapAction,
    pub(super) favorites_enabled: bool,
}

pub(super) fn feature_preview_chip(ui: &mut Ui, chip: FeaturePreviewChip<'_>) -> bool {
    let FeaturePreviewChip {
        theme,
        chip_id,
        label,
        fallback_icon,
        active,
        width,
        action,
        favorites_enabled,
    } = chip;
    let favorites_enabled = favorites_enabled && !matches!(action, AddMapAction::ImagePreset);
    let (rect, _) = ui.allocate_exact_size(vec2(width, TOOL_CHIP_H), Sense::hover());
    let response = ui.interact(
        rect,
        ui.scope_id().with(chip_id.with("chip")),
        Sense::click(),
    );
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
        let drag_id = chip_id.with("sidebar_grip");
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
        AddMapAction::MilSymbolPreset { sidc, .. } => Some(sidc.as_str()),
        #[cfg(feature = "milgraphics")]
        AddMapAction::MilGraphicPreset { sidc, .. } => Some(sidc.as_str()),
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
        AddMapAction::QuickText { value, size, .. } => {
            let display = ellipsize(value, MAP_TEXT_DISPLAY_MAX_CHARS);
            if display.trim().is_empty() {
                ComponentIcons::paint(
                    ui,
                    rect.center(),
                    UiIcon::Text,
                    color,
                    (extent * 0.58).clamp(14.0, 34.0),
                );
            } else if extent < 48.0 {
                let first_character = display.chars().next().unwrap_or('T').to_string();
                let galley = painter.layout_no_wrap(
                    first_character,
                    FontId::proportional((extent * 0.68).clamp(12.0, 34.0)),
                    color,
                );
                paint_contrast_outlined_galley(
                    ui,
                    rect.center() - galley.size() * 0.5,
                    galley,
                    color,
                );
            } else {
                let font_size = MarkerLabelSize::from_wire_value(*size)
                    .points()
                    .min((extent * 0.34).clamp(14.0, 32.0));
                let galley = painter.layout(
                    display,
                    FontId::proportional(font_size),
                    color,
                    (rect.width() - 12.0).max(1.0),
                );
                let position = rect.center() - galley.size() * 0.5;
                paint_contrast_outlined_galley(ui, position, galley, color);
            }
        }
        AddMapAction::PhosphorIconPreset {
            name,
            label,
            label_rgba,
            label_size,
            ..
        } => {
            let vehicle_texture =
                VehicleModelIdentity::from_icon_identifier(name).and_then(|model| {
                    let cache_id = Id::unique(("vehicle_action_preview", name, color.to_array()));
                    if let Some(texture) = ui
                        .ctx()
                        .data(|data| data.get_temp::<egui::TextureHandle>(cache_id))
                    {
                        return Some(texture);
                    }
                    let svg = vehicle_model_svg(
                        &model,
                        galileo::Color::rgba(color.r(), color.g(), color.b(), color.a()),
                    );
                    let image = rasterize_symbol_rgba_with_outline(
                        &svg,
                        96,
                        96,
                        1.0,
                        2.0,
                        [255, 255, 255, 230],
                    )?;
                    let color_image = ComponentMedia::color_image_from_rgba(
                        image.width,
                        image.height,
                        &image.rgba,
                    );
                    let texture = ui.ctx().load_texture(
                        "vehicle_action_preview",
                        color_image,
                        egui::TextureOptions::LINEAR,
                    );
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
                    Some(texture)
                });
            if let Some(texture) = vehicle_texture {
                let size = texture.size_vec2();
                let scale = (extent * 0.72 / size.x).min(extent * 0.72 / size.y);
                let size = size * scale;
                ui.painter().image(
                    texture.id(),
                    egui::Rect::from_center_size(rect.center(), size),
                    egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                paint_named_phosphor_icon(
                    ui,
                    rect.center(),
                    name,
                    color,
                    (extent * 0.76).clamp(18.0, 48.0),
                );
            }
            if !label.trim().is_empty() && extent >= 48.0 {
                let display = ellipsize(label, MAP_TEXT_DISPLAY_MAX_CHARS);
                let label_color = label_rgba.map_or(color, |rgba| {
                    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
                });
                let font_size = MarkerLabelSize::from_wire_value(*label_size).points();
                ui.painter().text(
                    pos2(rect.center().x, rect.top()),
                    Align2::CENTER_TOP,
                    display,
                    FontId::proportional(font_size.min(extent * 0.28)),
                    label_color,
                );
            }
        }
        AddMapAction::ImagePreset => {
            ComponentIcons::paint(
                ui,
                rect.center(),
                UiIcon::Image,
                color,
                (extent * 0.76).clamp(18.0, 48.0),
            );
        }
        AddMapAction::MilSymbolPreset {
            sidc, text_fields, ..
        } => {
            let symbol = WireMilSymbol {
                sidc: sidc.clone(),
                text_fields: text_fields.clone(),
            };
            if let Some(texture) = map_objects::milsymbol_texture(ui, &symbol) {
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
            AddMapDrawing::Rectangle => {
                if *fill {
                    painter.rect_filled(rect.shrink(3.0), 1.0, color.gamma_multiply(0.2));
                }
                painter.rect_stroke(rect.shrink(3.0), 1.0, stroke, egui::StrokeKind::Inside);
            }
            AddMapDrawing::Circle => {
                let radius = extent * 0.36;
                if *fill {
                    painter.circle_filled(rect.center(), radius, color.gamma_multiply(0.2));
                }
                painter.circle_stroke(rect.center(), radius, stroke);
            }
            AddMapDrawing::Ellipse => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Circle, color, extent * 0.82);
            }
            AddMapDrawing::Shape => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Hexagon, color, extent * 0.82);
            }
            AddMapDrawing::Freehand => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Pencil, color, extent * 0.82);
            }
            AddMapDrawing::Line => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Line, color, extent * 0.82);
            }
        },
        #[cfg(feature = "milgraphics")]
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

#[cfg(feature = "milgraphics")]
pub(super) fn paint_milgraphic_tool_preview(
    ui: &mut Ui,
    rect: Rect,
    sidc: &str,
    _label: &str,
    min_points: usize,
    color: Color32,
) {
    if !ui.clip_rect().intersects(rect) {
        return;
    }

    let cache_id = Id::unique(("feature_tools_milgraphic_vector_preview", sidc));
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
        let icon = if min_points <= 1 {
            UiIcon::Target
        } else if GraphicSidc::from_code(sidc).is_some_and(GraphicSidc::is_area) {
            UiIcon::Rect
        } else {
            UiIcon::Line
        };
        ComponentIcons::paint(
            ui,
            rect.center(),
            icon,
            color,
            (rect.width().min(rect.height()) * 0.72).clamp(16.0, 44.0),
        );
        return;
    };

    let canvas = rect;
    let base_stroke = (rect.width().min(rect.height()) * 0.035).clamp(1.15, 2.4);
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
        let stroke = Stroke::new(
            (base_stroke * path.stroke_width_ratio).clamp(0.85, 3.2),
            color,
        );
        if path.closed && path.filled && points.len() >= 3 {
            ui.painter().add(Shape::convex_polygon(
                points,
                color.gamma_multiply(0.12),
                stroke,
            ));
        } else if path.closed {
            ui.painter().add(Shape::closed_line(points, stroke));
        } else {
            ui.painter().add(Shape::line(points, stroke));
        }
    }
}

#[derive(Clone)]
#[cfg(feature = "milgraphics")]
struct ToolGraphicPath {
    points: Vec<egui::Pos2>,
    closed: bool,
    filled: bool,
    stroke_width_ratio: f32,
}

#[derive(Clone)]
#[cfg(feature = "milgraphics")]
struct ToolGraphicPreview {
    paths: Vec<ToolGraphicPath>,
}

#[cfg(feature = "milgraphics")]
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
    let vector = rendered.as_vector()?;
    let mut min = (f64::INFINITY, f64::INFINITY);
    let mut max = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for point in vector
        .paths
        .iter()
        .flat_map(|path| path.contours.iter())
        .flat_map(|contour| contour.points.iter())
    {
        if point.0.is_finite() && point.1.is_finite() {
            min.0 = min.0.min(point.0);
            min.1 = min.1.min(point.1);
            max.0 = max.0.max(point.0);
            max.1 = max.1.max(point.1);
        }
    }
    if !min.0.is_finite() || !min.1.is_finite() || !max.0.is_finite() || !max.1.is_finite() {
        return None;
    }
    let width = max.0 - min.0;
    let height = max.1 - min.1;
    let largest_span = width.max(height);
    if !largest_span.is_finite() || largest_span <= f64::EPSILON {
        return None;
    }

    const PREVIEW_INSET: f32 = 0.08;
    let scale = (1.0 - PREVIEW_INSET * 2.0) / largest_span as f32;
    let center_x = (min.0 + max.0) as f32 * 0.5;
    let center_y = (min.1 + max.1) as f32 * 0.5;
    let mut paths = Vec::new();
    for path in vector.paths {
        for contour in path.contours {
            let filled = path.fill.is_some() && contour.closed && is_convex(&contour.points);
            paths.push(ToolGraphicPath {
                points: contour
                    .points
                    .into_iter()
                    .map(|point| {
                        pos2(
                            0.5 + (point.0 as f32 - center_x) * scale,
                            0.5 + (point.1 as f32 - center_y) * scale,
                        )
                    })
                    .collect(),
                closed: contour.closed,
                filled,
                stroke_width_ratio: path.stroke_width_ratio as f32,
            });
        }
    }
    (!paths.is_empty()).then_some(ToolGraphicPreview { paths })
}

#[cfg(feature = "milgraphics")]
fn is_convex(points: &[(f64, f64)]) -> bool {
    if points.len() < 3 {
        return false;
    }
    let mut sign = 0.0_f64;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        let c = points[(index + 2) % points.len()];
        let cross = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
        if cross.abs() <= f64::EPSILON {
            continue;
        }
        if sign != 0.0 && sign.signum() != cross.signum() {
            return false;
        }
        sign = cross;
    }
    sign != 0.0
}

#[cfg(all(test, feature = "milgraphics"))]
mod tests {
    use super::build_tool_graphic_preview;
    use felrax_core::milgraphics::GraphicSidc;

    #[test]
    fn every_milgraphic_preview_is_finite_centered_and_inset() {
        for graphic in GraphicSidc::all() {
            let preview = build_tool_graphic_preview(graphic.sidc())
                .unwrap_or_else(|| panic!("{} has no preview", graphic.name()));
            let points = preview
                .paths
                .iter()
                .flat_map(|path| path.points.iter())
                .collect::<Vec<_>>();
            assert!(
                !points.is_empty(),
                "{} has no preview points",
                graphic.name()
            );

            let min_x = points
                .iter()
                .map(|point| point.x)
                .fold(f32::INFINITY, f32::min);
            let min_y = points
                .iter()
                .map(|point| point.y)
                .fold(f32::INFINITY, f32::min);
            let max_x = points
                .iter()
                .map(|point| point.x)
                .fold(f32::NEG_INFINITY, f32::max);
            let max_y = points
                .iter()
                .map(|point| point.y)
                .fold(f32::NEG_INFINITY, f32::max);

            assert!(
                min_x >= 0.079 && min_y >= 0.079 && max_x <= 0.921 && max_y <= 0.921,
                "{} escaped its preview inset: ({min_x}, {min_y})-({max_x}, {max_y})",
                graphic.name()
            );
            assert!(
                (min_x + max_x - 1.0).abs() < 0.001 && (min_y + max_y - 1.0).abs() < 0.001,
                "{} is not centered: ({min_x}, {min_y})-({max_x}, {max_y})",
                graphic.name()
            );
        }
    }
}
