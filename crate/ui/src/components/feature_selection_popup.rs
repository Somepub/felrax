use eframe::egui::{Align2, Slider, Ui, Window};

use crate::overlay::drawing::{DrawColorState, DrawSizeState, DrawingMode, DrawingModeState};

pub struct FeatureSelectionPopup<'a> {
    show_overlay: &'a mut bool,
    drawing_mode: &'a DrawingModeState,
    draw_color: &'a DrawColorState,
    draw_size: &'a DrawSizeState,
}

impl<'a> FeatureSelectionPopup<'a> {
    pub fn new(
        show_overlay: &'a mut bool,
        drawing_mode: &'a DrawingModeState,
        draw_color: &'a DrawColorState,
        draw_size: &'a DrawSizeState,
    ) -> Self {
        Self {
            show_overlay,
            drawing_mode,
            draw_color,
            draw_size,
        }
    }

    pub fn show(self, ui: &mut Ui) {
        if !*self.show_overlay {
            return;
        }

        Window::new("Choose feature")
            .collapsible(false)
            .resizable(false)
            .default_width(150.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    if ui.button("✕ Cancel").clicked() {
                        *self.show_overlay = false;
                    }
                    ui.separator();

                    if ui.button("Dot").clicked() {
                        *self.drawing_mode.write() = DrawingMode::Dot;
                        *self.show_overlay = false;
                    }
                    if ui.button("Rectangle").clicked() {
                        *self.drawing_mode.write() = DrawingMode::Rectangle;
                        *self.show_overlay = false;
                    }
                    if ui.button("Circle").clicked() {
                        *self.drawing_mode.write() = DrawingMode::Circle;
                        *self.show_overlay = false;
                    }
                });

                ui.separator();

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
                    if ui.add(Slider::new(&mut size, 2.0..=50.0)).changed() {
                        *self.draw_size.write() = size;
                    }
                });
            });
    }
}
