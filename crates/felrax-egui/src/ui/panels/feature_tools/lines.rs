use super::{FeatureToolsPanel, style_row};
use crate::ui::components::{UiIcon, UiTheme};
use eframe::egui::{Sense, Slider, Ui, color_picker, vec2};
use felrax_core::{map::DrawMode, milgraphics::GraphicSidc};

impl FeatureToolsPanel {
    pub(super) fn lines_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let draw_mode = self.drawing.read().mode;

        self.section(ui, theme, "DRAWINGS", |this, ui| {
            let chip_width = this.three_col_width(ui);

            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_width,
                    "Rectangle",
                    UiIcon::Rect,
                    draw_mode == DrawMode::Rectangle,
                    theme,
                ) {
                    this.start_drawing(DrawMode::Rectangle);
                }

                if this.choice_chip(
                    ui,
                    chip_width,
                    "Circle",
                    UiIcon::Circle,
                    draw_mode == DrawMode::Circle,
                    theme,
                ) {
                    this.start_drawing(DrawMode::Circle);
                }

                ui.allocate_exact_size(vec2(chip_width, 38.0), Sense::hover());
            });
        });

        self.drawing_style_body(ui, theme);

        ui.add_space(22.0);

        self.section(ui, theme, "TACTICAL LINES", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_LINES, this.active_graphic(), theme);
        });
    }

    fn drawing_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.drawing.read().mode;

        if !matches!(mode, DrawMode::Rectangle | DrawMode::Circle) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, theme, "DRAWING STYLE", |this, ui| {
            let style = this.drawing.read().style;

            style_row(ui, theme, "Color", |ui| {
                let mut color = style.color;

                if color_picker::color_edit_button_srgba(
                    ui,
                    &mut color,
                    color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    this.drawing.write().style.color = color;
                }
            });

            ui.add_space(12.0);

            style_row(ui, theme, "Outline", |ui| {
                let mut stroke_width = style.stroke_width;

                if ui
                    .add_sized(
                        [240.0, 20.0],
                        Slider::new(&mut stroke_width, 1.0..=12.0)
                            .show_value(true)
                            .text("px"),
                    )
                    .changed()
                {
                    this.drawing.write().style.stroke_width = stroke_width;
                }
            });

            ui.add_space(12.0);

            style_row(ui, theme, "Fill", |ui| {
                let mut fill = style.fill;

                if ui.checkbox(&mut fill, "").changed() {
                    this.drawing.write().style.fill = fill;
                }
            });
        });
    }
}
