use eframe::egui::ahash::HashMap as AHashMap;
use parking_lot::RwLock;
use std::{sync::Arc, time::Instant};

#[derive(Clone, Default)]
pub struct ChatState {
    map: AHashMap<String, bool>,
    pub active_uid: Option<String>,
    pub opened_at: Option<Instant>,
}
pub type ChatHandle = Arc<RwLock<ChatState>>;

impl ChatState {
    pub fn has_messages(&self, uid: &str) -> bool {
        self.map.get(uid).copied().unwrap_or(false)
    }
    pub fn set_has_messages(&mut self, uid: impl Into<String>, v: bool) {
        self.map.insert(uid.into(), v);
    }
}
