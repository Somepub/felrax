use futures::Stream;
use log::info;
use prost::Message;
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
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
    ts: u64,
    data: bytes::Bytes,
}

struct MessageStore {
    messages: Vec<StoredMessage>,
}

impl MessageStore {
    fn new() -> Self {
        Self {
            messages: Vec::new(),
        }
    }

    fn add(&mut self, ts_unix_ms: u64, data: bytes::Bytes) {
        self.messages.push(StoredMessage {
            ts: ts_unix_ms,
            data,
        });
    }

    fn fetch(&self, since_unix_ms: u64, limit: u32) -> Vec<Envelope> {
        let limit = if limit == 0 {
            usize::MAX
        } else {
            limit as usize
        };
        let mut results = Vec::new();

        for msg in self.messages.iter().rev() {
            if msg.ts < since_unix_ms {
                continue;
            }

            if let Ok(env) = Envelope::decode(&msg.data[..]) {
                results.push(env);
                if results.len() >= limit {
                    break;
                }
            }
        }

        results.reverse();
        results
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
        let ts_unix_ms = envelope_timestamp_ms(&env);
        let data = env.encode_to_vec().into();

        {
            let mut store = self.store.lock().await;
            store.add(ts_unix_ms, data);
        }

        let mut broadcast = self.broadcast.lock().await;
        let count = broadcast.send(&env, exclude_id);
        info!("broadcast to {} subscribers", count);
    }
}

fn envelope_timestamp_ms(env: &Envelope) -> u64 {
    if let Some(ts) = &env.ts {
        (ts.seconds as u64 * 1000) + (ts.nanos as u64 / 1_000_000)
    } else {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }
}

#[tonic::async_trait]
impl felrax_bus_server::FelraxBus for Arc<AppState> {
    type StreamStream = ResponseStream;
    type FetchStream = ResponseStream;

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
            uid: String::new(),
            ok: true,
        }))
    }

    async fn fetch(
        &self,
        request: Request<FetchRequest>,
    ) -> Result<Response<Self::FetchStream>, Status> {
        let req = request.into_inner();
        info!("fetch request: {:?}", req);
        let store = self.store.lock().await;
        let results = store.fetch(req.since_unix_ms, req.limit);
        let stream = tokio_stream::iter(results.into_iter().map(Ok));
        Ok(Response::new(Box::pin(stream)))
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
