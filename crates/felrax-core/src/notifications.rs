use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const NOTIFICATION_QUEUE_CAPACITY: usize = 128;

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
pub struct NotificationEvent {
    pub id: String,
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Default)]
pub struct NotificationCenter {
    subscribers: Mutex<Vec<Sender<NotificationEvent>>>,
}

pub type NotificationCenterHandle = Arc<NotificationCenter>;

impl NotificationCenter {
    pub fn subscribe(&self) -> Receiver<NotificationEvent> {
        let (sender, receiver) = bounded(NOTIFICATION_QUEUE_CAPACITY);
        self.subscribers.lock().push(sender);
        receiver
    }

    pub fn publish(&self, event: NotificationEvent) {
        let mut subscribers = self.subscribers.lock();
        subscribers.retain(|sender| match sender.try_send(event.clone()) {
            Ok(()) | Err(TrySendError::Full(_)) => true,
            Err(TrySendError::Disconnected(_)) => false,
        });
    }
}
