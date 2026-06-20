mod gps;
mod plugin;

use galileo::Map;

use crate::{
    device::Device,
    felrax_message::{Envelope, Feature, StreamAnnounce, WebRtcSignal},
    gps::GpsLocation,
    map::{
        OverlayHandle,
        chat::ChatMessage,
        controller::{gps::GpsReceiver as _, plugin::PluginReceiver as _},
        layer::LayerManager,
    },
    plugin::PluginError,
};

#[derive(Debug, Clone)]
pub enum ControllerEvent {
    Gps(GpsLocation),
    Plugin(Envelope),
}

#[derive(Debug, Clone)]
pub enum CameraEvent {
    StreamAnnounce(StreamAnnounce),
    WebRtcSignal(WebRtcSignal),
}

#[derive(Debug, Clone)]
pub enum MapEvent {
    SelfLocation(GpsLocation),
    AddFeature(Feature),
    RemoveFeature(Feature),
    ChatMessage(ChatMessage),
    StreamAnnounce(StreamAnnounce),
    WebRtcSignal(WebRtcSignal),
}

pub struct MapController {
    pub layer_manager: LayerManager,
    pub overlay_state: OverlayHandle,
    pub device: Device,
}

impl MapController {
    pub fn new(layer_manager: LayerManager, overlay_state: OverlayHandle, device: Device) -> Self {
        Self {
            layer_manager,
            overlay_state,
            device,
        }
    }

    pub fn process(&mut self, map: &mut Map, event: ControllerEvent) -> Result<(), PluginError> {
        match event {
            ControllerEvent::Gps(gps) => {
                self.receive_gps(map, gps)?;
            }

            ControllerEvent::Plugin(env) => {
                self.receive_plugin(map, env)?;
            }
        }

        Ok(())
    }
}
