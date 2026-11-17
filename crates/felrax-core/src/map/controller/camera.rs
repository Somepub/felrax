//! Camera behavior for map controller.

use crate::{
    camera::VideoCodec,
    felrax_message::{CameraSignal, CameraSignalType, StreamAnnounce, StreamTransport},
    group::GroupId,
    map::{
        MapError,
        controller::{CameraEvent, ControllerResult, MapController},
        state::CameraUiEvent,
    },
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
    fn receive_stream(
        &mut self,
        group_id: GroupId,
        stream: StreamAnnounce,
        callsign: String,
        sent_at: u64,
    ) -> Result<ControllerResult, MapError> {
        let mut state = self.map_state.write();
        state.queue_camera_ui_event(CameraUiEvent::Stream {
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
        let profile = self.profile.read();
        if !signal.to_uid.is_empty() && signal.to_uid != profile.identity.uid {
            return Ok(ControllerResult::unchanged());
        }

        if signal.from_uid == profile.identity.uid {
            return Ok(ControllerResult::unchanged());
        }

        if signal.payload.starts_with("SRTP1:")
            && !profile.groups.entries.values().any(|group| {
                group.id == group_id
                    && group.protocol == crate::group::GroupProtocol::StaticGroupKey
            })
        {
            log::warn!(
                "Ignoring SRTP key offer outside an encrypted Felrax group sender={}",
                signal.from_uid
            );
            return Ok(ControllerResult::unchanged());
        }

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

        if CameraSignalType::try_from(signal.r#type).ok() != Some(CameraSignalType::Offer)
            || signal.payload.len() > 16 * 1024
        {
            return Ok(ControllerResult::unchanged());
        }

        self.map_state
            .write()
            .queue_camera_ui_event(CameraUiEvent::IrohOffer {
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
