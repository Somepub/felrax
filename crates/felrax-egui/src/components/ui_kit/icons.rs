use eframe::egui::{
    self, Align2, Color32, FontId, Label, Rect, RichText, Shape, Stroke, Ui, pos2, vec2,
};
use egui_phosphor_icons::icons;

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
    Camera,
    Stack,
    Users,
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
                Align2::CENTER_CENTER,
                "T",
                FontId::proportional(size),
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
        UiIcon::Camera => {
            let body = Rect::from_center_size(center, vec2(size * 0.72, size * 0.55));
            painter.rect_stroke(body, 2.0, stroke, eframe::egui::StrokeKind::Inside);
            let lens = pos2(center.x + s * 0.15, center.y - s * 0.05);
            painter.circle_stroke(lens, s * 0.25, stroke);
            painter.circle_filled(lens, s * 0.12, color);
            painter.line_segment(
                [
                    pos2(center.x - s * 0.55, center.y + s * 0.45),
                    pos2(center.x - s * 0.15, center.y + s * 0.2),
                ],
                stroke,
            );
        }
        UiIcon::Stack => {
            let w = s * 0.65;
            let h = s * 0.42;
            for i in 0..3 {
                let y = center.y + (i as f32 - 1.0) * s * 0.32;
                let r = Rect::from_center_size(pos2(center.x, y), vec2(w * 2.0, h * 2.0));
                painter.rect_stroke(r, 1.5, stroke, eframe::egui::StrokeKind::Inside);
            }
        }
        UiIcon::Users => {
            painter.circle_stroke(pos2(center.x, center.y - s * 0.3), s * 0.3, stroke);
            painter.circle_stroke(
                pos2(center.x - s * 0.4, center.y + s * 0.35),
                s * 0.25,
                stroke,
            );
            painter.circle_stroke(
                pos2(center.x + s * 0.4, center.y + s * 0.35),
                s * 0.25,
                stroke,
            );
        }
    }
}

fn phosphor_rt(icon: UiIcon) -> RichText {
    match icon {
        UiIcon::Puzzle => icons::PUZZLE_PIECE.regular(),
        UiIcon::Refresh => icons::ARROW_COUNTER_CLOCKWISE.regular(),
        UiIcon::Power => icons::POWER.regular(),
        UiIcon::Close => icons::X.regular(),
        UiIcon::Settings => icons::GEAR_SIX.regular(),
        UiIcon::Radio => icons::BROADCAST.regular(),
        UiIcon::MapPin => icons::MAP_PIN.regular(),
        UiIcon::Check => icons::CHECK.regular(),
        UiIcon::Circle => icons::CIRCLE.regular(),
        UiIcon::Line => icons::LINE_SEGMENT.regular(),
        UiIcon::Rect => icons::SQUARE.regular(),
        UiIcon::Text => icons::TEXT_T.regular(),
        UiIcon::Shield => icons::SHIELD.regular(),
        UiIcon::Target => icons::CROSSHAIR.regular(),
        UiIcon::Pin => icons::MAP_PIN.regular(),
        UiIcon::Cbrn => icons::WARNING.regular(),
        UiIcon::Camera => icons::VIDEO_CAMERA.regular(),
        UiIcon::Stack => icons::STACK.regular(),
        UiIcon::Users => icons::USERS_THREE.regular(),
    }
}

pub fn phosphor_icon(
    ui: &mut Ui,
    center: eframe::egui::Pos2,
    icon: UiIcon,
    color: Color32,
    size: f32,
) {
    let rt = phosphor_rt(icon).color(color).size(size);
    let rect = Rect::from_center_size(center, vec2(size * 2.0, size * 2.0));
    ui.put(rect, Label::new(rt).selectable(false));
}
