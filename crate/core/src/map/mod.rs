pub mod chat;
pub mod controller;
pub mod feature;
pub mod handler;
pub mod pli;
pub mod query;
pub mod renderer;
pub mod state;

use crate::{
    envelope::EnvelopeError,
    map::{feature::FeatureError, renderer::MapRenderer, state::MapStateHandle},
    network::bus::NetworkBus,
};
pub use controller::MapController;
use galileo::Map;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MapError {
    #[error(transparent)]
    Feature(#[from] FeatureError),
    #[error(transparent)]
    Envelope(#[from] EnvelopeError),
}

pub fn create_renderer() -> MapRenderer {
    MapRenderer::new()
}

pub fn create_controller(
    overlay: MapStateHandle,
    device: crate::device::Device,
    plugin_bus: Option<NetworkBus>,
) -> MapController {
    let renderer = create_renderer();

    MapController::new(overlay, renderer, device, plugin_bus)
}

pub fn screen_points_to_symbol_diameter_px(map: &Map, points: f32) -> f32 {
    let dpi = map.view().dpi_scale_factor();

    points * dpi
}

pub fn screen_px_to_symbol_diameter(map: &Map, px: f32) -> f32 {
    let resolution = map.view().resolution();

    (px as f64 * resolution) as f32
}
