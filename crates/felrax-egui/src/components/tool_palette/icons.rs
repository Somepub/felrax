use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use felrax_core::milgraphics::GraphicSidc;

use super::PaletteIcon;

impl super::ToolPalette {
    pub(crate) fn paint_icon(
        &self,
        ui: &Ui,
        center: Pos2,
        icon: PaletteIcon,
        color: Color32,
        size: f32,
    ) {
        let painter = ui.painter();
        let stroke = Stroke::new(1.6, color);
        let s = size * 0.5;

        match icon {
            PaletteIcon::Circle => {
                painter.circle_stroke(center, s * 0.72, stroke);
            }

            PaletteIcon::Line => {
                painter.line_segment(
                    [
                        pos2(center.x - s * 0.8, center.y + s * 0.8),
                        pos2(center.x + s * 0.8, center.y - s * 0.8),
                    ],
                    stroke,
                );
            }

            PaletteIcon::Rect => {
                let rect = Rect::from_center_size(center, vec2(size * 0.75, size * 0.75));
                painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
            }

            PaletteIcon::Text => {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    "T",
                    FontId::proportional(size),
                    color,
                );
            }

            PaletteIcon::Shield => {
                let points = vec![
                    pos2(center.x, center.y - s * 0.85),
                    pos2(center.x + s * 0.62, center.y - s * 0.45),
                    pos2(center.x + s * 0.55, center.y + s * 0.35),
                    pos2(center.x, center.y + s * 0.82),
                    pos2(center.x - s * 0.55, center.y + s * 0.35),
                    pos2(center.x - s * 0.62, center.y - s * 0.45),
                ];

                painter.add(Shape::convex_polygon(points, Color32::TRANSPARENT, stroke));
            }

            PaletteIcon::Target => {
                painter.circle_stroke(center, s * 0.62, stroke);
                painter.circle_filled(center, 1.3, color);

                painter.line_segment(
                    [pos2(center.x - s, center.y), pos2(center.x + s, center.y)],
                    stroke,
                );

                painter.line_segment(
                    [pos2(center.x, center.y - s), pos2(center.x, center.y + s)],
                    stroke,
                );
            }

            PaletteIcon::Pin => {
                painter.circle_stroke(pos2(center.x, center.y - s * 0.2), s * 0.36, stroke);
                painter.circle_filled(pos2(center.x, center.y - s * 0.2), 1.2, color);

                painter.line_segment(
                    [
                        pos2(center.x, center.y + s * 0.1),
                        pos2(center.x, center.y + s * 0.9),
                    ],
                    stroke,
                );
            }

            PaletteIcon::Cbrn => {
                painter.circle_stroke(pos2(center.x, center.y - s * 0.45), s * 0.22, stroke);

                painter.circle_stroke(
                    pos2(center.x - s * 0.45, center.y + s * 0.3),
                    s * 0.22,
                    stroke,
                );

                painter.circle_stroke(
                    pos2(center.x + s * 0.45, center.y + s * 0.3),
                    s * 0.22,
                    stroke,
                );
            }
        }
    }
}

pub(crate) fn graphic_icon(graphic: GraphicSidc) -> PaletteIcon {
    match graphic {
        GraphicSidc::Target => PaletteIcon::Target,
        GraphicSidc::PointOfInterest => PaletteIcon::Pin,
        GraphicSidc::CbrnPoint => PaletteIcon::Cbrn,
        _ if graphic.is_area() => PaletteIcon::Rect,
        _ => PaletteIcon::Line,
    }
}

pub(crate) fn short_graphic_label(label: &str) -> &str {
    match label {
        "Point of Interest" => "Point of ...",
        "CBRN Point" => "CBRN P...",
        "Phase Line" => "Phase...",
        "Line of Contact" => "Line...",
        "Final Coord Line" => "Final...",
        "Limit of Advance" => "Limit...",
        "Line of Departure" => "Depart...",
        "Axis of Advance" => "Axis...",
        "Direction of Attack" => "Attack...",
        "Assembly Area" => "Assembly",
        "Engagement Area" => "Engage...",
        "Fortified Area" => "Fortified",
        "Extraction Zone" => "Extract...",
        "Landing Zone" => "Landing",
        "Pickup Zone" => "Pickup",
        "Obstacle Zone" => "Obstacle",
        other => other,
    }
}
