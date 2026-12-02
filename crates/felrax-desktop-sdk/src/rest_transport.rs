//! REST transport adapter for the desktop runtime.

use crate::{DesktopTransport, DesktopTransportSession};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_core::{
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{Envelope, ReplayCache, envelope::Body},
    network::monitor::NetworkIngressSource,
    profile::{DEVICE_AUTH_SECONDS, ProfileHandle},
};
use parking_lot::Mutex;
use prost::Message as _;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const OUTBOUND_ID_CAPACITY: usize = 4_096;
const INBOUND_ID_CAPACITY: usize = 16_384;
const DISCOVERY_CACHE_SCHEMA_VERSION: u32 = 2;

/// Built-in HTTP transport for a Felrax REST server.
pub struct RestTransport {
    server_url: String,
    client: reqwest::blocking::Client,
    profile: Option<ProfileHandle>,
    active: AtomicBool,
    outbound_ids: Mutex<OutboundIds>,
    inbound_ids: Mutex<OutboundIds>,
    generation: AtomicU64,
    replay_cache_path: Option<PathBuf>,
    route_history_path: Option<PathBuf>,
}

#[derive(Default)]
struct OutboundIds {
    order: VecDeque<Vec<u8>>,
    values: HashSet<Vec<u8>>,
}

impl OutboundIds {
    fn insert(&mut self, id: Vec<u8>) {
        if !self.values.insert(id.clone()) {
            return;
        }
        self.order.push_back(id);
        while self.order.len() > OUTBOUND_ID_CAPACITY {
            if let Some(oldest) = self.order.pop_front() {
                self.values.remove(&oldest);
            }
        }
    }

    fn remove(&mut self, id: &[u8]) -> bool {
        if !self.values.remove(id) {
            return false;
        }
        if let Some(index) = self.order.iter().position(|candidate| candidate == id) {
            self.order.remove(index);
        }
        true
    }

    fn insert_bounded(&mut self, id: Vec<u8>, capacity: usize) -> bool {
        if !self.values.insert(id.clone()) {
            return false;
        }
        self.order.push_back(id);
        while self.order.len() > capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.values.remove(&oldest);
            }
        }
        true
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchPage {
    store_id: String,
    high_watermark: u64,
    #[serde(default)]
    message_count: u64,
    items: Vec<StoredEnvelope>,
    has_more: bool,
}

#[derive(Deserialize)]
struct StoredEnvelope {
    cursor: u64,
    bytes: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RouteHistoryCheckpoint {
    store_id: String,
    cursor: u64,
}

impl RestTransport {
    /// Create a REST transport for `server_url` without a persistent replay cache.
    pub fn new(server_url: impl Into<String>) -> Result<Self, String> {
        Self::build(server_url.into(), None)
    }

    /// Create a REST transport and persist replay state at `replay_cache_path`.
    pub fn with_replay_cache(
        server_url: impl Into<String>,
        replay_cache_path: impl Into<PathBuf>,
    ) -> Result<Self, String> {
        Self::build(server_url.into(), Some(replay_cache_path.into()))
    }

    fn build(server_url: String, replay_cache_path: Option<PathBuf>) -> Result<Self, String> {
        let server_url = server_url.trim().trim_end_matches('/').to_owned();
        if !(server_url.starts_with("http://") || server_url.starts_with("https://")) {
            return Err(format!("invalid Felrax REST server URL: {server_url}"));
        }
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(35))
            .build()
            .map_err(|error| format!("failed to create REST client: {error}"))?;
        let route_history_path = replay_cache_path
            .as_ref()
            .map(|path| path.with_file_name("route-replay.json"));
        Ok(Self {
            server_url,
            client,
            profile: None,
            active: AtomicBool::new(false),
            outbound_ids: Mutex::new(OutboundIds::default()),
            inbound_ids: Mutex::new(OutboundIds::default()),
            generation: AtomicU64::new(0),
            replay_cache_path,
            route_history_path,
        })
    }

    /// Attach the runtime profile so requests include its active group filter.
    pub fn with_profile(mut self, profile: ProfileHandle) -> Self {
        self.profile = Some(profile);
        self
    }

    fn add_group_filter_headers(
        &self,
        request: reqwest::blocking::RequestBuilder,
    ) -> reqwest::blocking::RequestBuilder {
        let Some(profile) = &self.profile else {
            return request.header("x-felrax-groups", "");
        };
        let profile = profile.read();
        let expires_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .saturating_add(DEVICE_AUTH_SECONDS);
        request
            .header("x-felrax-groups", profile.groups.server_claims().join(","))
            .header(
                "x-felrax-device-key",
                hex_id(&profile.identity.signing_public_key()),
            )
            .header(
                "x-felrax-device-auth",
                hex_id(&profile.identity.device_auth(expires_at)),
            )
    }

    fn receive_loop(self: Arc<Self>, session: DesktopTransportSession, generation: u64) {
        let cached = self
            .replay_cache_path
            .as_deref()
            .and_then(load_replay_cache);
        let mut cursor = cached.as_ref().map(|cache| cache.cursor).unwrap_or(0);
        let mut store_id = cached
            .as_ref()
            .map(|cache| cache.store_id.clone())
            .unwrap_or_default();
        let mut history = true;
        let mut retry_attempt = 0_u32;
        let mut scanned = 0_u64;
        let mut cached_snapshot_delivered = false;
        let mut discovery_snapshot = DiscoverySnapshot::default();
        let mut history_app_bytes = Vec::<Vec<u8>>::new();
        if let Some(cache) = cached {
            for envelope in cache.snapshot {
                discovery_snapshot.push(envelope);
            }
        }
        session.report_replay_status(true, 0, 0);
        while self.is_current(generation) {
            let route = if history { "v1/envelopes" } else { "v1/live" };
            let request = self
                .client
                .get(format!("{}/{route}", self.server_url))
                .query(&[
                    ("afterCursor", cursor.to_string()),
                    ("limit", "1000".to_owned()),
                    ("maxBytes", (256 * 1024).to_string()),
                    ("waitMs", "25000".to_owned()),
                ]);
            let response = self
                .add_group_filter_headers(request)
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                .and_then(reqwest::blocking::Response::json::<FetchPage>);
            let page = match response {
                Ok(page) => {
                    session.connected();
                    retry_attempt = 0;
                    page
                }
                Err(error) => {
                    session.disconnected(&error.to_string());
                    log::debug!("Felrax REST connection unavailable: {error}");
                    retry_attempt = sleep_retry(&self.active, retry_attempt);
                    continue;
                }
            };

            let cursor_before_page = cursor;
            if !store_id.is_empty() && store_id != page.store_id {
                log::info!("Felrax REST store changed; restarting history sync");
                cursor = 0;
                history = true;
                store_id = page.store_id;
                scanned = 0;
                cached_snapshot_delivered = false;
                discovery_snapshot = DiscoverySnapshot::default();
                history_app_bytes.clear();
                continue;
            }
            store_id = page.store_id;
            if !cached_snapshot_delivered {
                for envelope in discovery_snapshot.clone().into_vec() {
                    self.deliver_inbound(
                        &session,
                        &envelope.encode_to_vec(),
                        NetworkIngressSource::Cache,
                    );
                }
                cached_snapshot_delivered = true;
            }
            for item in page.items {
                cursor = cursor.max(item.cursor);
                scanned = scanned.saturating_add(1);
                let Ok(bytes) = BASE64.decode(item.bytes) else {
                    log::warn!("Felrax REST returned invalid base64");
                    continue;
                };
                let Ok(envelope) = Envelope::decode(bytes.as_slice()) else {
                    log::warn!("Felrax REST returned invalid protobuf");
                    continue;
                };
                if history && is_discovery(&envelope) {
                    if is_live_history_envelope(&envelope) {
                        discovery_snapshot.push(envelope);
                    }
                    continue;
                }
                if history {
                    history_app_bytes.push(bytes);
                } else {
                    self.deliver_inbound(&session, &bytes, NetworkIngressSource::Stream);
                }
            }
            if history && page.has_more && cursor == cursor_before_page {
                log::warn!("Felrax REST history page made no cursor progress at {cursor}");
                sleep_interruptibly(&self.active, Duration::from_secs(1));
                continue;
            }
            if history {
                session.report_replay_status_with_server_total(
                    true,
                    scanned,
                    page.high_watermark,
                    page.message_count,
                );
            }
            if history && (!page.has_more || cursor >= page.high_watermark) {
                history = false;
                let snapshot = discovery_snapshot.clone().into_vec();
                for envelope in &snapshot {
                    if !self.deliver_history_until_accepted(
                        &session,
                        &envelope.encode_to_vec(),
                        NetworkIngressSource::History,
                        generation,
                    ) {
                        return;
                    }
                }
                for bytes in &history_app_bytes {
                    if !self.deliver_history_until_accepted(
                        &session,
                        bytes,
                        NetworkIngressSource::History,
                        generation,
                    ) {
                        return;
                    }
                }
                history_app_bytes.clear();
                if let Some(path) = self.replay_cache_path.as_deref() {
                    save_replay_cache(
                        path,
                        &ReplayCache {
                            store_id: store_id.clone(),
                            cursor: cursor.max(page.high_watermark),
                            snapshot,
                            discovery_schema_version: DISCOVERY_CACHE_SCHEMA_VERSION,
                        },
                    );
                }
                session.report_replay_status_with_server_total(
                    false,
                    scanned,
                    page.high_watermark,
                    page.message_count,
                );
                log::info!("Felrax REST history sync complete cursor={cursor}");
            }
        }
    }

    fn route_history_loop(self: Arc<Self>, session: DesktopTransportSession, generation: u64) {
        let Some(path) = self.route_history_path.as_deref() else {
            return;
        };
        let checkpoint = load_route_history_checkpoint(path).unwrap_or_default();
        let mut cursor = checkpoint.cursor;
        let mut store_id = checkpoint.store_id;
        let mut retry_attempt = 0_u32;
        log::info!("REST route history backfill starting cursor={cursor}");
        while self.is_current(generation) {
            let request = self
                .client
                .get(format!("{}/v1/envelopes", self.server_url))
                .query(&[
                    ("afterCursor", cursor.to_string()),
                    ("limit", "1000".to_owned()),
                    ("maxBytes", (256 * 1024).to_string()),
                    ("waitMs", "0".to_owned()),
                ]);
            let page = match self
                .add_group_filter_headers(request)
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                .and_then(reqwest::blocking::Response::json::<FetchPage>)
            {
                Ok(page) => {
                    retry_attempt = 0;
                    page
                }
                Err(error) => {
                    log::debug!("REST route history backfill unavailable: {error}");
                    retry_attempt = sleep_retry(&self.active, retry_attempt);
                    continue;
                }
            };
            if !store_id.is_empty() && store_id != page.store_id {
                log::info!("REST route history store changed; restarting backfill");
                cursor = 0;
            }
            store_id = page.store_id.clone();
            let cursor_before_page = cursor;
            for item in page.items {
                cursor = cursor.max(item.cursor);
                let Ok(bytes) = BASE64.decode(item.bytes) else {
                    continue;
                };
                let Ok(envelope) = Envelope::decode(bytes.as_slice()) else {
                    continue;
                };
                if is_discovery(&envelope) {
                    continue;
                }
                if !self.deliver_history_until_accepted(
                    &session,
                    &bytes,
                    NetworkIngressSource::RouteHistory,
                    generation,
                ) {
                    return;
                }
            }
            if let Err(error) = save_route_history_checkpoint(
                path,
                &RouteHistoryCheckpoint {
                    store_id: store_id.clone(),
                    cursor,
                },
            ) {
                log::warn!("Unable to save route history checkpoint: {error}");
            }
            if page.has_more && cursor == cursor_before_page {
                log::warn!("REST route history page made no cursor progress at {cursor}");
                sleep_interruptibly(&self.active, Duration::from_secs(1));
                continue;
            }
            if !page.has_more || cursor >= page.high_watermark {
                log::info!("REST route history backfill complete cursor={cursor}");
                return;
            }
        }
    }

    fn deliver_inbound(
        &self,
        session: &DesktopTransportSession,
        bytes: &[u8],
        source: NetworkIngressSource,
    ) -> bool {
        let Ok(envelope) = Envelope::decode(bytes) else {
            return true;
        };
        if !source.is_route_history() && self.outbound_ids.lock().remove(&envelope.transport_uid) {
            return true;
        }
        if !source.is_route_history()
            && !self
                .inbound_ids
                .lock()
                .insert_bounded(envelope.transport_uid.clone(), INBOUND_ID_CAPACITY)
        {
            log::debug!(
                "Felrax REST duplicate inbound message={} skipped",
                short_id(&envelope.transport_uid)
            );
            return true;
        }
        log::debug!(
            "REST RX message={} group={} type={} env={}B source={}",
            short_id(&envelope.transport_uid),
            short_id(&envelope.group_id),
            envelope_kind(&envelope),
            bytes.len(),
            source_name(&source),
        );
        let accepted = session.receive(bytes, source);
        if !accepted {
            self.inbound_ids.lock().remove(&envelope.transport_uid);
        }
        accepted
    }

    fn deliver_history_until_accepted(
        &self,
        session: &DesktopTransportSession,
        bytes: &[u8],
        source: NetworkIngressSource,
        generation: u64,
    ) -> bool {
        while self.is_current(generation) {
            if self.deliver_inbound(session, bytes, source) {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn is_current(&self, generation: u64) -> bool {
        self.active.load(Ordering::SeqCst) && self.generation.load(Ordering::SeqCst) == generation
    }
}

impl DesktopTransport for RestTransport {
    fn id(&self) -> &str {
        "rest"
    }

    fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String> {
        if self.active.swap(true, Ordering::SeqCst) {
            return Err("Felrax REST transport is already active".to_owned());
        }
        log::info!(
            "Felrax REST transport starting endpoint={}",
            self.server_url
        );
        let receiver = self.clone();
        let backfill_session = session.clone();
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Err(error) = thread::Builder::new()
            .name("felrax-rest-rx".to_owned())
            .spawn(move || receiver.receive_loop(session, generation))
        {
            self.active.store(false, Ordering::SeqCst);
            return Err(format!("failed to start Felrax REST receiver: {error}"));
        }
        if self.route_history_path.is_some() {
            let backfill = self.clone();
            if let Err(error) = thread::Builder::new()
                .name("felrax-route-history".to_owned())
                .spawn(move || backfill.route_history_loop(backfill_session, generation))
            {
                log::warn!("failed to start route history backfill: {error}");
            }
        }
        Ok(())
    }

    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        if let Ok(envelope) = Envelope::decode(bytes) {
            self.outbound_ids.lock().insert(envelope.transport_uid);
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let mut retry_attempt = 0_u32;
        while self.is_current(generation) {
            let request = self
                .client
                .post(format!("{}/v1/envelopes", self.server_url))
                .header("content-type", "application/x-protobuf")
                .body(bytes.to_vec());
            match self
                .add_group_filter_headers(request)
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
            {
                Ok(_) => {
                    if let Ok(envelope) = Envelope::decode(bytes) {
                        log::debug!(
                            "REST TX message={} group={} type={} env={}B",
                            short_id(&envelope.transport_uid),
                            short_id(&envelope.group_id),
                            envelope_kind(&envelope),
                            bytes.len()
                        );
                    }
                    return Ok(());
                }
                Err(error) => {
                    log::debug!("Felrax REST send unavailable: {error}");
                    retry_attempt = sleep_retry(&self.active, retry_attempt);
                }
            }
        }
        Err("Felrax REST transport stopped".to_owned())
    }

    fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
    }
}

fn envelope_kind(envelope: &Envelope) -> &'static str {
    match envelope.body.as_ref() {
        Some(Body::Discovery(_)) => "discovery",
        Some(Body::ReplayStatus(_)) => "replay-status",
        Some(Body::Ack(_)) => "ack",
        Some(Body::StaticGroup(_)) => "static-group",
        Some(Body::Transport(_)) => "transport",
        None => "none",
    }
}

fn source_name(source: &NetworkIngressSource) -> &'static str {
    match source {
        NetworkIngressSource::Stream => "stream",
        NetworkIngressSource::History => "history",
        NetworkIngressSource::RouteHistory => "route-history",
        NetworkIngressSource::Snapshot => "snapshot",
        NetworkIngressSource::Archive => "archive",
        NetworkIngressSource::Cache => "cache",
        NetworkIngressSource::Control => "control",
    }
}

fn is_discovery(envelope: &Envelope) -> bool {
    matches!(envelope.body.as_ref(), Some(Body::Discovery(_)))
}

fn is_live_history_envelope(envelope: &Envelope) -> bool {
    let Some(Body::Discovery(payload)) = envelope.body.as_ref() else {
        return true;
    };
    let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
        return false;
    };
    let expires_at = match packet.body {
        Some(discovery_packet::Body::Announcement(value)) => value.expires_at,
        Some(discovery_packet::Body::Presence(value)) => value.expires_at,
        Some(discovery_packet::Body::Invite(value)) => value.expires_at,
        Some(discovery_packet::Body::InviteDecision(value)) => value.expires_at,
        Some(discovery_packet::Body::GroupEvent(value)) => value.expires_at,
        Some(discovery_packet::Body::Sealed(value)) => value.expires_at,
        None => return false,
    };
    expires_at
        >= SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
}

#[derive(Clone, Default)]
struct DiscoverySnapshot {
    entries: HashMap<String, Envelope>,
}

impl DiscoverySnapshot {
    fn push(&mut self, envelope: Envelope) {
        for key in discovery_snapshot_keys(&envelope) {
            self.entries.insert(key, envelope.clone());
        }
    }

    fn into_vec(self) -> Vec<Envelope> {
        let mut keyed = self.entries.into_iter().collect::<Vec<_>>();
        keyed.sort_by(|left, right| left.0.cmp(&right.0));
        let mut seen = HashSet::new();
        keyed
            .into_iter()
            .filter_map(|(_, envelope)| {
                seen.insert(envelope.transport_uid.clone())
                    .then_some(envelope)
            })
            .collect()
    }
}

fn discovery_snapshot_keys(envelope: &Envelope) -> Vec<String> {
    let Some(Body::Discovery(payload)) = envelope.body.as_ref() else {
        return Vec::new();
    };
    let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
        return Vec::new();
    };
    match packet.body {
        Some(discovery_packet::Body::Announcement(value)) => vec![format!(
            "announcement:{}",
            hex_id(&value.signing_public_key)
        )],
        Some(discovery_packet::Body::Presence(value)) => value
            .group_ids
            .iter()
            .map(|group_id| format!("presence:{}:{}", hex_id(group_id), hex_id(&value.member_id)))
            .collect(),
        Some(discovery_packet::Body::Invite(value)) => {
            vec![format!("invite:{}", hex_id(&value.invite_id))]
        }
        Some(discovery_packet::Body::InviteDecision(value)) => vec![format!(
            "invite-decision:{}:{}",
            hex_id(&value.invite_id),
            hex_id(&value.signing_public_key)
        )],
        Some(discovery_packet::Body::GroupEvent(value)) => vec![format!(
            "group-event:{}:{}:{}",
            hex_id(&value.group_id),
            value.event_type,
            hex_id(&value.sender_signing_public_key)
        )],
        Some(discovery_packet::Body::Sealed(value)) => vec![format!(
            "sealed:{}{}:{}",
            hex_id(&value.target_signing_public_key),
            hex_id(&value.group_id),
            hex_id(&value.packet_id)
        )],
        None => Vec::new(),
    }
}

fn hex_id(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn load_replay_cache(path: &Path) -> Option<ReplayCache> {
    let bytes = std::fs::read(path)
        .or_else(|_| std::fs::read(path.with_extension("pb.bak")))
        .ok()?;
    let mut cache = ReplayCache::decode(bytes.as_slice()).ok()?;
    if cache.discovery_schema_version != DISCOVERY_CACHE_SCHEMA_VERSION {
        cache.snapshot.clear();
        cache.discovery_schema_version = DISCOVERY_CACHE_SCHEMA_VERSION;
    }
    Some(cache)
}

fn save_replay_cache(path: &Path, cache: &ReplayCache) {
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        log::warn!("failed to create REST replay cache directory: {error}");
        return;
    }
    let temporary = path.with_extension("tmp");
    let backup = path.with_extension("pb.bak");
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temporary)?;
        std::io::Write::write_all(&mut file, &cache.encode_to_vec())?;
        file.sync_all()?;
        let had_existing = path.exists();
        if had_existing {
            let _ = std::fs::remove_file(&backup);
            std::fs::rename(path, &backup)?;
        }
        if let Err(error) = std::fs::rename(&temporary, path) {
            if had_existing {
                let _ = std::fs::rename(&backup, path);
            }
            return Err(error);
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        log::warn!("failed to install REST replay cache: {error}");
    }
}

fn load_route_history_checkpoint(path: &Path) -> Option<RouteHistoryCheckpoint> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_route_history_checkpoint(
    path: &Path,
    checkpoint: &RouteHistoryCheckpoint,
) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Err("route history checkpoint has no parent directory".to_owned());
    };
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(checkpoint).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes).map_err(|error| error.to_string())?;
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    Ok(())
}

fn short_id(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sleep_interruptibly(active: &AtomicBool, duration: Duration) {
    let steps = duration.as_millis().div_ceil(100) as usize;
    for _ in 0..steps {
        if !active.load(Ordering::SeqCst) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn sleep_retry(active: &AtomicBool, previous_attempt: u32) -> u32 {
    let attempt = previous_attempt.saturating_add(1).min(6);
    let seconds = (1_u64 << (attempt - 1)).min(30);
    sleep_interruptibly(active, Duration::from_secs(seconds));
    attempt
}
