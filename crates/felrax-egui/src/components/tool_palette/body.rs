use eframe::egui::{Sense, Slider, Ui, color_picker, vec2};
use felrax_core::{
    map::handler::{drawing::DrawMode, marker::MarkerMode, milgraphic::GraphicMode},
    milgraphics::GraphicSidc,
};

use super::icons::{graphic_icon, short_graphic_label};
use super::widgets::style_row;
use super::{PaletteColors, PaletteIcon};
use crate::components::milsymbol::MilSymbolBuilder;

impl super::ToolPalette {
    pub(super) fn points_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let marker_mode = self.marker_meta.read().mode;

        self.section(ui, colors, "POINT TYPE", |this, ui| {
            ui.horizontal(|ui| {
                let chip_w = this.three_col_width(ui);

                if this.choice_chip(
                    ui,
                    chip_w,
                    "Dot",
                    PaletteIcon::Circle,
                    marker_mode == MarkerMode::Dot,
                    colors,
                ) {
                    this.select_dot();
                }

                if this.choice_chip(
                    ui,
                    chip_w,
                    "Text",
                    PaletteIcon::Text,
                    marker_mode == MarkerMode::Text,
                    colors,
                ) {
                    this.select_text();
                }

                if this.choice_chip(
                    ui,
                    chip_w,
                    "MilSym...",
                    PaletteIcon::Shield,
                    marker_mode == MarkerMode::MilSymbol,
                    colors,
                ) {
                    this.select_mil_symbol();
                }
            });
        });

        self.marker_style_body(ui, colors);

        ui.add_space(22.0);

        self.section(ui, colors, "TACTICAL POINTS", |this, ui| {
            let active_graphic = {
                let graphic = this.graphic_meta.read();

                if graphic.mode == GraphicMode::None {
                    None
                } else {
                    Some(graphic.state.graphic)
                }
            };

            ui.horizontal(|ui| {
                let chip_w = this.three_col_width(ui);

                for graphic in GraphicSidc::ALL_POINTS.iter().copied() {
                    if this.choice_chip(
                        ui,
                        chip_w,
                        short_graphic_label(graphic.label()),
                        graphic_icon(graphic),
                        active_graphic == Some(graphic),
                        colors,
                    ) {
                        this.start_graphic(graphic);
                    }
                }
            });
        });

        ui.add_space(22.0);

        if marker_mode == MarkerMode::MilSymbol {
            MilSymbolBuilder::new(self.marker_meta.clone()).show(ui);
        }
    }

    pub(super) fn lines_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let draw_mode = self.drawing.read().mode;

        self.section(ui, colors, "DRAWINGS", |this, ui| {
            let chip_w = this.three_col_width(ui);

            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_w,
                    "Rectangle",
                    PaletteIcon::Rect,
                    draw_mode == DrawMode::Rectangle,
                    colors,
                ) {
                    this.start_drawing(DrawMode::Rectangle);
                }

                if this.choice_chip(
                    ui,
                    chip_w,
                    "Circle",
                    PaletteIcon::Circle,
                    draw_mode == DrawMode::Circle,
                    colors,
                ) {
                    this.start_drawing(DrawMode::Circle);
                }

                ui.allocate_exact_size(vec2(chip_w, 38.0), Sense::hover());
            });
        });

        self.drawing_style_body(ui, colors);

        ui.add_space(22.0);

        self.section(ui, colors, "TACTICAL LINES", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_LINES, colors);
        });
    }

    pub(super) fn areas_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        self.section(ui, colors, "TACTICAL AREAS", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_AREAS, colors);
        });
    }

    fn marker_style_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let mode = self.marker_meta.read().mode;

        if !matches!(mode, MarkerMode::Dot | MarkerMode::Text) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, colors, "MARKER STYLE", |this, ui| {
            let style = this.marker_meta.read().style.clone();

            style_row(ui, colors, "Color", |ui| {
                let mut color = style.color;

                if color_picker::color_edit_button_srgba(
                    ui,
                    &mut color,
                    color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    this.marker_meta.write().style.color = color;
                }
            });
        });
    }

    fn drawing_style_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let mode = self.drawing.read().mode;

        if !matches!(mode, DrawMode::Rectangle | DrawMode::Circle) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, colors, "DRAWING STYLE", |this, ui| {
            let style = this.drawing.read().style.clone();

            style_row(ui, colors, "Color", |ui| {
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

            style_row(ui, colors, "Outline", |ui| {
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

            style_row(ui, colors, "Fill", |ui| {
                let mut fill = style.fill;

                if ui.checkbox(&mut fill, "").changed() {
                    this.drawing.write().style.fill = fill;
                }
            });
        });
    }

    fn graphic_grid(&self, ui: &mut Ui, graphics: &[GraphicSidc], colors: PaletteColors) {
        let chip_w = self.three_col_width(ui);
        let mut idx = 0;

        let active_graphic = {
            let graphic = self.graphic_meta.read();

            if graphic.mode == GraphicMode::None {
                None
            } else {
                Some(graphic.state.graphic)
            }
        };

        while idx < graphics.len() {
            ui.horizontal(|ui| {
                for col in 0..3 {
                    if let Some(graphic) = graphics.get(idx + col).copied() {
                        if self.choice_chip(
                            ui,
                            chip_w,
                            short_graphic_label(graphic.label()),
                            graphic_icon(graphic),
                            active_graphic == Some(graphic),
                            colors,
                        ) {
                            self.start_graphic(graphic);
                        }
                    } else {
                        ui.allocate_exact_size(vec2(chip_w, 38.0), Sense::hover());
                    }
                }
            });

            idx += 3;

            if idx < graphics.len() {
                ui.add_space(10.0);
            }
        }
    }
}
