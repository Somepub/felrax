//! Registry handling for map renderer.

use crate::map::renderer::shape::LayerType;
use ahash::{HashMap, HashMapExt as _};
use galileo::layer::FeatureId;

#[derive(Debug, Clone)]
pub struct RenderedFeature {
    pub uid: String,
    pub layer: LayerType,
    pub feature_id: FeatureId,
}

#[derive(Default)]
pub struct FeatureRegistry {
    features: HashMap<String, RenderedFeature>,
}

impl FeatureRegistry {
    pub fn new() -> Self {
        Self {
            features: HashMap::new(),
        }
    }

    pub fn insert(&mut self, uid: String, layer: LayerType, feature_id: FeatureId) {
        self.features.insert(
            uid.clone(),
            RenderedFeature {
                uid,
                layer,
                feature_id,
            },
        );
    }

    pub fn remove(&mut self, uid: &str) -> Option<RenderedFeature> {
        self.features.remove(uid)
    }

    pub fn get(&self, uid: &str) -> Option<&RenderedFeature> {
        self.features.get(uid)
    }

    pub fn all(&self) -> impl Iterator<Item = &RenderedFeature> {
        self.features.values()
    }

    pub fn uid_from_feature_id(&self, feature_id: FeatureId) -> Option<String> {
        self.features.values().find_map(|f| {
            if f.feature_id == feature_id {
                Some(f.uid.clone())
            } else {
                None
            }
        })
    }

    pub fn uid_from_layer_feature_id(
        &self,
        feature_id: FeatureId,
        layer: LayerType,
    ) -> Option<String> {
        self.features.values().find_map(|feature| {
            (feature.feature_id == feature_id && feature.layer == layer)
                .then(|| feature.uid.clone())
        })
    }
}
