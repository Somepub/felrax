//! Text input and formatting for reusable UI components.

use eframe::egui::{Color32, Galley, Pos2, Ui, vec2};
use std::sync::Arc;

pub(crate) fn paint_contrast_outlined_galley(
    ui: &Ui,
    position: Pos2,
    galley: Arc<Galley>,
    color: Color32,
) {
    let painter = ui.painter();
    let font_size = galley.size().y;
    let outer_radius = (font_size * 0.09).clamp(1.5, 2.8);
    let inner_radius = (font_size * 0.04).clamp(0.7, 1.2);
    let outer = Color32::from_rgba_unmultiplied(255, 255, 255, 230);
    let inner = Color32::from_rgba_unmultiplied(0, 0, 0, 245);

    for (x, y) in [
        (-0.7, -0.7),
        (0.0, -1.0),
        (0.7, -0.7),
        (-1.0, 0.0),
        (1.0, 0.0),
        (-0.7, 0.7),
        (0.0, 1.0),
        (0.7, 0.7),
    ] {
        painter.galley_with_override_text_color(
            position + vec2(x * outer_radius, y * outer_radius),
            galley.clone(),
            outer,
        );
    }

    for (x, y) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        painter.galley_with_override_text_color(
            position + vec2(x * inner_radius, y * inner_radius),
            galley.clone(),
            inner,
        );
    }

    painter.galley_with_override_text_color(position, galley, color);
}
