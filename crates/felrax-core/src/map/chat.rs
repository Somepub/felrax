//! Map chat state and message handling.

use ahash::{AHashMap, HashSet};
use parking_lot::RwLock;
use std::{path::PathBuf, sync::Arc};

#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Condvar, Mutex as StdMutex},
};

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
    #[serde(default)]
    pub sender_uid: String,
    #[serde(default)]
    pub sender_name: String,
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

const MAX_MESSAGES_PER_CHAT: usize = 2_000;
#[cfg(not(target_arch = "wasm32"))]
const CHAT_HISTORY_SCHEMA_VERSION: u32 = 1;

pub struct ChatHistoryStore {
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Arc<(StdMutex<Option<PersistedChatHistory>>, Condvar)>,
    #[cfg(not(target_arch = "wasm32"))]
    write_lock: Arc<StdMutex<()>>,
    #[cfg(not(target_arch = "wasm32"))]
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    restore_ready: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    read_overrides: parking_lot::Mutex<HashSet<String>>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<()>>,
    #[cfg(not(target_arch = "wasm32"))]
    restore: Option<crossbeam_channel::Receiver<Option<PersistedChatHistory>>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PersistedChatHistory {
    #[serde(default = "default_chat_history_schema_version")]
    schema_version: u32,
    chats: BTreeMap<String, Vec<ChatMessage>>,
    unread: BTreeMap<String, usize>,
    seen_uids: BTreeSet<String>,
}

#[cfg(not(target_arch = "wasm32"))]
fn default_chat_history_schema_version() -> u32 {
    CHAT_HISTORY_SCHEMA_VERSION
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
            let pending = Arc::new((StdMutex::new(None), Condvar::new()));
            let write_lock = Arc::new(StdMutex::new(()));
            let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let restore_ready = Arc::new(std::sync::atomic::AtomicBool::new(path.is_none()));
            let worker = path.as_ref().and_then(|path| {
                let pending = Arc::clone(&pending);
                let write_lock = Arc::clone(&write_lock);
                let shutdown = Arc::clone(&shutdown);
                let restore_ready = Arc::clone(&restore_ready);
                let path = path.clone();
                std::thread::Builder::new()
                    .name("felrax-chat-persistence".to_owned())
                    .spawn(move || {
                        chat_writer_loop(path, pending, write_lock, shutdown, restore_ready)
                    })
                    .ok()
            });
            let restore = path.as_ref().and_then(|path| {
                let (restore_tx, restore_rx) = crossbeam_channel::bounded(1);
                let path = path.clone();
                match std::thread::Builder::new()
                    .name("felrax-chat-restore".to_owned())
                    .spawn(move || {
                        let _ = restore_tx.send(load_chat_history_for_restore(&path));
                    }) {
                    Ok(_) => Some(restore_rx),
                    Err(error) => {
                        log::warn!("Unable to start chat history restore worker: {error}");
                        restore_ready.store(true, std::sync::atomic::Ordering::Release);
                        None
                    }
                }
            });

            Self {
                path,
                pending,
                write_lock,
                shutdown,
                restore_ready,
                read_overrides: parking_lot::Mutex::new(HashSet::default()),
                worker,
                restore,
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = (data_dir, persistent);
            Self {}
        }
    }

    pub fn poll_restore(&self, state: &mut ChatState) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = state;
            return false;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(receiver) = self.restore.as_ref() else {
                return false;
            };
            let persisted = match receiver.try_recv() {
                Ok(persisted) => persisted,
                Err(crossbeam_channel::TryRecvError::Empty) => return false,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.read_overrides.lock().clear();
                    self.restore_ready
                        .store(true, std::sync::atomic::Ordering::Release);
                    return false;
                }
            };
            let Some(persisted) = persisted else {
                self.read_overrides.lock().clear();
                self.restore_ready
                    .store(true, std::sync::atomic::Ordering::Release);
                return false;
            };
            let read_overrides = std::mem::take(&mut *self.read_overrides.lock());
            merge_persisted_chat_history(state, persisted, &read_overrides);
            if let Ok(mut pending) = self.pending.0.lock()
                && pending.is_some()
            {
                *pending = Some(persisted_chat_history(state));
            }
            self.restore_ready
                .store(true, std::sync::atomic::Ordering::Release);
            log::debug!(
                "Restored chat history conversations={} messages={}",
                state.chats.len(),
                state.chats.values().map(Vec::len).sum::<usize>()
            );
            true
        }
    }

    pub fn save(&self, state: &ChatState) {
        #[cfg(target_arch = "wasm32")]
        let _ = state;

        #[cfg(not(target_arch = "wasm32"))]
        if self.path.is_none() {
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        let persisted = persisted_chat_history(state);

        #[cfg(not(target_arch = "wasm32"))]
        {
            let (lock, wake) = &*self.pending;
            if let Ok(mut pending) = lock.lock() {
                *pending = Some(persisted);
                wake.notify_one();
            } else {
                log::error!("Unable to queue chat history persistence");
            }
            if self.worker.is_none() {
                let _writer = match self.write_lock.lock() {
                    Ok(writer) => writer,
                    Err(error) => {
                        log::error!("Unable to lock chat history writer: {error}");
                        return;
                    }
                };
                let snapshot = self
                    .pending
                    .0
                    .lock()
                    .ok()
                    .and_then(|mut pending| pending.take());
                if let (Some(path), Some(snapshot)) = (self.path.as_ref(), snapshot)
                    && let Err(error) = write_chat_history(path, &snapshot)
                {
                    log::error!("Unable to save chat history {}: {error}", path.display());
                }
            }
        }
    }

    pub fn save_immediately(&self, state: &ChatState) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = self.path.as_ref() else {
                return;
            };
            if self.worker.is_some()
                && !self
                    .restore_ready
                    .load(std::sync::atomic::Ordering::Acquire)
            {
                self.save(state);
                return;
            }
            let persisted = persisted_chat_history(state);
            let _writer = match self.write_lock.lock() {
                Ok(writer) => writer,
                Err(error) => {
                    log::error!("Unable to lock chat history writer: {error}");
                    return;
                }
            };
            match self.pending.0.lock() {
                Ok(mut pending) => {
                    pending.take();
                }
                Err(error) => {
                    log::error!("Unable to clear queued chat history snapshot: {error}");
                    return;
                }
            }
            if let Err(error) = write_chat_history(path, &persisted) {
                log::error!("Unable to save chat history {}: {error}", path.display());
            }
        }

        #[cfg(target_arch = "wasm32")]
        let _ = state;
    }

    pub(crate) fn mark_read_for_restore(&self, uid: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        if !self
            .restore_ready
            .load(std::sync::atomic::Ordering::Acquire)
        {
            self.read_overrides.lock().insert(uid.to_owned());
        }

        #[cfg(target_arch = "wasm32")]
        let _ = uid;
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn persisted_chat_history(state: &ChatState) -> PersistedChatHistory {
    PersistedChatHistory {
        schema_version: CHAT_HISTORY_SCHEMA_VERSION,
        chats: state
            .chats
            .iter()
            .map(|(uid, messages)| (uid.clone(), messages.clone()))
            .collect(),
        unread: state
            .unread
            .iter()
            .map(|(uid, count)| (uid.clone(), *count))
            .collect(),
        seen_uids: state.seen_uids.iter().cloned().collect(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for ChatHistoryStore {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Release);
        self.pending.1.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_chat_history(path: &std::path::Path) -> Result<PersistedChatHistory, String> {
    let protected = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let plaintext = secure_storage::unprotect(&protected)
        .map_err(|error| format!("unable to decrypt {}: {error}", path.display()))?;
    let plaintext = Zeroizing::new(plaintext);
    serde_json::from_slice::<PersistedChatHistory>(&plaintext)
        .map_err(|error| format!("invalid chat history {}: {error}", path.display()))
}

#[cfg(not(target_arch = "wasm32"))]
fn load_chat_history_for_restore(path: &std::path::Path) -> Option<PersistedChatHistory> {
    let started = std::time::Instant::now();
    let persisted = match load_chat_history(path) {
        Ok(persisted) => persisted,
        Err(primary_error) => {
            let backup = path.with_extension("enc.bak");
            match load_chat_history(&backup) {
                Ok(persisted) => {
                    log::warn!(
                        "Recovered chat history from backup {} after primary failure: {}",
                        backup.display(),
                        primary_error
                    );
                    persisted
                }
                Err(backup_error) => {
                    if !primary_error.contains("not found") || !backup_error.contains("not found") {
                        log::warn!(
                            "Unable to restore chat history (primary: {}; backup: {})",
                            primary_error,
                            backup_error
                        );
                    }
                    return None;
                }
            }
        }
    };
    if persisted.schema_version != CHAT_HISTORY_SCHEMA_VERSION {
        log::warn!(
            "Ignoring chat history schema={} expected={}",
            persisted.schema_version,
            CHAT_HISTORY_SCHEMA_VERSION
        );
        return None;
    }
    log::debug!("Chat history loaded in {}ms", started.elapsed().as_millis());
    Some(persisted)
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_persisted_chat_history(
    state: &mut ChatState,
    persisted: PersistedChatHistory,
    read_overrides: &HashSet<String>,
) {
    for (uid, messages) in persisted.chats {
        let chat = state.chats.entry(uid).or_default();
        for message in messages {
            if state.seen_uids.insert(message.uid.clone()) {
                chat.push(message);
            }
        }
        chat.sort_by_key(|message| message.ts);
        if chat.len() > MAX_MESSAGES_PER_CHAT {
            let excess = chat.len() - MAX_MESSAGES_PER_CHAT;
            chat.drain(..excess);
        }
    }
    for (uid, unread) in persisted.unread {
        if read_overrides.contains(&uid) {
            continue;
        }
        state
            .unread
            .entry(uid)
            .and_modify(|current| *current = (*current).max(unread))
            .or_insert(unread);
    }
    state.seen_uids.extend(persisted.seen_uids);
}

#[cfg(not(target_arch = "wasm32"))]
fn chat_writer_loop(
    path: PathBuf,
    pending: Arc<(StdMutex<Option<PersistedChatHistory>>, Condvar)>,
    write_lock: Arc<StdMutex<()>>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    restore_ready: Arc<std::sync::atomic::AtomicBool>,
) {
    loop {
        let has_pending = {
            let (lock, wake) = &*pending;
            let mut guard = match lock.lock() {
                Ok(guard) => guard,
                Err(_) => return,
            };
            while guard.is_none() && !shutdown.load(std::sync::atomic::Ordering::Acquire) {
                guard = match wake.wait(guard) {
                    Ok(guard) => guard,
                    Err(_) => return,
                };
            }
            if guard.is_none() && shutdown.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            guard.is_some()
        };
        if !has_pending {
            continue;
        }

        std::thread::sleep(std::time::Duration::from_millis(250));
        while !restore_ready.load(std::sync::atomic::Ordering::Acquire)
            && !shutdown.load(std::sync::atomic::Ordering::Acquire)
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if shutdown.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        let _writer = match write_lock.lock() {
            Ok(writer) => writer,
            Err(_) => return,
        };
        let snapshot = match pending.0.lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => return,
        };
        if let Some(snapshot) = snapshot
            && let Err(error) = write_chat_history(&path, &snapshot)
        {
            log::error!("Unable to save chat history {}: {error}", path.display());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_chat_history(
    path: &std::path::Path,
    persisted: &PersistedChatHistory,
) -> Result<(), String> {
    let json = serde_json::to_vec(persisted).map_err(|error| format!("serialize: {error}"))?;
    let protected = secure_storage::protect(&json).map_err(|error| format!("encrypt: {error}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("create directory: {error}"))?;
    }
    let temporary = path.with_extension("enc.tmp");
    let backup = path.with_extension("enc.bak");
    let mut file =
        std::fs::File::create(&temporary).map_err(|error| format!("create temp: {error}"))?;
    std::io::Write::write_all(&mut file, &protected)
        .map_err(|error| format!("write temp: {error}"))?;
    file.sync_all()
        .map_err(|error| format!("sync temp: {error}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(path, &backup).map_err(|error| format!("backup old file: {error}"))?;
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        if backup.exists() {
            let _ = std::fs::rename(&backup, path);
        }
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("install snapshot: {error}"));
    }
    Ok(())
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
        let messages = self.chats.entry(uid.clone()).or_default();
        let position = messages.partition_point(|existing| existing.ts <= msg.ts);
        messages.insert(position, msg);
        if messages.len() > MAX_MESSAGES_PER_CHAT {
            let excess = messages.len() - MAX_MESSAGES_PER_CHAT;
            let removed = messages
                .drain(..excess)
                .map(|message| (message.uid, message.from_self))
                .collect::<Vec<_>>();
            let removed_unread = removed.iter().filter(|(_, from_self)| !*from_self).count();
            for (uid, _) in removed {
                self.seen_uids.remove(&uid);
            }
            if removed_unread > 0
                && let Some(unread) = self.unread.get_mut(&uid)
            {
                *unread = unread.saturating_sub(removed_unread);
            }
        }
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

#[cfg(test)]
mod order_tests {
    use super::*;

    fn message(uid: &str, ts: u64) -> ChatMessage {
        ChatMessage {
            uid: uid.to_owned(),
            text: uid.to_owned(),
            ts,
            from_self: false,
            sender_uid: "sender".to_owned(),
            sender_name: "Sender".to_owned(),
        }
    }

    #[test]
    fn an_older_message_arriving_late_is_placed_by_its_time() {
        let mut state = ChatState::new();
        assert!(state.push_message("chat", message("new", 30)));
        assert!(state.push_message("chat", message("old", 10)));
        assert!(state.push_message("chat", message("middle", 20)));
        assert!(state.push_message("chat", message("same-time", 20)));

        let order = state
            .messages("chat")
            .unwrap()
            .iter()
            .map(|message| message.uid.as_str())
            .collect::<Vec<_>>();
        assert_eq!(order, ["old", "middle", "same-time", "new"]);
    }
}
