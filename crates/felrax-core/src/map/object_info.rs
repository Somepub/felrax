//! Object info handling for the map model.

use crate::felrax_message::{Feature, Pli, Point, drawing, feature::Geom};
use crate::group::GroupId;
use crate::map::{image_world_corners, lat_lon_to_web_mercator, web_mercator_to_lat_lon};
use ahash::{HashMap, HashSet};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};

#[derive(Debug, Clone)]
pub enum MapObjectPayload {
    Feature(Feature),
    Pli(Pli),
    SelfMarker(Pli),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TakDeliveryDestination {
    pub server_id: String,
    pub group_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MapObjectInfo {
    pub object_id: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub received_at: Option<u64>,
    pub sender_uid: String,
    pub sender_callsign: Option<String>,
    pub groups: Vec<GroupId>,
    pub tak_server_ids: Vec<String>,
    pub tak_destinations: Vec<TakDeliveryDestination>,
    /// Server-scoped conversation IDs for one-time shares, never routing targets.
    pub geochat_room_ids: Vec<String>,
    pub internal: bool,
    pub encoded_size: usize,
    pub owner_plugin_id: Option<String>,
    pub plugin_persistent: bool,
    pub payload: MapObjectPayload,
}

impl MapObjectInfo {
    pub fn has_delivery_history(&self) -> bool {
        !self.groups.is_empty()
            || !self.tak_server_ids.is_empty()
            || !self.geochat_room_ids.is_empty()
    }

    pub fn last_report_at(&self) -> u64 {
        self.received_at.unwrap_or(self.updated_at)
    }

    pub fn is_remote_feature(&self, own_uid: &str) -> bool {
        self.sender_uid != own_uid && matches!(&self.payload, MapObjectPayload::Feature(_))
    }

    pub fn position(&self) -> Option<(f64, f64)> {
        match &self.payload {
            MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
                pli.pos.as_ref().map(|pos| (pos.lat, pos.lon))
            }
            MapObjectPayload::Feature(feature) => {
                if let Some(pos) = &feature.pos {
                    return Some((pos.lat, pos.lon));
                }

                let points = match feature.geom.as_ref()? {
                    Geom::Milgraphic(graphic) => &graphic.control_points,
                    Geom::Drawing(drawing) => &drawing.points,
                    _ => return None,
                };
                let count = points.len() as f64;
                (count > 0.0).then(|| {
                    let lat = points.iter().map(|point| point.lat).sum::<f64>() / count;
                    let lon = points.iter().map(|point| point.lon).sum::<f64>() / count;
                    (lat, lon)
                })
            }
        }
    }

    pub fn projected_bounds(&self) -> Option<(Point2, Point2)> {
        let MapObjectPayload::Feature(feature) = &self.payload else {
            return None;
        };

        match feature.geom.as_ref()? {
            Geom::Image(image) if image.show_on_map => {
                let pos = feature.pos.as_ref()?;
                let corners = image_world_corners(
                    pos.lat,
                    pos.lon,
                    image.display_width_m,
                    image.width,
                    image.height,
                );
                let mut bounds = (
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                );
                for corner in corners {
                    bounds.0 = bounds.0.min(corner.x());
                    bounds.1 = bounds.1.min(corner.y());
                    bounds.2 = bounds.2.max(corner.x());
                    bounds.3 = bounds.3.max(corner.y());
                }
                Some((
                    Point2::new(bounds.0, bounds.1),
                    Point2::new(bounds.2, bounds.3),
                ))
            }
            Geom::Rectangle(rectangle) => {
                let pos = feature.pos.as_ref()?;
                let center = lat_lon_to_web_mercator(pos.lat, pos.lon);
                let half_width = rectangle.width_m.abs() * 0.5;
                let half_height = rectangle.height_m.abs() * 0.5;
                Some((
                    Point2::new(center.x() - half_width, center.y() - half_height),
                    Point2::new(center.x() + half_width, center.y() + half_height),
                ))
            }
            Geom::Circle(circle) => {
                let pos = feature.pos.as_ref()?;
                let center = lat_lon_to_web_mercator(pos.lat, pos.lon);
                let radius = circle.radius_m.abs();
                Some((
                    Point2::new(center.x() - radius, center.y() - radius),
                    Point2::new(center.x() + radius, center.y() + radius),
                ))
            }
            Geom::Drawing(drawing) => match drawing::Kind::try_from(drawing.kind).ok()? {
                drawing::Kind::Ellipse => {
                    let pos = feature.pos.as_ref()?;
                    let center = lat_lon_to_web_mercator(pos.lat, pos.lon);
                    let half_width = drawing.width_m.abs() * 0.5;
                    let half_height = drawing.height_m.abs() * 0.5;
                    let rotation = drawing.rotation_degrees.to_radians();
                    let (sin_rotation, cos_rotation) = rotation.sin_cos();
                    let extent_x = (half_width.powi(2) * cos_rotation.powi(2)
                        + half_height.powi(2) * sin_rotation.powi(2))
                    .sqrt();
                    let extent_y = (half_width.powi(2) * sin_rotation.powi(2)
                        + half_height.powi(2) * cos_rotation.powi(2))
                    .sqrt();
                    Some((
                        Point2::new(center.x() - extent_x, center.y() - extent_y),
                        Point2::new(center.x() + extent_x, center.y() + extent_y),
                    ))
                }
                drawing::Kind::Shape | drawing::Kind::Freehand | drawing::Kind::Line => {
                    projected_bounds_for_points(&drawing.points)
                }
                drawing::Kind::Unspecified => None,
            },
            Geom::Milgraphic(graphic) => {
                let mut points = graphic
                    .control_points
                    .iter()
                    .map(|point| lat_lon_to_web_mercator(point.lat, point.lon));
                let first = points.next()?;
                let (mut min_x, mut max_x) = (first.x(), first.x());
                let (mut min_y, mut max_y) = (first.y(), first.y());
                for point in points {
                    min_x = min_x.min(point.x());
                    max_x = max_x.max(point.x());
                    min_y = min_y.min(point.y());
                    max_y = max_y.max(point.y());
                }
                Some((Point2::new(min_x, min_y), Point2::new(max_x, max_y)))
            }
            _ => None,
        }
    }

    pub fn focus_position(&self) -> Option<(f64, f64)> {
        self.projected_bounds()
            .map(|(min, max)| {
                web_mercator_to_lat_lon(Point2::new(
                    (min.x() + max.x()) * 0.5,
                    (min.y() + max.y()) * 0.5,
                ))
            })
            .or_else(|| self.position())
    }

    pub fn feature(
        feature: Feature,
        timestamp: u64,
        sender_uid: String,
        groups: Vec<GroupId>,
        internal: bool,
        envelope_size: usize,
    ) -> Self {
        Self {
            object_id: feature.uid.clone(),
            created_at: timestamp,
            updated_at: timestamp,
            received_at: None,
            sender_uid,
            sender_callsign: None,
            groups,
            tak_server_ids: Vec::new(),
            tak_destinations: Vec::new(),
            geochat_room_ids: Vec::new(),
            internal,
            encoded_size: envelope_size,
            owner_plugin_id: None,
            plugin_persistent: false,
            payload: MapObjectPayload::Feature(feature),
        }
    }

    pub fn pli(
        pli: Pli,
        timestamp: u64,
        sender_uid: String,
        groups: Vec<GroupId>,
        internal: bool,
        envelope_size: usize,
    ) -> Self {
        Self::pli_with_kind(
            pli,
            timestamp,
            sender_uid,
            groups,
            internal,
            false,
            envelope_size,
        )
    }

    pub fn self_marker(
        pli: Pli,
        timestamp: u64,
        sender_uid: String,
        groups: Vec<GroupId>,
        envelope_size: usize,
    ) -> Self {
        Self::pli_with_kind(
            pli,
            timestamp,
            sender_uid,
            groups,
            true,
            true,
            envelope_size,
        )
    }

    fn pli_with_kind(
        pli: Pli,
        timestamp: u64,
        sender_uid: String,
        groups: Vec<GroupId>,
        internal: bool,
        self_marker: bool,
        envelope_size: usize,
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
            received_at: Some(timestamp),
            sender_uid,
            sender_callsign: None,
            groups,
            tak_server_ids: Vec::new(),
            tak_destinations: Vec::new(),
            geochat_room_ids: Vec::new(),
            internal,
            encoded_size: envelope_size,
            owner_plugin_id: None,
            plugin_persistent: false,
            payload,
        }
    }
}

fn projected_bounds_for_points(points: &[Point]) -> Option<(Point2, Point2)> {
    let mut points = points
        .iter()
        .map(|point| lat_lon_to_web_mercator(point.lat, point.lon));
    let first = points.next()?;
    let (mut min_x, mut max_x) = (first.x(), first.x());
    let (mut min_y, mut max_y) = (first.y(), first.y());
    for point in points {
        min_x = min_x.min(point.x());
        max_x = max_x.max(point.x());
        min_y = min_y.min(point.y());
        max_y = max_y.max(point.y());
    }
    Some((Point2::new(min_x, min_y), Point2::new(max_x, max_y)))
}

#[derive(Debug, Default)]
pub struct MapObjectInfoStore {
    entries: HashMap<String, MapObjectInfo>,
    point_overlay_ids: HashSet<String>,
    revisions: HashMap<String, u64>,
    next_revision: u64,
}

impl MapObjectInfoStore {
    /// Changes whenever an object is inserted, updated, or removed.
    pub fn revision(&self) -> u64 {
        self.next_revision
    }

    fn bump_revision(&mut self, uid: &str) {
        self.next_revision = self.next_revision.wrapping_add(1).max(1);
        if let Some(revision) = self.revisions.get_mut(uid) {
            *revision = self.next_revision;
        } else {
            self.revisions.insert(uid.to_owned(), self.next_revision);
        }
    }

    pub fn get_with_revision(&self, uid: &str) -> Option<(&MapObjectInfo, u64)> {
        let info = self.entries.get(uid)?;
        let revision = self.revisions.get(uid).copied().unwrap_or_default();
        Some((info, revision))
    }

    pub fn add_tak_servers(&mut self, uid: &str, server_ids: &[String]) -> bool {
        let Some(info) = self.entries.get_mut(uid) else {
            return false;
        };
        let mut changed = false;
        for server_id in server_ids {
            if !info.tak_server_ids.contains(server_id) {
                info.tak_server_ids.push(server_id.clone());
                changed = true;
            }
        }
        info.tak_server_ids.sort_unstable();
        if changed {
            self.bump_revision(uid);
        }
        changed
    }

    pub fn record_geochat_share(&mut self, uid: &str, room_id: String) -> bool {
        let Some(info) = self.entries.get_mut(uid) else {
            return false;
        };
        if info.geochat_room_ids.contains(&room_id) {
            return false;
        }
        info.geochat_room_ids.push(room_id);
        self.bump_revision(uid);
        true
    }

    pub fn add_tak_destinations(
        &mut self,
        uid: &str,
        destinations: &[TakDeliveryDestination],
    ) -> bool {
        let Some(info) = self.entries.get_mut(uid) else {
            return false;
        };
        let mut changed = false;
        for destination in destinations {
            if !info.tak_destinations.contains(destination) {
                info.tak_destinations.push(destination.clone());
                changed = true;
            }
            if !info.tak_server_ids.contains(&destination.server_id) {
                info.tak_server_ids.push(destination.server_id.clone());
                changed = true;
            }
        }
        info.tak_destinations.sort_by(|left, right| {
            left.server_id
                .cmp(&right.server_id)
                .then_with(|| left.group_name.cmp(&right.group_name))
        });
        info.tak_server_ids.sort_unstable();
        if changed {
            self.bump_revision(uid);
        }
        changed
    }

    pub fn add_groups(&mut self, uid: &str, groups: &[GroupId], envelope_size: usize) {
        let Some(info) = self.entries.get_mut(uid) else {
            return;
        };
        let mut changed = info.encoded_size != envelope_size;
        for group in groups {
            if !info.groups.contains(group) {
                info.groups.push(*group);
                changed = true;
            }
        }
        info.groups.sort_unstable();
        info.encoded_size = envelope_size;
        if changed {
            self.bump_revision(uid);
        }
    }

    pub fn add_group(&mut self, uid: &str, group: GroupId) -> bool {
        let Some(info) = self.entries.get_mut(uid) else {
            return false;
        };
        if info.groups.contains(&group) {
            return false;
        }
        info.groups.push(group);
        info.groups.sort_unstable();
        self.bump_revision(uid);
        true
    }

    pub fn get(&self, uid: &str) -> Option<&MapObjectInfo> {
        self.entries.get(uid)
    }

    pub fn mark_received(&mut self, uid: &str, received_at: u64) {
        if let Some(info) = self.entries.get_mut(uid)
            && info.received_at != Some(received_at)
        {
            info.received_at = Some(received_at);
            self.bump_revision(uid);
        }
    }

    pub fn update_callsign(&mut self, uid: &str, callsign: &str) -> bool {
        let Some(info) = self.entries.get_mut(uid) else {
            return false;
        };
        let payload = match &mut info.payload {
            MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => pli,
            MapObjectPayload::Feature(_) => return false,
        };
        if payload.callsign == callsign {
            return false;
        }
        payload.callsign = callsign.to_owned();
        self.bump_revision(uid);
        true
    }

    pub fn upsert(&mut self, mut info: MapObjectInfo) {
        let object_id = info.object_id.clone();
        let is_point_overlay = matches!(
            &info.payload,
            MapObjectPayload::Feature(feature)
                if matches!(
                    feature.geom.as_ref(),
                    Some(Geom::PhosphorIcon(_)) | Some(Geom::Text(_))
                )
        );
        if self.entries.contains_key(&object_id) {
            if let Some(existing) = self.entries.get_mut(&object_id) {
                for group in info.groups.drain(..) {
                    if !existing.groups.contains(&group) {
                        existing.groups.push(group);
                    }
                }
                existing.groups.sort_unstable();
                for server_id in info.tak_server_ids.drain(..) {
                    if !existing.tak_server_ids.contains(&server_id) {
                        existing.tak_server_ids.push(server_id);
                    }
                }
                existing.tak_server_ids.sort_unstable();
                for destination in info.tak_destinations.drain(..) {
                    if !existing.tak_destinations.contains(&destination) {
                        existing.tak_destinations.push(destination);
                    }
                }
                existing.tak_destinations.sort_by(|left, right| {
                    left.server_id
                        .cmp(&right.server_id)
                        .then_with(|| left.group_name.cmp(&right.group_name))
                });

                for room in info.geochat_room_ids {
                    if !existing.geochat_room_ids.contains(&room) {
                        existing.geochat_room_ids.push(room);
                    }
                }
                existing.updated_at = info.updated_at;
                existing.received_at = info.received_at;
                existing.sender_uid = info.sender_uid;
                existing.sender_callsign = info.sender_callsign.or(existing.sender_callsign.take());
                existing.internal = info.internal;
                existing.encoded_size = info.encoded_size;
                existing.payload = info.payload;
            }
            if is_point_overlay {
                self.point_overlay_ids.insert(object_id.clone());
            } else {
                self.point_overlay_ids.remove(&object_id);
            }
            self.bump_revision(&object_id);
            return;
        }

        info.groups.sort_unstable();
        info.groups.dedup();
        info.tak_server_ids.sort_unstable();
        info.tak_server_ids.dedup();
        info.tak_destinations.sort_by(|left, right| {
            left.server_id
                .cmp(&right.server_id)
                .then_with(|| left.group_name.cmp(&right.group_name))
        });
        info.tak_destinations.dedup();
        self.entries.insert(info.object_id.clone(), info);
        if is_point_overlay {
            self.point_overlay_ids.insert(object_id.clone());
        }
        self.bump_revision(&object_id);
    }

    pub fn remove(&mut self, uid: &str) -> Option<MapObjectInfo> {
        self.point_overlay_ids.remove(uid);
        let removed = self.entries.remove(uid);
        if removed.is_some() {
            self.revisions.remove(uid);
            self.next_revision = self.next_revision.wrapping_add(1).max(1);
        }
        removed
    }

    pub fn all(&self) -> impl Iterator<Item = &MapObjectInfo> {
        self.entries.values()
    }

    pub fn point_overlays(&self) -> impl Iterator<Item = &MapObjectInfo> {
        self.point_overlay_ids
            .iter()
            .filter_map(|uid| self.entries.get(uid))
    }
}

#[cfg(test)]
mod tests {
    use super::{Feature, Geom, MapObjectInfo, MapObjectInfoStore, Pli};
    use crate::felrax_message::PhosphorIcon;

    #[test]
    fn store_revision_changes_on_insert_update_and_remove() {
        let mut store = MapObjectInfoStore::default();
        let feature = Feature {
            uid: "object".into(),
            ..Default::default()
        };
        let info = MapObjectInfo::feature(feature, 1, "sender".into(), vec![], false, 0);
        let initial = store.revision();
        store.upsert(info.clone());
        let inserted = store.revision();
        assert_ne!(initial, inserted);
        store.upsert(info);
        let updated = store.revision();
        assert_ne!(inserted, updated);
        store.remove("object");
        let removed = store.revision();
        assert_ne!(updated, removed);
        store.remove("missing");
        assert_eq!(removed, store.revision());
    }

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
            123,
        ));
        store.upsert(MapObjectInfo::feature(
            updated,
            20,
            "sender".to_owned(),
            vec![2, 1],
            false,
            456,
        ));

        let info = store.get("object").unwrap();
        assert_eq!(info.created_at, 10);
        assert_eq!(info.updated_at, 20);
        assert_eq!(info.groups, vec![1, 2, 3]);
        assert_eq!(info.encoded_size, 456);
    }

    #[test]
    fn phosphor_icon_index_tracks_upserts_and_removals() {
        let icon = Feature {
            uid: "icon".to_owned(),
            geom: Some(Geom::PhosphorIcon(PhosphorIcon {
                name: "map-pin".to_owned(),
                label: String::new(),
                label_rgba: None,
                label_size: 0,
                size_points: 0,
            })),
            ..Default::default()
        };
        let mut store = MapObjectInfoStore::default();
        store.upsert(MapObjectInfo::feature(
            icon,
            1,
            "sender".to_owned(),
            vec![],
            true,
            0,
        ));
        assert_eq!(store.point_overlays().count(), 1);

        store.remove("icon");
        assert_eq!(store.point_overlays().count(), 0);
    }

    #[test]
    fn only_remote_features_are_persistently_hidden() {
        let remote_feature =
            MapObjectInfo::feature(Feature::default(), 1, "remote".to_owned(), vec![], false, 0);
        let remote_pli =
            MapObjectInfo::pli(Pli::default(), 1, "remote".to_owned(), vec![], false, 0);

        assert!(remote_feature.is_remote_feature("local"));
        assert!(!remote_feature.is_remote_feature("remote"));
        assert!(!remote_pli.is_remote_feature("local"));
    }
}
