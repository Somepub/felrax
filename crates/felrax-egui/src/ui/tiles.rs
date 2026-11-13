//! Tiles handling for the Felrax UI.

use felrax_core::profile::TileCacheLimit;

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
            let custom = self.profile_store.profile().read().settings.online_map_sources.iter().find(|source| matches!(tile, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id)).cloned();
            let previous_layer_count = if self.active_local_tile.is_some() {
                1
            } else {
                self.base_tile.layer_count()
            };
            let cache_limit = self
                .profile_store
                .profile()
                .read()
                .settings
                .tile_cache_limit;
            match switch_base_layer(
                &mut self.map_state,
                tile,
                previous_layer_count,
                Some(self.tile_cache_dir.as_path()),
                cache_limit,
                custom.as_ref(),
            ) {
                Ok(tile) => {
                    ctx.data_mut(|data| data.remove::<String>(Id::unique("server_map_error")));
                    self.base_tile = tile;
                    self.active_local_tile = None;
                    ctx.data_mut(|data| {
                        data.insert_temp(Id::unique(ACTIVE_LOCAL_TILE_ID), None::<String>);
                        data.insert_temp(
                            Id::unique("online_tile_refresh"),
                            (tile, web_time::Instant::now()),
                        );
                    });
                    self.profile_store.edit(|profile| {
                        profile.settings.active_map_tile =
                            Some(MapTilePreference::Online(encode_base_tile(tile)));
                    });
                }
                Err(error) => {
                    log::error!("Failed to switch base layer: {error}");
                    ctx.data_mut(|data| {
                        data.insert_temp(Id::unique("server_map_error"), error.to_string());
                        data.insert_temp(Id::unique("tiles_panel_selected_tile"), self.base_tile);
                    });
                }
            }
        }

        let pending_local =
            ctx.data(|data| data.get_temp::<LocalTileSource>(Id::unique(PENDING_LOCAL_TILE_ID)));
        ctx.data_mut(|data| data.remove::<LocalTileSource>(Id::unique(PENDING_LOCAL_TILE_ID)));
        if let Some(source) = pending_local {
            let previous_layer_count = if self.active_local_tile.is_some() {
                1
            } else {
                self.base_tile.layer_count()
            };
            match switch_local_base_layer(&mut self.map_state, &source, previous_layer_count) {
                Ok(()) => {
                    ctx.data_mut(|data| data.remove::<String>(Id::unique("tiles_local_error")));
                    self.active_local_tile = Some(source.id.clone());
                    ctx.data_mut(|data| {
                        data.insert_temp(Id::unique(ACTIVE_LOCAL_TILE_ID), Some(source.id.clone()));
                    });
                    self.profile_store.edit(|profile| {
                        profile.settings.active_map_tile =
                            Some(MapTilePreference::Local(source.id));
                    });
                }
                Err(error) => {
                    log::error!("Failed to switch local base layer: {error}");
                    ctx.data_mut(|data| {
                        data.insert_temp(Id::unique("tiles_local_error"), error.to_string());
                        data.insert_temp(
                            Id::unique(ACTIVE_LOCAL_TILE_ID),
                            self.active_local_tile.clone(),
                        );
                    });
                }
            }
        }
        if self.active_local_tile.is_none() {
            let interval = self.profile_store.profile().read().settings.online_map_sources.iter().find(|source| matches!(self.base_tile, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id)).map(|source| std::time::Duration::from_secs(source.effective_cache_seconds())).unwrap_or_else(|| self.base_tile.refresh_interval());
            let refresh = ctx.data_mut(|data| {
                let id = Id::unique("online_tile_refresh");
                let previous = data.get_temp::<(BaseTile, web_time::Instant)>(id);
                if previous.is_some_and(|(tile, since)| {
                    tile == self.base_tile && since.elapsed() < interval
                }) {
                    return false;
                }
                data.insert_temp(id, (self.base_tile, web_time::Instant::now()));
                previous.is_some_and(|(tile, _)| tile == self.base_tile)
            });
            if refresh {
                let limit = self
                    .profile_store
                    .profile()
                    .read()
                    .settings
                    .tile_cache_limit;
                self.apply_tile_cache_limit(limit);
            }
        }
    }

    pub(crate) fn apply_tile_cache_limit(&mut self, limit: TileCacheLimit) {
        if self.active_local_tile.is_some() {
            return;
        }
        let custom = self.profile_store.profile().read().settings.online_map_sources.iter().find(|source| matches!(self.base_tile, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id)).cloned();
        let previous_layer_count = self.base_tile.layer_count();
        if let Err(error) = switch_base_layer(
            &mut self.map_state,
            self.base_tile,
            previous_layer_count,
            Some(self.tile_cache_dir.as_path()),
            limit,
            custom.as_ref(),
        ) {
            log::error!("Failed to apply tile cache limit: {error}");
        }
    }
}

pub(crate) fn encode_base_tile(tile: BaseTile) -> String {
    match tile {
        BaseTile::Custom(id) => return format!("custom:{id}"),
        BaseTile::CustomOverlay(id) => return format!("overlay:{id}"),
        _ => {}
    }
    serde_json::to_value(tile)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(crate) fn decode_base_tile(tile: &str) -> Option<BaseTile> {
    if let Some(id) = tile.strip_prefix("custom:") {
        return id.parse().ok().map(BaseTile::Custom);
    }
    if let Some(id) = tile.strip_prefix("overlay:") {
        return id.parse().ok().map(BaseTile::CustomOverlay);
    }
    serde_json::from_value(serde_json::Value::String(tile.to_owned())).ok()
}
