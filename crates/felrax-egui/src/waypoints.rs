//! Local waypoints and route annotations for embedded Felrax maps.
use eframe::egui;
use std::collections::BTreeMap;

use felrax_core::felrax_message::{Feature, MilGraphic, Point, feature::Geom};
use felrax_core::map::FeatureInput;
use felrax_core::map::{lat_lon_to_web_mercator, web_mercator_to_lat_lon};
use felrax_core::milgraphics::GraphicKind;

use galileo::galileo_types::cartesian::{CartesianPoint2d as _, Point2};

pub use felrax_core::milgraphics::GraphicSidc as WaypointSymbol;

#[derive(Clone, Debug, PartialEq)]
pub struct Waypoint {
    pub position: (f64, f64),
    pub symbol: WaypointSymbol,
    pub speed_kmh: u32,
    pub color: galileo::Color,
}

pub fn pick(
    view: &galileo::MapView,
    x: f32,
    y: f32,
    default_symbol: WaypointSymbol,
    objects: Option<&felrax_core::map::MapObjectInfoStore>,
    excluded_owner: &str,
) -> Option<((f64, f64), WaypointSymbol)> {
    if let Some(objects) = objects {
        objects
            .all()
            .filter(|object| object.owner_plugin_id.as_deref() != Some(excluded_owner))
            .filter_map(|object| {
                let symbol = match &object.payload {
                    felrax_core::map::MapObjectPayload::Feature(feature) => match &feature.geom {
                        Some(felrax_core::felrax_message::feature::Geom::Milgraphic(graphic))
                            if graphic.control_points.len() == 1 =>
                        {
                            WaypointSymbol::from_code(&graphic.sidc)
                                .filter(|symbol| symbol.kind() == GraphicKind::Point)
                                .unwrap_or(default_symbol)
                        }
                        _ => default_symbol,
                    },
                    _ => default_symbol,
                };
                let (lat, lon) = object.position()?;
                let point = view.map_to_screen(lat_lon_to_web_mercator(lat, lon))?;
                let distance = (point.x() - f64::from(x)).hypot(point.y() - f64::from(y));
                (distance <= 18.).then_some((distance, (lat, lon), symbol))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, position, symbol)| (position, symbol))
    } else {
        view.screen_to_map(Point2::new(f64::from(x), f64::from(y)))
            .map(|point| (web_mercator_to_lat_lon(point), default_symbol))
    }
}

pub fn feature_input(
    uid: String,
    owner_plugin_id: &str,
    waypoint: &Waypoint,
    update: bool,
) -> FeatureInput {
    let point = Point {
        lat: waypoint.position.0,
        lon: waypoint.position.1,
    };
    let feature = Feature {
        uid,
        pos: Some(point.clone()),
        style: Some(felrax_core::map::quick_feature_style(
            waypoint.color.to_u8_array(),
            false,
            0.0,
        )),
        geom: Some(Geom::Milgraphic(MilGraphic {
            sidc: waypoint.symbol.sidc().to_owned(),
            control_points: vec![point],
        })),
        ..Default::default()
    };
    if update {
        FeatureInput::Update { feature }
    } else {
        FeatureInput::AddPlugin {
            feature,
            owner_plugin_id: owner_plugin_id.into(),
            persistent: false,
        }
    }
}

pub fn show_destination_labels(
    ui: &mut egui::Ui,
    view: &galileo::MapView,
    points: &BTreeMap<String, Waypoint>,
    feed: Option<&str>,
) {
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("felrax-waypoints"),
        ))
        .with_clip_rect(ui.clip_rect());
    let project = |position: (f64, f64)| {
        let point = view.map_to_screen(lat_lon_to_web_mercator(position.0, position.1))?;
        Some(egui::pos2(point.x() as f32, point.y() as f32))
    };
    let text = ui.visuals().text_color();
    for (id, waypoint) in points {
        if feed.is_some_and(|feed| feed != id) {
            continue;
        }
        let Some(end) = project(waypoint.position) else {
            continue;
        };
        painter.text(
            end + egui::vec2(0., -17.),
            egui::Align2::CENTER_BOTTOM,
            format!("{id} / {}", waypoint.symbol.label()),
            egui::FontId::proportional(13.),
            text,
        );
    }
}
