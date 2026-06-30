use eframe::egui::ahash::{AHashMap, HashSet, HashSetExt as _};
use felrax_core::map::chat::ChatMessage;

#[derive(serde::Deserialize, serde::Serialize, Clone)]
pub struct AppStorage {
    enabled_plugins: HashSet<String>,
    #[serde(default)]
    pub chat_history: AHashMap<String, Vec<ChatMessage>>,
    #[serde(default)]
    pub chat_seen_uids: HashSet<String>,
    #[serde(default)]
    pub deleted_feature_uids: HashSet<String>,
}

impl Default for AppStorage {
    fn default() -> Self {
        Self {
            enabled_plugins: HashSet::new(),
            chat_history: AHashMap::new(),
            chat_seen_uids: HashSet::new(),
            deleted_feature_uids: HashSet::new(),
        }
    }
}

impl AppStorage {
    pub fn is_plugin_enabled(&self, id: &str) -> bool {
        self.enabled_plugins.contains(id)
    }

    pub fn enable_plugin(&mut self, id: String) {
        self.enabled_plugins.insert(id);
    }

    pub fn disable_plugin(&mut self, id: &str) {
        self.enabled_plugins.remove(id);
    }
}
