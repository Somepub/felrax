mod gps;
mod plugin;

use galileo::Map;

use crate::{
    device::Device,
    felrax_message::{Envelope, StreamAnnounce, WebRtcSignal},
    gps::GpsLocation,
    map::{
        OverlayHandle,
        controller::{gps::GpsReceiver as _, plugin::PluginReceiver as _},
        layer::LayerManager,
        renderer::{MapRenderer, RenderEvent, RenderReceiver as _, RenderResult},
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

    pub fn map_changed() -> Self {
        Self {
            map_changed: true,
            ui_changed: true,
        }
    }

    pub fn ui_changed() -> Self {
        Self {
            map_changed: false,
            ui_changed: true,
        }
    }

    pub fn needs_repaint(&self) -> bool {
        self.map_changed || self.ui_changed
    }

    pub fn merge(&mut self, other: Self) {
        self.map_changed |= other.map_changed;
        self.ui_changed |= other.ui_changed;
    }
}

pub struct MapController {
    pub renderer: MapRenderer,
    pub overlay_state: OverlayHandle,
    pub device: Device,
}

impl MapController {
    pub fn new(layer_manager: LayerManager, overlay_state: OverlayHandle, device: Device) -> Self {
        Self {
            renderer: MapRenderer::new(layer_manager),
            overlay_state,
            device,
        }
    }

    pub fn init_layers(&mut self, map: &mut Map) -> Result<ControllerResult, PluginError> {
        let r = self
            .renderer
            .render(map, &self.overlay_state, RenderEvent::InitLayers)?;
        Ok(ControllerResult::from_render(r))
    }

    pub fn process(
        &mut self,
        map: &mut Map,
        event: ControllerEvent,
    ) -> Result<ControllerResult, PluginError> {
        match event {
            ControllerEvent::Gps(gps) => self.receive_gps(map, gps),
            ControllerEvent::Plugin(env) => self.receive_plugin(map, env),
        }
    }

    pub fn tick(&mut self, map: &mut Map) -> Result<ControllerResult, PluginError> {
        let r = self
            .renderer
            .render(map, &self.overlay_state, RenderEvent::TickPli)?;
        Ok(ControllerResult::from_render(r))
    }
}

impl ControllerResult {
    pub fn from_render(r: RenderResult) -> Self {
        Self {
            map_changed: r.map_changed,
            ui_changed: r.map_changed,
        }
    }
}
