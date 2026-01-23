use crate::{
    DrawingInProgressState,
    overlay::drawing::{
        DrawColorState, DrawFillState, DrawSizeState, DrawingMode, DrawingModeState,
    },
    symbols::text::PendingTextLabelState,
};
use eframe::egui::{Align2, Area, Frame, Id, Key, Slider, Ui, Window};

pub struct DrawingIndicator<'a> {
    drawing_mode: &'a DrawingModeState,
    draw_color: &'a DrawColorState,
    draw_size: &'a DrawSizeState,
    draw_fill: &'a DrawFillState,
    drawing_in_progress: &'a DrawingInProgressState,
    text_input_popup: &'a PendingTextLabelState,
}

impl<'a> DrawingIndicator<'a> {
    pub fn new(
        drawing_mode: &'a DrawingModeState,
        draw_color: &'a DrawColorState,
        draw_size: &'a DrawSizeState,
        draw_fill: &'a DrawFillState,
        drawing_in_progress: &'a DrawingInProgressState,
        text_input_popup: &'a PendingTextLabelState,
    ) -> Self {
        Self {
            drawing_mode,
            draw_color,
            draw_size,
            draw_fill,
            drawing_in_progress,
            text_input_popup,
        }
    }

    pub fn show(self, ui: &mut Ui) {
        let current_mode = *self.drawing_mode.read();
        if current_mode == DrawingMode::None {
            return;
        }

        Area::new(Id::new("drawing_indicator"))
            .anchor(Align2::CENTER_TOP, [0.0, super::get_top_margin()])
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    #[cfg(target_os = "android")]
                    self.render_android(ui, current_mode);

                    #[cfg(not(target_os = "android"))]
                    self.render_desktop(ui, current_mode);

                    let mut popup = self.text_input_popup.write();
                    if current_mode == DrawingMode::Text {
                        ui.label("Enter label for text:");
                        let response = ui.text_edit_singleline(&mut popup.input);

                        if ui.button("OK").clicked()
                            || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                        {
                            popup.show_input = false;
                            popup.ready = true;
                        }
                        if ui.button("Cancel").clicked() {
                            popup.show_input = false;
                            popup.ready = true;
                        }
                    }
                });
            });
    }

    #[cfg(target_os = "android")]
    fn render_android(&self, ui: &mut Ui, current_mode: DrawingMode) {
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
                    .add(Slider::new(&mut size, 2.0..=50.0).show_value(false))
                    .changed()
                {
                    *self.draw_size.write() = size;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Fill:");
                let mut fill = *self.draw_fill.read();
                if ui.checkbox(&mut fill, "").changed() {
                    *self.draw_fill.write() = fill;
                }
            });
        });
    }

    #[cfg(not(target_os = "android"))]
    fn render_desktop(&self, ui: &mut Ui, current_mode: DrawingMode) {
        ui.horizontal(|ui| {
            ui.label(format!("Drawing: {}", current_mode.as_str()));
            if ui.button("✕ Cancel").clicked() {
                *self.drawing_mode.write() = DrawingMode::None;
                self.drawing_in_progress.write().first_point = None;
            }
            ui.separator();

            ui.label("Color:");
            let mut color = *self.draw_color.read();
            if ui.color_edit_button_srgba(&mut color).changed() {
                *self.draw_color.write() = color;
            }

            if *self.drawing_mode.read() == DrawingMode::Dot {
                ui.label("Size:");
                let mut size = *self.draw_size.read();
                if ui.add(Slider::new(&mut size, 2.0..=50.0)).changed() {
                    *self.draw_size.write() = size;
                }
            }

            ui.label("Fill:");
            let mut fill = *self.draw_fill.read();
            if ui.checkbox(&mut fill, "").changed() {
                *self.draw_fill.write() = fill;
            }
        });
    }
}
