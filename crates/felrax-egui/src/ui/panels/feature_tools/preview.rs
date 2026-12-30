//! Feature preview display for feature tool application panels.

mod graphic;
#[cfg(all(test, feature = "milgraphics"))]
mod tests {
    use crate::ui::panels::feature_tools::preview::graphic::build_tool_graphic_preview;
    use crate::ui::panels::feature_tools::preview::{fill_enclosed_pixels, with_white_text};
    use felrax_core::milgraphics::GraphicSidc;

    #[test]
    fn only_enclosed_pixels_get_the_dark_backing() {
        let ring = [
            "......", ".####.", ".#..#.", ".#..#.", ".####.", "...#..", ".###..",
        ];
        let mut rgba: Vec<u8> = ring
            .iter()
            .flat_map(|row| row.chars())
            .flat_map(|cell| if cell == '#' { [255; 4] } else { [0; 4] })
            .collect();
        fill_enclosed_pixels(&mut rgba, 6, 7);
        let filled: Vec<_> = (0..42).filter(|i| rgba[i * 4] == 15).collect();
        assert_eq!(filled, [14, 15, 20, 21]);
    }

    #[test]
    fn only_the_text_of_a_map_symbol_turns_white() {
        let svg = "<path fill=\"#123456\"></path><text fill=\"#123456\" >A</text><path/>";
        assert_eq!(
            with_white_text(svg, "\"#123456\""),
            "<path fill=\"#123456\"></path><text fill=\"white\" >A</text><path/>"
        );
    }

    #[test]
    fn every_milgraphic_preview_is_finite_centered_and_inset() {
        for graphic in GraphicSidc::all() {
            let preview = build_tool_graphic_preview(graphic.sidc())
                .unwrap_or_else(|| panic!("{} has no preview", graphic.name()));
            let mut points = preview
                .paths
                .iter()
                .flat_map(|path| path.points.iter())
                .copied()
                .collect::<Vec<_>>();
            assert!(
                !points.is_empty(),
                "{} has no preview points",
                graphic.name()
            );
            for label in &preview.labels {
                let half_width = label.size * label.text.chars().count() as f32 * 0.35;
                points.push(eframe::egui::pos2(
                    label.position.x - half_width,
                    label.position.y - label.size,
                ));
                points.push(eframe::egui::pos2(
                    label.position.x + half_width,
                    label.position.y,
                ));
            }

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

use crate::ui::components::paint_contrast_outlined_galley;
use crate::ui::components::thicken_point_symbol_lines;
use crate::ui::components::{
    ComponentIcons, ComponentMedia, UiIcon, UiTheme, paint_named_phosphor_icon,
};
use crate::ui::panels::feature_tools::TOOL_CHIP_H;
use crate::ui::panels::feature_tools::preview::graphic::{
    ToolGraphicPreview, build_tool_graphic_preview, dashed_segments,
};
use crate::ui::panels::map_objects;
use crate::ui::widgets::{AddMapAction, AddMapDrawing};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};
use felrax_core::felrax_message::MilSymbol as WireMilSymbol;
use felrax_core::map::{MarkerLabelSize, VehicleModelIdentity};
use felrax_core::map::{
    rasterize_symbol_rgba_contained, rasterize_symbol_rgba_with_outline, vehicle_model_svg,
};
use felrax_core::milsymbol::{Affiliation, ControlPoint, MilSymbol, MilSymbolOptions, TextFields};
use felrax_core::tasks::TaskSymbol;
use felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS;
use felrax_core::text::ellipsize;

use eframe::egui::Shape;
use felrax_core::milgraphics::{GraphicSidc, VectorTextAnchor};

const THUMBNAILS_PER_FRAME: usize = 6;
const LARGE_PREVIEW_POINTS: f32 = 48.0;
const MAP_POINT_SYMBOL_POINTS: f32 = 54.0;
const MAX_MAP_POINT_SCALE: f32 = 0.36;
const MAP_SYMBOL_BACKING: [u8; 4] = [15, 20, 27, 255];
const CHIP_LABEL_ROWS: usize = 3;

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
        AddMapAction::QuickMilSymbol => "MilSymbol",
        AddMapAction::MilSymbolPreset { label, .. } => label,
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
    let favorites_enabled = favorites_enabled
        && !matches!(action, AddMapAction::ImagePreset)
        && !matches!(action, AddMapAction::QuickText { value, .. } if !felrax_core::text::has_map_text(value));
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
    let mut job = egui::text::LayoutJob::simple(
        label.to_owned(),
        FontId::proportional(13.0),
        text_color,
        text_rect.width(),
    );
    job.wrap.max_rows = CHIP_LABEL_ROWS;
    let galley = ui.painter().layout_job(job);
    let response = if galley.elided {
        response.on_hover_text(label)
    } else {
        response
    };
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
            sidc,
            text_fields,
            outline,
            ..
        } => {
            if ControlPoint::from_sidc(sidc).is_some() {
                paint_control_point(ui, rect, sidc, text_fields, color);
                return;
            }
            let symbol = WireMilSymbol {
                outline: *outline,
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

fn paint_control_point(
    ui: &mut Ui,
    rect: Rect,
    sidc: &str,
    text_fields: &std::collections::HashMap<String, String>,
    color: Color32,
) {
    if !ui.clip_rect().intersects(rect) {
        return;
    }
    let line_color = if color.intensity() > 0.5 {
        "white"
    } else {
        "black"
    };
    let options = MilSymbolOptions {
        size: rect.height().max(1.0) as f64,
        outside_frame_color: Some(line_color),
        text_fields: TextFields::from_map(text_fields),
        ..Default::default()
    };
    let cache_id = Id::unique((
        "feature_tools_control_point",
        sidc,
        line_color,
        (rect.width().ceil() as u32, rect.height().ceil() as u32),
        text_fields
            .iter()
            .collect::<std::collections::BTreeMap<_, _>>(),
    ));
    let cached = ui
        .ctx()
        .data(|data| data.get_temp::<egui::TextureHandle>(cache_id));
    let texture = cached.or_else(|| {
        if !thumbnail_allowed_this_frame(ui) {
            return None;
        }
        let mut svg = MilSymbol::with_options(sidc, options).into_svg();
        if rect.height() < LARGE_PREVIEW_POINTS {
            svg = thicken_point_symbol_lines(&svg);
        }
        let image = rasterize_symbol_rgba_contained(
            &svg,
            rect.width().ceil().max(1.0) as u32,
            rect.height().ceil().max(1.0) as u32,
            ui.ctx().pixels_per_point(),
        )?;
        let texture = ui.ctx().load_texture(
            "feature_tools_control_point",
            ComponentMedia::color_image_from_rgba(image.width, image.height, &image.rgba),
            egui::TextureOptions::LINEAR,
        );
        ui.ctx()
            .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
        Some(texture)
    });
    if let Some(texture) = texture {
        ComponentMedia::paint_texture_contained(
            ui,
            texture.id(),
            texture.size_vec2(),
            rect,
            rect.size(),
        );
    }
}

pub(crate) fn paint_task_symbol(ui: &mut Ui, rect: Rect, symbol: TaskSymbol, color: Color32) {
    match symbol {
        TaskSymbol::Point(point) => {
            let scale = (rect.width() / point_symbol(point).width() as f32)
                .min(rect.height() / point_symbol(point).height() as f32);
            if let Some(drawn) = tinted_point_symbol(ui, rect, point, color, scale, false) {
                let size = drawn.size;
                ComponentMedia::paint_texture_contained(ui, drawn.texture.id(), size, rect, size);
            }
        }
        TaskSymbol::Graphic(graphic) => {
            paint_milgraphic(ui, rect, graphic.sidc(), 1, color, false);
        }
    }
}

pub(crate) fn paint_task_symbol_on_map(
    ui: &mut Ui,
    spot: Pos2,
    symbol: TaskSymbol,
    color: Color32,
    scale: f32,
) -> Rect {
    let square = Rect::from_center_size(spot, vec2(32.0, 32.0) * scale);
    let TaskSymbol::Point(point) = symbol else {
        paint_milgraphic_map_symbol(ui, square, &symbol.code(), color);
        return square;
    };
    let reach = Rect::from_center_size(
        spot,
        vec2(1.0, 1.0) * (MAP_POINT_SYMBOL_POINTS * 2.0 * scale),
    );
    let Some(drawn) = tinted_point_symbol(
        ui,
        reach,
        point,
        color,
        map_point_scale(point) * scale,
        true,
    ) else {
        return square;
    };
    let rect = Rect::from_min_size(spot - drawn.anchor, drawn.size);
    ui.painter().image(
        drawn.texture.id(),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    rect
}

#[derive(Clone)]
struct DrawnPointSymbol {
    texture: egui::TextureHandle,
    size: egui::Vec2,
    anchor: egui::Vec2,
}

fn point_symbol(point: &ControlPoint) -> MilSymbol {
    MilSymbol::new(&point.sidc())
}

fn map_point_scale(point: &ControlPoint) -> f32 {
    let symbol = point_symbol(point);
    (MAP_POINT_SYMBOL_POINTS / symbol.width().max(symbol.height()) as f32).min(MAX_MAP_POINT_SCALE)
}

fn tinted_point_symbol(
    ui: &Ui,
    reach: Rect,
    point: &ControlPoint,
    color: Color32,
    scale: f32,
    outlined: bool,
) -> Option<DrawnPointSymbol> {
    if !ui.clip_rect().intersects(reach) {
        return None;
    }
    let dpi = ui.ctx().pixels_per_point();
    let cache_id = Id::unique((
        "task_point_symbol",
        point.code6(),
        color,
        (scale * 1000.0) as u32,
        (dpi * 100.0) as u32,
        outlined,
    ));
    if let Some(drawn) = ui
        .ctx()
        .data(|data| data.get_temp::<DrawnPointSymbol>(cache_id))
    {
        return Some(drawn);
    }
    if !outlined && !thumbnail_allowed_this_frame(ui) {
        return None;
    }
    let symbol = point_symbol(point);
    let (width, height) = (
        (symbol.width() as f32 * scale).ceil().max(1.0),
        (symbol.height() as f32 * scale).ceil().max(1.0),
    );
    let (x, y) = symbol.anchor();
    let anchor = vec2(
        x as f32 / symbol.width() as f32 * width,
        y as f32 / symbol.height() as f32 * height,
    );
    let tint = format!("\"#{:02X}{:02X}{:02X}\"", color.r(), color.g(), color.b());
    let svg = thicken_point_symbol_lines(symbol.as_svg()).replace("\"black\"", &tint);
    let image = if outlined {
        let mut image = rasterize_symbol_rgba_with_outline(
            &with_white_text(&svg, &tint),
            width as u32,
            height as u32,
            dpi,
            1.25,
            MAP_SYMBOL_BACKING,
        )?;
        fill_enclosed_pixels(&mut image.rgba, image.width as usize, image.height as usize);
        image
    } else {
        rasterize_symbol_rgba_contained(&svg, width as u32, height as u32, dpi)?
    };
    let pixels = dpi.max(1.0);
    let size = vec2(image.width as f32, image.height as f32) / pixels;
    let drawn = DrawnPointSymbol {
        texture: ui.ctx().load_texture(
            "task_point_symbol",
            ComponentMedia::color_image_from_rgba(image.width, image.height, &image.rgba),
            egui::TextureOptions::LINEAR,
        ),
        size,
        anchor: anchor + (size - vec2(width, height)) * 0.5,
    };
    ui.ctx()
        .data_mut(|data| data.insert_temp(cache_id, drawn.clone()));
    Some(drawn)
}

fn with_white_text(svg: &str, tint: &str) -> String {
    let mut parts = svg.split("<text");
    let mut result = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (attributes, rest) = part.split_once('>').unwrap_or((part, ""));
        result.push_str("<text");
        result.push_str(&attributes.replace(tint, "\"white\""));
        result.push('>');
        result.push_str(rest);
    }
    result
}

fn fill_enclosed_pixels(rgba: &mut [u8], width: usize, height: usize) {
    let open = |rgba: &[u8], index: usize| rgba[index * 4 + 3] < 128;
    let mut outside = vec![false; width * height];
    let mut pending: Vec<usize> = (0..width * height)
        .filter(|index| {
            let (x, y) = (index % width, index / width);
            x == 0 || y == 0 || x + 1 == width || y + 1 == height
        })
        .collect();
    while let Some(index) = pending.pop() {
        if outside[index] || !open(rgba, index) {
            continue;
        }
        outside[index] = true;
        let (x, y) = (index % width, index / width);
        if x > 0 {
            pending.push(index - 1);
        }
        if x + 1 < width {
            pending.push(index + 1);
        }
        if y > 0 {
            pending.push(index - width);
        }
        if y + 1 < height {
            pending.push(index + width);
        }
    }
    for (index, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (index % width, index / width);
        let on_edge = x == 0 || y == 0 || x + 1 == width || y + 1 == height;
        if outside[index]
            || on_edge
            || [index - 1, index + 1, index - width, index + width]
                .iter()
                .any(|&neighbor| outside[neighbor])
        {
            continue;
        }
        let alpha = u32::from(pixel[3]);
        for (channel, backing) in pixel.iter_mut().zip(MAP_SYMBOL_BACKING) {
            let blended = u32::from(*channel) * alpha + u32::from(backing) * (255 - alpha);
            *channel = (blended / 255) as u8;
        }
        pixel[3] = 255;
    }
}

fn thumbnail_allowed_this_frame(ui: &Ui) -> bool {
    let id = Id::unique("feature_tools_control_point_budget");
    let frame = ui.ctx().cumulative_frame_nr();
    let used = ui
        .ctx()
        .data(|data| data.get_temp::<(u64, usize)>(id))
        .filter(|(last, _)| *last == frame)
        .map_or(0, |(_, used)| used);
    if used >= THUMBNAILS_PER_FRAME {
        ui.ctx().request_repaint();
        return false;
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(id, (frame, used + 1)));
    true
}

fn paint_milgraphic_tool_preview(
    ui: &mut Ui,
    rect: Rect,
    sidc: &str,
    _label: &str,
    min_points: usize,
    color: Color32,
) {
    paint_milgraphic(ui, rect, sidc, min_points, color, false);
}

fn paint_milgraphic_map_symbol(ui: &mut Ui, rect: Rect, sidc: &str, color: Color32) {
    paint_milgraphic(ui, rect, sidc, 1, color, true);
}

fn paint_milgraphic(
    ui: &mut Ui,
    rect: Rect,
    sidc: &str,
    min_points: usize,
    color: Color32,
    outline: bool,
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

    let canvas = if outline {
        if let Some(anchor) = preview.anchor {
            rect.translate(vec2(
                (0.5 - anchor.x) * rect.width(),
                (0.5 - anchor.y) * rect.height(),
            ))
        } else {
            rect
        }
    } else {
        rect
    };
    let base_stroke = (rect.width().min(rect.height()) * 0.05).clamp(1.6, 2.8);
    for pass in 0..=usize::from(outline) {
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
            let halo = outline && pass == 0;
            let stroke_width = (base_stroke * path.stroke_width_ratio).clamp(1.6, 3.2);
            let stroke = Stroke::new(
                stroke_width + if halo { 2.5 } else { 0. },
                if halo {
                    Color32::from_rgb(15, 20, 27)
                } else {
                    color
                },
            );
            if !path.fill_triangles.is_empty() {
                let fill = if halo {
                    Color32::from_rgb(15, 20, 27)
                } else if GraphicSidc::from_code(sidc)
                    .is_some_and(|graphic| graphic.is_task_symbol())
                {
                    color
                } else {
                    color.gamma_multiply(0.12)
                };
                let mut mesh = egui::Mesh::default();
                for triangle in &path.fill_triangles {
                    let first = mesh.vertices.len() as u32;
                    for point in triangle {
                        mesh.colored_vertex(
                            pos2(
                                canvas.left() + point.x * canvas.width(),
                                canvas.top() + point.y * canvas.height(),
                            ),
                            fill,
                        );
                    }
                    mesh.add_triangle(first, first + 1, first + 2);
                }
                ui.painter().add(Shape::mesh(mesh));
            }
            if let Some((style, rings)) = &path.hatch {
                let rings: Vec<Vec<(f64, f64)>> = rings
                    .iter()
                    .map(|ring| {
                        ring.iter()
                            .map(|point| {
                                (
                                    (canvas.left() + point.x * canvas.width()) as f64,
                                    (canvas.top() + point.y * canvas.height()) as f64,
                                )
                            })
                            .collect()
                    })
                    .collect();
                let color = if halo {
                    Color32::from_rgb(15, 20, 27)
                } else {
                    Color32::from_rgba_unmultiplied(
                        style.color.r,
                        style.color.g,
                        style.color.b,
                        style.color.a,
                    )
                };
                let stroke = Stroke::new(style.width as f32 + if halo { 2.5 } else { 0.0 }, color);
                for (a, b) in style.segments(&rings, 1.0) {
                    ui.painter().add(Shape::line_segment(
                        [pos2(a.0 as f32, a.1 as f32), pos2(b.0 as f32, b.1 as f32)],
                        stroke,
                    ));
                }
            }
            if !path.has_stroke {
                continue;
            }
            if let Some(pattern) = &path.dasharray {
                let segments = dashed_segments(&points, path.closed, pattern, stroke_width);
                for segment in segments {
                    ui.painter().add(Shape::line_segment(segment, stroke));
                }
            } else if path.closed {
                ui.painter().add(Shape::closed_line(points, stroke));
            } else {
                ui.painter().add(Shape::line(points, stroke));
            }
        }
    }
    let (min_label_size, label_color) = if outline {
        (10., Color32::WHITE)
    } else {
        (7., color)
    };
    for label in &preview.labels {
        let font = FontId::proportional((label.size * canvas.width()).max(min_label_size));
        let offset_scale = font.size / 16.0;
        let position = pos2(
            canvas.left() + label.position.x * canvas.width() + label.offset.0 * offset_scale,
            canvas.top() + label.position.y * canvas.height() + label.offset.1 * offset_scale,
        );
        let alignment = match label.anchor {
            VectorTextAnchor::Start => Align2::LEFT_CENTER,
            VectorTextAnchor::Middle => Align2::CENTER_CENTER,
            VectorTextAnchor::End => Align2::RIGHT_CENTER,
        };
        let paint_label = |position, color| {
            if label.rotation.abs() <= f32::EPSILON {
                ui.painter()
                    .text(position, alignment, &label.text, font.clone(), color);
            } else {
                let galley = ui
                    .painter()
                    .layout_no_wrap(label.text.clone(), font.clone(), color);
                let top_left = alignment.anchor_size(position, galley.size()).min;
                ui.painter().add(Shape::Text(
                    eframe::egui::epaint::TextShape::new(top_left, galley, color)
                        .with_angle_and_anchor(label.rotation, alignment),
                ));
            }
        };
        if outline {
            for offset in [vec2(-1., 0.), vec2(1., 0.), vec2(0., -1.), vec2(0., 1.)] {
                paint_label(position + offset, Color32::from_rgb(15, 20, 27));
            }
        }
        paint_label(position, label_color);
    }
}
