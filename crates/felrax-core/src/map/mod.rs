mod chat;
mod controller;
mod feature;
mod handler;
mod pli;
mod query;
mod renderer;
mod state;

use crate::{envelope::EnvelopeError, map::feature::FeatureError};
pub use chat::{ChatHandle, ChatMessage, ChatState};
pub use controller::{
    CameraEvent, CameraInput, CameraReceiver, ChatInput, ControllerResult, FeatureInput,
    GpsReceiver, InputEvent, InputReceiver, InteractionInput, MapController, NetworkReceiver,
};
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{Crs, NewGeoPoint as _, impls::GeoPoint2d},
};
pub use handler::{
    DrawMode, DrawingHandler, DrawingStateHandle, GraphicMetaHandle, GraphicMode, MarkerHandler,
    MarkerMode, MarkerStateHandle, MilGraphicHandler, SelectionHandler, create_draw_handler,
    create_graphic_handler, create_marker_handler, create_selection_handler,
};
pub use query::{FeatureHit, FeatureQuery};
pub use renderer::{RendererHandle, rasterize_symbol_rgba, rasterize_symbol_svg};
pub use state::MapStateHandle;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MapError {
    #[error(transparent)]
    Feature(#[from] FeatureError),
    #[error(transparent)]
    Envelope(#[from] EnvelopeError),
}

pub fn lat_lon_to_web_mercator(lat: f64, lon: f64) -> Point2 {
    Crs::EPSG3857
        .get_projection::<GeoPoint2d, Point2>()
        .and_then(|projection| projection.project(&GeoPoint2d::latlon(lat, lon)))
        .expect("failed to project lat/lon to EPSG:3857")
}

pub fn web_mercator_to_lat_lon(point: Point2) -> (f64, f64) {
    const WEB_MERCATOR_EARTH_RADIUS_M: f64 = 6_378_137.0;

    let x = point.x();
    let y = point.y();

    let lon = (x / WEB_MERCATOR_EARTH_RADIUS_M).to_degrees();
    let lat = (2.0 * (y / WEB_MERCATOR_EARTH_RADIUS_M).exp().atan() - std::f64::consts::FRAC_PI_2)
        .to_degrees();

    (lat, lon)
}

pub fn screen_px_to_symbol_diameter(map: &Map, desired_px: f32) -> f32 {
    desired_px * map.view().dpi_scale_factor().max(1.0)
}

pub fn screen_points_to_symbol_diameter_px(map: &Map, desired_points: f32) -> f32 {
    desired_points * map.view().dpi_scale_factor().max(1.0)
}
