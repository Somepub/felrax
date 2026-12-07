//! Relay handling in the Felrax server.

use crate::{
    ServerConfig,
    store::{MessageStore, StoreReader},
    subscriptions::{ClientFilter, SubscriptionAccess},
    validation,
};
use felrax_network_engine::proto::message::{Envelope, FetchPage, FetchRequest};
use prost::Message as _;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex as StdMutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{Mutex, Notify, mpsc},
    time::sleep,
};

pub type SubscriberId = u64;
type Subscriber = (
    mpsc::Sender<QueuedEnvelope>,
    Option<SubscriptionAccess>,
    Arc<AtomicUsize>,
);

const READ_CONNECTIONS: usize = 4;

pub struct Relay {
    store: Mutex<MessageStore>,
    readers: Vec<StdMutex<StoreReader>>,
    next_reader: AtomicUsize,
    group_access: StdMutex<HashMap<Vec<u8>, Vec<u8>>>,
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
        let store = MessageStore::open_with_limit(&config.database, config.max_database_bytes)?;
        let mut readers = Vec::new();
        for _ in 0..READ_CONNECTIONS {
            match store.open_reader()? {
                Some(reader) => readers.push(StdMutex::new(reader)),
                None => break,
            }
        }
        let group_access = store.group_access()?.into_iter().collect();
        Ok(Self {
            group_access: StdMutex::new(group_access),
            store: Mutex::new(store),
            readers,
            next_reader: AtomicUsize::new(0),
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

    pub async fn authorize(&self, filter: ClientFilter) -> Result<SubscriptionAccess, String> {
        let mut groups = HashSet::new();
        for (group_id, token) in filter.groups {
            let registered = self
                .group_access
                .lock()
                .map_err(|_| "group access unavailable".to_owned())?
                .get(&group_id)
                .cloned();
            let allowed = match registered {
                Some(registered) => registered == token,
                None if token.is_empty() => true,
                None => {
                    let registered = self
                        .store
                        .lock()
                        .await
                        .register_group_access(&group_id, &token)
                        .map_err(|error| error.to_string())?;
                    let allowed = registered == token;
                    self.group_access
                        .lock()
                        .map_err(|_| "group access unavailable".to_owned())?
                        .insert(group_id.clone(), registered);
                    allowed
                }
            };
            if allowed {
                groups.insert(group_id);
            } else {
                log::warn!("Felrax group claim rejected: access token does not match");
            }
        }
        Ok(SubscriptionAccess {
            groups,
            device_signing_public_key: filter.device_signing_public_key,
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

    pub async fn update_subscription(
        &self,
        id: SubscriberId,
        access: SubscriptionAccess,
    ) -> Result<(), String> {
        let mut subscribers = self.subscribers.lock().await;
        let Some((_, current_access, _)) = subscribers.get_mut(&id) else {
            return Err("subscriber is no longer connected".to_owned());
        };
        if current_access.is_none() {
            return Err("subscriber has no authenticated filter".to_owned());
        }
        *current_access = Some(access);
        log::debug!("Felrax subscriber filter updated id={id}");
        Ok(())
    }

    pub async fn accept(
        &self,
        envelope: Envelope,
        exclude: Option<SubscriberId>,
    ) -> Result<bool, String> {
        let encoded_len = envelope.encoded_len();
        validation::envelope(&envelope, encoded_len, self.max_message_bytes)?;
        if self.ingress_delay(encoded_len as u64)?.is_some() {
            return Err("rate limit exceeded".to_owned());
        }
        self.admit(envelope, exclude).await
    }

    pub async fn accept_throttled(
        &self,
        envelope: Envelope,
        exclude: Option<SubscriberId>,
    ) -> Result<bool, String> {
        let encoded_len = envelope.encoded_len();
        validation::envelope(&envelope, encoded_len, self.max_message_bytes)?;
        while let Some(delay) = self.ingress_delay(encoded_len as u64)? {
            sleep(delay).await;
        }
        self.admit(envelope, exclude).await
    }

    fn ingress_delay(&self, bytes: u64) -> Result<Option<Duration>, String> {
        let mut messages = self
            .ingress_rate
            .lock()
            .map_err(|_| "rate limiter unavailable".to_owned())?;
        let mut ingress_bytes = self
            .ingress_bytes_rate
            .lock()
            .map_err(|_| "byte rate limiter unavailable".to_owned())?;
        if !ingress_bytes.fits(bytes) {
            return Err("rate limit exceeded".to_owned());
        }
        if !messages.allow() {
            return Ok(Some(messages.retry_after()));
        }
        if !ingress_bytes.allow(bytes) {
            return Ok(Some(ingress_bytes.retry_after()));
        }
        Ok(None)
    }

    async fn admit(
        &self,
        envelope: Envelope,
        exclude: Option<SubscriberId>,
    ) -> Result<bool, String> {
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
        if let Some(reader) = self.reader() {
            return reader.fetch(request).map_err(|error| error.to_string());
        }
        self.store
            .lock()
            .await
            .fetch(request)
            .map_err(|error| error.to_string())
    }

    fn reader(&self) -> Option<MutexGuard<'_, StoreReader>> {
        if self.readers.is_empty() {
            return None;
        }
        let start = self.next_reader.fetch_add(1, Ordering::Relaxed);
        for offset in 0..self.readers.len() {
            if let Ok(reader) = self.readers[(start + offset) % self.readers.len()].try_lock() {
                return Some(reader);
            }
        }
        self.readers[start % self.readers.len()].lock().ok()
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
        if let Some(reader) = self.reader() {
            return reader
                .fetch_authorized(request, access)
                .map_err(|error| error.to_string());
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use felrax_network_engine::proto::message::{TransportPayload, Version, envelope};
    use std::time::Instant;

    fn relay() -> Relay {
        Relay::open(&ServerConfig {
            grpc_bind: "127.0.0.1:0".parse().unwrap(),
            http_bind: "127.0.0.1:0".parse().unwrap(),
            allowed_origins: Vec::new(),
            enforce_websocket_origin: true,
            database: ":memory:".into(),
            max_message_bytes: 1024 * 1024,
            subscriber_capacity: 16,
            max_subscriber_buffer_bytes: 1024 * 1024,
            max_total_subscriber_buffer_bytes: 1024 * 1024,
            max_connections: 16,
            max_messages_per_second: 100,
            max_ingress_bytes_per_second: 1024 * 1024,
            max_messages_per_connection_per_second: 100,
            max_bytes_per_connection_per_second: 1024 * 1024,
            max_database_bytes: 0,
            retention_days: 0,
            max_history_envelopes: 0,
            max_history_bytes: 0,
        })
        .unwrap()
    }

    fn claim(group: u8, token: Option<u8>) -> ClientFilter {
        ClientFilter {
            groups: vec![(
                vec![group; 16],
                token.map(|token| vec![token; 32]).unwrap_or_default(),
            )],
            device_signing_public_key: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_group_is_closed_to_claims_without_its_registered_token() {
        let relay = relay();
        assert_eq!(
            relay
                .authorize(claim(1, Some(5)))
                .await
                .unwrap()
                .groups
                .len(),
            1
        );
        assert!(
            relay
                .authorize(claim(1, None))
                .await
                .unwrap()
                .groups
                .is_empty()
        );
        assert!(
            relay
                .authorize(claim(1, Some(6)))
                .await
                .unwrap()
                .groups
                .is_empty()
        );
        assert_eq!(
            relay
                .authorize(claim(1, Some(5)))
                .await
                .unwrap()
                .groups
                .len(),
            1
        );
    }

    fn message(index: u32) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            transport_uid: index.to_be_bytes().to_vec(),
            group_id: vec![7; 16],
            body: Some(envelope::Body::Transport(TransportPayload {
                sender_device_id: vec![1; 16],
                sequence: u64::from(index),
                payload: vec![1],
                ..TransportPayload::default()
            })),
        }
    }

    #[tokio::test]
    async fn a_burst_over_the_rate_limit_is_slowed_down_and_fully_stored() {
        let relay = relay();
        let started = Instant::now();
        for index in 0..150 {
            assert!(relay.accept_throttled(message(index), None).await.unwrap());
        }
        assert!(started.elapsed() >= Duration::from_millis(500));
        let page = relay
            .fetch(FetchRequest {
                limit: 1_000,
                max_bytes: 1024 * 1024,
                ..FetchRequest::default()
            })
            .await
            .unwrap();
        assert_eq!(page.items.len(), 150);
    }

    #[tokio::test]
    async fn a_single_request_over_the_rate_limit_is_refused() {
        let relay = relay();
        for index in 0..100 {
            relay.accept(message(index), None).await.unwrap();
        }
        assert!(relay.accept(message(100), None).await.is_err());
    }

    #[tokio::test]
    async fn a_group_nobody_registered_stays_open() {
        let relay = relay();
        assert_eq!(
            relay.authorize(claim(2, None)).await.unwrap().groups.len(),
            1
        );
    }
}
