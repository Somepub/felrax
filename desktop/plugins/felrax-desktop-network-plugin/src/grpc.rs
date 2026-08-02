use crate::felrax_message::felrax_bus_client::FelraxBusClient;
use crate::felrax_message::{Envelope, FetchRequest, ReplayCache, envelope};

use anyhow::{Context, Result};
use log::{error, info, warn};
use prost::Message as _;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::sleep;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Channel, Endpoint};

const FETCH_PAGE_SIZE: u32 = 1_000;
const REPLAY_PAGE_SIZE: usize = 100;

pub struct HistorySync {
    pub replay: Vec<Envelope>,
    pub cache: ReplayCache,
    pub scanned: usize,
}

pub fn load_replay_cache() -> Option<ReplayCache> {
    let path = replay_cache_path()?;
    let bytes = std::fs::read(path).ok()?;
    ReplayCache::decode(bytes.as_slice()).ok()
}

pub fn save_replay_cache(cache: &ReplayCache) {
    let Some(path) = replay_cache_path() else {
        return;
    };
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        warn!("failed to create replay cache directory: {error}");
        return;
    }
    let temp = path.with_extension("tmp");
    if let Err(error) = std::fs::write(&temp, cache.encode_to_vec()) {
        warn!("failed to write replay cache: {error}");
        return;
    }
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    if let Err(error) = std::fs::rename(&temp, &path) {
        warn!("failed to install replay cache: {error}");
    }
}

pub fn ordered_replay(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    let mut plis = Vec::new();
    let mut objects = Vec::new();
    for envelope in envelopes {
        if envelope
            .body
            .as_ref()
            .and_then(|body| match body {
                envelope::Body::Encrypted(payload) => Some(payload.expires_at != 0),
                _ => None,
            })
            .unwrap_or(false)
        {
            plis.push(envelope);
        } else {
            objects.push(envelope);
        }
    }

    let mut ordered = Vec::with_capacity(plis.len() + objects.len());
    let mut pli = plis.into_iter();
    let mut object = objects.into_iter();
    loop {
        let before = ordered.len();
        ordered.extend(pli.by_ref().take(REPLAY_PAGE_SIZE));
        ordered.extend(object.by_ref().take(REPLAY_PAGE_SIZE));
        if ordered.len() == before {
            break;
        }
    }
    ordered
}

pub async fn sync_history(addr: &str, cached: Option<ReplayCache>) -> Result<HistorySync> {
    let url = format!("http://{}", addr);
    let channel = configured_endpoint(url)?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);

    if let Some(cache) = cached {
        let first = fetch_page(&mut client, cache.cursor, 0, false).await?;
        if first.store_id == cache.store_id {
            let mut snapshot = snapshot_map(cache.snapshot);
            let mut replay = HashMap::<Vec<u8>, Envelope>::new();
            let mut scanned = 0;
            let mut after = cache.cursor;
            let high_watermark = first.high_watermark;
            let mut page = first;

            loop {
                scanned += page.items.len();
                apply_forward_page(&mut snapshot, &mut replay, &page.items);
                after = page.items.last().map(|item| item.cursor).unwrap_or(after);
                if !page.has_more {
                    break;
                }
                page =
                    fetch_page(&mut client, after, high_watermark.saturating_add(1), false).await?;
            }

            let cache = ReplayCache {
                store_id: page.store_id,
                cursor: high_watermark,
                snapshot: snapshot.into_values().collect(),
            };
            return Ok(HistorySync {
                replay: ordered_replay(replay.into_values()),
                cache,
                scanned,
            });
        }
        info!("server store changed; rebuilding replay cache");
    }

    let mut before = 0;
    let mut seen = HashSet::<Vec<u8>>::new();
    let mut snapshot = HashMap::<Vec<u8>, Envelope>::new();
    let mut scanned = 0;
    let mut store_id = String::new();
    let mut high_watermark = 0;

    loop {
        let page = fetch_page(&mut client, 0, before, true).await?;
        if store_id.is_empty() {
            store_id = page.store_id.clone();
            high_watermark = page.high_watermark;
        }
        scanned += page.items.len();
        for item in &page.items {
            let Some(envelope) = item.envelope.as_ref() else {
                continue;
            };
            let Some(payload) = encrypted_payload(envelope) else {
                continue;
            };
            if payload.snapshot_key.is_empty() || !seen.insert(payload.snapshot_key.clone()) {
                continue;
            }
            if payload.snapshot_visible && !expired(payload.expires_at) {
                snapshot.insert(payload.snapshot_key.clone(), envelope.clone());
            }
        }
        before = page.items.last().map(|item| item.cursor).unwrap_or(before);
        if !page.has_more {
            break;
        }
    }

    let replay = ordered_replay(snapshot.values().cloned());
    let cache = ReplayCache {
        store_id,
        cursor: high_watermark,
        snapshot: snapshot.into_values().collect(),
    };
    info!(
        "scanned {} historical messages; replaying {} current map objects",
        scanned,
        replay.len()
    );
    Ok(HistorySync {
        replay,
        cache,
        scanned,
    })
}

async fn fetch_page(
    client: &mut FelraxBusClient<Channel>,
    after_cursor: u64,
    before_cursor: u64,
    newest_first: bool,
) -> Result<crate::felrax_message::FetchPage> {
    Ok(client
        .fetch(tonic::Request::new(FetchRequest {
            after_cursor,
            before_cursor,
            limit: FETCH_PAGE_SIZE,
            newest_first,
        }))
        .await?
        .into_inner())
}

fn snapshot_map(envelopes: Vec<Envelope>) -> HashMap<Vec<u8>, Envelope> {
    envelopes
        .into_iter()
        .filter_map(|envelope| {
            let key = encrypted_payload(&envelope)?.snapshot_key.clone();
            (!key.is_empty()).then_some((key, envelope))
        })
        .collect()
}

fn apply_forward_page(
    snapshot: &mut HashMap<Vec<u8>, Envelope>,
    replay: &mut HashMap<Vec<u8>, Envelope>,
    items: &[crate::felrax_message::StoredEnvelope],
) {
    for item in items {
        let Some(envelope) = item.envelope.as_ref() else {
            continue;
        };
        let Some(payload) = encrypted_payload(envelope) else {
            continue;
        };
        if payload.snapshot_key.is_empty() {
            continue;
        }
        let key = payload.snapshot_key.clone();
        replay.insert(key.clone(), envelope.clone());
        if payload.snapshot_visible && !expired(payload.expires_at) {
            snapshot.insert(key, envelope.clone());
        } else {
            snapshot.remove(&key);
        }
    }
}

fn encrypted_payload(envelope: &Envelope) -> Option<&crate::felrax_message::EncryptedPayload> {
    match envelope.body.as_ref()? {
        envelope::Body::Encrypted(payload) => Some(payload),
        _ => None,
    }
}

fn expired(expires_at: u64) -> bool {
    expires_at != 0
        && std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            > expires_at
}

fn replay_cache_path() -> Option<PathBuf> {
    if let Some(directory) = std::env::var_os("FELRAX_PLUGIN_CACHE_DIR") {
        return Some(PathBuf::from(directory).join("map-replay.pb"));
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|path| {
                path.join("Felrax")
                    .join("network-plugin")
                    .join("map-replay.pb")
            });
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|path| path.join(".local").join("share"))
            })
            .map(|path| {
                path.join("felrax")
                    .join("network-plugin")
                    .join("map-replay.pb")
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::felrax_message::{EncryptedPayload, Version};

    fn snapshot_envelope(index: usize, keys: usize) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            transport_uid: format!("history-{index}").into_bytes(),
            group_id: vec![7; 16],
            body: Some(envelope::Body::Encrypted(EncryptedPayload {
                nonce: vec![0; 24],
                ciphertext: vec![0; 32],
                snapshot_key: (index % keys).to_le_bytes().to_vec(),
                snapshot_visible: true,
                expires_at: if index % 2 == 0 { u64::MAX } else { 0 },
            })),
        }
    }

    #[test]
    fn replay_order_prioritizes_pli_in_pages_of_one_hundred() {
        let ordered = ordered_replay((0..450).map(|index| snapshot_envelope(index, 450)));
        assert_eq!(ordered.len(), 450);
        assert!(
            ordered[..100]
                .iter()
                .all(|envelope| encrypted_payload(envelope).unwrap().expires_at != 0)
        );
        assert!(
            ordered[100..200]
                .iter()
                .all(|envelope| encrypted_payload(envelope).unwrap().expires_at == 0)
        );
    }

    #[test]
    #[ignore = "explicit million-message stress test"]
    fn million_messages_compact_to_live_key_count() {
        let mut seen = HashSet::new();
        let mut snapshot = HashMap::new();
        for index in (0..1_000_000).rev() {
            let envelope = snapshot_envelope(index, 10_000);
            let payload = encrypted_payload(&envelope).unwrap();
            if seen.insert(payload.snapshot_key.clone()) {
                snapshot.insert(payload.snapshot_key.clone(), envelope);
            }
        }
        assert_eq!(seen.len(), 10_000);
        assert_eq!(snapshot.len(), 10_000);
    }
}

pub struct GrpcClient {
    tx: mpsc::Sender<Envelope>,
}

impl GrpcClient {
    pub async fn start<F, G>(addr: &str, on_event: F, on_connected: G) -> Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
        G: Fn(u64) + Send + Sync + 'static,
    {
        let (tx, mut rx) = mpsc::channel::<Envelope>(4_096);
        let on_event = Arc::new(on_event);
        let on_connected = Arc::new(on_connected);
        let addr = addr.to_owned();

        tokio::spawn({
            let on_event = on_event.clone();
            let on_connected = on_connected.clone();
            async move {
                let mut pending = None;
                let mut reconnect_delay = Duration::from_millis(250);
                let mut generation = 0_u64;

                loop {
                    let channel =
                        match Self::connect_with_retry(&addr, Duration::from_secs(10)).await {
                            Ok(channel) => channel,
                            Err(e) => {
                                error!(
                                    "grpc connection failed: {e:#}; retrying in {reconnect_delay:?}"
                                );
                                sleep(reconnect_delay).await;
                                reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                                continue;
                            }
                        };

                    let mut client = FelraxBusClient::new(channel);
                    let (stream_tx, stream_rx) = mpsc::channel::<Envelope>(128);
                    let outbound = ReceiverStream::new(stream_rx);
                    let mut response = match client.stream(tonic::Request::new(outbound)).await {
                        Ok(response) => response.into_inner(),
                        Err(e) => {
                            error!("grpc stream setup failed: {e:#}");
                            sleep(reconnect_delay).await;
                            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                            continue;
                        }
                    };

                    info!("grpc stream established");
                    generation = generation.saturating_add(1);
                    (on_connected)(generation);
                    reconnect_delay = Duration::from_millis(250);

                    if let Some(env) = pending.take()
                        && let Err(e) = stream_tx.send(env).await
                    {
                        pending = Some(e.0);
                        continue;
                    }

                    loop {
                        tokio::select! {
                            outbound = rx.recv() => {
                                let Some(env) = outbound else {
                                    info!("grpc outbound channel closed");
                                    return;
                                };
                                if let Err(e) = stream_tx.send(env).await {
                                    pending = Some(e.0);
                                    break;
                                }
                            }
                            inbound = response.message() => {
                                match inbound {
                                    Ok(Some(env)) => (on_event)(env),
                                    Ok(None) => {
                                        warn!("grpc stream ended by server; reconnecting");
                                        break;
                                    }
                                    Err(e) => {
                                        warn!("grpc stream receive failed: {e:#}; reconnecting");
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    sleep(reconnect_delay).await;
                }
            }
        });

        Ok(Arc::new(Self { tx }))
    }

    async fn connect_with_retry(addr: &str, timeout: Duration) -> Result<Channel> {
        let url = format!("http://{}", addr);
        let start = std::time::Instant::now();
        let mut last_error = None;

        while start.elapsed() < timeout {
            match configured_endpoint(url.clone())?.connect().await {
                Ok(channel) => {
                    return Ok(channel);
                }
                Err(e) => {
                    last_error = Some(e);
                    sleep(Duration::from_millis(500)).await;
                }
            }
        }

        Err(last_error
            .map(|e| anyhow::anyhow!("grpc connection timeout: {:#}", e))
            .unwrap_or_else(|| anyhow::anyhow!("grpc connection timeout")))
    }

    pub async fn send(&self, env: Envelope) {
        let _ = self.tx.send(env).await;
    }
}

fn configured_endpoint(url: String) -> Result<Endpoint> {
    Ok(Channel::from_shared(url)
        .context("invalid grpc url")?
        .tcp_keepalive(Some(Duration::from_secs(30)))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .keep_alive_timeout(Duration::from_secs(10))
        .keep_alive_while_idle(true))
}
