mod tiles;

pub use tiles::{
    BaseTile, LocalTileFormat, LocalTileSource, switch_base_layer, switch_local_base_layer,
};
#[cfg(not(target_arch = "wasm32"))]
pub use tiles::{TileCacheStats, tile_cache_stats, tile_cache_stats_for_tile};
