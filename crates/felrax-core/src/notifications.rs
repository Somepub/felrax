//! Notifications panel for Felrax core.

use crate::time::now_ts;
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const NOTIFICATION_QUEUE_CAPACITY: usize = 128;
const NOTIFICATION_HISTORY_CAPACITY: usize = 100;
const MAX_NOTIFICATION_AGE_SECS: u64 = 15 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationKind {
    MapObject,
    Chat,
    GroupInvite,
    GroupChange,
    VideoStream,
}

impl NotificationKind {
    pub const fn settings_label(self) -> &'static str {
        match self {
            Self::MapObject => "Map objects",
            Self::Chat => "Chat messages",
            Self::GroupInvite => "Group invites",
            Self::GroupChange => "Group changes",
            Self::VideoStream => "Video streams",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationEvent {
    pub id: String,
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub created_at: u64,
}

#[derive(Debug, Default)]
pub struct NotificationCenter {
    subscribers: Mutex<Vec<Sender<NotificationEvent>>>,
    history: Mutex<NotificationHistory>,
    app_foreground: AtomicBool,
}

#[derive(Debug, Default)]
struct NotificationHistory {
    events: VecDeque<NotificationEvent>,
    unread: usize,
    revision: u64,
}

#[derive(Debug, Clone)]
pub struct NotificationInboxSnapshot {
    pub events: Vec<NotificationEvent>,
    pub unread: usize,
    pub revision: u64,
}

pub type NotificationCenterHandle = Arc<NotificationCenter>;

impl NotificationCenter {
    pub fn subscribe(&self) -> Receiver<NotificationEvent> {
        let (sender, receiver) = bounded(NOTIFICATION_QUEUE_CAPACITY);
        self.subscribers.lock().push(sender);
        receiver
    }

    pub fn subscribe_with_history(
        &self,
    ) -> (Receiver<NotificationEvent>, NotificationInboxSnapshot) {
        let (sender, receiver) = bounded(NOTIFICATION_QUEUE_CAPACITY);
        let mut subscribers = self.subscribers.lock();
        let snapshot = self.history.lock().snapshot();
        subscribers.push(sender);
        (receiver, snapshot)
    }

    pub fn inbox_snapshot_since(&self, revision: u64) -> Option<NotificationInboxSnapshot> {
        let history = self.history.lock();
        (history.revision != revision).then(|| history.snapshot())
    }

    pub fn mark_inbox_read(&self) {
        let mut history = self.history.lock();
        if history.unread > 0 {
            history.unread = 0;
            history.revision = history.revision.wrapping_add(1);
        }
    }

    pub fn set_app_foreground(&self, foreground: bool) {
        self.app_foreground.store(foreground, Ordering::Release);
    }

    pub fn clear_inbox(&self) -> u64 {
        let mut history = self.history.lock();
        history.events.clear();
        history.unread = 0;
        history.revision = history.revision.wrapping_add(1);
        history.revision
    }

    pub fn publish(&self, event: NotificationEvent) {
        let now = now_ts().seconds.max(0) as u64;
        let age = now.saturating_sub(event.created_at);
        if event.created_at == 0 || age > MAX_NOTIFICATION_AGE_SECS {
            log::debug!(
                "Dropping stale notification kind={} title={:?} age={}s",
                event.kind.settings_label(),
                event.title,
                age
            );
            return;
        }

        let mut subscribers = self.subscribers.lock();
        let kind = event.kind.settings_label();
        let title = event.title.clone();
        {
            let mut history = self.history.lock();
            if history.events.len() == NOTIFICATION_HISTORY_CAPACITY {
                history.events.pop_front();
            }
            history.events.push_back(event.clone());
            if !self.app_foreground.load(Ordering::Acquire) {
                history.unread = history.unread.saturating_add(1);
            }
            history.revision = history.revision.wrapping_add(1);
        }
        let mut queued = 0;
        let mut full = 0;
        subscribers.retain(|sender| match sender.try_send(event.clone()) {
            Ok(()) => {
                queued += 1;
                true
            }
            Err(TrySendError::Full(_)) => {
                full += 1;
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        });
        log::info!(
            "Notification published kind={kind} title={title:?} subscribers={} queued={queued} full={full}",
            subscribers.len()
        );
    }
}

impl NotificationHistory {
    fn snapshot(&self) -> NotificationInboxSnapshot {
        NotificationInboxSnapshot {
            events: self.events.iter().cloned().collect(),
            unread: self.unread,
            revision: self.revision,
        }
    }
}
