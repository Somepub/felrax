//! Camera behavior for map controller.

use super::helpers::command_publish_policy;
#[cfg(target_os = "android")]
use crate::camera::android::current_camera_offer_payload;
use crate::{
    camera::{VideoCodec, stream_announcement_is_fresh},
    envelope::EnvelopeBuilder,
    felrax_message::{
        CameraMediaKind, CameraSignal, CameraSignalType, StreamAnnounce, StreamTransport,
    },
    group::GroupId,
    map::{
        MapError,
        controller::{CameraEvent, ControllerResult, MapController},
        state::CameraUiEvent,
    },
    network::protocol_worker::OutboundGroupMessage,
};
use galileo::Map;

#[derive(Debug, Clone)]
pub enum CameraInput {
    StartStreaming {
        groups: Vec<GroupId>,
        transport: StreamTransport,
        codec: VideoCodec,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        iframe: u32,
        front: bool,
        #[cfg(not(target_os = "android"))]
        camera_device: usize,
    },
    StopStreaming {
        transport: StreamTransport,
        codec: VideoCodec,
    },
}

pub trait CameraReceiver {
    fn receive_camera(
        &mut self,
        map: &mut Map,
        event: CameraEvent,
    ) -> Result<ControllerResult, MapError>;
}

impl CameraReceiver for MapController {
    fn receive_camera(
        &mut self,
        _map: &mut Map,
        event: CameraEvent,
    ) -> Result<ControllerResult, MapError> {
        match event {
            CameraEvent::StreamAnnounce {
                group_id,
                stream,
                callsign,
                sent_at,
            } => self.receive_stream(group_id, stream, callsign, sent_at),
            CameraEvent::IrohOffer {
                group_id,
                signal,
                callsign,
            } => self.receive_iroh_offer(group_id, signal, callsign),
        }
    }
}

impl MapController {
    pub(super) fn publish_camera_offer_to_member(&self, group_id: GroupId, member_uid: &str) {
        let Some((sender_uid, _, codec)) = self.active_camera_stream.as_ref() else {
            return;
        };
        if sender_uid != &self.own_uid || !self.camera_stream_groups.contains(&group_id) {
            return;
        }

        #[cfg(target_os = "android")]
        let payload = current_camera_offer_payload();
        #[cfg(not(target_os = "android"))]
        let payload = self
            .camera_offer_payload
            .as_ref()
            .and_then(|payload| payload.lock().clone());

        let Some(payload) = payload else {
            log::warn!("Unable to send current camera offer to joined member; offer is not ready");
            return;
        };

        let now_ms = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let (identity, destination) = {
            let profile = self.profile.read();
            let destination = profile.groups.send_group(group_id).map(|group| {
                (
                    group.id,
                    group.name.clone(),
                    group.key_epoch,
                    group.protocol,
                )
            });
            (profile.identity.clone(), destination)
        };
        let Some((group_id, group_name, epoch, protocol)) = destination else {
            return;
        };
        let signal = CameraSignal {
            from_uid: identity.uid.clone(),
            to_uid: member_uid.to_owned(),
            r#type: CameraSignalType::Offer as i32,
            payload,
            ts_ms: now_ms,
            video_codec: *codec as i32,
            media_kind: CameraMediaKind::Video as i32,
        };
        let content = EnvelopeBuilder::camera_signal_command(&identity, group_id, 0, signal);
        let message = OutboundGroupMessage {
            group_id,
            group_name,
            protocol,
            epoch,
            summary: "action=send kind=camera-offer targeted=joined-member".to_owned(),
            policy: command_publish_policy(&content, group_id, &identity.uid),
            content,
            sequence: 0,
            publication: None,
            object_id: None,
            is_pli: false,
        };
        if !self.protocol_worker.submit_group_messages(vec![message]) {
            log::error!("Unable to queue current camera offer for joined group member");
        }
    }

    fn receive_stream(
        &mut self,
        group_id: GroupId,
        stream: StreamAnnounce,
        callsign: String,
        sent_at: u64,
    ) -> Result<ControllerResult, MapError> {
        if !stream_announcement_is_fresh(sent_at, crate::time::now_ts().seconds.max(0) as u64) {
            return Ok(ControllerResult::unchanged());
        }
        self.camera_ui_events.push(CameraUiEvent::Stream {
            group_id,
            stream,
            callsign,
            sent_at,
        });

        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
    fn receive_iroh_offer(
        &mut self,
        group_id: GroupId,
        signal: CameraSignal,
        callsign: String,
    ) -> Result<ControllerResult, MapError> {
        let now_ms = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        if signal.ts_ms <= 0
            || now_ms.saturating_sub(signal.ts_ms) > 60_000
            || signal.ts_ms.saturating_sub(now_ms) > 30_000
        {
            return Ok(ControllerResult::unchanged());
        }

        if signal.payload.len() > 16 * 1024 {
            return Ok(ControllerResult::unchanged());
        }

        if CameraMediaKind::try_from(signal.media_kind).ok() == Some(CameraMediaKind::Voice) {
            if matches!(
                CameraSignalType::try_from(signal.r#type).ok(),
                Some(CameraSignalType::Offer | CameraSignalType::Leave)
            ) && let Some(voice) = self.voice.as_ref()
            {
                voice.receive_signal(group_id, signal, callsign);
            }
            return Ok(ControllerResult {
                map_changed: false,
                ui_changed: true,
            });
        }

        if CameraSignalType::try_from(signal.r#type).ok() != Some(CameraSignalType::Offer) {
            return Ok(ControllerResult::unchanged());
        }

        self.camera_ui_events.push(CameraUiEvent::IrohOffer {
            group_id,
            signal,
            callsign,
        });

        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
}
