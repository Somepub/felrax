use crate::ui::components::tokens::*;
use crate::ui::components::UiTheme;
use crate::ui::platform_margin::safe_insets;
use eframe::egui::{
    Align2, Area, Color32, FontId, Id, Order, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use galileo::Map;

pub struct ScaleBar;

impl ScaleBar {
    pub fn show(ui: &mut Ui, _map: &Map) {
        let (_, bottom, _, left) = safe_insets();

        let theme = UiTheme::tactical_dark();

        Area::new(Id::new("scale_bar"))
            .order(Order::Foreground)
            .anchor(Align2::LEFT_BOTTOM, [12.0 + left, -(18.0 + bottom)])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                let width = 118.0;
                let height = 28.0;

                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

                ui.painter().rect_filled(rect, 6.0, theme.scale_bar_bg);

                let line_y = rect.bottom() - 8.0;
                let line_left = rect.left() + 12.0;
                let line_right = rect.right() - 12.0;

                ui.painter().line_segment(
                    [pos2(line_left, line_y), pos2(line_right, line_y)],
                    Stroke::new(2.0, Color32::WHITE),
                );

                ui.painter().line_segment(
                    [pos2(line_left, line_y - 5.0), pos2(line_left, line_y + 1.0)],
                    Stroke::new(2.0, Color32::WHITE),
                );

                ui.painter().line_segment(
                    [
                        pos2(line_right, line_y - 5.0),
                        pos2(line_right, line_y + 1.0),
                    ],
                    Stroke::new(2.0, Color32::WHITE),
                );

                ui.painter().rect_stroke(
                    Rect::from_min_size(rect.min, rect.size()),
                    6.0,
                    Stroke::new(SW, theme.scale_bar_stroke),
                    StrokeKind::Inside,
                );

                ui.painter().text(
                    pos2(rect.center().x, rect.top() + 10.0),
                    Align2::CENTER_CENTER,
                    "scale",
                    FontId::proportional(11.0),
                    Color32::WHITE,
                );
            });
    }
}
