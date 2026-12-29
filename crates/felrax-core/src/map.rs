//! Map state, interaction, persistence, and rendering.

mod camera_startup;
mod chat;
mod controller;
mod feature;
mod feature_factory;
mod focus;
mod handler;
mod image_feature;
mod object_info;
mod persistence;
mod persistence_codec;
mod persistence_metrics;
mod pli;
mod query;
mod renderer;
mod route;
mod state;
mod symbol_size;
#[cfg(not(target_arch = "wasm32"))]
mod terrain_scene;
pub mod tiles;

#[cfg(not(target_arch = "wasm32"))]
pub mod source_import;
#[cfg(not(target_arch = "wasm32"))]
mod vector_tiles;

use crate::envelope::EnvelopeError;
pub use camera_startup::{CameraStartupAction, MapCameraStartup};
pub use chat::{ChatHandle, ChatMessage, ChatState};
pub(crate) use controller::RestoredMapObject;
pub use controller::{
    CameraEvent, CameraInput, CameraReceiver, ChatInput, ControllerResult, FeatureInput,
    GpsReceiver, GroupApplicationReceiver, InputEvent, InputReceiver, InteractionInput,
    MaintenanceInput, MapController,
};
pub use feature::{
    FeatureError, MAX_IMAGE_FEATURE_BYTES, MAX_IMAGE_FEATURE_DIMENSION, cache_image_feature_rgba,
    decode_image_feature, feature_milsymbol,
};
pub use feature_factory::{build_feature_at, quick_feature_style, quick_phosphor_icon_style};
pub use focus::{
    MapFocusViewport, focus_map_object, focus_map_position, follow_map_object, follow_map_position,
    follow_map_route, map_focus_screen_center, select_map_route,
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
pub use handler::{
    DrawMode, DrawingHandler, DrawingStateHandle, GraphicMetaHandle, GraphicMode, MarkerHandler,
    MarkerLabelSize, MarkerMode, MarkerStateHandle, MilGraphicHandler, SelectionHandler,
    create_draw_handler, create_graphic_handler, create_marker_handler, create_selection_handler,
    finish_graphic_placement,
};
pub use image_feature::{
    MAX_IMAGE_IMPORT_BYTES, prepare_image_feature, prepare_rgba_image_feature,
};
pub use object_info::{
    MapObjectInfo, MapObjectInfoStore, MapObjectPayload, TakDeliveryDestination,
};
pub(crate) use persistence::{LocalMapCheckpointStore, LocalMapStore};
pub use persistence_metrics::LocalPersistenceSnapshot;
pub use pli::{
    PLI_REMOVE_AFTER_SECS, PLI_STALE_AFTER_SECS, PliFreshness, PliLocationUpdate,
    PliSymbolAppearance,
};
pub use query::{FeatureHit, FeatureQuery};
pub use renderer::{
    MapObjectLayer, RendererHandle, rasterize_symbol_rgba, rasterize_symbol_rgba_contained,
    rasterize_symbol_rgba_with_outline, rasterize_symbol_svg, rasterize_vehicle_model_with_outline,
};
pub use renderer::{
    VEHICLE_MODEL_ASSET_PACK_BYTES, VehicleModelCategory, VehicleModelIdentity, vehicle_model_svg,
};
pub use route::{
    RouteHistoryStore, RoutePoint, RoutePointSource, RoutePointStatus, RouteState,
    RouteStateHandle, RouteTrack, route_points_connect, route_points_uncertain,
};
pub use state::{
    CameraUiEvent, MapClickContext, MapSelectionUiHandles, MapStateHandle, MapTaskUiRegistration,
    MapTaskUiRequest,
};
pub use symbol_size::MapSymbolSize;
#[cfg(not(target_arch = "wasm32"))]
pub use terrain_scene::{
    SceneDetail, configure_terrain_cache, scene_details, terrain_scene_enabled,
    toggle_drone_preview, toggle_scene_detail, toggle_terrain_scene,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MapError {
    #[error(transparent)]
    Feature(#[from] FeatureError),
    #[error(transparent)]
    Envelope(#[from] EnvelopeError),
}

pub const WEB_MERCATOR_ZOOM_0_RESOLUTION: f64 = 156_543.033_928_000_14;
pub const MIN_MAP_ZOOM: f64 = 0.0;
pub const MAX_MAP_ZOOM: f64 = 21.0;

pub fn web_mercator_resolution_for_zoom(zoom: f64, dpi_scale: f64) -> f64 {
    WEB_MERCATOR_ZOOM_0_RESOLUTION / 2.0_f64.powf(zoom.clamp(MIN_MAP_ZOOM, MAX_MAP_ZOOM))
        * dpi_scale.max(1.0)
}

pub fn web_mercator_zoom_for_resolution(resolution: f64, dpi_scale: f64) -> f64 {
    let logical_resolution = resolution / dpi_scale.max(1.0);
    (WEB_MERCATOR_ZOOM_0_RESOLUTION / logical_resolution.max(f64::EPSILON))
        .log2()
        .clamp(MIN_MAP_ZOOM, MAX_MAP_ZOOM)
}

pub fn lat_lon_to_web_mercator(lat: f64, lon: f64) -> Point2 {
    const R: f64 = 6_378_137.0;
    let latitude = lat.clamp(-85.05112878, 85.05112878).to_radians();
    Point2::new(
        R * lon.to_radians(),
        R * (std::f64::consts::FRAC_PI_4 + latitude / 2.0).tan().ln(),
    )
}

pub fn resolve_image_display_width_m(width_m: f64) -> f64 {
    MapSymbolSize::resolve_image_display_width_m(width_m)
}

pub fn image_world_corners(
    lat: f64,
    lon: f64,
    width_m: f64,
    image_width: u32,
    image_height: u32,
) -> [Point2; 4] {
    let center = lat_lon_to_web_mercator(lat, lon);
    let latitude_scale = lat
        .clamp(-85.05112878, 85.05112878)
        .to_radians()
        .cos()
        .abs()
        .max(0.01);
    let projected_width = resolve_image_display_width_m(width_m) / latitude_scale;
    let aspect_height = projected_width * image_height.max(1) as f64 / image_width.max(1) as f64;
    let half_width = projected_width * 0.5;
    let half_height = aspect_height * 0.5;
    [
        Point2::new(center.x() - half_width, center.y() - half_height),
        Point2::new(center.x() - half_width, center.y() + half_height),
        Point2::new(center.x() + half_width, center.y() + half_height),
        Point2::new(center.x() + half_width, center.y() - half_height),
    ]
}

// TODO:: Maybe there is a lib or galileo func for this?
pub fn web_mercator_to_lat_lon(point: Point2) -> (f64, f64) {
    const WEB_MERCATOR_EARTH_RADIUS_M: f64 = 6_378_137.0;

    let x = point.x();
    let y = point.y();

    let lon = (x / WEB_MERCATOR_EARTH_RADIUS_M).to_degrees();
    let lat = (2.0 * (y / WEB_MERCATOR_EARTH_RADIUS_M).exp().atan() - std::f64::consts::FRAC_PI_2)
        .to_degrees();

    (lat, lon)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn map_tiles_loading() -> bool {
    vector_tiles::is_busy()
}

#[cfg(test)]
mod zoom_resolution_tests {
    use super::{
        MIN_MAP_ZOOM, WEB_MERCATOR_ZOOM_0_RESOLUTION, web_mercator_resolution_for_zoom,
        web_mercator_zoom_for_resolution,
    };
    #[test]
    fn zoom_and_resolution_are_inverse_at_any_dpi() {
        for dpi in [1.0, 1.5, 2.0, 3.0] {
            let resolution = web_mercator_resolution_for_zoom(16.0, dpi);
            let zoom = web_mercator_zoom_for_resolution(resolution, dpi);
            assert!((zoom - 16.0).abs() < 1e-10);
        }
    }

    #[test]
    fn zoom_is_clamped_to_supported_range() {
        assert_eq!(
            web_mercator_resolution_for_zoom(-1.0, 1.0),
            WEB_MERCATOR_ZOOM_0_RESOLUTION
        );
        assert_eq!(
            web_mercator_zoom_for_resolution(f64::INFINITY, 1.0),
            MIN_MAP_ZOOM
        );
    }
}
#[cfg(target_arch = "wasm32")]
pub fn map_tiles_loading() -> bool {
    false
}
