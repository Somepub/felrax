use crate::{components::UiStateHandle, util::tile_layer::BaseTile};
use eframe::egui::{Align2, Ui, Window};

pub struct TileSwitch<F>
where
    F: FnMut(BaseTile),
{
    pub menu_state: UiStateHandle,
    pub current: BaseTile,
    pub on_change: F,
}

impl<F> TileSwitch<F>
where
    F: FnMut(BaseTile),
{
    pub fn show(&mut self, ui: &Ui) {
        if self.menu_state.read().show_tiles_overlay {
            Window::new("Tiles")
                .movable(true)
                .title_bar(true)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ui.ctx(), |ui| {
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
                });
        }
    }

    fn tiles_content(&mut self, ui: &mut Ui) {
        if ui.button("aoe* Cancel").clicked() {
            self.menu_state.write().show_tiles_overlay = false;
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
            if ui.selectable_label(self.current == tile, label).clicked() {
                self.current = tile;
                (self.on_change)(tile);
                self.menu_state.write().show_tiles_overlay = false;
            }
        }
    }
}
