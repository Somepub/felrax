use eframe::egui::ahash::{AHashMap, HashSet};
use parking_lot::RwLock;
use std::sync::Arc;

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub struct ChatMessage {
    pub uid: String,
    pub text: String,
    pub ts: u64,
    pub from_self: bool,
}

#[derive(Clone, Default, Debug)]
pub struct ChatState {
    pub chats: AHashMap<String, Vec<ChatMessage>>,
    pub unread: AHashMap<String, usize>,
    pub seen_uids: HashSet<String>,
    pub active_uid: Option<String>,
    pub opened_at: Option<u64>,
}
pub type ChatHandle = Arc<RwLock<ChatState>>;

impl ChatState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn messages(&self, uid: &str) -> Option<&[ChatMessage]> {
        self.chats.get(uid).map(|v| v.as_slice())
    }

    pub fn push_message(&mut self, uid: impl Into<String>, msg: ChatMessage) -> bool {
        if !self.seen_uids.insert(msg.uid.clone()) {
            return false;
        }
        let uid = uid.into();
        if !msg.from_self {
            *self.unread.entry(uid.clone()).or_insert(0) += 1;
        }
        self.chats.entry(uid).or_default().push(msg);
        true
    }

    pub fn mark_read(&mut self, uid: &str) {
        self.unread.remove(uid);
    }

    pub fn is_unread(&self, uid: &str) -> bool {
        self.unread.get(uid).copied().unwrap_or(0) > 0
    }

    pub fn has_messages(&self, uid: &str) -> bool {
        self.chats.get(uid).map(|v| !v.is_empty()).unwrap_or(false)
    }
}
