use futures::Stream;
use log::info;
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

        let limit = if request.limit == 0 {
            DEFAULT_PAGE_SIZE
        } else {
            request.limit as usize
        }
        .min(MAX_PAGE_SIZE);
        let high_watermark = self.messages.len() as u64;
        let lower = request.after_cursor.min(high_watermark);
        let upper = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };

        let mut selected = Vec::with_capacity(limit);
        if lower < upper {
            if request.newest_first {
                let start = upper.saturating_sub(1) as usize;
                let end = lower as usize;
                for message in self.messages[end..start].iter().rev().take(limit) {
                    if let Ok(envelope) = Envelope::decode(&message.data[..]) {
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
                    if let Ok(envelope) = Envelope::decode(&message.data[..]) {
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
}

impl Broadcast {
    fn new() -> Self {
        Self {
            subscribers: HashMap::new(),
        }
    }

    fn add(&mut self, tx: mpsc::UnboundedSender<Envelope>) -> SubscriberId {
        let id = self.subscribers.len() as u64 + 1;
        self.subscribers.insert(id, tx);
        id
    }

    fn remove(&mut self, id: SubscriberId) {
        self.subscribers.remove(&id);
    }

    fn send(&mut self, env: &Envelope, exclude_id: Option<SubscriberId>) -> usize {
        self.subscribers.retain(|&id, tx| {
            if Some(id) == exclude_id {
                return true;
            }
            tx.send(env.clone()).is_ok()
        });
        self.subscribers.len()
    }
}

pub struct AppState {
    store: Mutex<MessageStore>,
    broadcast: Mutex<Broadcast>,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            store: Mutex::new(MessageStore::new()),
            broadcast: Mutex::new(Broadcast::new()),
        })
    }

    async fn store_and_broadcast(&self, env: Envelope, exclude_id: Option<SubscriberId>) {
        let data = env.encode_to_vec().into();

        {
            let mut store = self.store.lock().await;
            store.add(data);
        }

        let mut broadcast = self.broadcast.lock().await;
        let count = broadcast.send(&env, exclude_id);
        info!("broadcast to {} subscribers", count);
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

        let subscriber_id = {
            let mut b = self.broadcast.lock().await;
            b.add(tx)
        };

        let state = self.clone();
        tokio::spawn(async move {
            while let Ok(Some(env)) = inbound.message().await {
                state.store_and_broadcast(env, Some(subscriber_id)).await;
            }
            let mut b = state.broadcast.lock().await;
            b.remove(subscriber_id);
        });

        let outbound = UnboundedReceiverStream::new(rx).map(Ok);
        Ok(Response::new(Box::pin(outbound)))
    }

    async fn send(&self, request: Request<Envelope>) -> Result<Response<Ack>, Status> {
        let env = request.into_inner();
        self.store_and_broadcast(env, None).await;
        Ok(Response::new(Ack {
            uid: Vec::new(),
            ok: true,
        }))
    }

    async fn fetch(&self, request: Request<FetchRequest>) -> Result<Response<FetchPage>, Status> {
        let request = request.into_inner();
        info!("fetch request: {:?}", request);
        let store = self.store.lock().await;
        Ok(Response::new(store.fetch(request)))
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let port = std::env::var("PORT").unwrap_or_else(|_| "50051".to_string());
    let addr: std::net::SocketAddr = format!("0.0.0.0:{}", port).parse()?;
    let state = AppState::new();

    info!("Felrax bus server starting on {}", addr);

    Server::builder()
        .add_service(felrax_bus_server::FelraxBusServer::new(state))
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
        });
        assert_eq!(second.items.first().unwrap().cursor, 1_500);
        assert_eq!(second.items.last().unwrap().cursor, 501);
        assert!(second.has_more);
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
