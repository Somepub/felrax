use eframe::egui::{Align2, Area, Frame, Id, Ui, Window};
use felrax_core::{
    map::handler::{
        drawing::{DrawMode, DrawingStateHandle},
        marker::{MarkerMode, MarkerStateHandle},
        milgraphic::{GraphicMetaHandle, GraphicMode},
    },
    milgraphics::GraphicSidc,
};

use crate::components::{UiStateHandle, milsymbol::MilSymbolBuilder};

pub struct FeatureSelectionPopup {
    menu_state: UiStateHandle,
    drawing: DrawingStateHandle,
    graphic_meta: GraphicMetaHandle,
}

impl FeatureSelectionPopup {
    pub fn new(
        menu_state: UiStateHandle,
        drawing: DrawingStateHandle,
        graphic_meta: GraphicMetaHandle,
    ) -> Self {
        Self {
            menu_state,
            drawing,
            graphic_meta,
        }
    }

    pub fn show(self, ui: &mut Ui) {
        if !self.menu_state.read().show_draw_selection {
            return;
        }

        Area::new(Id::new("draw_indicator"))
            .movable(true)
            .default_width(150.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("X Cancel").clicked() {
                            self.menu_state.write().show_draw_selection = false;
                        }

                        ui.separator();

                        if ui.button("Rectangle").clicked() {
                            self.drawing.write().start(DrawMode::Rectangle);
                            self.menu_state.write().show_draw_selection = false;
                        }

                        if ui.button("Circle").clicked() {
                            self.drawing.write().start(DrawMode::Circle);
                            self.menu_state.write().show_draw_selection = false;
                        }
                    });

                    ui.separator();
                    ui.label("Tactical Graphics");

                    ui.horizontal_wrapped(|ui| {
                        for &g in GraphicSidc::ALL_LINES {
                            if ui.button(g.label()).clicked() {
                                self.select_graphic(g);
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        for &g in GraphicSidc::ALL_AREAS {
                            if ui.button(g.label()).clicked() {
                                self.select_graphic(g);
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        for &g in GraphicSidc::ALL_POINTS {
                            if ui.button(g.label()).clicked() {
                                self.select_graphic(g);
                            }
                        }
                    });
                });
            });
    }

    fn select_graphic(&self, graphic: GraphicSidc) {
        let mut meta = self.graphic_meta.write();

        meta.reset();
        meta.state.graphic = graphic;
        meta.mode = GraphicMode::Placing;

        self.menu_state.write().show_draw_selection = false;
    }
}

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
