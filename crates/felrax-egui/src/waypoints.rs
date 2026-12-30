//! Local waypoints and route annotations for embedded Felrax maps.
use eframe::egui::{self, FontId, Id, LayerId};
use std::collections::BTreeMap;

use felrax_core::felrax_message::{Feature, MarkerRoute, MilGraphic, Point, feature::Geom};
use felrax_core::map::{
    FeatureInput, MapObjectInfoStore, MapObjectPayload, quick_feature_style,
    rasterize_symbol_rgba_contained,
};
use felrax_core::map::{lat_lon_to_web_mercator, web_mercator_to_lat_lon};
use felrax_core::milgraphics::GraphicKind;
use felrax_core::runtime::RuntimeHandle;

use galileo::galileo_types::cartesian::{CartesianPoint2d as _, Point2};

pub use felrax_core::milgraphics::GraphicSidc as WaypointSymbol;

#[derive(Clone, Debug, PartialEq)]
pub struct Waypoint {
    pub position: (f64, f64),
    pub symbol: WaypointSymbol,
    pub speed_kmh: u32,
    pub color: galileo::Color,
}

/// Return a square RGBA thumbnail of a point with the same style as the map.
pub fn point_preview(symbol: WaypointSymbol, color: galileo::Color, side: u32) -> Option<Vec<u8>> {
    use felrax_core::milgraphics::{Cp, MilGraphic as Graphic, MilGraphicOptions};
    if symbol.kind() != GraphicKind::Point || !(1..=512).contains(&side) {
        return None;
    }
    let graphic = Graphic::with_options(
        symbol.sidc(),
        vec![Cp::new(0.0, 0.0)],
        MilGraphicOptions {
            stroke: format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b()),
            fill: String::new(),
            stroke_width: 4.0,
            ..Default::default()
        },
    );
    let image = rasterize_symbol_rgba_contained(graphic.as_svg(), side, side, 1.0)?;
    Some(image.rgba)
}

pub fn pick(
    view: &galileo::MapView,
    x: f32,
    y: f32,
    default_symbol: WaypointSymbol,
    objects: Option<&MapObjectInfoStore>,
    excluded_owner: &str,
) -> Option<((f64, f64), WaypointSymbol)> {
    if let Some(objects) = objects {
        objects
            .all()
            .filter(|object| object.owner_plugin_id.as_deref() != Some(excluded_owner))
            .filter_map(|object| {
                let symbol = match &object.payload {
                    MapObjectPayload::Feature(feature) => match &feature.geom {
                        Some(Geom::Milgraphic(graphic)) if graphic.control_points.len() == 1 => {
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

pub fn set_route(
    runtime: &RuntimeHandle,
    uid: String,
    owner: &str,
    waypoint: &Waypoint,
    update: bool,
    marker: &str,
) -> bool {
    let speed = runtime
        .renderer()
        .read()
        .route_speed(marker)
        .unwrap_or(waypoint.speed_kmh);
    let input = route_input(
        uid.clone(),
        owner,
        waypoint,
        update,
        marker.to_owned(),
        speed,
    );
    if !runtime.dispatcher().dispatch_feature(input) {
        return false;
    }
    runtime.renderer().write().set_marker_destination_color(
        marker,
        Some((&uid, waypoint.speed_kmh)),
        waypoint.color,
    );
    true
}

pub fn observe_fix(
    runtime: &RuntimeHandle,
    marker: &str,
    now_ms: u64,
    sample: Option<(u64, (f64, f64))>,
    uid: String,
    waypoint: &Waypoint,
) -> bool {
    let renderer = runtime.renderer();
    let Some(mut renderer) = renderer.try_write() else {
        return true;
    };
    let previous = renderer.route_speed(marker).unwrap_or(waypoint.speed_kmh);
    renderer.observe_route_fix(marker, now_ms, sample);
    let speed = renderer.route_speed(marker).unwrap_or(waypoint.speed_kmh);
    drop(renderer);
    previous == speed
        || runtime.dispatcher().dispatch_feature(route_input(
            uid,
            "",
            waypoint,
            true,
            marker.to_owned(),
            speed,
        ))
}

fn route_input(
    uid: String,
    owner: &str,
    waypoint: &Waypoint,
    update: bool,
    marker: String,
    speed_kmh: u32,
) -> FeatureInput {
    let mut input = feature_input(uid, owner, waypoint, update);
    if let FeatureInput::AddPlugin { feature, .. } | FeatureInput::Update { feature } = &mut input
        && let Some(Geom::Milgraphic(graphic)) = &mut feature.geom
    {
        graphic.route = Some(MarkerRoute {
            marker_uid: marker,
            speed_kmh,
        });
    }
    input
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
        pos: Some(point),
        style: Some(quick_feature_style(
            waypoint.color.to_u8_array(),
            false,
            0.0,
        )),
        geom: Some(Geom::Milgraphic(MilGraphic {
            route: None,
            drawing_resolution: 0.0,
            width: 0.0,
            sidc: waypoint.symbol.sidc().to_owned(),
            control_points: vec![point],
        })),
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
        .layer_painter(LayerId::new(
            egui::Order::Foreground,
            Id::unique("felrax-waypoints"),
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
            FontId::proportional(13.),
            text,
        );
    }
}
