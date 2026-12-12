//! Switch map tile sources and apply cache limits.

use felrax_core::profile::TileCacheLimit;

use super::app::FelraxUi;
use crate::map::{
    BaseTile, LocalTileSource, apply_tile_cache_limit as update_tile_cache_limit,
    select_local_tile, select_online_tile,
};
use crate::ui::panels::{ACTIVE_LOCAL_TILE_ID, TileSwitch};
use eframe::egui::{self, Id, Ui};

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
            match select_online_tile(
                &mut self.map_state,
                &self.profile_store,
                &self.tile_cache_dir,
                self.base_tile,
                self.active_local_tile.is_some(),
                tile,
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
            match select_local_tile(
                &mut self.map_state,
                &self.profile_store,
                self.base_tile,
                self.active_local_tile.is_some(),
                &source,
            ) {
                Ok(()) => {
                    ctx.data_mut(|data| data.remove::<String>(Id::unique("tiles_local_error")));
                    self.active_local_tile = Some(source.id.clone());
                    ctx.data_mut(|data| {
                        data.insert_temp(Id::unique(ACTIVE_LOCAL_TILE_ID), Some(source.id.clone()));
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
            let profile_store = self.profile_store.profile();
            let Some(profile) = profile_store.try_read() else {
                ctx.request_repaint_after(web_time::Duration::from_millis(50));
                return;
            };
            let interval = profile
                .settings
                .online_map_sources
                .iter()
                .find(|source| matches!(self.base_tile, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id))
                .map(|source| self.base_tile.refresh_interval_for(Some(source)))
                .unwrap_or_else(|| self.base_tile.refresh_interval());
            let limit = profile.settings.tile_cache_limit;
            drop(profile);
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
                self.apply_tile_cache_limit(limit);
            }
        }
    }

    pub(crate) fn apply_tile_cache_limit(&mut self, limit: TileCacheLimit) {
        if let Err(error) = update_tile_cache_limit(
            &mut self.map_state,
            &self.profile_store,
            &self.tile_cache_dir,
            self.base_tile,
            self.active_local_tile.is_some(),
            limit,
        ) {
            log::error!("Failed to apply tile cache limit: {error}");
        }
    }
}
