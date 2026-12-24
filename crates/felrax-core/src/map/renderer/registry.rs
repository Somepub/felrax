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
    uids_by_layer_feature: HashMap<(LayerType, FeatureId), String>,
}

impl FeatureRegistry {
    pub fn new() -> Self {
        Self {
            features: HashMap::new(),
            uids_by_layer_feature: HashMap::new(),
        }
    }

    pub fn insert(&mut self, uid: String, layer: LayerType, feature_id: FeatureId) {
        if let Some(previous) = self.features.remove(&uid) {
            self.uids_by_layer_feature
                .remove(&(previous.layer, previous.feature_id));
        }
        self.uids_by_layer_feature
            .insert((layer, feature_id), uid.clone());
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
        let removed = self.features.remove(uid)?;
        let key = (removed.layer, removed.feature_id);
        if self
            .uids_by_layer_feature
            .get(&key)
            .is_some_and(|indexed_uid| indexed_uid == uid)
        {
            self.uids_by_layer_feature.remove(&key);
        }
        Some(removed)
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
        self.uids_by_layer_feature
            .get(&(layer, feature_id))
            .cloned()
    }
}
