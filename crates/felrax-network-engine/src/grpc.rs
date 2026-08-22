use crate::proto::discovery::{DiscoveryPacket, discovery_packet};
use crate::proto::message::{
    Envelope, FetchPage, FetchRequest, ReplayCache, envelope, felrax_bus_client::FelraxBusClient,
};
use anyhow::{Context, Result};
use prost::Message as _;
use std::{
    collections::HashMap,
    fmt::Write as _,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc;
use tokio::sync::watch;
use tokio::time::sleep;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Channel, Endpoint};

const FETCH_PAGE_SIZE: u32 = 1_000;
const REPLAY_CACHE_SCHEMA_VERSION: u32 = 1;

pub struct HistorySync {
    pub cached_replay: Vec<Envelope>,
    pub replay: Vec<Envelope>,
    pub cache: ReplayCache,
    pub scanned: usize,
}

#[derive(Clone, Debug)]
pub struct ReplayCacheStore {
    path: PathBuf,
}

impl ReplayCacheStore {
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Option<ReplayCache> {
        let bytes = std::fs::read(&self.path).ok()?;
        let cache = ReplayCache::decode(bytes.as_slice()).ok()?;
        if cache.schema_version != REPLAY_CACHE_SCHEMA_VERSION {
            log::info!(
                "ignoring network replay cache schema={} expected={}",
                cache.schema_version,
                REPLAY_CACHE_SCHEMA_VERSION
            );
            return None;
        }
        Some(cache)
    }

    pub fn save(&self, cache: &ReplayCache) {
        if let Some(parent) = self.path.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                log::warn!("failed to create replay cache directory: {error}");
                return;
            }
        }
        let temp = self.path.with_extension("tmp");
        if let Err(error) = std::fs::write(&temp, cache.encode_to_vec()) {
            log::warn!("failed to write replay cache: {error}");
            return;
        }
        if self.path.exists() {
            let _ = std::fs::remove_file(&self.path);
        }
        if let Err(error) = std::fs::rename(&temp, &self.path) {
            log::warn!("failed to install replay cache: {error}");
        }
    }
}

pub fn default_replay_cache_store() -> Option<ReplayCacheStore> {
    if let Some(directory) = std::env::var_os("FELRAX_PLUGIN_CACHE_DIR") {
        return Some(ReplayCacheStore::at(
            PathBuf::from(directory).join("map-replay.pb"),
        ));
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|path| {
                ReplayCacheStore::at(
                    path.join("Felrax")
                        .join("network-plugin")
                        .join("map-replay.pb"),
                )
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
                ReplayCacheStore::at(
                    path.join("felrax")
                        .join("network-plugin")
                        .join("map-replay.pb"),
                )
            })
    }
}

pub fn ordered_replay(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    envelopes.into_iter().collect()
}

pub async fn sync_history(addr: &str, cached: Option<ReplayCache>) -> Result<HistorySync> {
    let channel = configured_endpoint(format!("http://{addr}"))?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);

    if let Some(cache) = cached {
        let cached_replay = compact_discovery(cache.snapshot);
        let mut discovery_snapshot = cached_replay.clone();
        let first = fetch_page(&mut client, cache.cursor, 0, false).await?;
        if first.store_id == cache.store_id {
            let mut replay = Vec::new();
            let mut scanned = 0;
            let mut after = cache.cursor;
            let high_watermark = first.high_watermark;
            let mut page = first;
            loop {
                scanned += page.items.len();
                let page_replay: Vec<_> = history_replay(&page).collect();
                discovery_snapshot
                    .extend(page_replay.iter().filter(|env| is_discovery(env)).cloned());
                replay.extend(page_replay);
                after = page.items.last().map(|item| item.cursor).unwrap_or(after);
                if !page.has_more {
                    break;
                }
                page =
                    fetch_page(&mut client, after, high_watermark.saturating_add(1), false).await?;
            }
            return Ok(HistorySync {
                cached_replay,
                replay,
                cache: ReplayCache {
                    store_id: page.store_id,
                    cursor: high_watermark,
                    snapshot: compact_discovery(discovery_snapshot),
                    schema_version: REPLAY_CACHE_SCHEMA_VERSION,
                },
                scanned,
            });
        }
        log::info!("server store changed; rebuilding replay cache");
    }

    let mut after = 0;
    let mut replay = Vec::new();
    let mut scanned = 0;
    let mut store_id = String::new();
    let mut high_watermark = 0;
    let mut discovery_snapshot = Vec::new();
    loop {
        let page = fetch_page(&mut client, after, 0, false).await?;
        if store_id.is_empty() {
            store_id = page.store_id.clone();
            high_watermark = page.high_watermark;
        }
        scanned += page.items.len();
        let page_replay: Vec<_> = history_replay(&page).collect();
        discovery_snapshot.extend(page_replay.iter().filter(|env| is_discovery(env)).cloned());
        replay.extend(page_replay);
        after = page.items.last().map(|item| item.cursor).unwrap_or(after);
        if !page.has_more {
            break;
        }
    }
    Ok(HistorySync {
        cached_replay: Vec::new(),
        replay,
        cache: ReplayCache {
            store_id,
            cursor: high_watermark,
            snapshot: compact_discovery(discovery_snapshot),
            schema_version: REPLAY_CACHE_SCHEMA_VERSION,
        },
        scanned,
    })
}

fn history_replay(page: &FetchPage) -> impl Iterator<Item = Envelope> + '_ {
    page.items.iter().filter_map(|item| {
        item.envelope
            .clone()
            .filter(|envelope| match envelope.body.as_ref() {
                Some(envelope::Body::Mls(_)) => true,
                Some(envelope::Body::Discovery(_)) => {
                    discovery_snapshot_key(envelope, unix_seconds()).is_some()
                }
                _ => false,
            })
    })
}

fn is_discovery(envelope: &Envelope) -> bool {
    matches!(envelope.body.as_ref(), Some(envelope::Body::Discovery(_)))
}

fn compact_discovery(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    let now = unix_seconds();
    let mut positions = HashMap::new();
    let mut compact: Vec<Option<Envelope>> = Vec::new();

    for envelope in envelopes {
        let Some(key) = discovery_snapshot_key(&envelope, now) else {
            continue;
        };
        if let Some(index) = positions.insert(key, compact.len()) {
            compact[index] = None;
        }
        compact.push(Some(envelope));
    }

    compact.into_iter().flatten().collect()
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn discovery_snapshot_key(envelope: &Envelope, now: u64) -> Option<String> {
    let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
        return None;
    };
    let packet = DiscoveryPacket::decode(payload.packet.as_slice()).ok()?;
    match packet.body? {
        discovery_packet::Body::Announcement(value) if value.expires_at >= now => Some(format!(
            "announcement:{}",
            binary_id(&value.signing_public_key)
        )),
        discovery_packet::Body::Presence(value) if value.expires_at >= now => Some(format!(
            "presence:{}:{}",
            binary_id(&value.group_id),
            binary_id(&value.member_id)
        )),
        discovery_packet::Body::Invite(value)
            if value.invite_id.len() == 16 && value.expires_at >= now =>
        {
            Some(format!("invite:{}", binary_id(&value.invite_id)))
        }
        discovery_packet::Body::KeyPackageRequest(value) if value.expires_at >= now => Some(
            format!("key-package-request:{}", binary_id(&value.request_id)),
        ),
        discovery_packet::Body::KeyPackageResponse(value) if value.expires_at >= now => Some(
            format!("key-package-response:{}", binary_id(&value.request_id)),
        ),
        discovery_packet::Body::InviteDecision(value) if value.expires_at >= now => Some(format!(
            "invite-decision:{}:{}",
            binary_id(&value.invite_id),
            binary_id(&value.signing_public_key)
        )),
        _ => None,
    }
}

fn binary_id(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(result, "{byte:02x}");
    }
    result
}

async fn fetch_page(
    client: &mut FelraxBusClient<Channel>,
    after_cursor: u64,
    before_cursor: u64,
    newest_first: bool,
) -> Result<FetchPage> {
    Ok(client
        .fetch(tonic::Request::new(FetchRequest {
            after_cursor,
            before_cursor,
            limit: FETCH_PAGE_SIZE,
            newest_first,
            max_bytes: 256 * 1024,
        }))
        .await?
        .into_inner())
}

pub async fn fetch_history_page(addr: &str, request: FetchRequest) -> Result<FetchPage> {
    let channel = configured_endpoint(format!("http://{addr}"))?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);
    Ok(client
        .fetch(tonic::Request::new(request))
        .await?
        .into_inner())
}

pub struct GrpcClient {
    tx: mpsc::Sender<Envelope>,
    shutdown: watch::Sender<bool>,
}

impl GrpcClient {
    pub async fn start<F, G, H>(
        addr: &str,
        on_event: F,
        on_connected: G,
        on_disconnected: H,
    ) -> Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
        G: Fn(u64) + Send + Sync + 'static,
        H: Fn(u64) + Send + Sync + 'static,
    {
        let (tx, mut rx) = mpsc::channel::<Envelope>(4_096);
        let (shutdown, mut shutdown_rx) = watch::channel(false);
        let on_event = Arc::new(on_event);
        let on_connected = Arc::new(on_connected);
        let on_disconnected = Arc::new(on_disconnected);
        let addr = addr.to_owned();
        tokio::spawn({
            let on_event = on_event.clone();
            let on_connected = on_connected.clone();
            let on_disconnected = on_disconnected.clone();
            async move {
                let mut pending = None;
                let mut reconnect_delay = Duration::from_millis(250);
                let mut generation = 0_u64;
                loop {
                    if *shutdown_rx.borrow() {
                        return;
                    }
                    let channel = match connect_with_retry(&addr, Duration::from_secs(10)).await {
                        Ok(channel) => channel,
                        Err(error) => {
                            log::error!(
                                "grpc connection failed: {error:#}; retrying in {reconnect_delay:?}"
                            );
                            sleep(reconnect_delay).await;
                            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                            continue;
                        }
                    };
                    let mut client = FelraxBusClient::new(channel);
                    let (stream_tx, stream_rx) = mpsc::channel::<Envelope>(128);
                    let mut response = match client
                        .stream(tonic::Request::new(ReceiverStream::new(stream_rx)))
                        .await
                    {
                        Ok(response) => response.into_inner(),
                        Err(error) => {
                            log::error!("grpc stream setup failed: {error:#}");
                            sleep(reconnect_delay).await;
                            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                            continue;
                        }
                    };
                    log::info!("grpc stream established");
                    generation = generation.saturating_add(1);
                    on_connected(generation);
                    reconnect_delay = Duration::from_millis(250);
                    if let Some(envelope) = pending.take() {
                        if let Err(error) = stream_tx.send(envelope).await {
                            pending = Some(error.0);
                            continue;
                        }
                    }
                    loop {
                        tokio::select! {
                            changed = shutdown_rx.changed() => {
                                if changed.is_ok() && *shutdown_rx.borrow() {
                                    return;
                                }
                            }
                            outbound = rx.recv() => {
                                let Some(envelope) = outbound else { return; };
                                if let Err(error) = stream_tx.send(envelope).await {
                                    pending = Some(error.0);
                                    break;
                                }
                            }
                            inbound = response.message() => match inbound {
                                Ok(Some(envelope)) => on_event(envelope),
                                Ok(None) => {
                                    log::warn!("grpc stream ended by server; reconnecting");
                                    on_disconnected(generation);
                                    break;
                                }
                                Err(error) => {
                                    log::warn!("grpc stream receive failed: {error:#}; reconnecting");
                                    on_disconnected(generation);
                                    break;
                                }
                            }
                        }
                    }
                    sleep(reconnect_delay).await;
                }
            }
        });
        Ok(Arc::new(Self { tx, shutdown }))
    }

    pub async fn send(&self, envelope: Envelope) {
        let _ = self.tx.send(envelope).await;
    }

    pub fn try_send(&self, envelope: Envelope) -> Result<(), Envelope> {
        self.tx
            .try_send(envelope)
            .map_err(|error| error.into_inner())
    }

    pub fn stop(&self) {
        let _ = self.shutdown.send(true);
    }
}

async fn connect_with_retry(addr: &str, timeout: Duration) -> Result<Channel> {
    let url = format!("http://{addr}");
    let started = std::time::Instant::now();
    let mut last_error = None;
    while started.elapsed() < timeout {
        match configured_endpoint(url.clone())?.connect().await {
            Ok(channel) => return Ok(channel),
            Err(error) => {
                last_error = Some(error);
                sleep(Duration::from_millis(500)).await;
            }
        }
    }
    Err(last_error
        .map(|error| anyhow::anyhow!("grpc connection timeout: {error:#}"))
        .unwrap_or_else(|| anyhow::anyhow!("grpc connection timeout")))
}

fn configured_endpoint(url: String) -> Result<Endpoint> {
    Ok(Channel::from_shared(url)
        .context("invalid grpc url")?
        .tcp_keepalive(Some(Duration::from_secs(30)))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .keep_alive_timeout(Duration::from_secs(10))
        .keep_alive_while_idle(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{
        discovery::DeviceAnnouncement,
        message::{DiscoveryPayload, MlsMessageKind, MlsPayload, Version},
    };

    #[test]
    fn replay_preserves_mls_ratchet_order() {
        let envelopes = (0_u64..450).map(|index| Envelope {
            version: Version::Version1 as i32,
            transport_uid: format!("history-{index}").into_bytes(),
            group_id: vec![7; 16],
            body: Some(envelope::Body::Mls(MlsPayload {
                kind: MlsMessageKind::MlsApplication as i32,
                epoch: 1,
                message: index.to_le_bytes().to_vec(),
            })),
        });
        let ordered = ordered_replay(envelopes);
        assert_eq!(ordered.len(), 450);
        assert_eq!(ordered[0].transport_uid, b"history-0");
        assert_eq!(ordered[449].transport_uid, b"history-449");
    }

    #[test]
    fn discovery_snapshot_keeps_latest_live_announcement_per_device() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let announcement = |transport_uid: u8, name: &str, expires_at: u64| {
            let packet = DiscoveryPacket {
                version: 1,
                body: Some(discovery_packet::Body::Announcement(DeviceAnnouncement {
                    discovery_id: vec![transport_uid; 16],
                    display_name: name.to_owned(),
                    signing_public_key: vec![1; 32],
                    encryption_public_key: vec![2; 32],
                    capability_flags: 1,
                    expires_at,
                    signature: vec![3; 64],
                })),
            };
            Envelope {
                version: Version::Version1 as i32,
                transport_uid: vec![transport_uid; 16],
                group_id: vec![0; 16],
                body: Some(envelope::Body::Discovery(DiscoveryPayload {
                    packet: packet.encode_to_vec(),
                })),
            }
        };

        let snapshot = compact_discovery([
            announcement(1, "old", now + 300),
            announcement(2, "latest", now + 600),
            announcement(3, "expired", now.saturating_sub(1)),
        ]);

        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].transport_uid, vec![2; 16]);
    }

    #[test]
    fn discovery_snapshot_drops_packets_from_an_incompatible_schema() {
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: vec![1; 8],
            group_id: Vec::new(),
            body: Some(envelope::Body::Discovery(DiscoveryPayload {
                packet: vec![8, 1, 82, 1, 63],
            })),
        };

        assert!(compact_discovery([envelope]).is_empty());
    }

    #[test]
    fn replay_cache_store_rejects_an_incompatible_schema() {
        let path = std::env::temp_dir().join(format!(
            "felrax-replay-cache-{}-{}.pb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = ReplayCacheStore::at(path.clone());
        std::fs::write(
            &path,
            ReplayCache {
                store_id: "store".to_owned(),
                cursor: 1,
                snapshot: Vec::new(),
                schema_version: 0,
            }
            .encode_to_vec(),
        )
        .unwrap();

        assert!(store.load().is_none());
        std::fs::remove_file(path).unwrap();
    }
}
