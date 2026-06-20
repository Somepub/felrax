pub mod events;
mod gps;
mod plugin;

use galileo::Map as GalileoMap;

use crate::{
    device::Device,
    map::{
        controller::events::ControllerEvent,
        renderer::{MapRenderer, RenderEvent, RenderReceiver as _},
        state::OverlayHandle,
    },
    plugin::PluginError,
};

use self::{gps::GpsReceiver as _, plugin::PluginReceiver as _};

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
    pub overlay_state: OverlayHandle,
    pub device: Device,
    pub renderer: MapRenderer,
}

impl MapController {
    pub fn new(overlay_state: OverlayHandle, device: Device) -> Self {
        Self {
            overlay_state,
            device,
            renderer: MapRenderer::new(),
        }
    }

    pub fn init_layers(&mut self, map: &mut GalileoMap) -> Result<ControllerResult, PluginError> {
        let result = self
            .renderer
            .render(map, &self.overlay_state, RenderEvent::InitLayers)?;

        Ok(ControllerResult {
            map_changed: result.map_changed,
            ui_changed: result.map_changed,
        })
    }

    pub fn process(
        &mut self,
        map: &mut GalileoMap,
        event: ControllerEvent,
    ) -> Result<ControllerResult, PluginError> {
        match event {
            ControllerEvent::Gps(gps) => self.receive_gps(map, gps),
            ControllerEvent::Plugin(env) => self.receive_plugin(map, env),
        }
    }

    pub fn process_queued(
        &mut self,
        map: &mut GalileoMap,
    ) -> Result<ControllerResult, PluginError> {
        let mut result = ControllerResult::unchanged();

        loop {
            let event = {
                let mut overlay = self.overlay_state.write();
                overlay.events.pop_front()
            };

            let Some(event) = event else {
                break;
            };

            result.merge(self.process(map, event)?);
        }

        Ok(result)
    }

    pub fn tick(&mut self, map: &mut GalileoMap) -> Result<ControllerResult, PluginError> {
        let result = self
            .renderer
            .render(map, &self.overlay_state, RenderEvent::TickPli)?;

        Ok(ControllerResult {
            map_changed: result.map_changed,
            ui_changed: result.map_changed,
        })
    }
}
