use eframe::egui::{Align2, Area, Frame, Id, Ui};
use felrax_core::map::handler::marker::{MarkerMode, MarkerStateHandle};

use crate::components::UiStateHandle;

pub struct MarkerSelectionPopup {
    ui_state: UiStateHandle,
    marker_meta: MarkerStateHandle,
}

impl MarkerSelectionPopup {
    pub fn new(menu_state: UiStateHandle, marker_meta: MarkerStateHandle) -> Self {
        Self {
            ui_state: menu_state,
            marker_meta,
        }
    }

    pub fn show(self, ui: &mut Ui) {
        if !self.ui_state.read().show_marker_selection {
            return;
        }

        Area::new(Id::new("marker_indicator"))
            .default_width(200.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("X Cancel").clicked() {
                            self.ui_state.write().show_marker_selection = false;
                        }
                        ui.separator();

                        if ui.button("Dot").clicked() {
                            self.marker_meta.write().mode = MarkerMode::Dot;
                            self.ui_state.write().show_marker_selection = false;
                        }
                        if ui.button("Text").clicked() {
                            self.marker_meta.write().mode = MarkerMode::Text;
                            self.ui_state.write().show_marker_selection = false;
                        }
                        if ui.button("MilSymbol").clicked() {
                            self.marker_meta.write().mode = MarkerMode::MilSymbol;
                            self.ui_state.write().show_marker_selection = false;
                        }
                    });
                });
            });
    }
}
