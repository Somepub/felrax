use crate::{
    felrax_message::{LocalMapBatch, LocalMapObject, local_map_object},
    group::{decode_group_id, encode_group_id},
    map::{MapObjectInfo, MapObjectPayload},
    text,
};
use prost::Message as _;
use sha2::{Digest, Sha256};
#[cfg(target_arch = "wasm32")]
use std::collections::HashMap;

pub(crate) const CACHE_VERSION: u32 = 1;

#[cfg(target_arch = "wasm32")]
pub(crate) fn decode_batch(bytes: &[u8]) -> HashMap<String, MapObjectInfo> {
    let mut entries = HashMap::new();
    let batch = match LocalMapBatch::decode(bytes) {
        Ok(batch) => batch,
        Err(error) => {
            log::warn!("Unable to read local map cache: {error}");
            return entries;
        }
    };
    if batch.version != CACHE_VERSION || !valid_integrity(&batch) {
        log::info!(
            "discarding local map cache version={} expected={CACHE_VERSION}",
            batch.version
        );
        return entries;
    }
    for uid in batch.removed_ids {
        entries.remove(&uid);
    }
    for object in batch.upserts {
        if let Some(info) = decode_object(object) {
            entries.insert(info.object_id.clone(), info);
        }
    }
    entries
}

pub(crate) fn with_integrity(mut batch: LocalMapBatch) -> LocalMapBatch {
    batch.record_count = (batch.upserts.len() + batch.removed_ids.len()) as u32;
    batch.checksum = batch_checksum(&batch);
    batch
}

pub(crate) fn valid_integrity(batch: &LocalMapBatch) -> bool {
    batch.record_count as usize == batch.upserts.len() + batch.removed_ids.len()
        && batch.checksum == batch_checksum(batch)
}

fn batch_checksum(batch: &LocalMapBatch) -> Vec<u8> {
    let canonical = LocalMapBatch {
        version: batch.version,
        upserts: batch.upserts.clone(),
        removed_ids: batch.removed_ids.clone(),
        checksum: Vec::new(),
        record_count: batch.record_count,
    };
    Sha256::digest(canonical.encode_to_vec()).to_vec()
}

pub(crate) fn encode_object(info: &MapObjectInfo) -> Option<LocalMapObject> {
    let payload = match &info.payload {
        MapObjectPayload::Feature(feature) => local_map_object::Payload::Feature(feature.clone()),
        MapObjectPayload::Pli(pli) => local_map_object::Payload::Pli(pli.clone()),
        MapObjectPayload::SelfMarker(_) => return None,
    };
    Some(LocalMapObject {
        object_id: info.object_id.clone(),
        created_at: info.created_at,
        updated_at: info.updated_at,
        sender_uid: info.sender_uid.clone(),
        group_id: info.groups.iter().map(|id| encode_group_id(*id)).collect(),
        internal: info.internal,
        encoded_size: info.encoded_size as u64,
        owner_plugin_id: info.owner_plugin_id.clone().unwrap_or_default(),
        plugin_persistent: info.plugin_persistent,
        payload: Some(payload),
    })
}

pub(crate) fn decode_object(object: LocalMapObject) -> Option<MapObjectInfo> {
    let groups = object
        .group_id
        .iter()
        .filter_map(|id| decode_group_id(id))
        .collect();
    let payload = match object.payload? {
        local_map_object::Payload::Feature(mut feature) => {
            text::normalize_feature_text(&mut feature);
            MapObjectPayload::Feature(feature)
        }
        local_map_object::Payload::Pli(pli) => MapObjectPayload::Pli(pli),
    };
    Some(MapObjectInfo {
        object_id: object.object_id,
        created_at: object.created_at,
        updated_at: object.updated_at,
        received_at: None,
        sender_uid: object.sender_uid,
        groups,
        internal: object.internal,
        encoded_size: object.encoded_size as usize,
        owner_plugin_id: (!object.owner_plugin_id.is_empty()).then_some(object.owner_plugin_id),
        plugin_persistent: object.plugin_persistent,
        payload,
    })
}
