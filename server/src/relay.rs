//! Relay handling in the Felrax server.

use crate::{ServerConfig, store::MessageStore, subscriptions::SubscriptionAccess, validation};
use felrax_network_engine::proto::message::{Envelope, FetchPage, FetchRequest};
use prost::Message as _;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Notify, mpsc};

pub type SubscriberId = u64;
type Subscriber = (
    mpsc::Sender<QueuedEnvelope>,
    Option<SubscriptionAccess>,
    Arc<AtomicUsize>,
);

pub struct Relay {
    store: Mutex<MessageStore>,
    subscribers: Mutex<HashMap<SubscriberId, Subscriber>>,
    next_subscriber: Mutex<u64>,
    stored: Notify,
    max_message_bytes: usize,
    subscriber_capacity: usize,
    max_connections: usize,
    ingress_rate: StdMutex<validation::RateWindow>,
    ingress_bytes_rate: StdMutex<validation::ByteRateWindow>,
    retention_days: u64,
    max_history_envelopes: u64,
    max_history_bytes: u64,
    total_queued_bytes: Arc<AtomicUsize>,
    max_subscriber_buffer_bytes: usize,
    max_total_subscriber_buffer_bytes: usize,
}

impl Relay {
    pub fn open(config: &ServerConfig) -> anyhow::Result<Self> {
        Ok(Self {
            store: Mutex::new(MessageStore::open_with_limit(
                &config.database,
                config.max_database_bytes,
            )?),
            subscribers: Mutex::new(HashMap::new()),
            next_subscriber: Mutex::new(1),
            stored: Notify::new(),
            max_message_bytes: config.max_message_bytes,
            subscriber_capacity: config.subscriber_capacity.max(1),
            max_connections: config.max_connections,
            ingress_rate: StdMutex::new(validation::RateWindow::new(
                config.max_messages_per_second,
            )),
            ingress_bytes_rate: StdMutex::new(validation::ByteRateWindow::new(
                config.max_ingress_bytes_per_second,
            )),
            retention_days: config.retention_days,
            max_history_envelopes: config.max_history_envelopes,
            max_history_bytes: config.max_history_bytes,
            total_queued_bytes: Arc::new(AtomicUsize::new(0)),
            max_subscriber_buffer_bytes: config.max_subscriber_buffer_bytes,
            max_total_subscriber_buffer_bytes: config.max_total_subscriber_buffer_bytes,
        })
    }

    pub async fn subscribe(
        &self,
        access: Option<SubscriptionAccess>,
    ) -> Result<(SubscriberId, mpsc::Receiver<QueuedEnvelope>), String> {
        let mut subscribers = self.subscribers.lock().await;
        if self.max_connections > 0 && subscribers.len() >= self.max_connections {
            return Err("connection limit reached".to_owned());
        }
        let mut next = self.next_subscriber.lock().await;
        let id = *next;
        *next = next.saturating_add(1).max(1);
        let queue_bytes = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel(self.subscriber_capacity);
        subscribers.insert(id, (tx, access, queue_bytes));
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
        if !self
            .ingress_bytes_rate
            .lock()
            .map_err(|_| "byte rate limiter unavailable".to_owned())?
            .allow(encoded_len as u64)
        {
            return Err("byte rate limit exceeded".to_owned());
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_secs());
        // Network clients do not supply trusted state-slot metadata. Keep this
        // false even when the payload sets state_metadata_signed: that flag is
        // not, by itself, authority to supersede stored state.
        let inserted = self
            .store
            .lock()
            .await
            .add_with_state_trust(&envelope, now, false)
            .map_err(|error| error.to_string())?;
        if !inserted {
            return Ok(false);
        }
        self.stored.notify_waiters();
        let mut subscribers = self.subscribers.lock().await;
        subscribers.retain(|id, (tx, access, queue_bytes)| {
            if Some(*id) == exclude {
                return true;
            }
            let delivery = match access {
                Some(access) => {
                    let Some(delivery) = access.filter_envelope(envelope.clone()) else {
                        return true;
                    };
                    delivery
                }
                None => envelope.clone(),
            };
            let bytes = delivery.encoded_len();
            if !charge_queue_bytes(
                queue_bytes,
                &self.total_queued_bytes,
                bytes,
                self.max_subscriber_buffer_bytes,
                self.max_total_subscriber_buffer_bytes,
            ) {
                log::warn!("disconnecting over-budget Felrax subscriber id={id}");
                return false;
            }
            match tx.try_send(QueuedEnvelope {
                envelope: delivery,
                bytes,
                subscriber_bytes: queue_bytes.clone(),
                total_bytes: self.total_queued_bytes.clone(),
            }) {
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
        let Some(access) = access else {
            return self.fetch(request).await;
        };
        self.store
            .lock()
            .await
            .fetch_authorized(request, access)
            .map_err(|error| error.to_string())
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

/// One fanout item whose lifetime owns its subscriber/global byte-budget charge.
pub struct QueuedEnvelope {
    envelope: Envelope,
    bytes: usize,
    subscriber_bytes: Arc<AtomicUsize>,
    total_bytes: Arc<AtomicUsize>,
}

impl QueuedEnvelope {
    pub fn take_envelope(mut self) -> Envelope {
        std::mem::take(&mut self.envelope)
    }
}

impl Drop for QueuedEnvelope {
    fn drop(&mut self) {
        self.subscriber_bytes
            .fetch_sub(self.bytes, Ordering::AcqRel);
        self.total_bytes.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

fn charge_queue_bytes(
    subscriber: &AtomicUsize,
    total: &AtomicUsize,
    bytes: usize,
    subscriber_limit: usize,
    total_limit: usize,
) -> bool {
    let subscriber_used = subscriber
        .fetch_add(bytes, Ordering::AcqRel)
        .saturating_add(bytes);
    let total_used = total
        .fetch_add(bytes, Ordering::AcqRel)
        .saturating_add(bytes);
    if subscriber_used > subscriber_limit || total_used > total_limit {
        subscriber.fetch_sub(bytes, Ordering::AcqRel);
        total.fetch_sub(bytes, Ordering::AcqRel);
        false
    } else {
        true
    }
}
