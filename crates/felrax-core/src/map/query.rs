use crate::map::renderer::{MapRenderer, shape::LayerType};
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
                if let Some(uid) = renderer.registry.uid_from_feature_id(id) {
                    result.push(FeatureHit {
                        uid,
                        layer: LayerType::Draw,
                    });
                }
            }
        }

        if let Some(layer) = renderer.layers.get_marker_layer() {
            let read = layer.read();

            for (id, _) in read.get_features_at(&position, tolerance) {
                if let Some(uid) = renderer.registry.uid_from_feature_id(id) {
                    result.push(FeatureHit {
                        uid,
                        layer: LayerType::Marker,
                    });
                }
            }
        }

        result
    }
}
