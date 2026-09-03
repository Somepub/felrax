use crate::map::BaseTile;
use eframe::egui::ahash::{AHashMap, HashSet, HashSetExt as _};
use felrax_core::map::ChatMessage;

#[derive(serde::Deserialize, serde::Serialize, Clone)]
pub struct AppStorage {
    enabled_plugins: HashSet<String>,
    #[serde(default)]
    disabled_plugins: HashSet<String>,
    #[serde(default)]
    pub chat_history: AHashMap<String, Vec<ChatMessage>>,
    #[serde(default)]
    pub chat_seen_uids: HashSet<String>,
    #[serde(default)]
    pub deleted_feature_uids: HashSet<String>,
    #[serde(default = "default_settings_sections")]
    pub settings_open_sections: u8,
    #[serde(default = "default_base_tile")]
    pub active_base_tile: BaseTile,
    #[serde(default)]
    pub active_local_tile: Option<String>,
}

impl Default for AppStorage {
    fn default() -> Self {
        Self {
            enabled_plugins: HashSet::new(),
            disabled_plugins: HashSet::new(),
            chat_history: AHashMap::new(),
            chat_seen_uids: HashSet::new(),
            deleted_feature_uids: HashSet::new(),
            settings_open_sections: default_settings_sections(),
            active_base_tile: default_base_tile(),
            active_local_tile: None,
        }
    }
}

const fn default_settings_sections() -> u8 {
    0b0000_0011
}

const fn default_base_tile() -> BaseTile {
    BaseTile::Osm
}

impl AppStorage {
    pub fn is_plugin_enabled(&self, id: &str) -> bool {
        self.enabled_plugins.contains(id)
    }

    pub fn enable_plugin(&mut self, id: String) {
        self.disabled_plugins.remove(&id);
        self.enabled_plugins.insert(id);
    }

    pub fn disable_plugin(&mut self, id: &str) {
        self.enabled_plugins.remove(id);
        self.disabled_plugins.insert(id.to_owned());
    }

    pub fn disabled_plugin_ids(&self) -> Vec<String> {
        self.disabled_plugins.iter().cloned().collect()
    }

    pub fn plugin_has_saved_choice(&self, id: &str) -> bool {
        self.enabled_plugins.contains(id) || self.disabled_plugins.contains(id)
    }
}

#[cfg(test)]
mod tests {
    use super::AppStorage;

    #[test]
    fn explicit_plugin_disable_is_remembered() {
        let mut storage = AppStorage::default();
        storage.enable_plugin("network".to_owned());
        storage.disable_plugin("network");
        assert!(!storage.is_plugin_enabled("network"));
        assert!(storage.plugin_has_saved_choice("network"));

        storage.enable_plugin("network".to_owned());
        assert!(storage.is_plugin_enabled("network"));
    }
}
