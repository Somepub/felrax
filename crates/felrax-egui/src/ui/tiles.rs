use super::app::FelraxUi;
use crate::map::{BaseTile, LocalTileSource, switch_base_layer, switch_local_base_layer};
use crate::ui::panels::{ACTIVE_LOCAL_TILE_ID, TileSwitch};
use eframe::egui::{self, Id, Ui};
use felrax_core::profile::MapTilePreference;

const PENDING_ONLINE_TILE_ID: &str = "tiles_pending_online";
const PENDING_LOCAL_TILE_ID: &str = "tiles_pending_local";

impl FelraxUi {
    pub(crate) fn show_tile_switch(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_tiles_overlay {
            return;
        }

        let menu_state = self.menu_state.clone();
        let current = self.base_tile;
        let current_local = self.active_local_tile.clone();
        let tile_cache_dir = self.tile_cache_dir.clone();

        let online_ctx = ui.ctx().clone();
        let local_ctx = ui.ctx().clone();

        TileSwitch {
            menu_state,
            profile_store: self.profile_store.clone(),
            current,
            current_local: current_local.as_deref(),
            tile_cache_dir: Some(tile_cache_dir.clone()),
            on_change: |tile| {
                online_ctx.data_mut(|data| {
                    data.insert_temp(Id::unique(PENDING_ONLINE_TILE_ID), tile);
                });
                online_ctx.request_repaint();
            },
            on_local_change: |source| {
                local_ctx.data_mut(|data| {
                    data.insert_temp(Id::unique(PENDING_LOCAL_TILE_ID), source.clone());
                });
                local_ctx.request_repaint();
                Ok(())
            },
        }
        .show(ui);
    }

    pub(crate) fn apply_pending_tile_changes(&mut self, ctx: &egui::Context) {
        let pending_online =
            ctx.data(|data| data.get_temp::<BaseTile>(Id::unique(PENDING_ONLINE_TILE_ID)));
        ctx.data_mut(|data| data.remove::<BaseTile>(Id::unique(PENDING_ONLINE_TILE_ID)));
        if let Some(tile) = pending_online {
            let cache_limit = self
                .profile_store
                .profile()
                .read()
                .settings
                .tile_cache_limit;
            match switch_base_layer(
                &mut self.map_state,
                tile,
                Some(self.tile_cache_dir.as_path()),
                cache_limit,
            ) {
                Ok(tile) => {
                    self.base_tile = tile;
                    self.active_local_tile = None;
                    ctx.data_mut(|data| {
                        data.insert_temp(Id::unique(ACTIVE_LOCAL_TILE_ID), None::<String>);
                    });
                    self.profile_store.edit(|profile| {
                        profile.settings.active_map_tile =
                            Some(MapTilePreference::Online(encode_base_tile(tile)));
                    });
                }
                Err(error) => log::error!("Failed to switch base layer: {error}"),
            }
        }

        let pending_local =
            ctx.data(|data| data.get_temp::<LocalTileSource>(Id::unique(PENDING_LOCAL_TILE_ID)));
        ctx.data_mut(|data| data.remove::<LocalTileSource>(Id::unique(PENDING_LOCAL_TILE_ID)));
        if let Some(source) = pending_local {
            match switch_local_base_layer(&mut self.map_state, &source) {
                Ok(()) => {
                    self.active_local_tile = Some(source.id.clone());
                    ctx.data_mut(|data| {
                        data.insert_temp(Id::unique(ACTIVE_LOCAL_TILE_ID), Some(source.id.clone()));
                    });
                    self.profile_store.edit(|profile| {
                        profile.settings.active_map_tile =
                            Some(MapTilePreference::Local(source.id));
                    });
                }
                Err(error) => log::error!("Failed to switch local base layer: {error}"),
            }
        }
    }

    pub(crate) fn apply_tile_cache_limit(&mut self, limit: felrax_core::profile::TileCacheLimit) {
        if self.active_local_tile.is_some() {
            return;
        }
        if let Err(error) = switch_base_layer(
            &mut self.map_state,
            self.base_tile,
            Some(self.tile_cache_dir.as_path()),
            limit,
        ) {
            log::error!("Failed to apply tile cache limit: {error}");
        }
    }
}

pub(crate) fn encode_base_tile(tile: BaseTile) -> String {
    serde_json::to_value(tile)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(crate) fn decode_base_tile(tile: &str) -> Option<BaseTile> {
    serde_json::from_value(serde_json::Value::String(tile.to_owned())).ok()
}
