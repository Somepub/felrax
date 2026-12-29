use galileo::{
    Map,
    decoded_image::DecodedImage,
    error::GalileoError,
    layer::{RasterTileLayer, raster_tile_layer::RasterTileSource},
    tile_schema::{TileIndex, WrappingTileIndex},
};
use galileo_types::cartesian::{Rect, Size};
use parking_lot::Mutex;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::OnceCell;

type TileCell = Arc<OnceCell<Arc<DecodedImage>>>;

pub(super) struct ImagerySource {
    source: RasterTileSource,
    parents: Mutex<HashMap<TileIndex, TileCell>>,
    overlay: bool,
}

pub(super) struct Texture {
    pub image: Arc<DecodedImage>,
    pub region: [f32; 4],
}

pub(super) fn selected_source(map: &Map) -> Option<Arc<ImagerySource>> {
    let vector_first = map
        .layers()
        .iter()
        .next()
        .is_some_and(|layer| layer.as_any().is::<galileo::layer::VectorTileLayer>());
    map.layers().iter().find_map(|layer| {
        layer
            .as_any()
            .downcast_ref::<RasterTileLayer>()
            .map(|layer| {
                Arc::new(ImagerySource {
                    source: layer.tile_source(),
                    parents: Mutex::default(),
                    overlay: vector_first,
                })
            })
    })
}

pub(super) fn vector_base(map: &Map) -> bool {
    let mut raster = false;
    let mut vector = false;
    for layer in map.layers().iter().take_while(|layer| {
        layer.as_any().is::<RasterTileLayer>()
            || layer.as_any().is::<galileo::layer::VectorTileLayer>()
    }) {
        raster |= layer.as_any().is::<RasterTileLayer>();
        vector |= layer.as_any().is::<galileo::layer::VectorTileLayer>();
    }
    vector && !raster
}

pub(super) async fn load(
    source: Option<&ImagerySource>,
    index: TileIndex,
    bounds: Rect,
) -> Result<Texture, String> {
    let Some(source) = source else {
        return neutral();
    };
    let missing = || {
        if source.overlay {
            transparent()
        } else {
            neutral()
        }
    };
    let schema = source.source.schema();
    let Some(level) = schema
        .lods()
        .map(|(z, _)| z)
        .filter(|z| *z <= index.z)
        .max()
    else {
        return missing();
    };
    let shift = index.z - level;
    if shift > 20 || index.x < 0 || index.y < 0 {
        return missing();
    }
    let parent = TileIndex::new(index.x >> shift, index.y >> shift, level);
    let Some(parent_bounds) =
        schema.tile_bbox(WrappingTileIndex::new(parent.x, parent.y, parent.z))
    else {
        return missing();
    };
    let Some(region) = texture_region(parent_bounds, bounds) else {
        return missing();
    };
    let image = if shift == 0 {
        source.source.load(parent).await
    } else {
        source.load_parent(parent).await
    };
    match image {
        Ok(image) => Ok(Texture { image, region }),
        Err(GalileoError::NotFound) => missing(),
        Err(error) => Err(error.to_string()),
    }
}

impl ImagerySource {
    async fn load_parent(&self, index: TileIndex) -> Result<Arc<DecodedImage>, GalileoError> {
        let cell = {
            let mut parents = self.parents.lock();
            if parents.len() >= 32
                && !parents.contains_key(&index)
                && let Some(old) = parents
                    .iter()
                    .find(|(_, cell)| cell.get().is_some() || Arc::strong_count(cell) == 1)
                    .map(|(key, _)| *key)
            {
                parents.remove(&old);
            }
            if parents.len() >= 32 && !parents.contains_key(&index) {
                Arc::new(OnceCell::new())
            } else {
                parents
                    .entry(index)
                    .or_insert_with(|| Arc::new(OnceCell::new()))
                    .clone()
            }
        };
        cell.get_or_try_init(|| self.source.load(index))
            .await
            .cloned()
    }
}

fn neutral() -> Result<Texture, String> {
    solid([173, 184, 164, 255])
}

fn transparent() -> Result<Texture, String> {
    solid([0, 0, 0, 0])
}

fn solid(pixel: [u8; 4]) -> Result<Texture, String> {
    let image = DecodedImage::from_raw(pixel.to_vec(), Size::new(1, 1))
        .map(Arc::new)
        .map_err(|error| error.to_string())?;
    Ok(Texture {
        image,
        region: [0.0, 0.0, 1.0, 1.0],
    })
}

fn texture_region(parent: Rect, child: Rect) -> Option<[f32; 4]> {
    if parent.width() <= 0.0
        || parent.height() <= 0.0
        || child.x_min() < parent.x_min() - 0.01
        || child.x_max() > parent.x_max() + 0.01
        || child.y_min() < parent.y_min() - 0.01
        || child.y_max() > parent.y_max() + 0.01
    {
        return None;
    }
    let u = |x: f64| ((x - parent.x_min()) / parent.width()).clamp(0.0, 1.0) as f32;
    let v = |y: f64| ((parent.y_max() - y) / parent.height()).clamp(0.0, 1.0) as f32;
    Some([
        u(child.x_min()),
        v(child.y_max()),
        u(child.x_max()),
        v(child.y_min()),
    ])
}

#[cfg(test)]
mod tests {
    use super::{ImagerySource, load, texture_region};
    use galileo::{
        decoded_image::DecodedImage,
        error::GalileoError,
        layer::raster_tile_layer::{RasterTileLayerBuilder, RasterTileLoader},
        tile_schema::{TileIndex, TileSchemaBuilder},
    };
    use galileo_types::cartesian::{Rect, Size};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct Loader(Arc<AtomicUsize>);

    #[async_trait::async_trait]
    impl RasterTileLoader for Loader {
        async fn load(&self, _: TileIndex) -> Result<DecodedImage, GalileoError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            DecodedImage::from_raw(vec![1, 2, 3, 255], Size::new(1, 1))
        }
    }

    #[tokio::test]
    async fn concurrent_children_share_the_parent_image() {
        let count = Arc::new(AtomicUsize::new(0));
        let layer = RasterTileLayerBuilder::new_with_loader(Loader(count.clone()))
            .with_tile_schema(TileSchemaBuilder::web_mercator(0..=9).build().unwrap())
            .build()
            .unwrap();
        let source = ImagerySource {
            source: layer.tile_source(),
            parents: Default::default(),
            overlay: false,
        };
        let schema = TileSchemaBuilder::web_mercator(14..=14).build().unwrap();
        let a = TileIndex::new(9318, 4808, 14);
        let b = TileIndex::new(9319, 4808, 14);
        let bounds = |index: TileIndex| schema.tile_bbox(index.into_wrapping()).unwrap();
        let (a, b) = tokio::join!(
            load(Some(&source), a, bounds(a)),
            load(Some(&source), b, bounds(b))
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        assert!(Arc::ptr_eq(&a.image, &b.image));
        assert_ne!(a.region, b.region);
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn selects_north_east_texture_quadrant() {
        let parent = Rect::new(0.0, 0.0, 2.0, 2.0);
        assert_eq!(
            texture_region(parent, Rect::new(1.0, 1.0, 2.0, 2.0)),
            Some([0.5, 0.0, 1.0, 0.5])
        );
        assert_eq!(texture_region(parent, Rect::new(1.0, 1.0, 3.0, 2.0)), None);
    }
}
