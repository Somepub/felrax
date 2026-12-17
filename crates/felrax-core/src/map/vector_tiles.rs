//! Vector tile processing for map rendering.

use galileo::layer::vector_tile_layer::{
    style::VectorTileStyle,
    tile_provider::{
        VtStyleId,
        processor::{TileProcessingError, VectorTileProcessor},
    },
};
use galileo::platform::native::vt_processor::ThreadVtProcessor;
use galileo::render::render_bundle::RenderBundle;
use galileo::tile_schema::TileIndex;
use galileo_mvt::{MvtTile, MvtValue};
use std::sync::{Arc, LazyLock};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

static PENDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(target_os = "android")]
const MAX_TILE_WORKERS: usize = 2;
#[cfg(not(target_os = "android"))]
const MAX_TILE_WORKERS: usize = 4;

pub(super) struct TileWork;
impl TileWork {
    pub(super) fn new() -> Self {
        PENDING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self
    }
}
impl Drop for TileWork {
    fn drop(&mut self) {
        PENDING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}
pub(super) fn is_busy() -> bool {
    PENDING.load(std::sync::atomic::Ordering::Relaxed) > 0
}

static WORKERS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| {
    let count = std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1).clamp(1, MAX_TILE_WORKERS))
        .unwrap_or(1);
    Arc::new(Semaphore::new(count))
});

pub(super) async fn worker_permit() -> Result<OwnedSemaphorePermit, TileProcessingError> {
    WORKERS
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| TileProcessingError::Internal)
}

pub(super) struct MapTileProcessor(Arc<ThreadVtProcessor>);
impl MapTileProcessor {
    pub(super) fn new(schema: galileo::TileSchema) -> Self {
        Self(Arc::new(ThreadVtProcessor::new(schema)))
    }
}

#[async_trait::async_trait]
impl VectorTileProcessor for MapTileProcessor {
    fn has_style(&self, id: VtStyleId) -> bool {
        self.0.has_style(id)
    }
    fn get_style(&self, id: VtStyleId) -> Option<Arc<VectorTileStyle>> {
        self.0.get_style(id)
    }
    fn add_style(&self, id: VtStyleId, style: VectorTileStyle) {
        self.0.add_style(id, style);
    }
    fn drop_style(&self, id: VtStyleId) {
        self.0.drop_style(id);
    }
    async fn process_tile(
        &self,
        tile: Arc<MvtTile>,
        index: TileIndex,
        id: VtStyleId,
    ) -> Result<RenderBundle, TileProcessingError> {
        let _work = TileWork::new();
        let permit = worker_permit().await?;
        let processor = self.0.clone();
        // Keep the CPU permit until the blocking processor finishes, even if its
        // viewport request is cancelled while that work is already running.
        tokio::spawn(async move {
            let _permit = permit;
            processor.process_tile(tile, index, id).await
        })
        .await
        .map_err(|_| TileProcessingError::Internal)?
    }
}

fn place_zoom(class: &str) -> u32 {
    match class {
        "continent" | "country" => 0,
        "state" | "province" => 4,
        "city" => 5,
        "town" => 8,
        "village" => 11,
        "suburb" | "quarter" => 12,
        _ => 14,
    }
}

pub(super) fn prepare_map_data(tile: &mut MvtTile, zoom: u32) {
    tile.layers.retain(|layer| match layer.name.as_str() {
        "landcover" | "water" | "boundary" | "waterway" | "transportation" | "place" => true,
        "landuse" => zoom >= 8,
        "building" => zoom >= 14,
        _ => false,
    });
    for layer in &mut tile.layers {
        if layer.name == "place" {
            layer.features.retain(|f| match f.properties.get("class") {
                Some(MvtValue::String(class)) => zoom >= place_zoom(class),
                _ => false,
            });
            layer.features.sort_by_key(|f| {
                let minimum = match f.properties.get("class") {
                    Some(MvtValue::String(class)) => place_zoom(class),
                    _ => 14,
                };
                let rank = f
                    .properties
                    .get("rank")
                    .and_then(MvtValue::as_f64)
                    .unwrap_or(100.0) as u32;
                (minimum, rank)
            });
            layer.features.truncate(if zoom < 5 {
                24
            } else if zoom < 10 {
                48
            } else {
                64
            });
        } else if layer.name == "transportation" && zoom < 8 {
            layer.features.retain(|f| match f.properties.get("class") {
                Some(MvtValue::String(class)) => {
                    matches!(class.as_str(), "motorway" | "trunk" | "primary")
                        || (zoom >= 6 && matches!(class.as_str(), "secondary" | "tertiary"))
                }
                _ => false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MvtTile, MvtValue, prepare_map_data};
    #[test]
    fn zoomed_out_map_has_a_bounded_set_of_major_labels() {
        let feature = |class: &str| galileo_mvt::MvtFeature {
            id: None,
            properties: [("class".into(), MvtValue::String(class.into()))].into(),
            geometry: galileo_mvt::MvtGeometry::Point(vec![]),
        };
        let mut tile = MvtTile {
            layers: vec![galileo_mvt::MvtLayer {
                name: "place".into(),
                features: (0..200)
                    .map(|_| feature("country"))
                    .chain((0..200).map(|_| feature("village")))
                    .collect(),
                properties: vec![],
                size: 4096,
            }],
        };
        prepare_map_data(&mut tile, 2);
        assert_eq!(tile.layers[0].features.len(), 24);
        assert!(
            tile.layers[0]
                .features
                .iter()
                .all(|f| f.properties["class"].eq_str("country"))
        );
    }
}
