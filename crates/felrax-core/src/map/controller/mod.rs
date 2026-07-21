mod camera;
mod chat;
mod feature;
mod gps;
mod input;
mod network;

use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{ChatMessage, Envelope, Feature, StreamAnnounce, StreamTransport},
    map::{
        MapError,
        renderer::{RenderEvent, RenderReceiver as _, RendererHandle},
        state::MapStateHandle,
    },
    network::publish,
    platform::gps::GpsLocation,
    profile::ProfileHandle,
    time::now_ts,
};
pub use camera::{CameraInput, CameraReceiver};
pub use chat::{ChatInput, ChatReceiver};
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
    pub renderer: RendererHandle,
    pub profile: ProfileHandle,
    last_pli_broadcast_at: Option<u64>,
}

impl MapController {
    pub fn new(profile: ProfileHandle) -> Self {
        Self {
            map_state: MapStateHandle::default(),
            renderer: RendererHandle::default(),
            profile,
            last_pli_broadcast_at: None,
        }
    }

    fn pli_report_due(&mut self, timestamp: u64) -> bool {
        let (enabled, interval) = {
            let profile = self.profile.read();
            (
                profile.settings.location_enabled,
                profile
                    .settings
                    .reporting_rate
                    .interval_seconds(profile.settings.manual_interval_seconds)
                    as u64,
            )
        };

        if !enabled {
            return false;
        }

        if let Some(last) = self.last_pli_broadcast_at {
            if timestamp >= last && timestamp - last < interval {
                return false;
            }
        }

        self.last_pli_broadcast_at = Some(timestamp);
        true
    }

    pub fn initialize(&mut self, map: &mut Map) -> Result<(), MapError> {
        self.renderer
            .write()
            .render(map, &self.map_state, RenderEvent::InitLayers)?;

        Ok(())
    }

    pub fn get_map_state(&self) -> &MapStateHandle {
        &self.map_state
    }

    pub fn broadcast_feature_added(&self, feature: Feature) {
        self.broadcast(|group| {
            EnvelopeBuilder::add_feature_command(
                &self.profile.read().identity,
                group,
                feature.clone(),
            )
        });
    }

    pub fn broadcast_feature_removed(&self, uid: String) {
        self.broadcast(|group| {
            EnvelopeBuilder::remove_feature_command(
                &self.profile.read().identity,
                group,
                uid.clone(),
            )
        });
    }

    pub fn broadcast_pli(&self, gps: &GpsLocation) {
        self.broadcast(|group| EnvelopeBuilder::pli(&self.profile.read().identity, group, &gps));
    }

    pub fn broadcast_stream_announce(
        &self,
        uid: &str,
        transport: StreamTransport,
        is_active: bool,
    ) {
        self.broadcast(|group| {
            let stream = StreamAnnounce {
                stream_uid: uid.to_string(),
                active: is_active,
                transport: transport as i32,
                stream_url: String::new(),
                multicast_group: if transport == StreamTransport::RtpUdp {
                    "239.255.42.99".to_string()
                } else {
                    String::new()
                },
                rtp_port: if transport == StreamTransport::RtpUdp {
                    5004
                } else {
                    0
                },
                sender_ip: String::new(),
            };

            EnvelopeBuilder::stream_announce(&self.profile.read().identity, group, stream)
        });
    }

    pub fn broadcast_chat_message(&self, to_uid: String, text: String, message_uid: String) {
        self.broadcast(|group| {
            EnvelopeBuilder::chat_message(
                &self.profile.read().identity,
                group,
                ChatMessage {
                    uid: message_uid.clone(),
                    recipient_uid: to_uid.clone(),
                    message: text.clone(),
                    ts: Some(now_ts()),
                },
            )
        });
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
