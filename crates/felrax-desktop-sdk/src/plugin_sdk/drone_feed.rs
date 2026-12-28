use felrax_core::milsymbol::selectable_main_icon;
use felrax_core::plugin::{
    PluginColor, PluginFeature, PluginGeometry, PluginLineStyle, PluginMapObject, PluginMapPayload,
    PluginPoint, PluginStyle,
};
use std::collections::BTreeMap;

/// Friendly MIL-STD-2525E symbol code for an unmanned aircraft system.
pub const DRONE_UAV_SIDC: &str = "140301000011030000000000000000";

const DRONE_OBJECT_PREFIX: &str = "drone-feed";
const MAX_DRONE_ID_LENGTH: usize = 96;
const MAX_CALLSIGN_LENGTH: usize = 64;
const MAX_TRAIL_POINTS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DroneFeedPosition {
    pub lat: f64,
    pub lon: f64,
}

impl From<PluginPoint> for DroneFeedPosition {
    fn from(value: PluginPoint) -> Self {
        Self {
            lat: value.lat,
            lon: value.lon,
        }
    }
}

impl From<DroneFeedPosition> for PluginPoint {
    fn from(value: DroneFeedPosition) -> Self {
        Self {
            lat: value.lat,
            lon: value.lon,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DroneFeed {
    /// Stable local identifier. It is namespaced by Felrax for this plugin.
    pub id: String,
    pub callsign: String,
    /// MIL-STD-2525E SIDC for an unmanned aircraft symbol.
    pub sidc: String,
    pub position: DroneFeedPosition,
    /// Ordered route history, from oldest to newest. Upserts append `position` when absent.
    pub trail: Vec<DroneFeedPosition>,
}

impl DroneFeed {
    pub fn new(
        id: impl Into<String>,
        callsign: impl Into<String>,
        position: DroneFeedPosition,
    ) -> Self {
        Self {
            id: id.into(),
            callsign: callsign.into(),
            sidc: DRONE_UAV_SIDC.to_owned(),
            position,
            trail: Vec::new(),
        }
    }
}

pub(super) fn validate_feed(feed: &DroneFeed) -> Result<(), String> {
    validate_id(&feed.id)?;
    if feed.callsign.trim().is_empty() || feed.callsign.len() > MAX_CALLSIGN_LENGTH {
        return Err(format!(
            "drone callsign must contain 1 to {MAX_CALLSIGN_LENGTH} bytes"
        ));
    }
    validate_position(feed.position)?;
    if route_points(feed).len() > MAX_TRAIL_POINTS {
        return Err(format!(
            "drone trail cannot contain more than {MAX_TRAIL_POINTS} points"
        ));
    }
    for position in &feed.trail {
        validate_position(*position)?;
    }
    if !is_uav_sidc(&feed.sidc) {
        return Err("drone SIDC must identify a MIL-STD-2525E UAV symbol".to_owned());
    }
    Ok(())
}

pub(super) fn validate_id(id: &str) -> Result<(), String> {
    let valid = !id.is_empty()
        && id != "."
        && id != ".."
        && id.len() <= MAX_DRONE_ID_LENGTH
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~'));
    if valid {
        Ok(())
    } else {
        Err(format!(
            "drone ID must contain 1 to {MAX_DRONE_ID_LENGTH} letters, digits, dot, underscore, hyphen, or tilde"
        ))
    }
}

fn validate_position(position: DroneFeedPosition) -> Result<(), String> {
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

fn is_uav_sidc(sidc: &str) -> bool {
    sidc.len() == 30
        && sidc.is_ascii()
        && sidc.bytes().all(|byte| byte.is_ascii_digit())
        && sidc.get(4..6) == Some("01")
        && sidc.get(10..16) == Some("110300")
        && selectable_main_icon("01", "110300").is_some()
}

pub(super) fn symbol_object_id(plugin_id: &str, id: &str) -> String {
    format!("{plugin_id}:{DRONE_OBJECT_PREFIX}/{id}/symbol")
}

pub(super) fn trail_object_id(plugin_id: &str, id: &str) -> String {
    format!("{plugin_id}:{DRONE_OBJECT_PREFIX}/{id}/trail")
}

fn local_symbol_id(id: &str) -> String {
    format!("{DRONE_OBJECT_PREFIX}/{id}/symbol")
}

fn local_trail_id(id: &str) -> String {
    format!("{DRONE_OBJECT_PREFIX}/{id}/trail")
}

pub(super) fn symbol_feature(feed: &DroneFeed) -> PluginFeature {
    let mut text_fields = BTreeMap::new();
    text_fields.insert("unique_designation".to_owned(), feed.callsign.clone());
    PluginFeature {
        id: local_symbol_id(&feed.id),
        position: Some(feed.position.into()),
        style: None,
        geometry: PluginGeometry::MilSymbol {
            sidc: feed.sidc.clone(),
            text_fields,
        },
    }
}

pub(super) fn trail_feature(feed: &DroneFeed) -> PluginFeature {
    PluginFeature {
        id: local_trail_id(&feed.id),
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
        geometry: PluginGeometry::Freehand {
            points: route_points(feed)
                .into_iter()
                .map(PluginPoint::from)
                .collect(),
        },
    }
}

pub(super) fn route_points(feed: &DroneFeed) -> Vec<DroneFeedPosition> {
    let mut points = feed.trail.clone();
    if points.last().copied() != Some(feed.position) {
        points.push(feed.position);
    }
    points
}

pub(super) fn decode_feeds(plugin_id: &str, objects: &[PluginMapObject]) -> Vec<DroneFeed> {
    let mut feeds = objects
        .iter()
        .filter(|object| object.owner_plugin_id.as_deref() == Some(plugin_id))
        .filter_map(|object| {
            let id = local_id_from_object_id(plugin_id, &object.id, "symbol")?;
            let PluginMapPayload::Feature { feature } = &object.payload else {
                return None;
            };
            let PluginGeometry::MilSymbol { sidc, text_fields } = &feature.geometry else {
                return None;
            };
            if !is_uav_sidc(sidc) {
                return None;
            }
            let position = feature.position.map(DroneFeedPosition::from)?;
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
                sidc: sidc.clone(),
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
                PluginGeometry::Freehand { points }
                    if feature
                        .style
                        .as_ref()
                        .is_some_and(|style| style.line_style == PluginLineStyle::Dotted) =>
                {
                    Some(points)
                }
                _ => None,
            }
        }) {
            let points = trail
                .iter()
                .copied()
                .map(DroneFeedPosition::from)
                .collect::<Vec<_>>();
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
    validate_id(id).ok()?;
    Some(id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uav_sidc_matches_the_local_military_symbol_table() {
        let icon = selectable_main_icon("01", "110300").expect("UAV icon should be selectable");
        assert!(icon.path.contains("Unmanned"));
        assert!(is_uav_sidc(DRONE_UAV_SIDC));
    }

    #[test]
    fn feed_features_use_stable_ids_and_a_dotted_uav_trail() {
        let feed = DroneFeed {
            id: "alpha-1".to_owned(),
            callsign: "RAVEN 2".to_owned(),
            sidc: DRONE_UAV_SIDC.to_owned(),
            position: DroneFeedPosition {
                lat: 59.4,
                lon: 24.7,
            },
            trail: vec![
                DroneFeedPosition {
                    lat: 59.3,
                    lon: 24.6,
                },
                DroneFeedPosition {
                    lat: 59.4,
                    lon: 24.7,
                },
            ],
        };
        let symbol = symbol_feature(&feed);
        assert_eq!(symbol.id, "drone-feed/alpha-1/symbol");
        assert_eq!(
            symbol.position,
            Some(PluginPoint {
                lat: 59.4,
                lon: 24.7
            })
        );
        assert!(matches!(symbol.geometry, PluginGeometry::MilSymbol { .. }));
        let trail = trail_feature(&feed);
        assert_eq!(trail.id, "drone-feed/alpha-1/trail");
        assert!(
            matches!(trail.geometry, PluginGeometry::Freehand { ref points } if points.len() == 2)
        );
    }

    #[test]
    fn decoder_only_returns_owned_uav_symbols_and_their_dotted_trails() {
        let feed = DroneFeed {
            id: "alpha-1".to_owned(),
            callsign: "RAVEN 2".to_owned(),
            sidc: DRONE_UAV_SIDC.to_owned(),
            position: DroneFeedPosition {
                lat: 59.4,
                lon: 24.7,
            },
            trail: vec![
                DroneFeedPosition {
                    lat: 59.3,
                    lon: 24.6,
                },
                DroneFeedPosition {
                    lat: 59.4,
                    lon: 24.7,
                },
            ],
        };
        let make_object =
            |id: String, feature: PluginFeature, owner: Option<&str>| PluginMapObject {
                id,
                revision: 1,
                created_at: 0,
                updated_at: 0,
                received_at: 0,
                sender_uid: String::new(),
                groups: Vec::new(),
                internal: true,
                owner_plugin_id: owner.map(str::to_owned),
                payload: PluginMapPayload::Feature { feature },
            };
        let objects = vec![
            make_object(
                symbol_object_id("demo", &feed.id),
                symbol_feature(&feed),
                Some("demo"),
            ),
            make_object(
                trail_object_id("demo", &feed.id),
                trail_feature(&feed),
                Some("demo"),
            ),
            make_object(
                symbol_object_id("other", "beta"),
                symbol_feature(&DroneFeed::new(
                    "beta",
                    "OTHER",
                    DroneFeedPosition { lat: 0.0, lon: 0.0 },
                )),
                Some("other"),
            ),
        ];
        let feeds = decode_feeds("demo", &objects);
        assert_eq!(feeds.len(), 1);
        assert_eq!(feeds[0].id, "alpha-1");
        assert_eq!(feeds[0].callsign, "RAVEN 2");
        assert_eq!(feeds[0].trail, feed.trail);
    }

    #[test]
    fn rejects_invalid_ids_and_non_uav_symbols() {
        assert!(validate_id("..").is_err());
        assert!(validate_id("a/b").is_err());
        assert!(validate_id("demo~1").is_ok());
        let mut feed = DroneFeed::new("alpha", "RAVEN", DroneFeedPosition { lat: 0.0, lon: 0.0 });
        feed.sidc = "140301000011020000000000000000".to_owned();
        assert!(validate_feed(&feed).is_err());
    }
}
