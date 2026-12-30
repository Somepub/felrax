//! Line drawing tools for feature tool application panels.

use super::{FeatureToolsPanel, FeatureType, style_row};
use crate::ui::components::UiTheme;
use eframe::egui::{Slider, Ui, color_picker};
use felrax_core::map::DrawMode;

#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicKind;

impl FeatureToolsPanel {
    pub(super) fn lines_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        #[cfg(feature = "milgraphics")]
        self.tool_catalog(
            ui,
            theme,
            FeatureType::Drawing,
            &[
                ("TACTICAL LINES", GraphicKind::Line),
                ("TACTICAL AREAS", GraphicKind::Area),
            ],
        );
        #[cfg(not(feature = "milgraphics"))]
        self.basic_section(ui, theme, FeatureType::Drawing);

        if self.drawing.read().mode != DrawMode::None {
            ui.add_space(22.0);
            let options_start = ui.cursor().min;
            self.drawing_style_body(ui, theme);
            self.scroll_to_options_if_requested(ui, options_start);
        }
    }

    fn drawing_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.drawing.read().mode;

        if mode == DrawMode::None {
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

            if matches!(
                mode,
                DrawMode::Rectangle | DrawMode::Circle | DrawMode::Ellipse | DrawMode::Shape
            ) {
                style_row(ui, theme, "Fill", |ui| {
                    let mut fill = style.fill;

                    if ui.checkbox(&mut fill, "").changed() {
                        this.drawing.write().style.fill = fill;
                    }
                });
            }
        });
    }
}
