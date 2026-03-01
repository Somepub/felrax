use eframe::egui::{Align2, Area, Frame, Id, Ui};

use crate::{
    components::UiStateHandle,
    components::milgraphic_builder::GraphicSidc,
    overlay::drawing::{DrawMetaHandle, DrawingMode},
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
                        if ui.button("✕ Cancel").clicked() {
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
