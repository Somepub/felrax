use eframe::egui::ahash::{AHashMap, HashSet};
use parking_lot::RwLock;
use std::{collections::{BTreeMap, BTreeSet}, path::PathBuf, sync::Arc};

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage;

#[cfg(not(target_arch = "wasm32"))]
use zeroize::Zeroizing;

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

pub struct ChatHistoryStore {
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    save_lock: parking_lot::Mutex<()>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedChatHistory {
    chats: BTreeMap<String, Vec<ChatMessage>>,
    unread: BTreeMap<String, usize>,
    seen_uids: BTreeSet<String>,
}

impl ChatHistoryStore {
    pub fn open(data_dir: Option<PathBuf>, persistent: bool) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = persistent
                .then_some(data_dir)
                .flatten()
                .map(|dir| dir.join("chat-history.enc"));
            if let Some(path) = path.as_ref() {
                let legacy = path.with_file_name("felrax.ron");
                match std::fs::remove_file(&legacy) {
                    Ok(()) => log::info!(
                        "Removed obsolete egui persistence file {}",
                        legacy.display()
                    ),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => log::warn!(
                        "Unable to remove obsolete egui persistence file {}: {error}",
                        legacy.display()
                    ),
                }
            }
            let store = Self {
                path,
                save_lock: parking_lot::Mutex::new(()),
            };
            return store;
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = (data_dir, persistent);
            Self {}
        }
    }

    pub fn restore(&self, state: &mut ChatState) {
        #[cfg(not(target_arch = "wasm32"))]
        let Some(path) = &self.path else {
            return;
        };

        #[cfg(not(target_arch = "wasm32"))]
        let protected = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                log::warn!("Unable to read chat history {}: {error}", path.display());
                return;
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        let plaintext = match secure_storage::unprotect(&protected) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) => {
                log::warn!("Unable to decrypt chat history {}: {error}", path.display());
                return;
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        let Ok(persisted) = serde_json::from_slice::<PersistedChatHistory>(&plaintext) else {
            log::warn!("Unable to parse chat history {}", path.display());
            return;
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            state.chats = persisted.chats.into_iter().collect();
            state.unread = persisted.unread.into_iter().collect();
            state.seen_uids = persisted.seen_uids.into_iter().collect();
            log::debug!(
                "Restored chat history conversations={} messages={}",
                state.chats.len(),
                state.chats.values().map(Vec::len).sum::<usize>()
            );
        }
    }

    pub fn save(&self, state: &ChatState) {
        #[cfg(not(target_arch = "wasm32"))]
        let Some(path) = &self.path else {
            return;
        };

        #[cfg(not(target_arch = "wasm32"))]
        let _guard = self.save_lock.lock();

        #[cfg(not(target_arch = "wasm32"))]
        let persisted = PersistedChatHistory {
            chats: state.chats.iter().map(|(uid, messages)| (uid.clone(), messages.clone())).collect(),
            unread: state.unread.iter().map(|(uid, count)| (uid.clone(), *count)).collect(),
            seen_uids: state.seen_uids.iter().cloned().collect(),
        };

        #[cfg(not(target_arch = "wasm32"))]
        let Ok(json) = serde_json::to_vec(&persisted) else {
            log::error!("Unable to serialize chat history");
            return;
        };

        #[cfg(not(target_arch = "wasm32"))]
        let protected = match secure_storage::protect(&json) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::error!("Unable to encrypt chat history: {error}");
                return;
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(parent) = path.parent()
                && let Err(error) = std::fs::create_dir_all(parent)
            {
                log::error!("Unable to create chat history directory: {error}");
                return;
            }
            let temporary = path.with_extension("enc.tmp");
            if let Err(error) = std::fs::write(&temporary, protected)
                .and_then(|_| {
                    if path.exists() {
                        std::fs::remove_file(path)?;
                    }
                    std::fs::rename(&temporary, path)
                })
            {
                let _ = std::fs::remove_file(&temporary);
                log::error!("Unable to save chat history {}: {error}", path.display());
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Default for ChatHistoryStore {
    fn default() -> Self {
        Self {}
    }
}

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
