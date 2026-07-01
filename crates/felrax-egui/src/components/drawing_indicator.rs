use eframe::egui::{Frame, Ui, Window};
use felrax_core::map::handler::{
    drawing::{DrawMode, DrawingStateHandle},
    milgraphic::{GraphicMetaHandle, GraphicMode},
};

pub struct DrawingIndicator {
    drawing: DrawingStateHandle,
    graphic_meta: GraphicMetaHandle,
}

impl DrawingIndicator {
    pub fn new(drawing: DrawingStateHandle, graphic_meta: GraphicMetaHandle) -> Self {
        Self {
            drawing,
            graphic_meta,
        }
    }

    pub fn show(self, ui: &mut Ui) {
        let current_mode = {
            let drawing = self.drawing.read();
            drawing.mode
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

        if current_mode == DrawMode::None && graphic_mode == GraphicMode::None {
            return;
        }

        Window::new("Drawing Indicator")
            .movable(true)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    #[cfg(target_os = "android")]
                    {
                        if current_mode != DrawMode::None {
                            self.render_android(ui, current_mode);
                        }
                        if graphic_mode != GraphicMode::None {
                            self.render_android_graphic(ui, graphic_label, pending, needed);
                        }
                    }

                    #[cfg(not(target_os = "android"))]
                    {
                        if current_mode != DrawMode::None {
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
    fn render_android(&self, ui: &mut Ui, current_mode: DrawMode) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Drawing: {}", current_mode.as_str()));

                if ui.button("X").clicked() {
                    self.drawing.write().cancel();
                }
            });

            ui.horizontal(|ui| {
                ui.label("Color:");

                let mut color = {
                    let drawing = self.drawing.read();
                    drawing.style.color
                };

                if ui.color_edit_button_srgba(&mut color).changed() {
                    self.drawing.write().style.color = color;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Fill:");

                let mut fill = {
                    let drawing = self.drawing.read();
                    drawing.style.fill
                };

                if ui.checkbox(&mut fill, "").changed() {
                    self.drawing.write().style.fill = fill;
                }
            });
        });
    }

    #[cfg(target_os = "android")]
    fn render_android_graphic(&self, ui: &mut Ui, label: &str, pending: usize, needed: usize) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Graphic: {label}"));

                if ui.button("X").clicked() {
                    let mut meta = self.graphic_meta.write();
                    meta.mode = GraphicMode::None;
                    meta.reset();
                }
            });

            ui.label(format!("Points: {pending} / {needed}"));
        });
    }

    #[cfg(not(target_os = "android"))]
    fn render_desktop(&self, ui: &mut Ui, current_mode: DrawMode) {
        ui.horizontal(|ui| {
            ui.label(format!("Drawing: {}", current_mode.as_str()));

            if ui.button("X Cancel").clicked() {
                self.drawing.write().cancel();
            }

            ui.separator();

            ui.label("Color:");

            let mut color = {
                let drawing = self.drawing.read();
                drawing.style.color
            };

            if ui.color_edit_button_srgba(&mut color).changed() {
                self.drawing.write().style.color = color;
            }

            ui.label("Fill:");

            let mut fill = {
                let drawing = self.drawing.read();
                drawing.style.fill
            };

            if ui.checkbox(&mut fill, "").changed() {
                self.drawing.write().style.fill = fill;
            }
        });
    }

    #[cfg(not(target_os = "android"))]
    fn render_desktop_graphic(&self, ui: &mut Ui, label: &str, pending: usize, needed: usize) {
        ui.horizontal(|ui| {
            ui.label(format!("Graphic: {label}"));
            ui.separator();
            ui.label(format!("Points: {pending} / {needed}"));

            if ui.button("X Cancel").clicked() {
                let mut meta = self.graphic_meta.write();
                meta.mode = GraphicMode::None;
                meta.reset();
            }
        });
    }
}
