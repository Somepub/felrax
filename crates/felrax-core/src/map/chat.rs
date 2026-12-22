//! Map chat state and message handling.

use ahash::{AHashMap, HashSet};
use parking_lot::RwLock;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::BTreeSet,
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

#[derive(Clone, Default, Debug, serde::Serialize, serde::Deserialize)]
struct TakRoomState {
    id: String,
    owner: Option<String>,
    updated: u64,
    removed: bool,
    #[serde(default)]
    hidden_locally: bool,
}

#[derive(Clone, Default, Debug)]
pub struct ChatState {
    tak_room_state: BTreeMap<String, TakRoomState>,
    tak_room_notices: Vec<String>,
    /// Server-scoped room ID -> participant UID -> last known callsign.
    pub tak_room_members: BTreeMap<String, BTreeMap<String, String>>,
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

#[cfg_attr(target_arch = "wasm32", derive(Default))]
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
    #[serde(default)]
    tak_room_state: BTreeMap<String, TakRoomState>,
    #[serde(default)]
    tak_room_members: BTreeMap<String, BTreeMap<String, String>>,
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
            false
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
        tak_room_state: state.tak_room_state.clone(),
        tak_room_members: state.tak_room_members.clone(),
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
    for (room, saved) in persisted.tak_room_state {
        if state
            .tak_room_state
            .get(&room)
            .is_none_or(|live| live.updated < saved.updated)
        {
            state.tak_room_state.insert(room, saved);
        }
    }
    for (uid, messages) in persisted.chats {
        if state.tak_room_removed(&uid) {
            state.tak_room_members.remove(&uid);
            state.mark_read(&uid);
        } else if let Some(saved) = persisted.tak_room_members.get(&uid) {
            // A live update during startup wins. Only fill missing names for
            // members still present, never re-add a removed member.
            state
                .tak_room_members
                .entry(uid.clone())
                .and_modify(|live| {
                    fill_missing_callsigns(live, saved);
                })
                .or_insert_with(|| saved.clone());
        }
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
        if read_overrides.contains(&uid)
            || state.tak_room_removed(&uid)
            || state.tak_room_hidden(&uid)
        {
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

fn fill_missing_callsigns(
    members: &mut BTreeMap<String, String>,
    previous: &BTreeMap<String, String>,
) {
    for (id, name) in members {
        if name.is_empty()
            && let Some(old) = previous.get(id)
        {
            name.clone_from(old);
        }
    }
}

impl ChatState {
    pub fn tak_room_removed(&self, room: &str) -> bool {
        self.tak_room_state.get(room).is_some_and(|s| s.removed)
    }

    pub fn tak_room_hidden(&self, room: &str) -> bool {
        self.tak_room_state
            .get(room)
            .is_some_and(|s| s.hidden_locally)
    }

    pub(crate) fn tak_room_wire_id<'a>(&'a self, room: &str, fallback: &'a str) -> &'a str {
        self.tak_room_state
            .get(room)
            .map(|s| s.id.as_str())
            .filter(|id| !id.is_empty())
            .unwrap_or(fallback)
    }

    pub(crate) fn hide_room_locally(&mut self, room: &str) -> bool {
        let Some((_, name)) = crate::tak::parse_tak_server_group_chat_id(room) else {
            return false;
        };
        if !self.chats.contains_key(room)
            || crate::tak::is_tak_broadcast_chatroom(name)
            || self.tak_room_removed(room)
            || self.tak_room_hidden(room)
        {
            return false;
        }
        self.tak_room_state
            .entry(room.to_owned())
            .or_default()
            .hidden_locally = true;
        self.close_tak_room(room);
        true
    }

    pub fn take_tak_room_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.tak_room_notices)
    }

    pub(crate) fn room_notice(&mut self, text: String) {
        if self.tak_room_notices.len() >= 32 {
            self.tak_room_notices.remove(0);
        }
        self.tak_room_notices.push(text);
    }

    fn hide_tak_room(&mut self, room: &str, timestamp: u64, notice: String) {
        let state = self.tak_room_state.entry(room.to_owned()).or_default();
        state.removed = true;
        state.updated = timestamp;
        self.tak_room_members.remove(room);
        self.close_tak_room(room);
        self.room_notice(notice);
    }

    fn close_tak_room(&mut self, room: &str) {
        self.mark_read(room);
        if self.active_uid.as_deref() == Some(room) {
            self.active_uid = None;
            self.opened_at = None;
        }
    }

    pub(crate) fn delete_tak_room(
        &mut self,
        server: &str,
        child: &str,
        sender: &str,
        timestamp: u64,
    ) -> bool {
        use crate::tak::{is_tak_broadcast_chatroom, parse_tak_server_group_chat_id};
        if server.is_empty() || child.is_empty() || is_tak_broadcast_chatroom(child) {
            return false;
        }
        let target = self.chats.keys().find_map(|room| {
            let (id, name) = parse_tak_server_group_chat_id(room)?;
            if id != server || is_tak_broadcast_chatroom(name) {
                return None;
            }
            let state = self.tak_room_state.get(room);
            let room_id = state
                .map(|s| s.id.as_str())
                .filter(|id| !id.is_empty())
                .unwrap_or(name);
            if child != room_id || state.is_some_and(|s| s.removed || s.updated > timestamp) {
                return None;
            }
            let authorized = match state.and_then(|s| s.owner.as_deref()) {
                Some(owner) => sender == owner,
                None => self.tak_room_roster(room).contains_key(sender),
            };
            authorized.then(|| (room.clone(), name.to_owned()))
        });
        let Some((room, name)) = target else {
            return false;
        };
        self.hide_tak_room(
            &room,
            timestamp,
            format!("GeoChat group “{name}” was deleted"),
        );
        true
    }

    pub(crate) fn apply_tak_room_event(
        &mut self,
        room: &str,
        event: &crate::tak::TakRoomEvent,
        message: &ChatMessage,
        mut members: BTreeMap<String, String>,
        (local_uid, local_name): (&str, &str),
    ) {
        let Some((_, name)) = crate::tak::parse_tak_server_group_chat_id(room) else {
            return;
        };
        let state = self.tak_room_state.entry(room.to_owned()).or_default();
        let same_owner = state
            .owner
            .as_ref()
            .is_none_or(|uid| uid == &message.sender_uid);
        if message.ts < state.updated || (event.owner && !same_owner) {
            return;
        }
        let restored = state.removed;
        if restored && (!event.owner || message.ts <= state.updated) {
            return;
        }
        if event.owner {
            state.owner = Some(message.sender_uid.clone());
        }
        if !event.id.is_empty() && (event.owner || state.id.is_empty()) {
            state.id.clone_from(&event.id);
        }
        state.updated = message.ts;
        let includes_local = |roster: &BTreeMap<String, String>| {
            roster.contains_key(local_uid)
                || (!local_name.is_empty()
                    && roster.iter().any(|(id, callsign)| {
                        id.eq_ignore_ascii_case(local_name)
                            || callsign.eq_ignore_ascii_case(local_name)
                    }))
        };
        let authoritative = event.owner && event.has_group_hierarchy;
        let previous = self.tak_room_members.get(room);
        if authoritative
            && !includes_local(&members)
            && (restored || previous.is_some_and(includes_local))
        {
            if !restored {
                self.hide_tak_room(
                    room,
                    message.ts,
                    format!("You were removed from GeoChat group “{name}”"),
                );
            }
            return;
        }
        state.removed = false;
        if let Some(old) = previous {
            if state.owner.is_some() && !event.owner {
                members.retain(|uid, _| old.contains_key(uid));
            }
            // Ordinary replies often contain only the sender and room ID.
            if !event.owner || (!authoritative && members.len() <= 1) {
                for (id, callsign) in old {
                    members
                        .entry(id.clone())
                        .or_insert_with(|| callsign.clone());
                }
            }
            if old.keys().ne(members.keys()) && !self.tak_room_hidden(room) {
                self.room_notice(format!("GeoChat group “{name}” members updated"));
            }
        } else if restored {
            self.room_notice(format!("GeoChat group “{name}” is available again"));
        }
        self.update_tak_room(room, members);
    }

    pub(crate) fn update_tak_room(&mut self, room: &str, mut members: BTreeMap<String, String>) {
        if let Some(previous) = self.tak_room_members.get(room) {
            fill_missing_callsigns(&mut members, previous);
        }
        self.tak_room_members.insert(room.to_owned(), members);
    }

    pub fn tak_room_roster(&self, room: &str) -> BTreeMap<String, String> {
        if self.tak_room_removed(room) {
            return BTreeMap::new();
        }
        if let Some(roster) = self.tak_room_members.get(room) {
            return roster.clone();
        }
        // Older histories contain no membership snapshot. Offer only the
        // latest sender, explicitly identified in the recipient picker.
        self.messages(room)
            .and_then(|messages| {
                messages
                    .iter()
                    .rev()
                    .find(|m| !m.from_self && !m.sender_uid.is_empty())
            })
            .map(|m| BTreeMap::from([(m.sender_uid.clone(), m.sender_name.clone())]))
            .unwrap_or_default()
    }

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
    use super::{ChatMessage, ChatState};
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

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn history_restores_room_without_overwriting_live_membership() {
        let room = "takgroup:server:Team";
        let mut state = ChatState::new();
        state.push_message(room, message("first", 10));
        state.update_tak_room(
            room,
            [
                ("sender".into(), "Sender".into()),
                ("peer".into(), "Peer".into()),
            ]
            .into(),
        );
        let json = serde_json::to_vec(&super::persisted_chat_history(&state)).unwrap();
        let restore = |target: &mut ChatState| {
            super::merge_persisted_chat_history(
                target,
                serde_json::from_slice(&json).unwrap(),
                &Default::default(),
            )
        };
        let mut fresh = ChatState::new();
        restore(&mut fresh);
        assert_eq!(fresh.tak_room_roster(room), state.tak_room_roster(room));
        let mut live = ChatState::new();
        live.update_tak_room(
            room,
            [
                ("sender".into(), String::new()),
                ("new".into(), "New".into()),
            ]
            .into(),
        );
        restore(&mut live);
        assert_eq!(
            live.tak_room_roster(room),
            [
                ("sender".into(), "Sender".into()),
                ("new".into(), "New".into())
            ]
            .into()
        );
        let mut legacy: serde_json::Value = serde_json::from_slice(&json).unwrap();
        legacy.as_object_mut().unwrap().remove("tak_room_members");
        let mut old = ChatState::new();
        super::merge_persisted_chat_history(
            &mut old,
            serde_json::from_value(legacy).unwrap(),
            &Default::default(),
        );
        assert_eq!(
            old.tak_room_roster(room),
            [("sender".into(), "Sender".into())].into()
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn geochat_owner_updates_removal_and_delete_survive_restore() {
        use crate::tak::{TakCotObject, TakCotParser, tak_server_group_chat_id};
        let room = tak_server_group_chat_id("alpha", "Team");
        let other = tak_server_group_chat_id("beta", "Team");
        let mut state = ChatState::new();
        let parse = |detail: &str| {
            let xml = format!(
                r#"<event uid="GeoChat.sender.team.msg" type="b-t-f"><detail>{detail}</detail></event>"#
            );
            let TakCotObject::Chat(chat) = TakCotParser::new().parse_event(&xml, 1).unwrap() else {
                panic!("expected chat")
            };
            chat
        };
        let update = |state: &mut ChatState, time, contacts: &str| {
            let chat = parse(&format!(
                r#"<__chat groupOwner="true" id="team-id" chatroom="Team"><chatgrp uid0="sender" uid1="old"/><hierarchy><group uid="root"><group uid="team-id">{contacts}</group><group uid="other"><contact uid="stranger"/></group></group></hierarchy></__chat>"#
            ));
            let roster = chat
                .participant_uids
                .into_iter()
                .map(|id| (id, String::new()))
                .collect();
            state.apply_tak_room_event(
                &room,
                &chat.room_event,
                &message("update", time),
                roster,
                ("me", "MkLinux"),
            );
        };
        let local = "<contact uid='me' name='MkLinux'/>";
        update(&mut state, 10, &format!("{local}<contact uid='peer'/>"));
        state.push_message(room.clone(), message("first", 10));
        state.push_message(other.clone(), message("other", 10));
        assert_eq!(state.tak_room_roster(&room).len(), 3);
        update(&mut state, 11, local);
        assert!(!state.tak_room_roster(&room).contains_key("peer"));
        assert!(state.take_tak_room_notices()[0].contains("members updated"));
        state.active_uid = Some(room.clone());
        update(&mut state, 12, "<contact uid='sender'/>");
        assert!(state.tak_room_removed(&room));
        assert!(state.active_uid.is_none() && !state.is_unread(&room));
        assert!(state.take_tak_room_notices()[0].contains("removed"));
        update(&mut state, 13, local);
        assert!(!state.tak_room_removed(&room));
        let deletion = parse(
            r#"<__chat id="root" chatroom="Groups" deleteChild="team-id"><chatgrp uid0="sender"/></__chat>"#,
        );
        let target = deletion.room_event.delete_child.unwrap();
        assert!(!state.delete_tak_room("alpha", &target, "stranger", 14));
        assert!(!state.delete_tak_room("alpha", &target, "sender", 9));
        assert!(state.delete_tak_room("alpha", &target, "sender", 14));
        assert!(!state.delete_tak_room("alpha", &target, "sender", 14));
        assert!(
            state
                .take_tak_room_notices()
                .iter()
                .any(|n| n.contains("deleted"))
        );
        let mut restored = ChatState::new();
        super::merge_persisted_chat_history(
            &mut restored,
            super::persisted_chat_history(&state),
            &Default::default(),
        );
        update(&mut restored, 11, local);
        assert!(restored.tak_room_removed(&room));
        assert!(restored.tak_room_roster(&room).is_empty());
        assert!(!restored.tak_room_removed(&other));
        assert!(restored.is_unread(&other));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn local_geo_room_removal_survives_restart() {
        let mut state = ChatState::new();
        let room = "takgroup:one:Team";
        let all = "takgroup:one:All Chat Rooms";
        state.push_message(room, message("first", 1));
        state.push_message(all, message("broadcast", 1));
        state.active_uid = Some(room.into());
        assert!(!state.hide_room_locally(all));
        assert!(state.hide_room_locally(room));
        assert!(!state.is_unread(room) && state.active_uid.is_none());
        assert!(state.is_unread(all));
        let mut restored = ChatState::new();
        super::merge_persisted_chat_history(
            &mut restored,
            super::persisted_chat_history(&state),
            &Default::default(),
        );
        assert!(restored.tak_room_hidden(room));
        assert!(!restored.tak_room_removed(room));
        assert!(!restored.hide_room_locally(room));
        assert!(restored.has_messages(room));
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
