use eframe::egui::{Frame, Ui, Window};
use felrax_core::map::handler::marker::{MarkerMode, MarkerStateHandle};

use crate::components::milsymbol::MilSymbolBuilder;

pub struct MarkerIndicator {
    marker_meta: MarkerStateHandle,
}

impl MarkerIndicator {
    pub fn new(marker_meta: MarkerStateHandle) -> Self {
        Self { marker_meta }
    }

    pub fn show(self, ui: &mut Ui) {
        let current_mode = {
            let marker_meta = self.marker_meta.read();
            marker_meta.mode
        };

        if current_mode == MarkerMode::None {
            return;
        }

        Window::new("Marker Indicator")
            .movable(true)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("Marker: {}", current_mode.as_str()));
                            if ui.button("X").clicked() {
                                self.marker_meta.write().mode = MarkerMode::None;
                            }
                        });

                        if current_mode != MarkerMode::MilSymbol {
                            ui.label("Color:");
                            let mut color = self.marker_meta.read().style.color;
                            if ui.color_edit_button_srgba(&mut color).changed() {
                                self.marker_meta.write().style.color = color;
                            }
                        }

                        if current_mode == MarkerMode::MilSymbol {
                            ui.add_space(4.0);
                            MilSymbolBuilder::new(self.marker_meta.clone()).show(ui);
                        }
                    });
                });
            });
    }
}
