use eframe::egui::ahash::HashMap as AHashMap;
use parking_lot::RwLock;
use std::{sync::Arc, time::Instant};

#[derive(Clone)]
pub struct ChatMessage {
    pub text: String,
    pub timestamp: Instant,
    pub from_self: bool,
}

#[derive(Clone, Default)]
pub struct ChatState {
    pub chats: AHashMap<String, Vec<ChatMessage>>,
    pub active_uid: Option<String>,
    pub opened_at: Option<Instant>,
    pub opened_frame: Option<u64>,
}
pub type ChatHandle = Arc<RwLock<ChatState>>;

impl ChatState {
    pub fn messages(&self, uid: &str) -> Option<&[ChatMessage]> {
        self.chats.get(uid).map(|v| v.as_slice())
    }

    pub fn push_message(&mut self, uid: impl Into<String>, msg: ChatMessage) {
        self.chats.entry(uid.into()).or_default().push(msg);
    }

    pub fn has_messages(&self, uid: &str) -> bool {
        self.chats.get(uid).map(|v| !v.is_empty()).unwrap_or(false)
    }
}
