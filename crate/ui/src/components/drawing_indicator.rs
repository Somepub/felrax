use crate::drawing::{DrawColorState, DrawSizeState, DrawingMode, DrawingModeState};
use eframe::egui;

pub struct DrawingIndicator<'a> {
    drawing_mode: &'a DrawingModeState,
    draw_color: &'a DrawColorState,
    draw_size: &'a DrawSizeState,
}

impl<'a> DrawingIndicator<'a> {
    pub fn new(
        drawing_mode: &'a DrawingModeState,
        draw_color: &'a DrawColorState,
        draw_size: &'a DrawSizeState,
    ) -> Self {
        Self {
            drawing_mode,
            draw_color,
            draw_size,
        }
    }

    pub fn show(self, ui: &mut egui::Ui) {
        let current_mode = *self.drawing_mode.read();
        if current_mode == DrawingMode::None {
            return;
        }

        egui::Area::new(egui::Id::new("drawing_indicator"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, super::get_top_margin()])
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    #[cfg(target_os = "android")]
                    self.render_android(ui, current_mode);

                    #[cfg(not(target_os = "android"))]
                    self.render_desktop(ui, current_mode);
                });
            });
    }

    #[cfg(target_os = "android")]
    fn render_android(&self, ui: &mut egui::Ui, current_mode: DrawingMode) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Drawing: {}", current_mode.as_str()));
                if ui.button("✕").clicked() {
                    *self.drawing_mode.write() = DrawingMode::None;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Color:");
                let mut color = *self.draw_color.read();
                if ui.color_edit_button_srgba(&mut color).changed() {
                    *self.draw_color.write() = color;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Size:");
                let mut size = *self.draw_size.read();
                if ui
                    .add(egui::Slider::new(&mut size, 2.0..=50.0).show_value(false))
                    .changed()
                {
                    *self.draw_size.write() = size;
                }
            });
        });
    }

    #[cfg(not(target_os = "android"))]
    fn render_desktop(&self, ui: &mut egui::Ui, current_mode: DrawingMode) {
        ui.horizontal(|ui| {
            ui.label(format!("Drawing: {}", current_mode.as_str()));
            if ui.button("✕ Cancel").clicked() {
                *self.drawing_mode.write() = DrawingMode::None;
            }
            ui.separator();

            ui.label("Color:");
            let mut color = *self.draw_color.read();
            if ui.color_edit_button_srgba(&mut color).changed() {
                *self.draw_color.write() = color;
            }

            ui.label("Size:");
            let mut size = *self.draw_size.read();
            if ui.add(egui::Slider::new(&mut size, 2.0..=50.0)).changed() {
                *self.draw_size.write() = size;
            }
        });
    }
}
