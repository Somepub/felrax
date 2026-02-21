use crate::{
    DrawingInProgressHandle,
    overlay::drawing::{DrawMetaHandle, DrawingMode},
    overlay::milgraphic::{GraphicMetaHandle, GraphicMode},
};
use eframe::egui::{Frame, Ui, Window};

pub struct DrawingIndicator {
    drawing_meta: DrawMetaHandle,
    drawing_in_progress: DrawingInProgressHandle,
    graphic_meta: GraphicMetaHandle,
}

impl DrawingIndicator {
    pub fn new(
        drawing_meta: DrawMetaHandle,
        drawing_in_progress: DrawingInProgressHandle,
        graphic_meta: GraphicMetaHandle,
    ) -> Self {
        Self {
            drawing_meta,
            drawing_in_progress,
            graphic_meta,
        }
    }

    pub fn show(self, ui: &mut Ui) {
        let current_mode = {
            let meta = self.drawing_meta.read();
            meta.mode
        };

        let (graphic_mode, graphic_label, pending, needed) = {
            let meta = self.graphic_meta.read();
            (
                meta.mode,
                meta.state.graphic.label(),
                meta.pending.len(),
                meta.state.graphic.min_points(),
            )
        };

        if current_mode == DrawingMode::None && graphic_mode == GraphicMode::None {
            return;
        }

        Window::new("Marker Indicator")
            .movable(true)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    #[cfg(target_os = "android")]
                    {
                        if current_mode != DrawingMode::None {
                            self.render_android(ui, current_mode);
                        }
                        if graphic_mode != GraphicMode::None {
                            self.render_android_graphic(ui, graphic_label, pending, needed);
                        }
                    }

                    #[cfg(not(target_os = "android"))]
                    {
                        if current_mode != DrawingMode::None {
                            self.render_desktop(ui, current_mode);
                        }
                        if graphic_mode != GraphicMode::None {
                            self.render_desktop_graphic(ui, graphic_label, pending, needed);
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

    #[cfg(target_os = "android")]
    fn render_android_graphic(&self, ui: &mut Ui, label: &str, pending: usize, needed: usize) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Graphic: {label}"));
                if ui.button("✕").clicked() {
                    let mut meta = self.graphic_meta.write();
                    meta.mode = GraphicMode::None;
                    meta.reset();
                }
            });
            ui.label(format!("Points: {pending} / {needed}"));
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

    #[cfg(not(target_os = "android"))]
    fn render_desktop_graphic(&self, ui: &mut Ui, label: &str, pending: usize, needed: usize) {
        ui.horizontal(|ui| {
            ui.label(format!("Graphic: {label}"));
            ui.separator();
            ui.label(format!("Points: {pending} / {needed}"));
            if ui.button("✕ Cancel").clicked() {
                let mut meta = self.graphic_meta.write();
                meta.mode = GraphicMode::None;
                meta.reset();
            }
        });
    }
}
