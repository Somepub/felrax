use crate::profile::{LocalTileSource, MapTilePreference, ProfileStoreHandle, TileCacheLimit};
use galileo_egui::EguiMapState;
use std::path::Path;

use super::{BaseTile, switch_base_layer, switch_local_base_layer};

pub struct ActiveTileSelection {
    pub base: BaseTile,
    pub local_id: Option<String>,
}

pub fn restore_active_tile(
    map_state: &mut EguiMapState,
    profile_store: &ProfileStoreHandle,
    tile_cache_dir: &Path,
    local_sources: &[LocalTileSource],
    fallback_local_id: Option<String>,
) -> (ActiveTileSelection, Option<String>) {
    let profile = profile_store.profile();
    let profile = profile.read();
    let saved = profile.settings.active_map_tile.clone();
    let cache_limit = profile.settings.tile_cache_limit;
    let custom_sources = profile.settings.online_map_sources.clone();
    drop(profile);

    let mut base = match saved.as_ref() {
        Some(MapTilePreference::Online(key)) => BaseTile::from_preference_key(key),
        _ => None,
    }
    .unwrap_or_default();
    let mut local_id = match saved.as_ref() {
        Some(MapTilePreference::Local(id)) => Some(id.clone()),
        _ if saved.is_none() => fallback_local_id,
        _ => None,
    };

    let local_source = local_id
        .as_deref()
        .and_then(|id| local_sources.iter().find(|source| source.id == id));
    if let Some(source) = local_source {
        match switch_local_base_layer(map_state, source, 1) {
            Ok(()) => {
                let normalized = MapTilePreference::Local(source.id.clone());
                if saved.as_ref() != Some(&normalized) {
                    profile_store.edit(|profile| {
                        profile.settings.active_map_tile = Some(normalized);
                    });
                }
                return (ActiveTileSelection { base, local_id }, None);
            }
            Err(error) => {
                local_id = None;
                let message = error.to_string();
                base = BaseTile::default();
                let _ =
                    switch_base_layer(map_state, base, 1, Some(tile_cache_dir), cache_limit, None);
                profile_store.edit(|profile| {
                    profile.settings.active_map_tile =
                        Some(MapTilePreference::Online(base.preference_key()));
                });
                return (ActiveTileSelection { base, local_id }, Some(message));
            }
        }
    }

    local_id = None;
    let custom = custom_sources
        .iter()
        .find(|source| matches!(base, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id));
    if let Some(source) = custom {
        base = if source.overlay {
            BaseTile::CustomOverlay(source.id)
        } else {
            BaseTile::Custom(source.id)
        };
    } else if matches!(base, BaseTile::Custom(_) | BaseTile::CustomOverlay(_)) {
        base = BaseTile::default();
    }

    let custom = custom_sources
        .iter()
        .find(|source| matches!(base, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id));
    let error = switch_base_layer(
        map_state,
        base,
        1,
        Some(tile_cache_dir),
        cache_limit,
        custom,
    )
    .err()
    .map(|error| {
        base = BaseTile::default();
        let _ = switch_base_layer(map_state, base, 1, Some(tile_cache_dir), cache_limit, None);
        error.to_string()
    });
    if error.is_some() {
        local_id = None;
    }
    let normalized = local_id
        .clone()
        .map(MapTilePreference::Local)
        .unwrap_or_else(|| MapTilePreference::Online(base.preference_key()));
    if saved.as_ref() != Some(&normalized) {
        profile_store.edit(|profile| profile.settings.active_map_tile = Some(normalized));
    }
    (ActiveTileSelection { base, local_id }, error)
}

pub fn select_online_tile(
    map_state: &mut EguiMapState,
    profile_store: &ProfileStoreHandle,
    tile_cache_dir: &Path,
    current_base: BaseTile,
    has_local_tile: bool,
    tile: BaseTile,
) -> Result<BaseTile, String> {
    let profile = profile_store.profile();
    let profile = profile.read();
    let cache_limit = profile.settings.tile_cache_limit;
    let custom = profile
        .settings
        .online_map_sources
        .iter()
        .find(|source| matches!(tile, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id))
        .cloned();
    drop(profile);

    let previous_layer_count = if has_local_tile {
        1
    } else {
        current_base.layer_count()
    };
    let selected = switch_base_layer(
        map_state,
        tile,
        previous_layer_count,
        Some(tile_cache_dir),
        cache_limit,
        custom.as_ref(),
    )
    .map_err(|error| error.to_string())?;
    profile_store.edit(|profile| {
        profile.settings.active_map_tile =
            Some(MapTilePreference::Online(selected.preference_key()));
    });
    Ok(selected)
}

pub fn select_local_tile(
    map_state: &mut EguiMapState,
    profile_store: &ProfileStoreHandle,
    current_base: BaseTile,
    has_local_tile: bool,
    source: &LocalTileSource,
) -> Result<(), String> {
    let previous_layer_count = if has_local_tile {
        1
    } else {
        current_base.layer_count()
    };
    switch_local_base_layer(map_state, source, previous_layer_count)
        .map_err(|error| error.to_string())?;
    profile_store.edit(|profile| {
        profile.settings.active_map_tile = Some(MapTilePreference::Local(source.id.clone()));
    });
    Ok(())
}

pub fn apply_tile_cache_limit(
    map_state: &mut EguiMapState,
    profile_store: &ProfileStoreHandle,
    tile_cache_dir: &Path,
    base: BaseTile,
    has_local_tile: bool,
    limit: TileCacheLimit,
) -> Result<(), String> {
    if has_local_tile {
        return Ok(());
    }
    let custom = profile_store
        .profile()
        .read()
        .settings
        .online_map_sources
        .iter()
        .find(|source| matches!(base, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id))
        .cloned();
    switch_base_layer(
        map_state,
        base,
        base.layer_count(),
        Some(tile_cache_dir),
        limit,
        custom.as_ref(),
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}
