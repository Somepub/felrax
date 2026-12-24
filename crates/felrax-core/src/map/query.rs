//! Map object queries for the map model.

use crate::map::renderer::{LayerType, MapRenderer};
use galileo::Map;
use galileo_types::cartesian::Point2;

#[derive(Debug, Clone)]
pub struct FeatureHit {
    pub uid: String,
    pub layer: LayerType,
}

pub struct FeatureQuery;

impl FeatureQuery {
    pub fn features_at_position(
        map: &Map,
        renderer: &MapRenderer,
        position: Point2,
    ) -> Vec<FeatureHit> {
        let tolerance = map.view().resolution() * 7.0;
        let mut result = Vec::new();

        if let Some(layer) = renderer.layers.get_draw_layer() {
            let read = layer.read();

            for (id, _) in read.get_features_at(&position, tolerance) {
                if let Some(uid) = renderer
                    .registry
                    .uid_from_layer_feature_id(id, LayerType::Draw)
                {
                    result.push(FeatureHit {
                        uid,
                        layer: LayerType::Draw,
                    });
                }
            }
        }

        for (layer, kind) in [
            (
                renderer.layers.get_background_image_layer(),
                LayerType::BackgroundImage,
            ),
            (renderer.layers.get_marker_layer(), LayerType::Marker),
        ] {
            if let Some(layer) = layer {
                let read = layer.read();

                for (id, _) in read.get_features_at(&position, tolerance) {
                    if let Some(uid) = renderer.registry.uid_from_layer_feature_id(id, kind) {
                        result.push(FeatureHit { uid, layer: kind });
                    }
                }
            }
        }

        result
    }
}
