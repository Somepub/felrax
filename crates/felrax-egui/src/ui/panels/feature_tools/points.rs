use super::{FeatureToolsPanel, style_row};
use crate::ui::components::{MilSymbolBuilder, UiIcon, UiTheme};
use crate::ui::widgets::AddMapAction;
use eframe::egui::{Sense, Ui, color_picker, vec2};
use felrax_core::{map::MarkerMode, milgraphics::GraphicSidc};

impl FeatureToolsPanel {
    pub(super) fn points_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let marker_mode = self.marker_meta.read().mode;

        self.section(ui, theme, "POINT TYPE", |this, ui| {
            let chip_width = this.two_col_width(ui);

            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_width,
                    "Dot",
                    UiIcon::Circle,
                    marker_mode == MarkerMode::Dot,
                    theme,
                    AddMapAction::QuickMarker {
                        rgba: this.marker_meta.read().style.color.to_array(),
                    },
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
                    AddMapAction::QuickText {
                        rgba: this.marker_meta.read().style.color.to_array(),
                    },
                ) {
                    this.select_text();
                }
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_width,
                    "MilSymbol",
                    UiIcon::MilSymbolInfantry,
                    marker_mode == MarkerMode::MilSymbol,
                    theme,
                    AddMapAction::QuickMilSymbol,
                ) {
                    this.select_mil_symbol();
                }
                ui.allocate_exact_size(vec2(chip_width, 48.0), Sense::hover());
            });
        });

        ui.add_space(22.0);

        self.section(ui, theme, "TACTICAL POINTS", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_POINTS, this.active_graphic(), theme);
        });

        let active_mode = self.marker_meta.read().mode;
        if active_mode != MarkerMode::None {
            ui.add_space(22.0);
            let options_start = ui.cursor().min;
            match active_mode {
                MarkerMode::Dot | MarkerMode::Text => self.marker_style_body(ui, theme),
                MarkerMode::MilSymbol => {
                    self.section(ui, theme, "MILSYMBOL OPTIONS", |this, ui| {
                        MilSymbolBuilder::new(this.marker_meta.clone()).show(ui);
                    });
                }
                MarkerMode::None => {}
            }
            self.scroll_to_options_if_requested(ui, options_start);
        }
    }

    fn marker_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.marker_meta.read().mode;

        if !matches!(mode, MarkerMode::Dot | MarkerMode::Text) {
            return;
        }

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
