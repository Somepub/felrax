use eframe::egui::{Align2, Area, Frame, Id, Ui, Window};

use crate::{
    DrawingInProgressHandle,
    components::UiStateHandle,
    components::milsymbol::milgraphic_builder::GraphicSidc,
    components::milsymbol::milsymbol_builder::MilSymbolBuilder,
    overlay::drawing::{DrawMetaHandle, DrawingMode},
    overlay::marker::{MarkerMetaHandle, MarkerMode},
    overlay::milgraphic::{GraphicMetaHandle, GraphicMode},
};

pub struct FeatureSelectionPopup {
    menu_state: UiStateHandle,
    drawing_state: DrawMetaHandle,
    graphic_meta: GraphicMetaHandle,
}

impl FeatureSelectionPopup {
    pub fn new(
        menu_state: UiStateHandle,
        drawing_state: DrawMetaHandle,
        graphic_meta: GraphicMetaHandle,
    ) -> Self {
        Self {
            menu_state,
            drawing_state,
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
                            self.drawing_state.write().mode = DrawingMode::Rectangle;
                            self.menu_state.write().show_draw_selection = false;
                        }
                        if ui.button("Circle").clicked() {
                            self.drawing_state.write().mode = DrawingMode::Circle;
                            self.menu_state.write().show_draw_selection = false;
                        }
                    });

                    ui.separator();
                    ui.label("Tactical Graphics");

                    ui.horizontal_wrapped(|ui| {
                        for &g in GraphicSidc::ALL_LINES {
                            if ui.button(g.label()).clicked() {
                                let mut meta = self.graphic_meta.write();
                                meta.state.graphic = g;
                                meta.mode = GraphicMode::Placing;
                                meta.reset();
                                self.menu_state.write().show_draw_selection = false;
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        for &g in GraphicSidc::ALL_AREAS {
                            if ui.button(g.label()).clicked() {
                                let mut meta = self.graphic_meta.write();
                                meta.state.graphic = g;
                                meta.mode = GraphicMode::Placing;
                                meta.reset();
                                self.menu_state.write().show_draw_selection = false;
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        for &g in GraphicSidc::ALL_POINTS {
                            if ui.button(g.label()).clicked() {
                                let mut meta = self.graphic_meta.write();
                                meta.state.graphic = g;
                                meta.mode = GraphicMode::Placing;
                                meta.reset();
                                self.menu_state.write().show_draw_selection = false;
                            }
                        }
                    });
                });
            });
    }
}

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
                if ui.button("X").clicked() {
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
    fn render_desktop(&self, ui: &mut Ui, current_mode: DrawingMode) {
        ui.horizontal(|ui| {
            ui.label(format!("Drawing: {}", current_mode.as_str()));
            if ui.button("X Cancel").clicked() {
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
            if ui.button("X Cancel").clicked() {
                let mut meta = self.graphic_meta.write();
                meta.mode = GraphicMode::None;
                meta.reset();
            }
        });
    }
}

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
                            let mut color = self.marker_meta.read().color;
                            if ui.color_edit_button_srgba(&mut color).changed() {
                                self.marker_meta.write().color = color;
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
    marker_meta: MarkerMetaHandle,
}

impl MarkerSelectionPopup {
    pub fn new(menu_state: UiStateHandle, marker_meta: MarkerMetaHandle) -> Self {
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
