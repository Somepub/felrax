use super::{
    PluginColor, PluginError, PluginFeature, PluginGeometry, PluginHost, PluginLineStyle,
    PluginMapObject, PluginMapPayload, PluginPoint, PluginResult, PluginStyle, capability,
    plugin_error, require,
};
use crate::map::FeatureInput;
use crate::milsymbol::{is_complete_numeric_sidc, selectable_main_icon};
use std::collections::{BTreeMap, BTreeSet};

pub const DRONE_UAV_SIDC: &str = "140301000011030000000000000000";

const DRONE_OBJECT_PREFIX: &str = "drone-feed";
const MAX_DRONE_ID_LENGTH: usize = 96;
const MAX_CALLSIGN_LENGTH: usize = 64;
const MAX_TRAIL_POINTS: usize = 4_096;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DroneFeed {
    pub id: String,
    pub callsign: String,
    #[serde(default)]
    pub sidc: String,
    pub position: PluginPoint,
    /// Ordered route history, from oldest to newest. Upserts append `position` when absent.
    #[serde(default)]
    pub trail: Vec<PluginPoint>,
}

impl DroneFeed {
    pub fn new(id: impl Into<String>, callsign: impl Into<String>, position: PluginPoint) -> Self {
        Self {
            id: id.into(),
            callsign: callsign.into(),
            sidc: DRONE_UAV_SIDC.to_owned(),
            position,
            trail: Vec::new(),
        }
    }

    pub fn normalized(mut self) -> Self {
        self.sidc = normalized_sidc(Some(&self.sidc)).to_owned();
        self.trail = self.route_points();
        if self.trail.len() < 2 {
            self.trail.clear();
        }
        self
    }

    pub fn with_sidc(mut self, sidc: Option<&str>) -> Self {
        self.sidc = normalized_sidc(sidc).to_owned();
        self
    }

    fn validate(&self) -> Result<(), String> {
        Self::validate_id(&self.id)?;
        if self.callsign.trim().is_empty() || self.callsign.len() > MAX_CALLSIGN_LENGTH {
            return Err(format!(
                "drone callsign must contain 1 to {MAX_CALLSIGN_LENGTH} bytes"
            ));
        }
        validate_position(self.position)?;
        if self.route_points().len() > MAX_TRAIL_POINTS {
            return Err(format!(
                "drone trail cannot contain more than {MAX_TRAIL_POINTS} points"
            ));
        }
        for position in &self.trail {
            validate_position(*position)?;
        }
        if !is_uav_sidc(&self.sidc) {
            return Err("drone SIDC must identify a MIL-STD-2525E UAV symbol".to_owned());
        }
        Ok(())
    }

    fn validate_id(id: &str) -> Result<(), String> {
        let valid = !id.is_empty()
            && id != "."
            && id != ".."
            && id.len() <= MAX_DRONE_ID_LENGTH
            && id.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
            });
        if valid {
            Ok(())
        } else {
            Err(format!(
                "drone ID must contain 1 to {MAX_DRONE_ID_LENGTH} letters, digits, dot, underscore, hyphen, or tilde"
            ))
        }
    }

    fn symbol_feature(&self) -> PluginFeature {
        let mut text_fields = BTreeMap::new();
        text_fields.insert("unique_designation".to_owned(), self.callsign.clone());
        PluginFeature {
            id: local_symbol_id(&self.id),
            position: Some(self.position),
            style: None,
            geometry: PluginGeometry::MilSymbol {
                sidc: normalized_sidc(Some(&self.sidc)).to_owned(),
                text_fields,
                outline: None,
            },
        }
    }

    fn trail_feature(&self) -> PluginFeature {
        PluginFeature {
            id: local_trail_id(&self.id),
            position: None,
            style: Some(PluginStyle {
                line_style: PluginLineStyle::Dotted,
                color: Some(PluginColor {
                    r: 64,
                    g: 207,
                    b: 255,
                    a: 255,
                }),
                stroke: 2.5,
                size: 0.0,
                fill: false,
                fill_color: None,
            }),
            geometry: PluginGeometry::DottedLine {
                points: self.route_points(),
            },
        }
    }

    fn route_points(&self) -> Vec<PluginPoint> {
        let mut points = self.trail.clone();
        if points.last().copied() != Some(self.position) {
            points.push(self.position);
        }
        points
    }
}

impl PluginHost {
    pub(super) fn list_drone_feeds(
        &self,
        plugin_id: &str,
        capabilities: &BTreeSet<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::MAP_OBJECTS_READ)?;
        let objects: Vec<_> = self.state.lock().objects.values().cloned().collect();
        Ok(PluginResult::DroneFeeds {
            feeds: decode_feeds(plugin_id, &objects),
        })
    }

    pub(super) fn remove_drone_feed(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        id: &str,
    ) -> Result<PluginResult, PluginError> {
        DroneFeed::validate_id(id).map_err(|e| plugin_error("invalidDroneFeed", e))?;
        require(capabilities, capability::MAP_OBJECTS_WRITE_OWN)?;
        let ids = [
            symbol_object_id(plugin_id, id),
            trail_object_id(plugin_id, id),
        ];
        for object_id in ids {
            let owned = self
                .state
                .lock()
                .objects
                .get(&object_id)
                .is_some_and(|o| o.owner_plugin_id.as_deref() == Some(plugin_id));
            if owned {
                self.remove_map_object(plugin_id, request_id, capabilities, object_id, None)?;
            }
        }
        Ok(PluginResult::Accepted)
    }

    pub(super) fn sync_drone_feed_changes(
        &self,
        session_id: u64,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        feeds: Vec<DroneFeed>,
        replace: bool,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::MAP_OBJECTS_READ)?;
        require(capabilities, capability::MAP_OBJECTS_WRITE_OWN)?;
        if feeds.len() > 4096 {
            return Err(plugin_error("invalidDroneFeed", "too many feeds"));
        }
        let mut wanted = std::collections::BTreeSet::new();
        let mut normalized = Vec::with_capacity(feeds.len());
        for mut feed in feeds {
            feed = feed.normalized();
            feed.validate()
                .map_err(|e| plugin_error("invalidDroneFeed", e))?;
            if !wanted.insert(feed.id.clone()) {
                return Err(plugin_error("invalidDroneFeed", "duplicate feed ID"));
            }
            normalized.push(feed);
        }
        let objects: Vec<_> = self
            .state
            .lock()
            .objects
            .values()
            .filter(|o| o.owner_plugin_id.as_deref() == Some(plugin_id))
            .cloned()
            .collect();
        let existing = decode_feeds(plugin_id, &objects);
        for feed in &normalized {
            if existing.iter().any(|current| current == feed) {
                continue;
            }
            let symbol_id = symbol_object_id(plugin_id, &feed.id);
            let trail_id = trail_object_id(plugin_id, &feed.id);
            let exists = |id: &str| objects.iter().any(|o| o.id == id);
            let reserved = |id: &str| {
                self.state
                    .lock()
                    .owners
                    .get(id)
                    .is_some_and(|owner| owner.plugin_id == plugin_id)
            };
            let write = |mut feature: PluginFeature, id: &str| {
                if exists(id) {
                    self.update_map_object(plugin_id, request_id, capabilities, feature, None)
                } else if reserved(id) {
                    feature.id = id.to_owned();
                    let mut feature = feature.to_feature()?;
                    crate::text::normalize_feature_text(&mut feature);
                    self.dispatcher
                        .dispatch_feature(FeatureInput::Update { feature });
                    Ok(PluginResult::Accepted)
                } else {
                    self.create_map_object(
                        session_id,
                        plugin_id,
                        request_id,
                        capabilities,
                        feature,
                        super::PluginObjectPersistence::default(),
                    )
                }
            };
            write(feed.symbol_feature(), &symbol_id)?;
            if feed.route_points().len() >= 2 {
                write(feed.trail_feature(), &trail_id)?;
            } else if exists(&trail_id) {
                self.remove_map_object(plugin_id, request_id, capabilities, trail_id, None)?;
            } else if reserved(&trail_id) {
                self.dispatcher
                    .dispatch_feature(FeatureInput::Remove { uid: trail_id });
            }
        }
        if replace {
            for feed in existing {
                if !wanted.contains(&feed.id) {
                    self.remove_drone_feed(plugin_id, request_id, capabilities, &feed.id)?;
                }
            }
        }
        Ok(PluginResult::Accepted)
    }
}

fn validate_position(position: PluginPoint) -> Result<(), String> {
    if position.lat.is_finite()
        && (-90.0..=90.0).contains(&position.lat)
        && position.lon.is_finite()
        && (-180.0..=180.0).contains(&position.lon)
    {
        Ok(())
    } else {
        Err("drone coordinates must contain a valid latitude and longitude".to_owned())
    }
}

pub(crate) fn is_uav_sidc(sidc: &str) -> bool {
    is_complete_numeric_sidc(sidc)
        && sidc.get(4..6) == Some("01")
        && sidc.get(10..16).is_some_and(|entity| {
            matches!(entity, "110300" | "110400" | "120300")
                && selectable_main_icon("01", entity).is_some()
        })
}

fn normalized_sidc(sidc: Option<&str>) -> &str {
    sidc.filter(|code| is_uav_sidc(code))
        .unwrap_or(DRONE_UAV_SIDC)
}

pub fn symbol_object_id(plugin_id: &str, id: &str) -> String {
    format!("{plugin_id}:{DRONE_OBJECT_PREFIX}/{id}/symbol")
}

pub fn trail_object_id(plugin_id: &str, id: &str) -> String {
    format!("{plugin_id}:{DRONE_OBJECT_PREFIX}/{id}/trail")
}

fn local_symbol_id(id: &str) -> String {
    format!("{DRONE_OBJECT_PREFIX}/{id}/symbol")
}

fn local_trail_id(id: &str) -> String {
    format!("{DRONE_OBJECT_PREFIX}/{id}/trail")
}

fn decode_feeds(plugin_id: &str, objects: &[PluginMapObject]) -> Vec<DroneFeed> {
    let mut feeds = objects
        .iter()
        .filter(|object| object.owner_plugin_id.as_deref() == Some(plugin_id))
        .filter_map(|object| {
            let id = local_id_from_object_id(plugin_id, &object.id, "symbol")?;
            let PluginMapPayload::Feature { feature } = &object.payload else {
                return None;
            };
            let PluginGeometry::MilSymbol {
                sidc, text_fields, ..
            } = &feature.geometry
            else {
                return None;
            };
            let position = feature.position?;
            if validate_position(position).is_err() {
                return None;
            }
            let callsign = text_fields
                .get("unique_designation")
                .filter(|callsign| !callsign.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| id.clone());
            Some(DroneFeed {
                id,
                callsign,
                sidc: normalized_sidc(Some(sidc)).to_owned(),
                position,
                trail: Vec::new(),
            })
        })
        .collect::<Vec<_>>();

    for feed in &mut feeds {
        if let Some(trail) = objects.iter().find_map(|object| {
            if object.owner_plugin_id.as_deref() != Some(plugin_id)
                || local_id_from_object_id(plugin_id, &object.id, "trail").as_deref()
                    != Some(feed.id.as_str())
            {
                return None;
            }
            let PluginMapPayload::Feature { feature } = &object.payload else {
                return None;
            };
            match &feature.geometry {
                PluginGeometry::DottedLine { points } => Some(points),
                _ => None,
            }
        }) {
            let points = trail.to_vec();
            if points.iter().all(|point| validate_position(*point).is_ok()) {
                feed.trail = points;
            }
        }
    }
    feeds.sort_by(|left, right| left.id.cmp(&right.id));
    feeds
}

fn local_id_from_object_id(plugin_id: &str, object_id: &str, part: &str) -> Option<String> {
    let local_id = object_id.strip_prefix(&format!("{plugin_id}:"))?;
    let prefix = format!("{DRONE_OBJECT_PREFIX}/");
    let suffix = format!("/{part}");
    let id = local_id.strip_prefix(&prefix)?.strip_suffix(&suffix)?;
    DroneFeed::validate_id(id).ok()?;
    Some(id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{DRONE_UAV_SIDC, DroneFeed, PluginPoint, normalized_sidc};

    #[test]
    fn preserves_complete_codes_and_falls_back() {
        let sidc = "140301000012030009041234567890";
        assert_eq!(normalized_sidc(Some(sidc)), sidc);
        assert_eq!(normalized_sidc(Some("invalid")), DRONE_UAV_SIDC);
    }

    #[test]
    fn validates_and_appends_current_position() {
        let position = PluginPoint { lat: 1.0, lon: 2.0 };
        let mut feed = DroneFeed::new("alpha", "A", position);
        assert!(feed.validate().is_ok());
        feed.trail.push(PluginPoint { lat: 0.0, lon: 2.0 });
        assert_eq!(feed.route_points().len(), 2);
        feed.position.lat = f64::NAN;
        assert!(feed.validate().is_err());
    }
}
