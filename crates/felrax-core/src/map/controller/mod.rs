mod camera;
mod chat;
mod feature;
mod gps;
mod input;
mod network;

use crate::{
    envelope::{EnvelopeBuilder, encrypt_group_envelope},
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
                profile.settings.location_enabled
                    && !profile.groups.active_location_groups().is_empty(),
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

    pub fn tick_pli(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        let render = self
            .renderer
            .write()
            .render(map, &self.map_state, RenderEvent::TickPli)?;
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }

    pub fn get_map_state(&self) -> &MapStateHandle {
        &self.map_state
    }

    pub fn broadcast_feature_added(&self, feature: Feature) {
        let groups = self.profile.read().groups.active_send_groups();
        self.broadcast_feature_added_to(feature, &groups);
    }

    pub fn broadcast_feature_added_to(&self, feature: Feature, groups: &[u32]) -> usize {
        self.broadcast_to(groups, |identity, group| {
            EnvelopeBuilder::add_feature_command(identity, group, feature.clone())
        })
    }

    pub fn broadcast_feature_removed(&self, uid: String) {
        let groups = self.profile.read().groups.active_send_groups();
        self.broadcast_feature_removed_to(uid, &groups);
    }

    pub fn broadcast_feature_removed_to(&self, uid: String, groups: &[u32]) {
        self.broadcast_to(groups, |identity, group| {
            EnvelopeBuilder::remove_feature_command(identity, group, uid.clone())
        });
    }

    pub fn broadcast_pli(&self, gps: &GpsLocation) -> usize {
        let groups = self
            .profile
            .read()
            .groups
            .active_location_groups()
            .into_iter()
            .map(|group| group.id)
            .collect::<Vec<_>>();
        self.broadcast_to(&groups, |identity, group| {
            EnvelopeBuilder::pli_command(identity, group, gps)
        })
    }

    pub fn broadcast_stream_announce(
        &self,
        uid: &str,
        transport: StreamTransport,
        is_active: bool,
    ) {
        let groups = self.profile.read().groups.active_send_groups();
        self.broadcast_to(&groups, |identity, group| {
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

            EnvelopeBuilder::stream_announce_command(identity, group, stream)
        });
    }

    pub fn broadcast_chat_message(&self, to_uid: String, text: String, message_uid: String) {
        let groups = self.profile.read().groups.active_send_groups();
        self.broadcast_to(&groups, |identity, group| {
            EnvelopeBuilder::chat_message_command(
                identity,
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

    pub fn broadcast_to<F>(&self, groups: &[u32], mut build: F) -> usize
    where
        F: FnMut(&crate::profile::Identity, u32) -> Envelope,
    {
        let profile = self.profile.read();
        let destinations = groups
            .iter()
            .filter_map(|group_id| {
                profile
                    .groups
                    .send_group(*group_id)
                    .map(|group| (group.id, group.passphrase.clone()))
            })
            .collect::<Vec<_>>();
        let identity = profile.identity.clone();
        drop(profile);

        let mut envelope_size = 0;
        for (group, passphrase) in destinations {
            match encrypt_group_envelope(build(&identity, group), &passphrase) {
                Ok(envelope) => {
                    envelope_size = envelope.encoded_len();
                    publish(envelope);
                }
                Err(error) => {
                    log::error!("Failed to encrypt envelope for group {group}: {error}");
                }
            }
        }
        envelope_size
    }
}
