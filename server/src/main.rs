use futures::Stream;
use log::info;
use prost::Message;
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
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
    ts_unix_ms: u64,
    msg_type: String,
    data: bytes::Bytes,
}

struct MessageStore {
    messages: Vec<StoredMessage>,
    by_type: HashMap<String, Vec<usize>>,
}

impl MessageStore {
    fn new() -> Self {
        Self {
            messages: Vec::new(),
            by_type: HashMap::new(),
        }
    }

    fn add(&mut self, msg_type: String, ts_unix_ms: u64, data: bytes::Bytes) {
        let idx = self.messages.len();
        self.messages.push(StoredMessage {
            ts_unix_ms,
            msg_type: msg_type.clone(),
            data,
        });
        self.by_type.entry(msg_type).or_default().push(idx);
    }

    fn fetch(&self, types: &[String], since_unix_ms: u64, limit: u32) -> Vec<Envelope> {
        let limit = if limit == 0 {
            usize::MAX
        } else {
            limit as usize
        };
        let mut results = Vec::new();
        let type_set: Option<std::collections::HashSet<&str>> = if types.is_empty() {
            None
        } else {
            Some(types.iter().map(|s| s.as_str()).collect())
        };

        for msg in self.messages.iter().rev() {
            if msg.ts_unix_ms < since_unix_ms {
                continue;
            }
            if let Some(ref types) = type_set {
                if !types.contains(msg.msg_type.as_str()) {
                    continue;
                }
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

    fn evict(&mut self, older_than_unix_ms: u64) {
        let before = self.messages.len();
        self.messages.retain(|m| m.ts_unix_ms >= older_than_unix_ms);
        if self.messages.len() < before {
            self.by_type.clear();
            for (i, msg) in self.messages.iter().enumerate() {
                self.by_type
                    .entry(msg.msg_type.clone())
                    .or_default()
                    .push(i);
            }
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
        let msg_type = extract_message_type(&env).to_string();
        let ts_unix_ms = envelope_timestamp_ms(&env);
        let data = env.encode_to_vec().into();

        {
            let mut store = self.store.lock().await;
            store.add(msg_type, ts_unix_ms, data);
        }

        let mut broadcast = self.broadcast.lock().await;
        let count = broadcast.send(&env, exclude_id);
        info!("broadcast to {} subscribers", count);
    }
}

fn extract_message_type(env: &Envelope) -> &str {
    match &env.body {
        Some(envelope::Body::Command(cmd)) => match &cmd.cmd {
            Some(command::Cmd::AddFeature(f)) => {
                match f.feature.as_ref().and_then(|feat| feat.geom.as_ref()) {
                    Some(feature::Geom::Pli(_)) => "pli",
                    Some(feature::Geom::Milsymbol(_)) => "milsymbol",
                    Some(feature::Geom::Text(_)) => "text",
                    Some(feature::Geom::Dot(_)) => "dot",
                    Some(feature::Geom::Rectangle(_)) => "rectangle",
                    Some(feature::Geom::Circle(_)) => "circle",
                    None => "add_feature",
                }
            }
            Some(command::Cmd::RemoveFeature(_)) => "remove_feature",
            Some(command::Cmd::ChatMessage(_)) => "chat_message",
            Some(command::Cmd::VideoFrame(_)) => "video_frame",
            Some(command::Cmd::StreamAnnounce(_)) => "stream_announce",
            Some(command::Cmd::WebrtcSignal(_)) => "webrtc_signal",
            None => "unknown",
        },
        Some(envelope::Body::Event(ev)) => match &ev.ev {
            Some(event::Ev::FeatureAdded(f)) => {
                match f.feature.as_ref().and_then(|feat| feat.geom.as_ref()) {
                    Some(feature::Geom::Pli(_)) => "pli",
                    Some(feature::Geom::Milsymbol(_)) => "milsymbol",
                    Some(feature::Geom::Text(_)) => "text",
                    Some(feature::Geom::Dot(_)) => "dot",
                    Some(feature::Geom::Rectangle(_)) => "rectangle",
                    Some(feature::Geom::Circle(_)) => "circle",
                    None => "feature_added",
                }
            }
            Some(event::Ev::FeatureRemoved(_)) => "feature_removed",
            Some(event::Ev::ChatMessage(_)) => "chat_message",
            Some(event::Ev::VideoFrame(_)) => "video_frame",
            Some(event::Ev::StreamAnnounce(_)) => "stream_announce",
            Some(event::Ev::WebrtcSignal(_)) => "webrtc_signal",
            None => "unknown",
        },
        Some(envelope::Body::Ack(_)) => "ack",
        None => "unknown",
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
        let results = store.fetch(&req.message_types, req.since_unix_ms, req.limit);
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

    let evict_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let cutoff = (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64)
                .saturating_sub(30 * 60 * 1000);
            let mut store = evict_state.store.lock().await;
            store.evict(cutoff);
        }
    });

    info!("Felrax bus server starting on {}", addr);

    Server::builder()
        .add_service(felrax_bus_server::FelraxBusServer::new(state))
        .serve(addr)
        .await?;

    Ok(())
}
