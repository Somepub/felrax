use super::{FeatureToolsPanel, style_row};
use crate::ui::components::{MilSymbolBuilder, UiIcon, UiTheme};
use eframe::egui::{Ui, color_picker};
use felrax_core::{map::MarkerMode, milgraphics::GraphicSidc};

impl FeatureToolsPanel {
    pub(super) fn points_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let marker_mode = self.marker_meta.read().mode;

        self.section(ui, theme, "POINT TYPE", |this, ui| {
            let chip_width = this.three_col_width(ui);

            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_width,
                    "Dot",
                    UiIcon::Circle,
                    marker_mode == MarkerMode::Dot,
                    theme,
                ) {
                    this.select_dot();
                }

                if this.choice_chip(
                    ui,
                    chip_width,
                    "Text",
                    UiIcon::Text,
                    marker_mode == MarkerMode::Text,
                    theme,
                ) {
                    this.select_text();
                }

                if this.choice_chip(
                    ui,
                    chip_width,
                    "MilSym...",
                    UiIcon::Shield,
                    marker_mode == MarkerMode::MilSymbol,
                    theme,
                ) {
                    this.select_mil_symbol();
                }
            });
        });

        self.marker_style_body(ui, theme);

        ui.add_space(22.0);

        self.section(ui, theme, "TACTICAL POINTS", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_POINTS, this.active_graphic(), theme);
        });

        ui.add_space(22.0);

        if marker_mode == MarkerMode::MilSymbol {
            MilSymbolBuilder::new(self.marker_meta.clone()).show(ui);
        }
    }

    fn marker_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.marker_meta.read().mode;

        if !matches!(mode, MarkerMode::Dot | MarkerMode::Text) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, theme, "MARKER STYLE", |this, ui| {
            let style = this.marker_meta.read().style.clone();

            style_row(ui, theme, "Color", |ui| {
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
}
