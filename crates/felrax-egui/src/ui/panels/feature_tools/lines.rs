//! Line drawing tools for feature tool application panels.

use super::{FeatureToolsPanel, actions::FeatureChoiceChip, style_row};
use crate::ui::components::{UiIcon, UiTheme};
use crate::ui::widgets::{AddMapAction, AddMapDrawing};
use eframe::egui::{Slider, Ui, color_picker};
use felrax_core::map::DrawMode;

#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicSidc;

struct DrawingChoiceChip<'a> {
    width: f32,
    label: &'a str,
    icon: UiIcon,
    mode: DrawMode,
    drawing: AddMapDrawing,
    theme: UiTheme,
}

impl FeatureToolsPanel {
    pub(super) fn lines_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        self.section(ui, theme, "DRAWINGS", |this, ui| {
            let chip_width = this.tool_chip_width(ui);

            ui.horizontal_wrapped(|ui| {
                this.drawing_choice_chip(
                    ui,
                    DrawingChoiceChip {
                        width: chip_width,
                        label: "Rectangle",
                        icon: UiIcon::Rect,
                        mode: DrawMode::Rectangle,
                        drawing: AddMapDrawing::Rectangle,
                        theme,
                    },
                );
                this.drawing_choice_chip(
                    ui,
                    DrawingChoiceChip {
                        width: chip_width,
                        label: "Circle",
                        icon: UiIcon::Circle,
                        mode: DrawMode::Circle,
                        drawing: AddMapDrawing::Circle,
                        theme,
                    },
                );
                this.drawing_choice_chip(
                    ui,
                    DrawingChoiceChip {
                        width: chip_width,
                        label: "Ellipse",
                        icon: UiIcon::Circle,
                        mode: DrawMode::Ellipse,
                        drawing: AddMapDrawing::Ellipse,
                        theme,
                    },
                );
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                this.drawing_choice_chip(
                    ui,
                    DrawingChoiceChip {
                        width: chip_width,
                        label: "Shape",
                        icon: UiIcon::Hexagon,
                        mode: DrawMode::Shape,
                        drawing: AddMapDrawing::Shape,
                        theme,
                    },
                );
                this.drawing_choice_chip(
                    ui,
                    DrawingChoiceChip {
                        width: chip_width,
                        label: "Freehand",
                        icon: UiIcon::Pencil,
                        mode: DrawMode::Freehand,
                        drawing: AddMapDrawing::Freehand,
                        theme,
                    },
                );
                this.drawing_choice_chip(
                    ui,
                    DrawingChoiceChip {
                        width: chip_width,
                        label: "Line",
                        icon: UiIcon::Line,
                        mode: DrawMode::Line,
                        drawing: AddMapDrawing::Line,
                        theme,
                    },
                );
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

    fn drawing_choice_chip(&mut self, ui: &mut Ui, chip: DrawingChoiceChip<'_>) {
        let DrawingChoiceChip {
            width,
            label,
            icon,
            mode,
            drawing,
            theme,
        } = chip;
        let style = self.drawing.read().style;
        if self.choice_chip(
            ui,
            FeatureChoiceChip {
                width,
                label,
                icon,
                active: self.drawing.read().mode == mode,
                theme,
                drag_action: AddMapAction::DrawingPreset {
                    drawing,
                    rgba: style.color.to_array(),
                    fill: style.fill,
                    stroke_width: style.stroke_width,
                },
            },
        ) {
            self.start_drawing(mode);
        }
    }
}
