use crate::felrax_message::{Feature, Pli, feature::Geom};
use egui::ahash::HashMap;
use prost::Message as _;

#[derive(Debug, Clone)]
pub enum MapObjectPayload {
    Feature(Feature),
    Pli(Pli),
    SelfMarker(Pli),
}

#[derive(Debug, Clone)]
pub struct MapObjectInfo {
    pub object_id: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub sender_uid: String,
    pub groups: Vec<u32>,
    pub internal: bool,
    pub encoded_size: usize,
    pub payload: MapObjectPayload,
}

impl MapObjectInfo {
    pub fn position(&self) -> Option<(f64, f64)> {
        match &self.payload {
            MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
                pli.pos.as_ref().map(|pos| (pos.lat, pos.lon))
            }
            MapObjectPayload::Feature(feature) => {
                if let Some(pos) = &feature.pos {
                    return Some((pos.lat, pos.lon));
                }

                let Some(Geom::Milgraphic(graphic)) = &feature.geom else {
                    return None;
                };
                let count = graphic.control_points.len() as f64;
                (count > 0.0).then(|| {
                    let lat = graphic
                        .control_points
                        .iter()
                        .map(|point| point.lat)
                        .sum::<f64>()
                        / count;
                    let lon = graphic
                        .control_points
                        .iter()
                        .map(|point| point.lon)
                        .sum::<f64>()
                        / count;
                    (lat, lon)
                })
            }
        }
    }

    pub fn feature(
        feature: Feature,
        timestamp: u64,
        sender_uid: String,
        groups: Vec<u32>,
        internal: bool,
    ) -> Self {
        Self {
            object_id: feature.uid.clone(),
            created_at: timestamp,
            updated_at: timestamp,
            sender_uid,
            groups,
            internal,
            encoded_size: feature.encoded_len(),
            payload: MapObjectPayload::Feature(feature),
        }
    }

    pub fn pli(
        pli: Pli,
        timestamp: u64,
        sender_uid: String,
        groups: Vec<u32>,
        internal: bool,
    ) -> Self {
        Self::pli_with_kind(pli, timestamp, sender_uid, groups, internal, false)
    }

    pub fn self_marker(pli: Pli, timestamp: u64, sender_uid: String, groups: Vec<u32>) -> Self {
        Self::pli_with_kind(pli, timestamp, sender_uid, groups, true, true)
    }

    fn pli_with_kind(
        pli: Pli,
        timestamp: u64,
        sender_uid: String,
        groups: Vec<u32>,
        internal: bool,
        self_marker: bool,
    ) -> Self {
        let payload = if self_marker {
            MapObjectPayload::SelfMarker(pli.clone())
        } else {
            MapObjectPayload::Pli(pli.clone())
        };

        Self {
            object_id: pli.uid.clone(),
            created_at: timestamp,
            updated_at: pli.ts,
            sender_uid,
            groups,
            internal,
            encoded_size: pli.encoded_len(),
            payload,
        }
    }
}

#[derive(Debug, Default)]
pub struct MapObjectInfoStore {
    entries: HashMap<String, MapObjectInfo>,
}

impl MapObjectInfoStore {
    pub fn get(&self, uid: &str) -> Option<&MapObjectInfo> {
        self.entries.get(uid)
    }

    pub fn upsert(&mut self, mut info: MapObjectInfo) {
        if let Some(existing) = self.entries.get_mut(&info.object_id) {
            for group in info.groups.drain(..) {
                if !existing.groups.contains(&group) {
                    existing.groups.push(group);
                }
            }
            existing.groups.sort_unstable();

            existing.updated_at = info.updated_at;
            existing.sender_uid = info.sender_uid;
            existing.internal = info.internal;
            existing.encoded_size = info.encoded_size;
            existing.payload = info.payload;
            return;
        }

        info.groups.sort_unstable();
        info.groups.dedup();
        self.entries.insert(info.object_id.clone(), info);
    }

    pub fn remove(&mut self, uid: &str) -> Option<MapObjectInfo> {
        self.entries.remove(uid)
    }

    pub fn all(&self) -> impl Iterator<Item = &MapObjectInfo> {
        self.entries.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_preserves_created_time_and_merges_groups() {
        let first = Feature {
            uid: "object".to_owned(),
            ..Default::default()
        };
        let updated = first.clone();
        let mut store = MapObjectInfoStore::default();

        store.upsert(MapObjectInfo::feature(
            first,
            10,
            "sender".to_owned(),
            vec![3, 1],
            false,
        ));
        store.upsert(MapObjectInfo::feature(
            updated,
            20,
            "sender".to_owned(),
            vec![2, 1],
            false,
        ));

        let info = store.get("object").unwrap();
        assert_eq!(info.created_at, 10);
        assert_eq!(info.updated_at, 20);
        assert_eq!(info.groups, vec![1, 2, 3]);
    }
}
