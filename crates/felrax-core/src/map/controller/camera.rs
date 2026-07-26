use crate::{
    felrax_message::{StreamAnnounce, StreamTransport, WebRtcSignal},
    map::{
        MapError,
        controller::{CameraEvent, ControllerResult, MapController},
    },
};
use galileo::Map;

#[derive(Debug, Clone)]
pub enum CameraInput {
    StartStreaming {
        groups: Vec<crate::group::GroupId>,
        transport: StreamTransport,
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
            CameraEvent::StreamAnnounce { group_id, stream } => {
                self.receive_stream(group_id, stream)
            }
            CameraEvent::WebRtcSignal { group_id, signal } => self.receive_webrtc(group_id, signal),
        }
    }
}

impl MapController {
    fn receive_stream(
        &mut self,
        group_id: crate::group::GroupId,
        stream: StreamAnnounce,
    ) -> Result<ControllerResult, MapError> {
        let key = (group_id, stream.stream_uid.clone());
        let mut state = self.map_state.write();
        if stream.active {
            state.active_streams.insert(key, stream);
        } else {
            state.active_streams.remove(&key);
        }

        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
    fn receive_webrtc(
        &mut self,
        group_id: crate::group::GroupId,
        signal: WebRtcSignal,
    ) -> Result<ControllerResult, MapError> {
        let profile = self.profile.read();
        if !signal.to_uid.is_empty() && signal.to_uid != profile.identity.uid {
            return Ok(ControllerResult::unchanged());
        }

        if signal.from_uid == profile.identity.uid {
            return Ok(ControllerResult::unchanged());
        }

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        if signal.ts_ms > 0 && now_ms - signal.ts_ms > 60_000 {
            return Ok(ControllerResult::unchanged());
        }

        self.map_state
            .write()
            .pending_iroh_signals
            .push((group_id, signal));

        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
}
