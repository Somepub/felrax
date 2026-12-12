pub(crate) use felrax_core::map::map_tiles_loading;
pub use felrax_core::map::tiles::{
    BaseTile, BrowserTileArchiveDescriptor, LocalTileFormat, LocalTileSource,
    apply_tile_cache_limit, restore_active_tile, select_local_tile, select_online_tile,
};

#[cfg(target_arch = "wasm32")]
pub use felrax_core::map::tiles::{MAX_BROWSER_MBTILES_BYTES, MAX_BROWSER_PMTILES_BYTES};

#[cfg(not(target_arch = "wasm32"))]
pub use felrax_core::map::tiles::{TileCacheStats, tile_cache_stats, tile_cache_stats_for_tile};

#[cfg(target_arch = "wasm32")]
pub(crate) use felrax_core::map::tiles::{
    validate_browser_pmtiles_header, validate_browser_tile_archive,
};

#[cfg(not(target_arch = "wasm32"))]
pub use felrax_core::map::source_import;
