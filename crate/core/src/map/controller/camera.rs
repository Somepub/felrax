use crate::{
    felrax_message::{StreamAnnounce, WebRtcSignal},
    map::controller::{CameraEvent, ControllerResult, MapController},
    plugin::PluginError,
};
use galileo::Map;

pub trait CameraReceiver {
    fn receive_camera(
        &mut self,
        map: &mut Map,
        event: CameraEvent,
    ) -> Result<ControllerResult, PluginError>;
}

impl CameraReceiver for MapController {
    fn receive_camera(
        &mut self,
        _map: &mut Map,
        event: CameraEvent,
    ) -> Result<ControllerResult, PluginError> {
        match event {
            CameraEvent::StreamAnnounce(stream) => self.receive_stream(stream),

            CameraEvent::WebRtcSignal(signal) => self.receive_webrtc(signal),
        }
    }
}

impl MapController {
    fn receive_stream(&mut self, stream: StreamAnnounce) -> Result<ControllerResult, PluginError> {
        self.overlay
            .write()
            .camera_events
            .push_back(CameraEvent::StreamAnnounce(stream));

        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }

    fn receive_webrtc(&mut self, signal: WebRtcSignal) -> Result<ControllerResult, PluginError> {
        if !signal.to_uid.is_empty() && signal.to_uid != self.device.uid {
            return Ok(ControllerResult::unchanged());
        }

        if signal.from_uid == self.device.uid {
            return Ok(ControllerResult::unchanged());
        }

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        if signal.ts_ms > 0 && now_ms - signal.ts_ms > 60_000 {
            return Ok(ControllerResult::unchanged());
        }

        self.overlay
            .write()
            .camera_events
            .push_back(CameraEvent::WebRtcSignal(signal));

        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
}
