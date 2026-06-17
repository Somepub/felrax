use std::collections::{HashMap, HashSet};

use galileo::layer::FeatureId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerType {
    Draw,
    Marker,
}

#[derive(Default)]
pub struct PluginFeatureIndex {
    pub by_uid: HashMap<String, (LayerType, FeatureId)>,
    pub by_feature_id: HashMap<FeatureId, String>,
    pub self_placed: HashSet<String>,
}

impl PluginFeatureIndex {
    pub fn insert(&mut self, uid: String, kind: LayerType, id: FeatureId) {
        self.by_uid.insert(uid.clone(), (kind, id));
        self.by_feature_id.insert(id, uid);
    }

    pub fn insert_self(&mut self, uid: String, kind: LayerType, id: FeatureId) {
        self.self_placed.insert(uid.clone());
        self.insert(uid, kind, id);
    }

    pub fn is_self_placed(&self, uid: &str) -> bool {
        self.self_placed.contains(uid)
    }

    pub fn remove_by_uid(&mut self, uid: &str) -> Option<(LayerType, FeatureId)> {
        if let Some((kind, id)) = self.by_uid.remove(uid) {
            self.by_feature_id.remove(&id);
            self.self_placed.remove(uid);
            Some((kind, id))
        } else {
            None
        }
    }

    pub fn remove_by_feature_id(&mut self, fid: FeatureId) -> Option<String> {
        if let Some(uid) = self.by_feature_id.remove(&fid) {
            self.by_uid.remove(&uid);
            self.self_placed.remove(&uid);
            Some(uid)
        } else {
            None
        }
    }
}
