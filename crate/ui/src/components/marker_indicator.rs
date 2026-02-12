use crate::components::sidc_builder::SidcBuilder;
use crate::overlay::marker::{MarkerMetaHandle, MarkerMode};
use eframe::egui::{Align2, Area, Frame, Id, Slider, Ui};

pub struct MarkerIndicator {
    marker_meta: MarkerMetaHandle,
}

impl MarkerIndicator {
    pub fn new(marker_meta: MarkerMetaHandle) -> Self {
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

        Area::new(Id::new("marker_indicator"))
            .anchor(Align2::CENTER_CENTER, [0.0, super::get_top_margin()])
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    #[cfg(target_os = "android")]
                    self.render_android(ui, current_mode);

                    #[cfg(not(target_os = "android"))]
                    self.render_desktop(ui, current_mode);
                });
            });
    }

    #[cfg(target_os = "android")]
    fn render_android(&self, ui: &mut Ui, current_mode: MarkerMode) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Marker: {}", current_mode.as_str()));
                if ui.button("✕").clicked() {
                    self.marker_meta.write().mode = MarkerMode::None;
                }
            });

            if current_mode != MarkerMode::MilSymbol {
                ui.label("Color:");
                let mut color = self.marker_meta.read().color;
                if ui.color_edit_button_srgba(&mut color).changed() {
                    self.marker_meta.write().color = color;
                }
            }

            ui.horizontal(|ui| {
                ui.label("Size:");
                let mut size = self.marker_meta.read().size;
                if ui
                    .add(Slider::new(&mut size, 2.0..=50.0).show_value(false))
                    .changed()
                {
                    self.marker_meta.write().size = size;
                }
            });

            if current_mode == MarkerMode::MilSymbol {
                ui.add_space(4.0);
                SidcBuilder::new(self.marker_meta.clone()).show(ui);
            }
        });
    }

    #[cfg(not(target_os = "android"))]
    fn render_desktop(&self, ui: &mut Ui, current_mode: MarkerMode) {
        ui.horizontal(|ui| {
            ui.label(format!("Marker: {}", current_mode.as_str()));
            if ui.button("✕ Cancel").clicked() {
                self.marker_meta.write().mode = MarkerMode::None;
            }
            ui.separator();

            if current_mode != MarkerMode::MilSymbol {
                ui.label("Color:");
                let mut color = self.marker_meta.read().color;
                if ui.color_edit_button_srgba(&mut color).changed() {
                    self.marker_meta.write().color = color;
                }
            }

            ui.label("Size:");
            let mut size = self.marker_meta.read().size;
            if ui
                .add(Slider::new(&mut size, 2.0..=50.0).show_value(false))
                .changed()
            {
                self.marker_meta.write().size = size;
            }

            if current_mode == MarkerMode::MilSymbol {
                ui.add_space(4.0);
                SidcBuilder::new(self.marker_meta.clone()).show(ui);
            }
        });
    }
}
