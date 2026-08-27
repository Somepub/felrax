use crate::proto::discovery::{DiscoveryPacket, discovery_packet};
use crate::proto::message::{
    Envelope, FetchPage, FetchRequest, ReplayCache, StoredEnvelope, envelope,
};
use anyhow::{Result, anyhow};
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use prost::Message as _;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;
use wasm_bindgen::{JsCast, JsValue};

const FETCH_PAGE_SIZE: u32 = 1_000;
const DISCOVERY_CACHE_SCHEMA_VERSION: u32 = 2;
const PRESENCE_GROUPS_PER_PACKET: usize = 16;

pub struct HistorySync {
    pub cached_replay: Vec<Envelope>,
    pub replay: Vec<Envelope>,
    pub cache: ReplayCache,
    pub scanned: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ReplayCacheStore;

impl ReplayCacheStore {
    pub fn load(&self) -> Option<ReplayCache> {
        None
    }

    pub fn save(&self, _cache: &ReplayCache) {}
}

pub fn default_replay_cache_store() -> Option<ReplayCacheStore> {
    None
}

pub fn ordered_replay(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    envelopes.into_iter().collect()
}

pub struct TransportClient {
    fetch_fn: Function,
    send_fn: Function,
}

impl TransportClient {
    pub fn start(transport: &JsValue) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            fetch_fn: get_function(transport, "fetch")?,
            send_fn: get_function(transport, "send")?,
        }))
    }

    pub async fn send(&self, envelope: Envelope) {
        if let Err(error) = call_send(&self.send_fn, envelope.encode_to_vec()).await {
            log::warn!("outbound send failed: {error:#}");
        }
    }

    pub fn try_send(&self, envelope: Envelope) -> Result<(), Envelope> {
        let send_fn = self.send_fn.clone();
        let bytes = envelope.encode_to_vec();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = call_send(&send_fn, bytes).await {
                log::warn!("outbound send failed: {error:#}");
            }
        });
        Ok(())
    }

    async fn fetch_page(
        &self,
        after_cursor: u64,
        before_cursor: u64,
        newest_first: bool,
    ) -> Result<FetchPage> {
        call_fetch(
            &self.fetch_fn,
            after_cursor,
            before_cursor,
            FETCH_PAGE_SIZE,
            newest_first,
        )
        .await
    }

    pub fn stop(&self) {}
}

pub async fn sync_history(
    transport: &TransportClient,
    cached: Option<ReplayCache>,
) -> Result<HistorySync> {
    if let Some(cache) = cached {
        let cached_replay = compact_discovery(cache.snapshot);
        let mut discovery_snapshot = cached_replay.clone();
        let first = transport.fetch_page(cache.cursor, 0, false).await?;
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
                page = transport
                    .fetch_page(after, high_watermark.saturating_add(1), false)
                    .await?;
            }
            return Ok(HistorySync {
                cached_replay,
                replay,
                cache: ReplayCache {
                    store_id: page.store_id,
                    cursor: high_watermark,
                    snapshot: compact_discovery(discovery_snapshot),
                    discovery_schema_version: DISCOVERY_CACHE_SCHEMA_VERSION,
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
        let page = transport.fetch_page(after, 0, false).await?;
        if store_id.is_empty() {
            store_id = page.store_id.clone();
            high_watermark = page.high_watermark;
        }
        scanned += page.items.len();
        let page_replay: Vec<_> = history_replay(&page).collect();
        discovery_snapshot.extend(page_replay.iter().filter(|env| is_discovery(env)).cloned());
        replay.extend(page_replay.into_iter().filter(|env| !is_discovery(env)));
        after = page.items.last().map(|item| item.cursor).unwrap_or(after);
        if !page.has_more {
            break;
        }
    }
    let snapshot = compact_discovery(discovery_snapshot);
    Ok(HistorySync {
        cached_replay: snapshot.clone(),
        replay,
        cache: ReplayCache {
            store_id,
            cursor: high_watermark,
            snapshot,
            discovery_schema_version: DISCOVERY_CACHE_SCHEMA_VERSION,
        },
        scanned,
    })
}

pub async fn fetch_history_page(
    transport: &TransportClient,
    request: FetchRequest,
) -> Result<FetchPage> {
    transport
        .fetch_page(
            request.after_cursor,
            request.before_cursor,
            request.newest_first,
        )
        .await
}

fn history_replay(page: &FetchPage) -> impl Iterator<Item = Envelope> + '_ {
    page.items.iter().filter_map(|item| {
        item.envelope
            .clone()
            .filter(|envelope| match envelope.body.as_ref() {
                Some(envelope::Body::Mls(_)) => true,
                Some(envelope::Body::Discovery(_)) => {
                    !discovery_snapshot_keys(envelope, unix_seconds()).is_empty()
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
    let mut compact = Vec::new();

    for envelope in envelopes {
        let keys = discovery_snapshot_keys(&envelope, now);
        if keys.is_empty() {
            continue;
        }
        let index = compact.len();
        for key in keys {
            positions.insert(key, index);
        }
        compact.push(envelope);
    }

    let latest = positions
        .into_values()
        .collect::<std::collections::HashSet<_>>();
    compact
        .into_iter()
        .enumerate()
        .filter_map(|(index, envelope)| latest.contains(&index).then_some(envelope))
        .collect()
}

fn unix_seconds() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}

fn discovery_snapshot_keys(envelope: &Envelope, now: u64) -> Vec<String> {
    let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
        return Vec::new();
    };
    let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
        return Vec::new();
    };
    match packet.body {
        Some(discovery_packet::Body::Announcement(value)) if value.expires_at >= now => {
            vec![format!(
                "announcement:{}",
                binary_id(&value.signing_public_key)
            )]
        }
        Some(discovery_packet::Body::Presence(value))
            if value.expires_at >= now
                && !value.group_ids.is_empty()
                && value.group_ids.len() <= PRESENCE_GROUPS_PER_PACKET
                && value.group_ids.iter().all(|group_id| {
                    group_id.len() == 16 && group_id.iter().any(|byte| *byte != 0)
                })
                && value.group_ids.windows(2).all(|pair| pair[0] < pair[1]) =>
        {
            value
                .group_ids
                .iter()
                .map(|group_id| {
                    format!(
                        "presence:{}:{}",
                        binary_id(group_id),
                        binary_id(&value.member_id)
                    )
                })
                .collect()
        }
        Some(discovery_packet::Body::Invite(value))
            if value.invite_id.len() == 16 && value.expires_at >= now =>
        {
            vec![format!("invite:{}", binary_id(&value.invite_id))]
        }
        Some(discovery_packet::Body::KeyPackageRequest(value)) if value.expires_at >= now => {
            vec![format!(
                "key-package-request:{}",
                binary_id(&value.request_id)
            )]
        }
        Some(discovery_packet::Body::KeyPackageResponse(value)) if value.expires_at >= now => {
            vec![format!(
                "key-package-response:{}",
                binary_id(&value.request_id)
            )]
        }
        Some(discovery_packet::Body::InviteDecision(value)) if value.expires_at >= now => {
            vec![format!(
                "invite-decision:{}:{}",
                binary_id(&value.invite_id),
                binary_id(&value.signing_public_key)
            )]
        }
        _ => Vec::new(),
    }
}

fn binary_id(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(result, "{byte:02x}");
    }
    result
}

fn get_function(transport: &JsValue, name: &str) -> Result<Function> {
    let value = Reflect::get(transport, &JsValue::from_str(name))
        .map_err(|error| anyhow!("transport.{name} missing: {error:?}"))?;
    value
        .dyn_into::<Function>()
        .map_err(|_| anyhow!("transport.{name} is not a function"))
}

async fn await_maybe_promise(value: JsValue) -> Result<JsValue> {
    if value.is_instance_of::<Promise>() {
        let promise: Promise = value.unchecked_into();
        wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|error| anyhow!("promise rejected: {error:?}"))
    } else {
        Ok(value)
    }
}

async fn call_send(send_fn: &Function, bytes: Vec<u8>) -> Result<()> {
    let array = Uint8Array::from(bytes.as_slice());
    let result = send_fn
        .call1(&JsValue::NULL, &array)
        .map_err(|error| anyhow!("send call failed: {error:?}"))?;
    await_maybe_promise(result).await?;
    Ok(())
}

async fn call_fetch(
    fetch_fn: &Function,
    after_cursor: u64,
    before_cursor: u64,
    limit: u32,
    newest_first: bool,
) -> Result<FetchPage> {
    let request = Object::new();
    set(
        &request,
        "afterCursor",
        JsValue::from_f64(after_cursor as f64),
    )?;
    set(
        &request,
        "beforeCursor",
        JsValue::from_f64(before_cursor as f64),
    )?;
    set(&request, "limit", JsValue::from_f64(limit as f64))?;
    set(&request, "newestFirst", JsValue::from_bool(newest_first))?;

    let result = fetch_fn
        .call1(&JsValue::NULL, &request)
        .map_err(|error| anyhow!("fetch call failed: {error:?}"))?;
    let result = await_maybe_promise(result).await?;
    parse_fetch_page(&result)
}

fn set(target: &Object, key: &str, value: JsValue) -> Result<()> {
    Reflect::set(target, &JsValue::from_str(key), &value)
        .map_err(|error| anyhow!("failed to set {key}: {error:?}"))?;
    Ok(())
}

fn get(value: &JsValue, key: &str) -> Result<JsValue> {
    Reflect::get(value, &JsValue::from_str(key))
        .map_err(|error| anyhow!("{key} missing: {error:?}"))
}

fn get_string(value: &JsValue, key: &str) -> Result<String> {
    get(value, key)?
        .as_string()
        .ok_or_else(|| anyhow!("{key} is not a string"))
}

fn get_u64(value: &JsValue, key: &str) -> Result<u64> {
    get(value, key)?
        .as_f64()
        .map(|number| number as u64)
        .ok_or_else(|| anyhow!("{key} is not a number"))
}

fn get_bool(value: &JsValue, key: &str) -> Result<bool> {
    Ok(get(value, key)?.as_bool().unwrap_or(false))
}

fn get_bytes(value: &JsValue, key: &str) -> Result<Vec<u8>> {
    let raw = get(value, key)?;
    let array: Uint8Array = raw
        .dyn_into()
        .map_err(|_| anyhow!("{key} is not a byte array"))?;
    Ok(array.to_vec())
}

fn parse_fetch_page(value: &JsValue) -> Result<FetchPage> {
    let store_id = get_string(value, "storeId")?;
    let high_watermark = get_u64(value, "highWatermark")?;
    let has_more = get_bool(value, "hasMore")?;
    let items_value = get(value, "items")?;
    let items_array: Array = items_value
        .dyn_into()
        .map_err(|_| anyhow!("items is not an array"))?;

    let mut items = Vec::with_capacity(items_array.length() as usize);
    for entry in items_array.iter() {
        let cursor = get_u64(&entry, "cursor")?;
        let bytes = get_bytes(&entry, "bytes")?;
        let envelope = Envelope::decode(bytes.as_slice()).ok();
        items.push(StoredEnvelope { cursor, envelope });
    }

    Ok(FetchPage {
        store_id,
        high_watermark,
        items,
        has_more,
    })
}
