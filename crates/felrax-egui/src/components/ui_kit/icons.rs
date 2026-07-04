use eframe::egui::{Color32, Rect, Shape, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiIcon {
    Puzzle,
    Refresh,
    Power,
    Close,
    Settings,
    Radio,
    MapPin,
    Check,
    Circle,
    Line,
    Rect,
    Text,
    Shield,
    Target,
    Pin,
    Cbrn,
}

pub fn paint_icon(ui: &Ui, center: eframe::egui::Pos2, icon: UiIcon, color: Color32, size: f32) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.6, color);
    let s = size * 0.5;

    match icon {
        UiIcon::Puzzle => {
            let r = Rect::from_center_size(center, vec2(size * 0.72, size * 0.72));

            painter.rect_stroke(r, 3.0, stroke, eframe::egui::StrokeKind::Inside);
            painter.circle_stroke(pos2(r.center().x, r.top()), s * 0.18, stroke);
            painter.circle_stroke(pos2(r.right(), r.center().y), s * 0.18, stroke);
            painter.circle_stroke(pos2(r.center().x, r.bottom()), s * 0.18, stroke);
        }

        UiIcon::Refresh => {
            painter.circle_stroke(center, s * 0.65, stroke);

            painter.line_segment(
                [
                    pos2(center.x + s * 0.55, center.y - s * 0.65),
                    pos2(center.x + s * 0.9, center.y - s * 0.65),
                ],
                stroke,
            );

            painter.line_segment(
                [
                    pos2(center.x + s * 0.9, center.y - s * 0.65),
                    pos2(center.x + s * 0.9, center.y - s * 0.3),
                ],
                stroke,
            );
        }

        UiIcon::Power => {
            painter.line_segment(
                [
                    pos2(center.x, center.y - s * 0.65),
                    pos2(center.x, center.y - s * 0.1),
                ],
                stroke,
            );

            painter.circle_stroke(pos2(center.x, center.y + s * 0.1), s * 0.62, stroke);
        }

        UiIcon::Close => {
            painter.line_segment(
                [
                    pos2(center.x - s * 0.55, center.y - s * 0.55),
                    pos2(center.x + s * 0.55, center.y + s * 0.55),
                ],
                stroke,
            );

            painter.line_segment(
                [
                    pos2(center.x + s * 0.55, center.y - s * 0.55),
                    pos2(center.x - s * 0.55, center.y + s * 0.55),
                ],
                stroke,
            );
        }

        UiIcon::Settings => {
            painter.circle_stroke(center, s * 0.52, stroke);

            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                let inner = pos2(center.x + a.cos() * s * 0.72, center.y + a.sin() * s * 0.72);
                let outer = pos2(center.x + a.cos() * s, center.y + a.sin() * s);

                painter.line_segment([inner, outer], stroke);
            }

            painter.circle_filled(center, 1.5, color);
        }

        UiIcon::Radio => {
            painter.circle_stroke(center, s * 0.62, stroke);

            painter.line_segment(
                [
                    pos2(center.x - s * 0.7, center.y + s * 0.8),
                    pos2(center.x + s * 0.7, center.y + s * 0.8),
                ],
                stroke,
            );

            painter.circle_filled(center, 1.5, color);
        }

        UiIcon::MapPin | UiIcon::Pin => {
            painter.circle_stroke(pos2(center.x, center.y - s * 0.25), s * 0.38, stroke);
            painter.circle_filled(pos2(center.x, center.y - s * 0.25), 1.2, color);

            painter.line_segment(
                [
                    pos2(center.x, center.y + s * 0.1),
                    pos2(center.x, center.y + s * 0.9),
                ],
                stroke,
            );
        }

        UiIcon::Check => {
            painter.line_segment(
                [
                    pos2(center.x - s * 0.55, center.y),
                    pos2(center.x - s * 0.15, center.y + s * 0.42),
                ],
                stroke,
            );

            painter.line_segment(
                [
                    pos2(center.x - s * 0.15, center.y + s * 0.42),
                    pos2(center.x + s * 0.62, center.y - s * 0.45),
                ],
                stroke,
            );
        }

        UiIcon::Circle => {
            painter.circle_stroke(center, s * 0.72, stroke);
        }

        UiIcon::Line => {
            painter.line_segment(
                [
                    pos2(center.x - s * 0.8, center.y + s * 0.8),
                    pos2(center.x + s * 0.8, center.y - s * 0.8),
                ],
                stroke,
            );
        }

        UiIcon::Rect => {
            let rect = Rect::from_center_size(center, vec2(size * 0.75, size * 0.75));

            painter.rect_stroke(rect, 2.0, stroke, eframe::egui::StrokeKind::Inside);
        }

        UiIcon::Text => {
            painter.text(
                center,
                eframe::egui::Align2::CENTER_CENTER,
                "T",
                eframe::egui::FontId::proportional(size),
                color,
            );
        }

        UiIcon::Shield => {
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

        UiIcon::Target => {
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

        UiIcon::Cbrn => {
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
