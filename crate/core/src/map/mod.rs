pub mod chat;
pub mod controller;
pub mod feature;
pub mod handler;
pub mod pli;
pub mod query;
pub mod renderer;
pub mod state;

use crate::{envelope::EnvelopeError, map::feature::FeatureError};
pub use controller::MapController;
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{Crs, GeoPoint as _, NewGeoPoint as _, impls::GeoPoint2d},
};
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

pub fn screen_points_to_symbol_diameter_px(map: &Map, points: f32) -> f32 {
    let dpi = map.view().dpi_scale_factor();

    points * dpi
}

pub fn screen_px_to_symbol_diameter(map: &Map, px: f32) -> f32 {
    let resolution = map.view().resolution();

    (px as f64 * resolution) as f32
}
