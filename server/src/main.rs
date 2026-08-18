use futures::Stream;
use prost::Message;
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::UnboundedReceiverStream;
use tonic::{Request, Response, Status, Streaming, transport::Server};

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

use felrax_message::*;

type SubscriberId = u64;
type ResponseStream = Pin<Box<dyn Stream<Item = Result<Envelope, Status>> + Send>>;

struct StoredMessage {
    cursor: u64,
    data: bytes::Bytes,
}

struct MessageStore {
    store_id: String,
    messages: Vec<StoredMessage>,
}

impl MessageStore {
    fn new() -> Self {
        Self {
            store_id: uuid::Uuid::new_v4().to_string(),
            messages: Vec::new(),
        }
    }

    fn add(&mut self, data: bytes::Bytes) {
        let cursor = self.messages.len() as u64 + 1;
        self.messages.push(StoredMessage { cursor, data });
    }

    fn fetch(&self, request: FetchRequest) -> FetchPage {
        const DEFAULT_PAGE_SIZE: usize = 1_000;
        const MAX_PAGE_SIZE: usize = 5_000;
        const DEFAULT_PAGE_BYTES: usize = 256 * 1024;
        const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;

        let limit = if request.limit == 0 {
            DEFAULT_PAGE_SIZE
        } else {
            request.limit as usize
        }
        .min(MAX_PAGE_SIZE);

        let max_bytes = if request.max_bytes == 0 {
            DEFAULT_PAGE_BYTES
        } else {
            request.max_bytes as usize
        }
        .min(MAX_PAGE_BYTES);

        let high_watermark = self.messages.len() as u64;
        let lower = request.after_cursor.min(high_watermark);

        let upper = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request
                .before_cursor
                .min(high_watermark.saturating_add(1))
        };

        let mut selected = Vec::with_capacity(limit);
        let mut selected_bytes = 0usize;

        if lower < upper {
            if request.newest_first {
                let start = upper.saturating_sub(1) as usize;
                let end = lower as usize;

                for message in self.messages[end..start].iter().rev().take(limit) {
                    if !selected.is_empty()
                        && selected_bytes.saturating_add(message.data.len()) > max_bytes
                    {
                        break;
                    }

                    if let Ok(envelope) = Envelope::decode(&message.data[..]) {
                        selected_bytes =
                            selected_bytes.saturating_add(message.data.len());

                        selected.push(StoredEnvelope {
                            cursor: message.cursor,
                            envelope: Some(envelope),
                        });
                    }
                }
            } else {
                let start = lower as usize;
                let end = upper.saturating_sub(1) as usize;

                for message in self.messages[start..end].iter().take(limit) {
                    if !selected.is_empty()
                        && selected_bytes.saturating_add(message.data.len()) > max_bytes
                    {
                        break;
                    }

                    if let Ok(envelope) = Envelope::decode(&message.data[..]) {
                        selected_bytes =
                            selected_bytes.saturating_add(message.data.len());

                        selected.push(StoredEnvelope {
                            cursor: message.cursor,
                            envelope: Some(envelope),
                        });
                    }
                }
            }
        }

        let has_more = selected.last().is_some_and(|item| {
            if request.newest_first {
                item.cursor > lower.saturating_add(1)
            } else {
                item.cursor.saturating_add(1) < upper
            }
        });

        FetchPage {
            store_id: self.store_id.clone(),
            high_watermark,
            items: selected,
            has_more,
        }
    }
}

struct Broadcast {
    subscribers: HashMap<SubscriberId, mpsc::UnboundedSender<Envelope>>,

    // Never derive IDs from subscribers.len().
    // Connections may disappear in arbitrary order, so len()+1 can collide
    // with an existing subscriber and silently replace its sender.
    next_subscriber_id: SubscriberId,
}

impl Broadcast {
    fn new() -> Self {
        Self {
            subscribers: HashMap::new(),
            next_subscriber_id: 1,
        }
    }

    fn add(&mut self, tx: mpsc::UnboundedSender<Envelope>) -> SubscriberId {
        let id = self.allocate_subscriber_id();

        self.subscribers.insert(id, tx);

        log::info!(
            "subscriber connected id={} total={}",
            id,
            self.subscribers.len()
        );

        id
    }

    fn allocate_subscriber_id(&mut self) -> SubscriberId {
        loop {
            let id = self.next_subscriber_id;

            self.next_subscriber_id = self.next_subscriber_id.wrapping_add(1);

            // Keep 0 unused and handle the practically-impossible wraparound
            // case without ever overwriting a live subscriber.
            if self.next_subscriber_id == 0 {
                self.next_subscriber_id = 1;
            }

            if id != 0 && !self.subscribers.contains_key(&id) {
                return id;
            }
        }
    }

    fn remove(&mut self, id: SubscriberId) {
        if self.subscribers.remove(&id).is_some() {
            log::info!(
                "subscriber disconnected id={} total={}",
                id,
                self.subscribers.len()
            );
        }
    }

    /// Broadcast an envelope and return the number of subscribers that
    /// actually accepted it.
    fn send(
        &mut self,
        env: &Envelope,
        exclude_id: Option<SubscriberId>,
    ) -> usize {
        let mut delivered = 0usize;

        self.subscribers.retain(|&id, tx| {
            if Some(id) == exclude_id {
                return true;
            }

            match tx.send(env.clone()) {
                Ok(()) => {
                    delivered += 1;
                    true
                }

                Err(_) => {
                    log::warn!(
                        "dropping dead subscriber id={} while broadcasting message={}",
                        id,
                        short_binary_id(&env.transport_uid)
                    );

                    false
                }
            }
        });

        delivered
    }

    fn len(&self) -> usize {
        self.subscribers.len()
    }
}

pub struct AppState {
    store: Mutex<MessageStore>,
    broadcast: Mutex<Broadcast>,
    mls_epochs: Mutex<HashMap<Vec<u8>, u64>>,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            store: Mutex::new(MessageStore::new()),
            broadcast: Mutex::new(Broadcast::new()),
            mls_epochs: Mutex::new(HashMap::new()),
        })
    }

    async fn store_and_broadcast(
        &self,
        env: Envelope,
        exclude_id: Option<SubscriberId>,
    ) -> bool {
        let is_mls_commit = matches!(
            env.body.as_ref(),
            Some(envelope::Body::Mls(payload))
                if payload.kind == MlsMessageKind::MlsCommit as i32
        );

        if is_mls_commit {
            let Some(envelope::Body::Mls(payload)) = env.body.as_ref() else {
                return false;
            };

            let mut epochs = self.mls_epochs.lock().await;

            if let Some(current) = epochs.get(&env.group_id) {
                if payload.epoch != current.saturating_add(1) {
                    log::warn!(
                        "rejecting MLS commit message={} group={} epoch={} expected={}",
                        short_binary_id(&env.transport_uid),
                        short_binary_id(&env.group_id),
                        payload.epoch,
                        current.saturating_add(1)
                    );

                    return false;
                }
            }

            epochs.insert(env.group_id.clone(), payload.epoch);
        }

        log::debug!(
            "storing message={} group={} body={} sender={:?}",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env),
            exclude_id
        );

        let data = env.encode_to_vec().into();

        {
            let mut store = self.store.lock().await;
            store.add(data);
        }

        let mut broadcast = self.broadcast.lock().await;

        // MLS commits are intentionally echoed to their sender so the sender
        // can observe/apply the server-accepted commit.
        //
        // Normal messages are not echoed back to the stream that sent them.
        let excluded = if is_mls_commit {
            None
        } else {
            exclude_id
        };

        let delivered = broadcast.send(&env, excluded);

        log::info!(
            "broadcast message={} body={} sender={:?} excluded={:?} delivered={} subscribers={}",
            short_binary_id(&env.transport_uid),
            body_kind(&env),
            exclude_id,
            excluded,
            delivered,
            broadcast.len()
        );

        true
    }
}

#[tonic::async_trait]
impl felrax_bus_server::FelraxBus for Arc<AppState> {
    type StreamStream = ResponseStream;

    async fn stream(
        &self,
        request: Request<Streaming<Envelope>>,
    ) -> Result<Response<Self::StreamStream>, Status> {
        let mut inbound = request.into_inner();

        let (tx, rx) = mpsc::unbounded_channel();
        let response_tx = tx.clone();

        let subscriber_id = {
            let mut broadcast = self.broadcast.lock().await;
            broadcast.add(tx)
        };

        log::info!("stream opened subscriber={subscriber_id}");

        let state = self.clone();

        tokio::spawn(async move {
            loop {
                match inbound.message().await {
                    Ok(Some(env)) => {
                        let uid = env.transport_uid.clone();

                        log::info!(
                            "stream RX subscriber={} message={} group={} body={}",
                            subscriber_id,
                            short_binary_id(&env.transport_uid),
                            short_binary_id(&env.group_id),
                            body_kind(&env)
                        );

                        let is_mls_commit = matches!(
                            env.body.as_ref(),
                            Some(envelope::Body::Mls(payload))
                                if payload.kind
                                    == MlsMessageKind::MlsCommit as i32
                        );

                        let ok = state
                            .store_and_broadcast(
                                env,
                                Some(subscriber_id),
                            )
                            .await;

                        if is_mls_commit && !ok {
                            log::warn!(
                                "sending rejected MLS commit ack subscriber={} message={}",
                                subscriber_id,
                                short_binary_id(&uid)
                            );

                            let _ = response_tx.send(Envelope {
                                version: Version::Version1 as i32,
                                transport_uid: uuid::Uuid::new_v4()
                                    .as_bytes()[..8]
                                    .to_vec(),
                                group_id: vec![0; 16],
                                body: Some(envelope::Body::Ack(Ack {
                                    uid,
                                    ok: false,
                                })),
                            });
                        }
                    }

                    Ok(None) => {
                        log::info!(
                            "stream ended normally subscriber={}",
                            subscriber_id
                        );
                        break;
                    }

                    Err(error) => {
                        log::warn!(
                            "stream receive error subscriber={}: {}",
                            subscriber_id,
                            error
                        );
                        break;
                    }
                }
            }

            let mut broadcast = state.broadcast.lock().await;
            broadcast.remove(subscriber_id);
        });

        let outbound = UnboundedReceiverStream::new(rx).map(Ok);

        Ok(Response::new(Box::pin(outbound)))
    }

    async fn send(
        &self,
        request: Request<Envelope>,
    ) -> Result<Response<Ack>, Status> {
        let env = request.into_inner();

        log::info!(
            "unary RX message={} group={} body={}",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env)
        );

        let uid = env.transport_uid.clone();
        let ok = self.store_and_broadcast(env, None).await;

        Ok(Response::new(Ack {
            uid,
            ok,
        }))
    }

    async fn fetch(
        &self,
        request: Request<FetchRequest>,
    ) -> Result<Response<FetchPage>, Status> {
        let request = request.into_inner();

        log::info!(
            "fetch after={} before={} limit={} newest_first={} max_bytes={}",
            request.after_cursor,
            request.before_cursor,
            request.limit,
            request.newest_first,
            request.max_bytes
        );

        let store = self.store.lock().await;

        Ok(Response::new(store.fetch(request)))
    }
}

fn short_binary_id(bytes: &[u8]) -> String {
    const EDGE_BYTES: usize = 4;

    if bytes.is_empty() {
        return "empty".to_owned();
    }

    if bytes.len() <= EDGE_BYTES * 2 {
        return bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    }

    format!(
        "{}…{}",
        bytes[..EDGE_BYTES]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        bytes[bytes.len() - EDGE_BYTES..]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(envelope::Body::Mls(payload)) => {
            match MlsMessageKind::try_from(payload.kind).ok() {
                Some(MlsMessageKind::MlsApplication) => "mls-application",
                Some(MlsMessageKind::MlsCommit) => "mls-commit",
                Some(MlsMessageKind::MlsWelcome) => "mls-welcome",
                _ => "mls",
            }
        }

        Some(envelope::Body::Ack(_)) => "ack",
        Some(envelope::Body::ReplayStatus(_)) => "replay-status",
        Some(envelope::Body::Discovery(_)) => "discovery",
        None => "none",
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info"),
    )
    .init();

    let port =
        std::env::var("PORT").unwrap_or_else(|_| "50051".to_string());

    let addr: std::net::SocketAddr =
        format!("0.0.0.0:{port}").parse()?;

    let state = AppState::new();

    log::info!("Felrax bus server starting on {addr}");

    Server::builder()
        .add_service(
            felrax_bus_server::FelraxBusServer::new(state),
        )
        .serve(addr)
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(index: usize) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            transport_uid: format!("message-{index}").into_bytes(),
            group_id: vec![1; 16],
            body: None,
        }
    }

    fn mls_commit(epoch: u64) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            transport_uid: format!("commit-{epoch}").into_bytes(),
            group_id: vec![9; 16],
            body: Some(envelope::Body::Mls(MlsPayload {
                kind: MlsMessageKind::MlsCommit as i32,
                epoch,
                message: vec![epoch as u8],
                target_device_id: String::new(),
                welcome_metadata: None,
            })),
        }
    }

    #[tokio::test]
    async fn accepts_one_commit_per_next_group_epoch() {
        let state = AppState::new();

        assert!(
            state
                .store_and_broadcast(mls_commit(4), None)
                .await
        );

        assert!(
            !state
                .store_and_broadcast(mls_commit(4), None)
                .await
        );

        assert!(
            !state
                .store_and_broadcast(mls_commit(6), None)
                .await
        );

        assert!(
            state
                .store_and_broadcast(mls_commit(5), None)
                .await
        );

        assert_eq!(state.store.lock().await.messages.len(), 2);
    }

    #[test]
    fn subscriber_ids_do_not_collide_after_disconnect() {
        let mut broadcast = Broadcast::new();

        let (tx1, _rx1) = mpsc::unbounded_channel();
        let (tx2, _rx2) = mpsc::unbounded_channel();

        let id1 = broadcast.add(tx1);
        let id2 = broadcast.add(tx2);

        assert_eq!(id1, 1);
        assert_eq!(id2, 2);

        broadcast.remove(id1);

        let (tx3, _rx3) = mpsc::unbounded_channel();
        let id3 = broadcast.add(tx3);

        // Old len()+1 implementation would return 2 here and overwrite
        // the existing subscriber.
        assert_eq!(id3, 3);

        assert!(broadcast.subscribers.contains_key(&id2));
        assert!(broadcast.subscribers.contains_key(&id3));
        assert_eq!(broadcast.subscribers.len(), 2);
    }

    #[test]
    fn broadcast_reports_actual_delivery_count() {
        let mut broadcast = Broadcast::new();

        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let (tx2, mut rx2) = mpsc::unbounded_channel();

        let id1 = broadcast.add(tx1);
        let _id2 = broadcast.add(tx2);

        let env = envelope(1);

        let delivered = broadcast.send(&env, Some(id1));

        assert_eq!(delivered, 1);

        assert!(rx1.try_recv().is_err());
        assert!(rx2.try_recv().is_ok());
    }

    #[test]
    fn paged_fetch_has_stable_cursor_order_without_materializing_history() {
        let mut store = MessageStore::new();

        for index in 0..2_500 {
            store.add(envelope(index).encode_to_vec().into());
        }

        let first = store.fetch(FetchRequest {
            after_cursor: 0,
            before_cursor: 0,
            limit: 1_000,
            newest_first: true,
            max_bytes: 0,
        });

        assert_eq!(first.items.len(), 1_000);
        assert_eq!(first.items.first().unwrap().cursor, 2_500);
        assert_eq!(first.items.last().unwrap().cursor, 1_501);
        assert!(first.has_more);

        let second = store.fetch(FetchRequest {
            after_cursor: 0,
            before_cursor: 1_501,
            limit: 1_000,
            newest_first: true,
            max_bytes: 0,
        });

        assert_eq!(
            second.items.first().unwrap().cursor,
            1_500
        );

        assert_eq!(
            second.items.last().unwrap().cursor,
            501
        );

        assert!(second.has_more);
    }

    #[test]
    fn paged_fetch_honors_byte_budget() {
        let mut store = MessageStore::new();

        for index in 0..100 {
            store.add(envelope(index).encode_to_vec().into());
        }

        let page = store.fetch(FetchRequest {
            after_cursor: 0,
            before_cursor: 0,
            limit: 100,
            newest_first: false,
            max_bytes: 256,
        });

        let bytes: usize = page
            .items
            .iter()
            .map(|item| {
                item.envelope
                    .as_ref()
                    .unwrap()
                    .encoded_len()
            })
            .sum();

        assert!(bytes <= 256);
        assert!(page.has_more);
    }

    #[test]
    #[ignore = "explicit million-message stress test"]
    fn million_message_history_pages_with_bounded_response_size() {
        let mut store = MessageStore::new();

        for index in 0..1_000_000 {
            store.add(envelope(index).encode_to_vec().into());
        }

        let mut before = 0;
        let mut fetched = 0;

        loop {
            let page = store.fetch(FetchRequest {
                after_cursor: 0,
                before_cursor: before,
                limit: 1_000,
                newest_first: true,
                max_bytes: 0,
            });

            assert!(page.items.len() <= 1_000);

            fetched += page.items.len();

            before = page
                .items
                .last()
                .map(|item| item.cursor)
                .unwrap_or(before);

            if !page.has_more {
                break;
            }
        }

        assert_eq!(fetched, 1_000_000);
    }
}
