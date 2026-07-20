use crate::ui::components::UiTheme;
use crate::ui::components::tokens::*;
use crate::ui::platform_margin::safe_insets;
use eframe::egui::{
    Align2, Area, Color32, FontId, Id, Order, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use galileo::Map;

pub struct ScaleBar;

impl ScaleBar {
    pub fn show(ui: &mut Ui, map: &Map) {
        let (_, bottom, _, left) = safe_insets();
        let theme = UiTheme::tactical_dark();
        let width = 140.0f32;
        let horizontal_padding = 12.0f32;

        let dpi_scale = map.view().dpi_scale_factor().max(1.0) as f64;
        let res_m_per_point = map.view().resolution() / dpi_scale;
        let bar_width_points = (width - horizontal_padding * 2.0) as f64;
        let meters = res_m_per_point * bar_width_points;

        let mut z_level: Option<u32> = None;
        for layer in map.layers().iter() {
            if let Some(schema) = layer.tile_schema() {
                let mut best_z: Option<u32> = None;
                let mut best_diff = f64::INFINITY;

                for z in 0u32..64 {
                    if let Some(lod_res) = schema.lod_resolution(z) {
                        let diff = (lod_res - res_m_per_point).abs();
                        if diff < best_diff {
                            best_diff = diff;
                            best_z = Some(z);
                        }
                    } else {
                        break;
                    }
                }

                if best_z.is_some() {
                    z_level = best_z;
                    break;
                }
            }
        }

        let z = if let Some(z) = z_level {
            z as i32
        } else {
            const TOP_RES: f64 = 156543.03392800014;
            let zoom = (TOP_RES / (res_m_per_point + f64::EPSILON)).log2();
            zoom.round().clamp(0.0, 30.0) as i32
        };

        let text = if meters >= 1000.0 {
            format!("{:.2} km · z{}", meters / 1000.0, z)
        } else {
            format!("{:.0} m · z{}", meters, z)
        };

        Area::new(Id::new("scale_bar"))
            .order(Order::Foreground)
            .anchor(Align2::LEFT_BOTTOM, [12.0 + left, -(18.0 + bottom)])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                let height = 28.0;

                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

                ui.painter().rect_filled(rect, R6, theme.scale_bar_bg);

                let line_y = rect.bottom() - 8.0;
                let line_left = rect.left() + horizontal_padding;
                let line_right = rect.right() - horizontal_padding;

                ui.painter().line_segment(
                    [pos2(line_left, line_y), pos2(line_right, line_y)],
                    Stroke::new(S2, Color32::WHITE),
                );

                ui.painter().line_segment(
                    [pos2(line_left, line_y - 5.0), pos2(line_left, line_y + 1.0)],
                    Stroke::new(S2, Color32::WHITE),
                );

                ui.painter().line_segment(
                    [
                        pos2(line_right, line_y - 5.0),
                        pos2(line_right, line_y + 1.0),
                    ],
                    Stroke::new(S2, Color32::WHITE),
                );

                ui.painter().rect_stroke(
                    Rect::from_min_size(rect.min, rect.size()),
                    R6,
                    Stroke::new(SW, theme.scale_bar_stroke),
                    StrokeKind::Inside,
                );

                ui.painter().text(
                    pos2(rect.center().x, rect.top() + 10.0),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(FS),
                    Color32::WHITE,
                );
            });
    }
}
