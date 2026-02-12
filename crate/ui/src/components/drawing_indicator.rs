use crate::{
    DrawingInProgressHandle,
    overlay::drawing::{DrawMetaHandle, DrawingMode},
};
use eframe::egui::{Align2, Area, Frame, Id, Ui};

pub struct DrawingIndicator {
    drawing_meta: DrawMetaHandle,
    drawing_in_progress: DrawingInProgressHandle,
}

impl DrawingIndicator {
    pub fn new(drawing_meta: DrawMetaHandle, drawing_in_progress: DrawingInProgressHandle) -> Self {
        Self {
            drawing_meta,
            drawing_in_progress,
        }
    }

    pub fn show(self, ui: &mut Ui) {
        let current_mode = {
            let meta = self.drawing_meta.read();
            meta.mode
        };

        if current_mode == DrawingMode::None {
            return;
        }

        Area::new(Id::new("drawing_indicator"))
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
    fn render_android(&self, ui: &mut Ui, current_mode: DrawingMode) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Drawing: {}", current_mode.as_str()));
                if ui.button("✕").clicked() {
                    self.drawing_meta.write().mode = DrawingMode::None;
                    self.drawing_in_progress.write().first_point = None;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Color:");
                let mut color = { self.drawing_meta.read().color };
                if ui.color_edit_button_srgba(&mut color).changed() {
                    self.drawing_meta.write().color = color;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Fill:");
                let mut fill = { self.drawing_meta.read().fill };
                if ui.checkbox(&mut fill, "").changed() {
                    self.drawing_meta.write().fill = fill;
                }
            });
        });
    }

    #[cfg(not(target_os = "android"))]
    fn render_desktop(&self, ui: &mut Ui, current_mode: DrawingMode) {
        ui.horizontal(|ui| {
            ui.label(format!("Drawing: {}", current_mode.as_str()));
            if ui.button("✕ Cancel").clicked() {
                self.drawing_meta.write().mode = DrawingMode::None;
                self.drawing_in_progress.write().first_point = None;
            }
            ui.separator();

            ui.label("Color:");
            let mut color = { self.drawing_meta.read().color };
            if ui.color_edit_button_srgba(&mut color).changed() {
                self.drawing_meta.write().color = color;
            }

            ui.label("Fill:");
            let mut fill = { self.drawing_meta.read().fill };
            if ui.checkbox(&mut fill, "").changed() {
                self.drawing_meta.write().fill = fill;
            }
        });
    }
}
