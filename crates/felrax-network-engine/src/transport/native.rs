//! Native network transport, replay cache, and history synchronization.

mod discovery;
mod fetch;
mod history;

use discovery::binary_id;
pub use fetch::fetch_history_page;
pub use history::{
    sync_history, sync_history_streaming_with_config, sync_history_with_config,
    sync_map_state_streaming_with_config, sync_retained_state_history_streaming_with_config,
};

use crate::proto::message::{Envelope, ReplayCache, felrax_bus_client::FelraxBusClient};
use crate::transport::{REPLAY_CACHE_SCHEMA_VERSION, TransportCapabilities};
use anyhow::{Context, Result};
use prost::Message as _;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio::sync::watch;
use tokio::time::sleep;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Channel, Endpoint};
use tonic::{Request, metadata::MetadataValue};

const FETCH_PAGE_SIZE: u32 = 5_000;
const FETCH_MAX_BYTES: u32 = 2 * 1024 * 1024;
const SNAPSHOT_DELIVERY_BATCH: usize = 1_000;
const PRESENCE_GROUPS_PER_PACKET: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub enum HistoryFilter {
    #[default]
    ExcludeRetainedState,
    RetainedStateOnly,
    ExcludeState,
    All,
}

#[derive(Clone, PartialEq, Eq)]
pub struct TransportConfig {
    pub endpoint: String,
    pub group_ids: Vec<Vec<u8>>,
    pub device_signing_public_key: Vec<u8>,
    pub group_access_tokens: Vec<Vec<u8>>,
    pub device_auth: Vec<u8>,
}

impl TransportConfig {
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: normalize_endpoint(&endpoint.into()),
            group_ids: Vec::new(),
            device_signing_public_key: Vec::new(),
            group_access_tokens: Vec::new(),
            device_auth: Vec::new(),
        }
    }

    pub fn with_group_filter(
        mut self,
        group_ids: Vec<Vec<u8>>,
        device_signing_public_key: Vec<u8>,
    ) -> Self {
        self.group_ids = group_ids;
        self.device_signing_public_key = device_signing_public_key;
        self
    }

    pub fn with_access_proofs(
        mut self,
        group_access_tokens: Vec<Vec<u8>>,
        device_auth: Vec<u8>,
    ) -> Self {
        self.group_access_tokens = group_access_tokens;
        self.device_auth = device_auth;
        self
    }
}

pub struct HistorySync {
    pub cached_replay: Vec<Envelope>,
    pub replay: Vec<Envelope>,
    pub cache: ReplayCache,
    pub scanned: usize,
    pub total: u64,
    pub server_total: u64,
}

pub struct HistoryBatchSync {
    pub cached_delivered: u64,
    pub replay_delivered: u64,
    pub cache: ReplayCache,
    pub scanned: usize,
    pub total: u64,
    pub server_total: u64,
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
        let bytes = std::fs::read(&self.path)
            .or_else(|_| {
                let backup = self.path.with_extension("pb.bak");
                std::fs::read(backup)
            })
            .ok()?;
        let cache = ReplayCache::decode(bytes.as_slice()).ok()?;
        if cache.discovery_schema_version != REPLAY_CACHE_SCHEMA_VERSION {
            log::info!(
                "resetting server replay cache schema={} expected={}",
                cache.discovery_schema_version,
                REPLAY_CACHE_SCHEMA_VERSION
            );
            return None;
        }
        Some(cache)
    }

    pub fn save(&self, cache: &ReplayCache) {
        if let Some(parent) = self.path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            log::warn!("failed to create replay cache directory: {error}");
            return;
        }
        let temp = self.path.with_extension("tmp");
        let bytes = cache.encode_to_vec();
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&temp)?;
            std::io::Write::write_all(&mut file, &bytes)?;
            file.sync_all()?;
            let backup = self.path.with_extension("pb.bak");
            let had_existing = self.path.exists();
            if had_existing {
                let _ = std::fs::remove_file(&backup);
                std::fs::rename(&self.path, &backup)?;
            }
            if let Err(error) = std::fs::rename(&temp, &self.path) {
                if had_existing {
                    let _ = std::fs::rename(&backup, &self.path);
                }
                return Err(error);
            }
            Ok(())
        })();
        if let Err(error) = write_result {
            let _ = std::fs::remove_file(&temp);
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
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|path| {
                ReplayCacheStore::at(
                    path.join("Felrax")
                        .join("network-plugin")
                        .join("map-replay.pb"),
                )
            })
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
    let mut seen = HashSet::new();
    envelopes
        .into_iter()
        .filter(|envelope| seen.insert(envelope.encode_to_vec()))
        .collect()
}

pub struct TransportClient {
    tx: mpsc::Sender<Envelope>,
    shutdown: watch::Sender<bool>,
}

impl TransportClient {
    pub const fn capabilities() -> TransportCapabilities {
        TransportCapabilities::history_stream()
    }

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
        Self::start_with_config(
            TransportConfig::new(addr),
            on_event,
            on_connected,
            on_disconnected,
        )
        .await
    }

    pub async fn start_with_config<F, G, H>(
        config: TransportConfig,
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
        let config = config.clone();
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
                    let channel = match connect_with_retry(&config, Duration::from_secs(10)).await {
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
                    let request =
                        match group_filtered_request(ReceiverStream::new(stream_rx), &config) {
                            Ok(request) => request,
                            Err(error) => {
                                log::error!("grpc authorization setup failed: {error:#}");
                                return;
                            }
                        };
                    let mut response = match client.stream(request).await {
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
                    let connected_at = Instant::now();
                    if let Some(envelope) = pending.take()
                        && let Err(error) = stream_tx.send(envelope).await
                    {
                        pending = Some(error.0);
                        on_disconnected(generation);
                        reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                        sleep(reconnect_delay).await;
                        continue;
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
                    if connected_at.elapsed() >= Duration::from_secs(5) {
                        reconnect_delay = Duration::from_millis(250);
                    } else {
                        reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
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

    #[allow(clippy::result_large_err)]
    pub fn try_send(&self, envelope: Envelope) -> Result<(), Envelope> {
        self.tx
            .try_send(envelope)
            .map_err(|error| error.into_inner())
    }

    pub fn stop(&self) {
        let _ = self.shutdown.send(true);
    }
}

async fn connect_with_retry(config: &TransportConfig, timeout: Duration) -> Result<Channel> {
    let started = Instant::now();
    let mut last_error = None;
    while started.elapsed() < timeout {
        match configured_endpoint(config.endpoint.clone())?
            .connect()
            .await
        {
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
    Ok(Endpoint::new(url)
        .context("invalid grpc url")?
        .tcp_keepalive(Some(Duration::from_secs(30)))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .keep_alive_timeout(Duration::from_secs(10))
        .keep_alive_while_idle(true))
}

fn normalize_endpoint(endpoint: &str) -> String {
    let endpoint = endpoint.trim().trim_end_matches('/');
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        endpoint.to_owned()
    } else {
        format!("http://{endpoint}")
    }
}

fn group_filtered_request<T>(value: T, config: &TransportConfig) -> Result<Request<T>> {
    let mut request = Request::new(value);
    let group_ids = config
        .group_ids
        .iter()
        .enumerate()
        .map(|(index, group_id)| {
            match config
                .group_access_tokens
                .get(index)
                .filter(|token| !token.is_empty())
            {
                Some(token) => format!("{}:{}", binary_id(group_id), binary_id(token)),
                None => binary_id(group_id),
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let group_value =
        MetadataValue::try_from(group_ids.as_str()).context("invalid group filter metadata")?;
    request
        .metadata_mut()
        .insert("x-felrax-groups", group_value);
    if !config.device_signing_public_key.is_empty() {
        let device_key = binary_id(&config.device_signing_public_key);
        let device_value = MetadataValue::try_from(device_key.as_str())
            .context("invalid device signing key metadata")?;
        request
            .metadata_mut()
            .insert("x-felrax-device-key", device_value);
        if !config.device_auth.is_empty() {
            let auth_value = MetadataValue::try_from(binary_id(&config.device_auth).as_str())
                .context("invalid device auth metadata")?;
            request
                .metadata_mut()
                .insert("x-felrax-device-auth", auth_value);
        }
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::discovery::{compact_discovery, unix_seconds};
    use super::{Envelope, REPLAY_CACHE_SCHEMA_VERSION, ReplayCache, ReplayCacheStore};
    use crate::proto::{
        discovery::{DeviceAnnouncement, DiscoveryPacket, GroupPresence, discovery_packet},
        message::{DiscoveryPayload, Version, envelope},
    };
    use prost::Message as _;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn https_endpoint_has_an_explicit_tls_provider() {
        assert!(super::configured_endpoint("https://example.org:443".into()).is_ok());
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
    fn discovery_snapshot_compacts_overlapping_presence_batches_per_group() {
        let now = unix_seconds();
        let presence = |transport_uid: u8, group_ids: &[u8]| {
            let packet = DiscoveryPacket {
                version: 1,
                body: Some(discovery_packet::Body::Presence(GroupPresence {
                    group_ids: group_ids
                        .iter()
                        .map(|group_id| vec![*group_id; 16])
                        .collect(),
                    member_id: vec![9; 8],
                    observed_at: now,
                    expires_at: now + 600,
                    display_name: String::new(),
                    signature: vec![3; 64],
                })),
            };
            Envelope {
                version: Version::Version1 as i32,
                transport_uid: vec![transport_uid; 8],
                group_id: Vec::new(),
                body: Some(envelope::Body::Discovery(DiscoveryPayload {
                    packet: packet.encode_to_vec(),
                })),
            }
        };

        let compact = compact_discovery([
            presence(1, &[1, 2]),
            presence(2, &[2, 3]),
            presence(3, &[1]),
        ]);
        assert_eq!(compact.len(), 2);
        assert_eq!(compact[0].transport_uid, vec![2; 8]);
        assert_eq!(compact[1].transport_uid, vec![3; 8]);

        let compact = compact_discovery([
            presence(1, &[1, 2]),
            presence(2, &[2, 3]),
            presence(4, &[1, 2, 3]),
        ]);
        assert_eq!(compact.len(), 1);
        assert_eq!(compact[0].transport_uid, vec![4; 8]);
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
    fn replay_cache_store_rejects_incompatible_discovery_schema() {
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
                discovery_schema_version: 0,
            }
            .encode_to_vec(),
        )
        .unwrap();

        assert!(store.load().is_none());
        store.save(&ReplayCache {
            store_id: "store".to_owned(),
            cursor: 1,
            snapshot: Vec::new(),
            discovery_schema_version: REPLAY_CACHE_SCHEMA_VERSION,
        });
        let cache = store.load().unwrap();
        assert_eq!(cache.store_id, "store");
        assert_eq!(cache.cursor, 1);
        assert!(cache.snapshot.is_empty());
        assert_eq!(cache.discovery_schema_version, REPLAY_CACHE_SCHEMA_VERSION);
        std::fs::remove_file(path.with_extension("pb.bak")).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
