use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_network_engine::proto::message::*;
use futures::Stream;
use prost::Message;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::{Mutex, Notify, mpsc};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::UnboundedReceiverStream;
use tonic::{Request, Response, Status, Streaming, transport::Server};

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
            request.before_cursor.min(high_watermark.saturating_add(1))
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
                        selected_bytes = selected_bytes.saturating_add(message.data.len());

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
                        selected_bytes = selected_bytes.saturating_add(message.data.len());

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

    fn send(&mut self, env: &Envelope, exclude_id: Option<SubscriberId>) -> usize {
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
    stored: Notify,
}

struct FelraxBusService(Arc<AppState>);

impl Deref for FelraxBusService {
    type Target = AppState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AppState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            store: Mutex::new(MessageStore::new()),
            broadcast: Mutex::new(Broadcast::new()),
            stored: Notify::new(),
        })
    }

    async fn store_and_broadcast(&self, env: Envelope, exclude_id: Option<SubscriberId>) -> bool {
        log::debug!(
            "storing message={} group={} body={} sender={:?}",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env),
            exclude_id
        );

        let data = env.encode_to_vec().into();

        let mut store = self.store.lock().await;
        store.add(data);
        drop(store);
        self.stored.notify_waiters();

        let mut broadcast = self.broadcast.lock().await;

        let delivered = broadcast.send(&env, exclude_id);

        log::info!(
            "broadcast message={} body={} sender={:?} excluded={:?} delivered={} subscribers={}",
            short_binary_id(&env.transport_uid),
            body_kind(&env),
            exclude_id,
            exclude_id,
            delivered,
            broadcast.len()
        );

        true
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestFetchRequest {
    #[serde(default)]
    after_cursor: u64,
    #[serde(default)]
    before_cursor: u64,
    #[serde(default = "rest_page_limit")]
    limit: u32,
    #[serde(default)]
    newest_first: bool,
    #[serde(default = "rest_page_bytes")]
    max_bytes: u32,
    #[serde(default = "rest_wait_ms")]
    wait_ms: u64,
}

fn rest_page_limit() -> u32 {
    1_000
}

fn rest_page_bytes() -> u32 {
    256 * 1024
}

fn rest_wait_ms() -> u64 {
    25_000
}

impl RestFetchRequest {
    fn proto(&self) -> FetchRequest {
        FetchRequest {
            after_cursor: self.after_cursor,
            before_cursor: self.before_cursor,
            limit: self.limit,
            newest_first: self.newest_first,
            max_bytes: self.max_bytes,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestStoredEnvelope {
    cursor: u64,
    bytes: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestFetchPage {
    store_id: String,
    high_watermark: u64,
    items: Vec<RestStoredEnvelope>,
    has_more: bool,
}

impl From<FetchPage> for RestFetchPage {
    fn from(page: FetchPage) -> Self {
        Self {
            store_id: page.store_id,
            high_watermark: page.high_watermark,
            items: page
                .items
                .into_iter()
                .filter_map(|item| {
                    item.envelope.map(|envelope| RestStoredEnvelope {
                        cursor: item.cursor,
                        bytes: BASE64.encode(envelope.encode_to_vec()),
                    })
                })
                .collect(),
            has_more: page.has_more,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestSendResult {
    accepted: bool,
    transport_uid: String,
}

async fn rest_health() -> &'static str {
    "ok"
}

async fn rest_send(
    State(state): State<Arc<AppState>>,
    bytes: Bytes,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let envelope = Envelope::decode(bytes).map_err(|error| {
        (
            StatusCode::BAD_REQUEST,
            format!("invalid envelope: {error}"),
        )
    })?;
    let transport_uid = BASE64.encode(&envelope.transport_uid);
    let accepted = state.store_and_broadcast(envelope, None).await;
    Ok((
        StatusCode::ACCEPTED,
        Json(RestSendResult {
            accepted,
            transport_uid,
        }),
    ))
}

async fn rest_fetch(
    State(state): State<Arc<AppState>>,
    Query(request): Query<RestFetchRequest>,
) -> Json<RestFetchPage> {
    let page = state.store.lock().await.fetch(request.proto());
    Json(page.into())
}

async fn rest_live(
    State(state): State<Arc<AppState>>,
    Query(request): Query<RestFetchRequest>,
) -> Json<RestFetchPage> {
    let notified = state.stored.notified();
    let mut page = state.store.lock().await.fetch(request.proto());
    if page.items.is_empty() && page.high_watermark <= request.after_cursor {
        let wait = request.wait_ms.clamp(100, 30_000);
        let _ = tokio::time::timeout(std::time::Duration::from_millis(wait), notified).await;
        page = state.store.lock().await.fetch(request.proto());
    }
    Json(page.into())
}

fn rest_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(rest_health))
        .route("/v1/envelopes", post(rest_send).get(rest_fetch))
        .route("/v1/live", get(rest_live))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .layer(tower_http::cors::CorsLayer::permissive())
        .with_state(state)
}

#[tonic::async_trait]
impl felrax_bus_server::FelraxBus for FelraxBusService {
    type StreamStream = ResponseStream;

    async fn stream(
        &self,
        request: Request<Streaming<Envelope>>,
    ) -> Result<Response<Self::StreamStream>, Status> {
        let mut inbound = request.into_inner();

        let (tx, rx) = mpsc::unbounded_channel();

        let subscriber_id = {
            let mut broadcast = self.broadcast.lock().await;
            broadcast.add(tx)
        };

        log::info!("stream opened subscriber={subscriber_id}");

        let state = self.0.clone();

        tokio::spawn(async move {
            loop {
                match inbound.message().await {
                    Ok(Some(env)) => {
                        log::info!(
                            "stream RX subscriber={} message={} group={} body={}",
                            subscriber_id,
                            short_binary_id(&env.transport_uid),
                            short_binary_id(&env.group_id),
                            body_kind(&env)
                        );

                        state.store_and_broadcast(env, Some(subscriber_id)).await;
                    }

                    Ok(None) => {
                        log::info!("stream ended normally subscriber={}", subscriber_id);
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

    async fn send(&self, request: Request<Envelope>) -> Result<Response<Ack>, Status> {
        let env = request.into_inner();

        log::info!(
            "unary RX message={} group={} body={}",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env)
        );

        let uid = env.transport_uid.clone();
        let ok = self.store_and_broadcast(env, None).await;

        Ok(Response::new(Ack { uid, ok }))
    }

    async fn fetch(&self, request: Request<FetchRequest>) -> Result<Response<FetchPage>, Status> {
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
        return bytes.iter().map(|byte| format!("{byte:02x}")).collect();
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
        Some(envelope::Body::Mls(payload)) => match MlsMessageKind::try_from(payload.kind).ok() {
            Some(MlsMessageKind::MlsApplication) => "mls-application",
            Some(MlsMessageKind::MlsCommit) => "mls-commit",
            _ => "mls",
        },

        Some(envelope::Body::Ack(_)) => "ack",
        Some(envelope::Body::ReplayStatus(_)) => "replay-status",
        Some(envelope::Body::Discovery(_)) => "discovery",
        Some(envelope::Body::StaticGroup(_)) => "static-group",
        Some(envelope::Body::Transport(_)) => "transport-only",
        None => "none",
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let port = std::env::var("PORT").unwrap_or_else(|_| "50051".to_string());
    let addr: std::net::SocketAddr = format!("0.0.0.0:{port}").parse()?;
    let http_port = std::env::var("HTTP_PORT").unwrap_or_else(|_| "8080".to_string());
    let http_addr: std::net::SocketAddr = format!("0.0.0.0:{http_port}").parse()?;

    let state = AppState::new();

    log::info!("Felrax gRPC server starting on {addr}");
    log::info!("Felrax REST server starting on {http_addr}");

    let grpc = Server::builder()
        .add_service(felrax_bus_server::FelraxBusServer::new(FelraxBusService(
            state.clone(),
        )))
        .serve(addr);
    let listener = tokio::net::TcpListener::bind(http_addr).await?;
    let rest = axum::serve(listener, rest_router(state));
    tokio::select! {
        result = grpc => result?,
        result = rest => result?,
    }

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
            })),
        }
    }

    #[tokio::test]
    async fn relays_commits_without_group_state() {
        let state = AppState::new();

        assert!(state.store_and_broadcast(mls_commit(4), None).await);
        assert!(state.store_and_broadcast(mls_commit(4), None).await);
        assert!(state.store_and_broadcast(mls_commit(6), None).await);

        assert_eq!(state.store.lock().await.messages.len(), 3);
    }

    #[tokio::test]
    async fn rest_live_wakes_for_the_next_stored_envelope() {
        let state = AppState::new();
        let request = RestFetchRequest {
            after_cursor: 0,
            before_cursor: 0,
            limit: 10,
            newest_first: false,
            max_bytes: 4_096,
            wait_ms: 1_000,
        };
        let waiting_state = state.clone();
        let waiting =
            tokio::spawn(async move { rest_live(State(waiting_state), Query(request)).await.0 });

        tokio::task::yield_now().await;
        state.store_and_broadcast(envelope(7), None).await;

        let page = waiting.await.unwrap();
        assert_eq!(page.high_watermark, 1);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].cursor, 1);
        assert_eq!(
            Envelope::decode(BASE64.decode(&page.items[0].bytes).unwrap().as_slice())
                .unwrap()
                .transport_uid,
            b"message-7"
        );
    }

    #[test]
    fn rest_history_uses_the_same_stable_cursors_as_grpc() {
        let mut store = MessageStore::new();
        for index in 0..3 {
            store.add(envelope(index).encode_to_vec().into());
        }

        let page: RestFetchPage = store
            .fetch(FetchRequest {
                after_cursor: 1,
                before_cursor: 0,
                limit: 10,
                newest_first: false,
                max_bytes: 4_096,
            })
            .into();

        assert_eq!(page.high_watermark, 3);
        assert_eq!(
            page.items
                .iter()
                .map(|item| item.cursor)
                .collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert!(!page.has_more);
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

        assert_eq!(second.items.first().unwrap().cursor, 1_500);

        assert_eq!(second.items.last().unwrap().cursor, 501);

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
            .map(|item| item.envelope.as_ref().unwrap().encoded_len())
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

            before = page.items.last().map(|item| item.cursor).unwrap_or(before);

            if !page.has_more {
                break;
            }
        }

        assert_eq!(fetched, 1_000_000);
    }
}
