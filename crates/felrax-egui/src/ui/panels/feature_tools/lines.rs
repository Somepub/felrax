use super::{FeatureToolsPanel, style_row};
use crate::ui::components::{UiIcon, UiTheme};
use crate::ui::widgets::{AddMapAction, AddMapDrawing};
use eframe::egui::{Slider, Ui, color_picker};
use felrax_core::map::DrawMode;
#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicSidc;

impl FeatureToolsPanel {
    pub(super) fn lines_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let draw_mode = self.drawing.read().mode;

        self.section(ui, theme, "DRAWINGS", |this, ui| {
            let chip_width = this.two_col_width(ui);

            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_width,
                    "Rectangle",
                    UiIcon::Rect,
                    draw_mode == DrawMode::Rectangle,
                    theme,
                    AddMapAction::DrawingPreset {
                        drawing: AddMapDrawing::Rectangle,
                        rgba: this.drawing.read().style.color.to_array(),
                        fill: this.drawing.read().style.fill,
                        stroke_width: this.drawing.read().style.stroke_width,
                    },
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
                    AddMapAction::DrawingPreset {
                        drawing: AddMapDrawing::Circle,
                        rgba: this.drawing.read().style.color.to_array(),
                        fill: this.drawing.read().style.fill,
                        stroke_width: this.drawing.read().style.stroke_width,
                    },
                ) {
                    this.start_drawing(DrawMode::Circle);
                }
            });
        });

        #[cfg(feature = "milgraphics")]
        {
            ui.add_space(22.0);
            self.section(ui, theme, "TACTICAL LINES", |this, ui| {
                this.graphic_grid(ui, GraphicSidc::all_lines(), this.active_graphic(), theme);
            });

            ui.add_space(22.0);
            self.section(ui, theme, "TACTICAL AREAS", |this, ui| {
                this.graphic_grid(ui, GraphicSidc::all_areas(), this.active_graphic(), theme);
            });
        }

        if self.drawing.read().mode != DrawMode::None {
            ui.add_space(22.0);
            let options_start = ui.cursor().min;
            self.drawing_style_body(ui, theme);
            self.scroll_to_options_if_requested(ui, options_start);
        }
    }

    fn drawing_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.drawing.read().mode;

        if !matches!(mode, DrawMode::Rectangle | DrawMode::Circle) {
            return;
        }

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
