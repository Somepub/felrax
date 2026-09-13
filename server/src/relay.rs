use crate::{
    ServerConfig,
    store::MessageStore,
    subscriptions::{SubscriptionAccess, SubscriptionStore},
    validation,
};
use felrax_network_engine::proto::message::{Envelope, FetchPage, FetchRequest};
use prost::Message as _;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex as StdMutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Notify, mpsc};

pub type SubscriberId = u64;

pub struct Relay {
    store: Mutex<MessageStore>,
    subscribers: Mutex<HashMap<SubscriberId, (mpsc::Sender<Envelope>, Option<SubscriptionAccess>)>>,
    next_subscriber: Mutex<u64>,
    stored: Notify,
    max_message_bytes: usize,
    subscriber_capacity: usize,
    max_connections: usize,
    ingress_rate: StdMutex<validation::RateWindow>,
    retention_days: u64,
    max_history_envelopes: u64,
    max_history_bytes: u64,
    subscriptions: Arc<SubscriptionStore>,
}

impl Relay {
    pub fn open(
        config: &ServerConfig,
        subscriptions: Arc<SubscriptionStore>,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            store: Mutex::new(MessageStore::open(&config.database)?),
            subscribers: Mutex::new(HashMap::new()),
            next_subscriber: Mutex::new(1),
            stored: Notify::new(),
            max_message_bytes: config.max_message_bytes,
            subscriber_capacity: config.subscriber_capacity.max(1),
            max_connections: config.max_connections,
            ingress_rate: StdMutex::new(validation::RateWindow::new(
                config.max_messages_per_second,
            )),
            retention_days: config.retention_days,
            max_history_envelopes: config.max_history_envelopes,
            max_history_bytes: config.max_history_bytes,
            subscriptions,
        })
    }

    pub async fn subscribe(
        &self,
        access: Option<SubscriptionAccess>,
    ) -> Result<(SubscriberId, mpsc::Receiver<Envelope>), String> {
        let mut subscribers = self.subscribers.lock().await;
        if self.max_connections > 0 && subscribers.len() >= self.max_connections {
            return Err("connection limit reached".to_owned());
        }
        let mut next = self.next_subscriber.lock().await;
        let id = *next;
        *next = next.saturating_add(1).max(1);
        let (tx, rx) = mpsc::channel(self.subscriber_capacity);
        subscribers.insert(id, (tx, access));
        log::info!("Felrax subscriber connected id={id}");
        Ok((id, rx))
    }

    pub async fn unsubscribe(&self, id: SubscriberId) {
        self.subscribers.lock().await.remove(&id);
        log::info!("Felrax subscriber disconnected id={id}");
    }

    pub async fn accept(
        &self,
        envelope: Envelope,
        exclude: Option<SubscriberId>,
    ) -> Result<bool, String> {
        let encoded_len = envelope.encoded_len();
        validation::envelope(&envelope, encoded_len, self.max_message_bytes)?;
        if !self
            .ingress_rate
            .lock()
            .map_err(|_| "rate limiter unavailable".to_owned())?
            .allow()
        {
            return Err("rate limit exceeded".to_owned());
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_secs());
        let inserted = self
            .store
            .lock()
            .await
            .add(&envelope, now)
            .map_err(|error| error.to_string())?;
        if !inserted {
            return Ok(false);
        }
        self.stored.notify_waiters();
        let mut subscribers = self.subscribers.lock().await;
        subscribers.retain(|id, (tx, access)| {
            if Some(*id) == exclude {
                return true;
            }
            if let Some(access) = access
                && !access.allows(&envelope)
            {
                return true;
            }
            match tx.try_send(envelope.clone()) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    log::warn!("disconnecting slow Felrax subscriber id={id}");
                    false
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            }
        });
        Ok(true)
    }

    pub async fn fetch(&self, request: FetchRequest) -> Result<FetchPage, String> {
        self.store
            .lock()
            .await
            .fetch(request)
            .map_err(|error| error.to_string())
    }

    pub async fn wait_for_message(&self) {
        self.stored.notified().await;
    }

    pub async fn fetch_authorized(
        &self,
        request: FetchRequest,
        access: Option<&SubscriptionAccess>,
    ) -> Result<FetchPage, String> {
        if access.is_none() {
            return self.fetch(request).await;
        }
        let access = access.ok_or_else(|| "subscription access missing".to_owned())?;
        let mut cursor = request.after_cursor;
        let mut before = request.before_cursor;
        let mut output = FetchPage::default();
        let mut completed = false;
        for _ in 0..32 {
            let page = self
                .fetch(FetchRequest {
                    after_cursor: cursor,
                    before_cursor: before,
                    limit: request.limit.clamp(1, 5000),
                    newest_first: request.newest_first,
                    max_bytes: request.max_bytes,
                })
                .await?;
            output.store_id = page.store_id.clone();
            output.high_watermark = page.high_watermark;
            output.message_count = page.message_count;
            let last = page.items.last().map(|item| item.cursor);
            let page_has_more = page.has_more;
            output.items.extend(page.items.into_iter().filter(|item| {
                item.envelope
                    .as_ref()
                    .is_some_and(|envelope| access.allows(envelope))
            }));
            if output.items.len() >= request.limit as usize || !page_has_more || last.is_none() {
                output.items.truncate(request.limit.clamp(1, 5000) as usize);
                output.has_more = page_has_more;
                completed = true;
                break;
            }
            if request.newest_first {
                if let Some(last) = last {
                    before = last;
                }
            } else {
                if let Some(last) = last {
                    cursor = last;
                }
            }
        }
        if !completed {
            output.has_more = true;
        }
        Ok(output)
    }

    pub fn subscription_access(&self, token: &str) -> Result<Option<SubscriptionAccess>, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_secs());
        self.subscriptions
            .access(token, now)
            .map_err(|error| error.to_string())
    }

    pub fn issue_subscription(
        &self,
        grant: &felrax_network_engine::proto::message::GroupMembershipGrant,
    ) -> anyhow::Result<(String, u64)> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_secs());
        self.subscriptions.issue(grant, now)
    }

    pub async fn compact(&self) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_secs());
        match self.store.lock().await.compact(
            self.retention_days,
            self.max_history_envelopes,
            self.max_history_bytes,
            now,
        ) {
            Ok(removed) if removed > 0 => {
                log::info!("Felrax retention removed {removed} envelopes")
            }
            Ok(_) => {}
            Err(error) => log::warn!("Felrax retention failed: {error}"),
        }
    }
}

pub type RelayHandle = Arc<Relay>;
