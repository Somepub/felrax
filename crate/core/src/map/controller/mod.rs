mod camera;
mod chat;
mod feature;
mod gps;
mod input;
mod network;

use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{Envelope, Feature},
    map::{
        MapError,
        renderer::{MapRenderer, RenderEvent, RenderReceiver as _},
        state::MapStateHandle,
    },
    network::publish,
    platform::gps::GpsLocation,
    profile::ProfileHandle,
};
pub use camera::CameraReceiver;
pub use chat::ChatReceiver;
pub use feature::FeatureReceiver;
use galileo::Map;
pub use gps::GpsReceiver;
pub use input::{FeatureInput, InputEvent, InputReceiver, InteractionInput};
pub use network::NetworkReceiver;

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
    pub map_state: MapStateHandle,
    pub renderer: MapRenderer,
    pub profile: ProfileHandle,
}

impl MapController {
    pub fn new(profile: ProfileHandle) -> Self {
        Self {
            map_state: MapStateHandle::default(),
            renderer: MapRenderer::new(),
            profile,
        }
    }

    pub fn initialize(&mut self, map: &mut Map) -> Result<(), MapError> {
        self.renderer
            .render(map, &self.map_state, RenderEvent::InitLayers)?;

        Ok(())
    }

    pub fn get_map_state(&self) -> &MapStateHandle {
        &self.map_state
    }

    pub fn broadcast_feature_added(&self, feature: Feature) {
        self.broadcast(|group| {
            EnvelopeBuilder::feature_added(&self.profile.read().identity, group, feature.clone())
        });
    }

    pub fn broadcast_feature_removed(&self, uid: String) {
        self.broadcast(|group| {
            EnvelopeBuilder::feature_removed(&self.profile.read().identity, group, uid.clone())
        });
    }

    pub fn broadcast_pli(&self, gps: &GpsLocation) {
        self.broadcast(|group| EnvelopeBuilder::pli(&self.profile.read().identity, group, &gps));
    }

    pub fn broadcast<F>(&self, mut build: F)
    where
        F: FnMut(u32) -> Envelope,
    {
        let profile = self.profile.read();
        for group in profile.groups.active_send_groups() {
            publish(build(group));
        }
    }
}
