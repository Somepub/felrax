use galileo::Map;
use galileo::layer::FeatureId;

use crate::overlay::layer::LayerManager;
use crate::overlay::{LayerType, ShapeFeature};

pub fn add_shape(
    layer_manager: &LayerManager,
    map: &mut Map,
    kind: LayerType,
    feature: ShapeFeature,
) -> FeatureId {
    let layer = match kind {
        LayerType::Marker => layer_manager.set_marker_layer(map),
        LayerType::Draw => layer_manager.set_draw_layer(map),
    };

    let id = {
        let mut l = layer.write();
        l.features_mut().add(feature)
    };

    layer.read().update_feature(id);
    id
}

pub fn remove_shape(layer_manager: &LayerManager, map: &mut Map, kind: LayerType, id: FeatureId) {
    let layer = match kind {
        LayerType::Marker => layer_manager.set_marker_layer(map),
        LayerType::Draw => layer_manager.set_draw_layer(map),
    };

    let mut l = layer.write();
    l.features_mut().remove(id);
}
