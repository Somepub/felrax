//! Map state, interaction, persistence, and rendering.

mod tiles;

pub use tiles::{
    BaseTile, LocalTileFormat, LocalTileSource, switch_base_layer, switch_local_base_layer,
};
#[cfg(not(target_arch = "wasm32"))]
pub use tiles::{TileCacheStats, tile_cache_stats, tile_cache_stats_for_tile};
#[cfg(target_arch = "wasm32")]
pub(crate) use tiles::{validate_browser_pmtiles_header, validate_browser_tile_archive};

#[cfg(not(target_arch = "wasm32"))]
pub mod source_import;

#[cfg(not(target_arch = "wasm32"))]
mod vector_tiles;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn map_tiles_loading() -> bool {
    vector_tiles::is_busy()
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn map_tiles_loading() -> bool {
    false
}
