mod camera;
mod chat;
mod feature;
mod gps;
mod input;
mod network;

use crate::{
    device::Device,
    map::{
        renderer::{MapRenderer, RenderEvent, RenderReceiver as _},
        state::MapStateHandle,
    },
    plugin::{PluginError, bus::PluginBus},
};
pub use camera::CameraReceiver;
pub use chat::ChatReceiver;
pub use feature::FeatureReceiver;
use galileo::Map;
pub use gps::GpsReceiver;
pub use input::{FeatureInput, InputEvent, InputReceiver, InteractionInput};
pub use network::NetworkReceiver;
use prost::Message as _;

#[derive(Debug, Clone, Copy, Default)]
pub struct ControllerResult {
    pub map_changed: bool,
    pub ui_changed: bool,
}

impl ControllerResult {
    pub fn unchanged() -> Self {
        Self {
            map_changed: false,
            ui_changed: false,
        }
    }

    pub fn changed() -> Self {
        Self {
            map_changed: true,
            ui_changed: true,
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.map_changed |= other.map_changed;
        self.ui_changed |= other.ui_changed;
    }
}

#[derive(Debug, Clone)]
pub enum CameraEvent {
    StreamAnnounce(crate::felrax_message::StreamAnnounce),
    WebRtcSignal(crate::felrax_message::WebRtcSignal),
}

pub struct MapController {
    pub overlay: MapStateHandle,
    pub renderer: MapRenderer,
    pub device: Device,
    pub plugin_bus: Option<PluginBus>,
}

impl MapController {
    pub fn new(
        overlay: MapStateHandle,
        renderer: MapRenderer,
        device: Device,
        plugin_bus: Option<PluginBus>,
    ) -> Self {
        Self {
            overlay,
            renderer,
            device,
            plugin_bus,
        }
    }

    pub fn publish_envelope(
        &self,
        env: crate::felrax_message::Envelope,
    ) -> Result<(), PluginError> {
        if let Some(bus) = &self.plugin_bus {
            bus.submit_message(&env.encode_to_vec());
        }

        Ok(())
    }

    pub fn initialize(&mut self, map: &mut Map) -> Result<(), PluginError> {
        self.renderer
            .render(map, &self.overlay, RenderEvent::InitLayers)?;

        Ok(())
    }
}
