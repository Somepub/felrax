use crate::util::tile_layer::BaseTile;
use eframe::egui::{Align2, Frame, Margin, Ui, Window};

pub struct TileSwitch<'a> {
    pub show_tiles_overlay: &'a mut bool,
    pub current: &'a mut BaseTile,
    pub on_change: &'a mut dyn FnMut(BaseTile),
}

impl<'a> TileSwitch<'a> {
    pub fn show(&mut self, ui: &Ui) {
        if *self.show_tiles_overlay {
            Window::new("Map Style")
                .title_bar(false)
                .resizable(false)
                .anchor(Align2::RIGHT_TOP, [0.0, 50.0])
                .show(ui.ctx(), |ui| {
                    if *self.show_tiles_overlay {
                        #[cfg(target_os = "android")]
                        {
                            ui.vertical(|ui| {
                                self.tiles_content(ui);
                            });
                        }

                        #[cfg(not(target_os = "android"))]
                        {
                            ui.horizontal(|ui| {
                                self.tiles_content(ui);
                            });
                        }
                    }
                });
        }
    }

    fn tiles_content(&mut self, ui: &mut Ui) {
        if ui.button("✕ Cancel").clicked() {
            *self.show_tiles_overlay = false;
        }

        ui.separator();

        for (label, tile) in [
            ("OSM", BaseTile::Osm),
            ("Streets", BaseTile::Streets),
            ("Winter", BaseTile::Winter),
            ("Satellite", BaseTile::Satellite),
            ("Hybrid", BaseTile::SatelliteHybrid),
            ("Topo", BaseTile::Topo),
        ] {
            if ui.selectable_label(*self.current == tile, label).clicked() {
                *self.current = tile;
                (self.on_change)(tile);
                *self.show_tiles_overlay = false;
            }
        }
    }
}
