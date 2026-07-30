use super::FeatureToolsPanel;
use crate::ui::components::UiTheme;
use eframe::egui::Ui;
use felrax_core::milgraphics::GraphicSidc;

impl FeatureToolsPanel {
    pub(super) fn areas_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        self.section(ui, theme, "TACTICAL AREAS", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::all_areas(), this.active_graphic(), theme);
        });
    }
}
